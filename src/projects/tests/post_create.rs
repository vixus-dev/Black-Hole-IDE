use super::*;
use crate::runtime::WakeCallback;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn write_mock_tool(dir: &Path, stem: &str, windows_cmd: &str, unix_sh: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let _ = unix_sh;
        let path = dir.join(format!("{stem}.cmd"));
        fs::write(&path, windows_cmd.replace('\n', "\r\n")).unwrap();
        path
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = windows_cmd;
        let path = dir.join(stem);
        fs::write(&path, unix_sh).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
        path
    }
}

fn collect_events_until_completed(
    worker: &PostCreateWorker,
    target_job_id: PostCreateJobId,
) -> Vec<PostCreateEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    while Instant::now() < deadline {
        let mut batch = worker.poll_events();
        if batch.is_empty()
            && let Some(next) = worker.recv_event_timeout(Duration::from_millis(250))
        {
            batch.push(next);
            batch.extend(worker.poll_events());
        }
        let mut completed = false;
        for event in batch {
            if matches!(
                &event,
                PostCreateEvent::Completed(summary) if summary.job_id == target_job_id
            ) {
                completed = true;
            }
            events.push(event);
        }
        if completed {
            return events;
        }
    }
    panic!("timeout aguardando conclusão do job {target_job_id}; eventos={events:?}");
}

#[test]
fn tool_probe_detects_available_and_missing_tools_and_runs_async_with_waker() {
    let base = temp_project_dir("tool-probe");
    let tools_dir = base.join("bin");
    fs::create_dir_all(&tools_dir).unwrap();

    let git_bin = write_mock_tool(
        &tools_dir,
        "git",
        "@echo off\nif \"%1\"==\"--version\" (\necho git version 2.47.1.windows.1\nexit /b 0\n)\nexit /b 1\n",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo \"git version 2.47.1\"\n  exit 0\nfi\nexit 1\n",
    );
    let mvn_bin = write_mock_tool(
        &tools_dir,
        "mvn",
        "@echo off\nif \"%1\"==\"--version\" (\necho Apache Maven 3.9.9\nexit /b 0\n)\nexit /b 1\n",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo \"Apache Maven 3.9.9\"\n  exit 0\nfi\nexit 1\n",
    );

    let mut available_sources = ToolProbeSources::isolated(None);
    available_sources.extra_search_dirs.push(tools_dir.clone());

    let wake_count = Arc::new(AtomicUsize::new(0));
    let waker: WakeCallback = {
        let wake_count = Arc::clone(&wake_count);
        Arc::new(move || {
            wake_count.fetch_add(1, Ordering::SeqCst);
        })
    };

    let handle = probe_creation_tools_with_async(available_sources, Some(waker));
    let detected = handle.wait();
    assert_eq!(wake_count.load(Ordering::SeqCst), 1);
    assert!(detected.git.available);
    assert_eq!(
        detected.git.executable.as_deref(),
        Some(crate::runtime::jvm_safe_path(&git_bin).as_path())
    );
    assert_eq!(
        detected.git.version.as_deref(),
        Some("git version 2.47.1.windows.1").or(Some("git version 2.47.1"))
    );
    assert!(detected.maven.available);
    assert_eq!(
        detected.maven.executable.as_deref(),
        Some(crate::runtime::jvm_safe_path(&mvn_bin).as_path())
    );
    assert_eq!(
        detected.maven.version.as_deref(),
        Some("Apache Maven 3.9.9")
    );

    // Sem ferramentas configuradas no ambiente isolado, ambas reportam indisponível.
    let missing = probe_creation_tools_with(&ToolProbeSources::isolated(None));
    assert!(!missing.git.available);
    assert!(missing.git.executable.is_none());
    assert!(!missing.maven.available);
    assert!(missing.maven.executable.is_none());

    // Maven encontrado sem JAVA_HOME global ainda deve sinalizar disponibilidade para o Wizard.
    let mvn_no_jdk_dir = base.join("bin-no-jdk");
    fs::create_dir_all(&mvn_no_jdk_dir).unwrap();
    let mvn_needs_jdk = write_mock_tool(
        &mvn_no_jdk_dir,
        "mvn",
        "@echo off\necho The JAVA_HOME environment variable is not defined correctly 1>&2\nexit /b 1\n",
        "#!/bin/sh\necho \"The JAVA_HOME environment variable is not defined correctly\" >&2\nexit 1\n",
    );
    let mut no_jdk_sources = ToolProbeSources::isolated(None);
    no_jdk_sources.maven_override = Some(mvn_needs_jdk);
    let no_jdk_res = probe_creation_tools_with(&no_jdk_sources);
    assert!(no_jdk_res.maven.available);
    assert!(no_jdk_res.maven.version.is_none());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn post_create_worker_runs_git_init_and_maven_wrapper_in_background_and_signals_refresh() {
    let base = temp_project_dir("post-create-ok");
    let project_root = base.join("orbital-maven");
    let cfg = MavenProjectConfig::advanced("orbital-maven", JavaVersionSpec::JAVA_21);
    scaffold_project(&project_root, &cfg).unwrap();

    let fake_jdk = base.join("jdk-21");
    fs::create_dir_all(fake_jdk.join("bin")).unwrap();

    let tools_dir = base.join("tools");
    fs::create_dir_all(&tools_dir).unwrap();

    let git_bin = write_mock_tool(
        &tools_dir,
        "git",
        "@echo off\nif \"%1\"==\"init\" (\n  mkdir .git 2>nul\n  echo ref: refs/heads/main> .git\\HEAD\n  echo Initialized empty Git repository\n  exit /b 0\n)\nexit /b 1\n",
        "#!/bin/sh\nif [ \"$1\" = \"init\" ]; then\n  mkdir -p .git\n  echo \"ref: refs/heads/main\" > .git/HEAD\n  exit 0\nfi\nexit 1\n",
    );
    let mvn_bin = write_mock_tool(
        &tools_dir,
        "mvn",
        "@echo off\nif not \"%1\"==\"-B\" exit /b 2\nif not \"%2\"==\"-N\" exit /b 3\nif not \"%3\"==\"wrapper:wrapper\" exit /b 4\nif \"%JAVA_HOME%\"==\"\" exit /b 5\nmkdir .mvn\\wrapper 2>nul\necho distributionUrl=https://repo.maven.apache.org/maven2> .mvn\\wrapper\\maven-wrapper.properties\necho @echo off> mvnw.cmd\necho #!/bin/sh> mvnw\nexit /b 0\n",
        "#!/bin/sh\nif [ \"$1\" = \"-B\" ] && [ \"$2\" = \"-N\" ] && [ \"$3\" = \"wrapper:wrapper\" ] && [ -n \"$JAVA_HOME\" ]; then\n  mkdir -p .mvn/wrapper\n  echo \"distributionUrl=https://repo.maven.apache.org\" > .mvn/wrapper/maven-wrapper.properties\n  echo \"#!/bin/sh\" > mvnw\n  echo \"@echo off\" > mvnw.cmd\n  exit 0\nfi\nexit 1\n",
    );

    let wake_count = Arc::new(AtomicUsize::new(0));
    let waker: WakeCallback = {
        let wake_count = Arc::clone(&wake_count);
        Arc::new(move || {
            wake_count.fetch_add(1, Ordering::SeqCst);
        })
    };

    let mut worker = PostCreateWorker::new(Some(waker));
    let mut request = PostCreateRequest::new(&project_root, "orbital-maven");
    request.run_git_init = true;
    request.generate_maven_wrapper = true;
    request.jdk_home = Some(fake_jdk.clone());

    let mut sources = ToolProbeSources::isolated(Some(fake_jdk));
    sources.git_override = Some(git_bin);
    sources.maven_override = Some(mvn_bin);

    let job_id = worker.submit_with_tools(request, sources);
    let events = collect_events_until_completed(&worker, job_id);

    assert!(wake_count.load(Ordering::SeqCst) >= 4);
    assert!(matches!(
        &events[0],
        PostCreateEvent::Started { job_id: id, .. } if *id == job_id
    ));
    assert!(events.iter().any(|ev| matches!(
        ev,
        PostCreateEvent::StepFinished {
            step: PostCreateStep::GitInit,
            outcome: PostCreateStepOutcome::Succeeded { .. },
            refresh_explorer: true,
            ..
        }
    )));
    assert!(events.iter().any(|ev| matches!(
        ev,
        PostCreateEvent::StepFinished {
            step: PostCreateStep::MavenWrapper,
            outcome: PostCreateStepOutcome::Succeeded { .. },
            refresh_explorer: true,
            ..
        }
    )));

    let summary = match events.last() {
        Some(PostCreateEvent::Completed(summary)) => summary,
        other => panic!("esperado Completed no final, recebido {other:?}"),
    };
    assert!(!summary.has_warnings());
    assert!(summary.refresh_explorer);
    assert!(project_root.join(".git/HEAD").is_file());
    assert!(project_root.join("mvnw").is_file());
    assert!(project_root.join("mvnw.cmd").is_file());
    assert!(
        project_root
            .join(".mvn/wrapper/maven-wrapper.properties")
            .is_file()
    );
    assert!(project_root.join("pom.xml").is_file());
    assert!(project_root.join(".black-hole/project.dat").is_file());

    worker.shutdown();
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn post_create_worker_preserves_project_intact_on_offline_or_missing_tool_failures() {
    let base = temp_project_dir("post-create-offline");
    let project_root = base.join("offline-app");
    let cfg = MavenProjectConfig::advanced("offline-app", JavaVersionSpec::JAVA_21);
    scaffold_project(&project_root, &cfg).unwrap();

    // Captura todo o conteúdo original antes de executar o pós-processamento.
    let before_snapshot: BTreeMap<String, DiskEntrySnapshot> = collect_disk_tree(&project_root);

    let tools_dir = base.join("tools");
    fs::create_dir_all(&tools_dir).unwrap();
    let git_ok = write_mock_tool(
        &tools_dir,
        "git",
        "@echo off\nmkdir .git 2>nul\necho ref: refs/heads/main> .git\\HEAD\nexit /b 0\n",
        "#!/bin/sh\nmkdir -p .git\necho \"ref: refs/heads/main\" > .git/HEAD\nexit 0\n",
    );
    let mvn_offline = write_mock_tool(
        &tools_dir,
        "mvn",
        "@echo off\necho [ERROR] Failed to execute goal: java.net.UnknownHostException: repo.maven.apache.org 1>&2\nexit /b 1\n",
        "#!/bin/sh\necho \"[ERROR] Failed to execute goal: java.net.UnknownHostException: repo.maven.apache.org\" >&2\nexit 1\n",
    );

    let mut worker = PostCreateWorker::new(None);
    let mut request = PostCreateRequest::new(&project_root, "offline-app");
    request.run_git_init = true;
    request.generate_maven_wrapper = true;

    let mut sources = ToolProbeSources::isolated(None);
    sources.git_override = Some(git_ok);
    sources.maven_override = Some(mvn_offline);

    let job_id = worker.submit_with_tools(request, sources);
    let events = collect_events_until_completed(&worker, job_id);
    let summary = match events.last() {
        Some(PostCreateEvent::Completed(summary)) => summary.clone(),
        other => panic!("esperado Completed, recebido {other:?}"),
    };

    assert!(summary.git_result.as_ref().unwrap().is_succeeded());
    assert!(summary.maven_wrapper_result.as_ref().unwrap().is_warning());
    assert!(summary.has_warnings());
    assert!(summary.refresh_explorer);
    assert!(
        summary.warnings()[0]
            .to_ascii_lowercase()
            .contains("offline")
            || summary.warnings()[0].to_ascii_lowercase().contains("rede")
    );

    // Todos os arquivos originais do projeto permanecem byte-a-byte intactos.
    let after_snapshot = collect_disk_tree(&project_root);
    for (rel_path, expected_entry) in &before_snapshot {
        assert_eq!(
            after_snapshot.get(rel_path),
            Some(expected_entry),
            "arquivo original alterado ou removido após falha do mvnw: {rel_path}"
        );
    }

    // Sem pom.xml (projeto Java simples), pedir mvnw retorna aviso claro e não falha nem apaga nada.
    let java_root = base.join("java-sem-pom");
    let java_cfg = JavaProjectConfig::simple("java-sem-pom", JavaVersionSpec::JAVA_21);
    scaffold_project(&java_root, &java_cfg).unwrap();
    let java_before = collect_disk_tree(&java_root);

    let mut java_req = PostCreateRequest::new(&java_root, "java-sem-pom");
    java_req.generate_maven_wrapper = true;
    let java_job = worker.submit_with_tools(java_req, ToolProbeSources::isolated(None));
    let java_events = collect_events_until_completed(&worker, java_job);
    let java_summary = match java_events.last() {
        Some(PostCreateEvent::Completed(s)) => s.clone(),
        other => panic!("esperado Completed, recebido {other:?}"),
    };
    assert!(java_summary.has_warnings());
    assert!(!java_summary.refresh_explorer);
    assert_eq!(collect_disk_tree(&java_root), java_before);

    // Sem tarefas selecionadas, completa imediatamente sem refresh e sem avisos.
    let mut noop_req = PostCreateRequest::new(&java_root, "java-sem-pom");
    noop_req.run_git_init = false;
    noop_req.generate_maven_wrapper = false;
    let noop_job = worker.submit_with_tools(noop_req, ToolProbeSources::isolated(None));
    let noop_events = collect_events_until_completed(&worker, noop_job);
    let noop_summary = match noop_events.last() {
        Some(PostCreateEvent::Completed(s)) => s.clone(),
        other => panic!("esperado Completed, recebido {other:?}"),
    };
    assert!(!noop_summary.has_warnings());
    assert!(!noop_summary.refresh_explorer);
    assert!(noop_summary.git_result.is_none());
    assert!(noop_summary.maven_wrapper_result.is_none());

    worker.shutdown();
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn real_git_init_smoke_when_git_is_installed_on_host() {
    let base = temp_project_dir("real-git-init");
    let mut git_only_sources = ToolProbeSources::system(None);
    git_only_sources.maven_override = Some(base.join("skip-mvn-probe"));
    let tools = probe_creation_tools_with_async(git_only_sources, None).wait();
    if !tools.git.available {
        let _ = fs::remove_dir_all(&base);
        return;
    }

    let project_root = base.join("real-git-java");
    let cfg = JavaProjectConfig::advanced("real-git-java", JavaVersionSpec::JAVA_21);
    scaffold_project(&project_root, &cfg).unwrap();

    let mut worker = PostCreateWorker::new(None);
    let mut req = PostCreateRequest::new(&project_root, "real-git-java");
    req.run_git_init = true;

    let job_id = worker.submit(req);
    let events = collect_events_until_completed(&worker, job_id);
    let summary = match events.last() {
        Some(PostCreateEvent::Completed(s)) => s.clone(),
        other => panic!("esperado Completed, recebido {other:?}"),
    };

    assert!(summary.git_result.as_ref().unwrap().is_succeeded());
    assert!(summary.refresh_explorer);
    assert!(project_root.join(".git").is_dir());
    assert!(project_root.join("src/Main.java").is_file());

    worker.shutdown();
    let _ = fs::remove_dir_all(&base);
}

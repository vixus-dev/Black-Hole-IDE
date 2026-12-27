use super::*;

#[test]
fn inv04_matrix_all_eight_cases_and_ui_flows() {
    let mut app = new_headless_app();
    let proj_dir = temp_project_dir("inv04");
    let main_file = proj_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_V1");
    }
}"#,
    )
    .unwrap();

    let root_node = read_project_tree(&proj_dir).unwrap();
    app.explorer.projects.push(root_node);
    app.open_path(main_file.clone());
    let doc_id = app.editor.active;

    // Case 6 (CEN-UI-08): auto_save_run = false, dirty file, NO prior valid build
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_UNSAVED");
    }
}"#
    .to_owned();
    app.trigger_run();
    let plan_case6 = app
        .exec
        .pre_run_modal
        .as_ref()
        .expect("modal must open in Case 6");
    assert!(
        plan_case6.last_valid_snapshot.is_none(),
        "no valid snapshot should exist yet"
    );
    assert_eq!(app.exec.instances.len(), 0);

    // Case 8 (CEN-UI-10): user cancels modal -> stays dirty, nothing launched
    app.exec.pre_run_modal = None;
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty()
    );
    assert_eq!(app.exec.instances.len(), 0);

    // Revert buffer to clean V1 and test Case 4 (CEN-UI-06): auto_save_run = false, clean project
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = fs::read_to_string(&main_file).unwrap();
    app.trigger_run();
    assert!(app.exec.pre_run_modal.is_none());
    assert_eq!(app.exec.instances.len(), 1);
    let inst1 = app.exec.instances[0].id;
    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        matches!(a.exec.instances[0].state, RunState::Exited { code: 0 })
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst1)
            .unwrap()
            .combined_text()
            .contains("OUT_V1")
    );

    // Case 5 (CEN-UI-07): auto_save_run = false, dirty file, valid build V1 exists -> run V1 snapshot
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_V2_DIRTY");
    }
}"#
    .to_owned();
    app.trigger_run();
    let snap_v1 = app
        .exec
        .pre_run_modal
        .take()
        .expect("modal must open in Case 5")
        .last_valid_snapshot
        .expect("V1 snapshot must be offered");
    app.begin_snapshot_run(snap_v1);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty(),
        "dirty buffer must remain unsaved when running previous valid snapshot"
    );
    let inst2 = app.exec.active_instance.unwrap();
    assert!(wait_app_until(&mut app, Duration::from_secs(10), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst2 && matches!(s.state, RunState::Exited { code: 0 }))
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst2)
            .unwrap()
            .combined_text()
            .contains("OUT_V1")
    );

    // Case 7 (CEN-UI-09): auto_save_run = false, user chooses Save & Run on broken syntax -> fails build, does NOT run V1
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text =
        "public class Main { public static void main(String[] a) { ERRO_SINTAXE } }".to_owned();
    app.trigger_run();
    let plan_case7 = app
        .exec
        .pre_run_modal
        .take()
        .expect("modal must open in Case 7");
    assert!(app.commit_dirty_documents_for_run(&plan_case7.dirty_doc_ids));
    let refreshed_doc = app.editor.target_document().cloned().unwrap();
    let fresh_plan7 = app.exec.runtime.prepare_run_preflight(
        &refreshed_doc,
        &app.editor.documents,
        &app.explorer.projects,
    );
    app.begin_build_and_run(fresh_plan7);
    let inst3 = app.exec.active_instance.unwrap();
    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst3 && matches!(s.state, RunState::Failed { .. }))
    }));
    assert!(!app.exec.diagnostics.is_empty());
    assert!(
        !app.exec
            .runtime
            .instance_output(inst3)
            .unwrap()
            .combined_text()
            .contains("OUT_V1")
    );

    // Case 2 & Case 1 (CEN-UI-04 & CEN-UI-03): auto_save_run = true, dirty -> saves automatically and runs V2
    app.ui.auto_save_run = true;
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_AUTOSAVE_V2");
    }
}"#
    .to_owned();
    app.trigger_run();
    assert!(app.exec.pre_run_modal.is_none());
    assert!(
        !app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty()
    );
    let inst4 = app.exec.active_instance.unwrap();
    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst4 && matches!(s.state, RunState::Exited { code: 0 }))
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst4)
            .unwrap()
            .combined_text()
            .contains("OUT_AUTOSAVE_V2")
    );

    // Case 3 (CEN-UI-05): auto_save_run = true, external conflict causes save failure -> aborts run, keeps dirty
    let instance_count_before = app.exec.instances.len();
    fs::write(&main_file, "// mudanca externa conflitante\n").unwrap();
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = "// edicao local conflitante\n".to_owned();
    app.trigger_run();
    assert!(app.ui.error.is_some(), "conflict error must be surfaced");
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty(),
        "buffer must remain dirty on save failure"
    );
    assert_eq!(
        app.exec.instances.len(),
        instance_count_before,
        "no new instance may start when auto-save fails"
    );
}

#[test]
fn window_close_d3_terminates_active_java_processes() {
    let mut app = new_headless_app();
    let proj_dir = temp_project_dir("close-d3");
    let main_file = proj_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"public class Main {
    public static void main(String[] args) throws Exception {
        System.out.println("SLEEPING_START");
        Thread.sleep(60000);
    }
}"#,
    )
    .unwrap();

    let root_node = read_project_tree(&proj_dir).unwrap();
    app.explorer.projects.push(root_node);
    app.open_path(main_file);
    app.trigger_run();
    let inst_id = app.exec.active_instance.unwrap();

    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        a.exec
            .runtime
            .instance_output(inst_id)
            .is_some_and(|o| o.combined_text().contains("SLEEPING_START"))
    }));
    let pid = app.exec.instances[0]
        .pid
        .expect("running instance must have PID");
    assert!(pid > 0);

    // Simulate window close D3 policy
    app.exec.runtime.shutdown_all();

    let stopped = wait_app_until(&mut app, Duration::from_secs(5), |a| {
        !matches!(
            a.exec.runtime.instance_state(inst_id),
            Some(RunState::Running { .. } | RunState::Preparing)
        )
    });
    assert!(
        stopped,
        "active Java process must terminate on shutdown_all"
    );
}

#[test]
fn pre_run_modal_receives_async_snapshot_discovery_and_shows_preparing_state() {
    let mut app = new_headless_app();
    let proj_dir = temp_project_dir("async-preflight-modal");
    let src_dir = proj_dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_file = src_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("ASYNC_MODAL_V1");
    }
}"#,
    )
    .unwrap();

    let jdk = app.exec.runtime.jdk_status().unwrap();
    let snap_classes = proj_dir
        .join(".black-hole")
        .join("build")
        .join("snapshots")
        .join("snap-03")
        .join("classes");
    fs::create_dir_all(&snap_classes).unwrap();
    assert!(
        std::process::Command::new(&jdk.javac_bin)
            .args(["-encoding", "UTF-8", "-d"])
            .arg(&snap_classes)
            .arg(&main_file)
            .status()
            .unwrap()
            .success()
    );

    let root_node = read_project_tree(&proj_dir).unwrap();
    app.explorer.projects.push(root_node);
    app.open_path(main_file.clone());
    let doc_id = app.editor.active;

    // Edição não salva com auto_save_run = false: modal deve abrir imediatamente sem varrer disco,
    // e receber Build #3 assim que o worker concluir a descoberta em background.
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("DIRTY_V2");
    }
}"#
    .to_owned();

    app.trigger_run();
    let modal_initial = app
        .exec
        .pre_run_modal
        .as_ref()
        .expect("modal must open immediately");
    assert!(
        modal_initial.last_valid_snapshot.is_none(),
        "initial preflight in modal must not perform synchronous disk scan"
    );

    assert!(wait_app_until(&mut app, Duration::from_secs(5), |a| {
        a.exec
            .pre_run_modal
            .as_ref()
            .and_then(|m| m.last_valid_snapshot.as_ref())
            .is_some_and(|s| s.build_number == 3)
    }));

    let snap = app
        .exec
        .pre_run_modal
        .take()
        .unwrap()
        .last_valid_snapshot
        .unwrap();
    app.begin_snapshot_run(snap);
    let inst_snap = app.exec.active_instance.unwrap();
    assert!(matches!(
        app.exec
            .instances
            .iter()
            .find(|s| s.id == inst_snap)
            .unwrap()
            .state,
        RunState::Preparing
    ));
    assert!(wait_app_until(&mut app, Duration::from_secs(10), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst_snap && matches!(s.state, RunState::Exited { code: 0 }))
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst_snap)
            .unwrap()
            .combined_text()
            .contains("ASYNC_MODAL_V1")
    );
}

#[test]
fn workspace_project_jdk_override_compiles_and_runs_without_altering_workspace_jdk() {
    let mut app = new_headless_app();
    let proj_dir = temp_project_dir("proj-jdk-override");
    let src_dir = proj_dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_file = src_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("WORKSPACE_PROJ_JDK_OK");
    }
}"#,
    )
    .unwrap();

    let real_jdk = app.exec.runtime.jdk_status().unwrap();
    let missing_ws_jdk = proj_dir.join("absent-ws-jdk");

    let mut manifest = app.workspace.store.create_workspace("WS MultiJDK").unwrap();
    manifest.settings.jdk_home = Some(missing_ws_jdk.clone());
    manifest
        .projects
        .push(crate::workspace::WorkspaceProjectRef {
            id: "proj-1".to_owned(),
            path: proj_dir.clone(),
            label: Some("Projeto A".to_owned()),
            jdk_home: Some(real_jdk.home.clone()),
        });
    app.workspace.store.save_workspace(&manifest).unwrap();
    app.activate_workspace_manifest(manifest, false);
    app.wait_for_tree_scan();

    assert!(wait_app_until(&mut app, Duration::from_secs(5), |a| {
        matches!(a.exec.runtime.cached_jdk_status(), Some(Err(_)))
    }));

    app.open_path(main_file);
    app.trigger_run();
    let inst_id = app
        .exec
        .active_instance
        .expect("projeto com jdk_home próprio deve iniciar execução");
    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst_id && matches!(s.state, RunState::Exited { code: 0 }))
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst_id)
            .unwrap()
            .combined_text()
            .contains("WORKSPACE_PROJ_JDK_OK")
    );
    assert_eq!(
        app.exec.runtime.custom_jdk_home().as_deref(),
        Some(missing_ws_jdk.as_path())
    );
    assert!(matches!(app.exec.runtime.cached_jdk_status(), Some(Err(_))));
}

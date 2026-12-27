use super::coordinator::{
    SharedState, fail_instance, get_instance_handle, push_event, push_system_line,
};
use super::java_source::{
    collect_project_sources_from_inputs_cached, detect_maven_module, detect_source_roots_for_path,
    normalized_path_key,
};
use super::jdk::probe_jdk;
use super::launcher::spawn_java_instance;
use super::project_config::resolve_project_runtime_config;
use super::snapshot_cache::{
    discover_last_valid_snapshot_cancellable, preload_disk_source_cache_from_latest_snapshot,
    resolve_maven_cp_for_snapshot_run,
};
use super::types::{
    BuildMode, JdkInfo, ProjectKey, RunInstanceId, RunPreflight, RunTargetPlan, RuntimeEvent,
    SnapshotSummary, SourceInput, StreamKind, WakeCallback,
};
use super::worker_build::execute_build_and_run_with_jdk;
use crate::documents::same_file_path;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};

pub(super) enum WorkerCommand {
    ProbeJdk {
        seq: u64,
        custom_jdk: Option<PathBuf>,
        is_custom: bool,
    },
    DiscoverSnapshot {
        generation: u64,
        project_key: ProjectKey,
        main_source_hint: Option<String>,
        active_doc_path: Option<PathBuf>,
        open_java_docs: Vec<SourceInput>,
        workspace_project_jdk: Option<PathBuf>,
        workspace_jdk_home: Option<PathBuf>,
    },
    #[cfg_attr(not(test), allow(dead_code))]
    BuildAndRun {
        instance_id: RunInstanceId,
        plan: RunTargetPlan,
        workspace_project_jdk: Option<PathBuf>,
        custom_jdk: Option<PathBuf>,
        workspace_libs: Vec<PathBuf>,
    },
    PrepareAndRun {
        instance_id: RunInstanceId,
        preflight: RunPreflight,
        workspace_project_jdk: Option<PathBuf>,
        custom_jdk: Option<PathBuf>,
        workspace_libs: Vec<PathBuf>,
    },
    RunSnapshot {
        instance_id: RunInstanceId,
        snapshot: SnapshotSummary,
        workspace_project_jdk: Option<PathBuf>,
        custom_jdk: Option<PathBuf>,
    },
    Shutdown,
}

pub(super) fn launcher_worker_loop(
    rx: mpsc::Receiver<WorkerCommand>,
    shared: Arc<Mutex<SharedState>>,
    waker: WakeCallback,
    jdk_probe_done: Arc<(Mutex<u64>, Condvar)>,
    discovery_gen: Arc<AtomicU64>,
) {
    while let Ok(command) = rx.recv() {
        match command {
            WorkerCommand::ProbeJdk {
                seq,
                custom_jdk,
                is_custom,
            } => {
                let status = probe_jdk(custom_jdk.as_deref());
                if let Ok(mut guard) = shared.lock()
                    && guard.custom_jdk_home == custom_jdk
                {
                    guard.cached_jdk_status = Some(status.clone());
                }
                let (lock, cvar) = &*jdk_probe_done;
                if let Ok(mut done) = lock.lock() {
                    if seq > *done {
                        *done = seq;
                    }
                    cvar.notify_all();
                }
                push_event(
                    &shared,
                    &waker,
                    RuntimeEvent::JdkStatusUpdated { status, is_custom },
                );
            }
            WorkerCommand::DiscoverSnapshot {
                generation,
                project_key,
                main_source_hint,
                active_doc_path,
                open_java_docs,
                workspace_project_jdk,
                workspace_jdk_home,
            } => {
                handle_discover_snapshot(
                    generation,
                    project_key,
                    main_source_hint,
                    active_doc_path,
                    open_java_docs,
                    workspace_project_jdk,
                    workspace_jdk_home,
                    &shared,
                    &waker,
                    &discovery_gen,
                );
            }
            WorkerCommand::BuildAndRun {
                instance_id,
                plan,
                workspace_project_jdk,
                custom_jdk,
                workspace_libs,
            } => {
                handle_build_and_run(
                    instance_id,
                    plan,
                    workspace_project_jdk,
                    custom_jdk,
                    workspace_libs,
                    &shared,
                    &waker,
                );
            }
            WorkerCommand::PrepareAndRun {
                instance_id,
                preflight,
                workspace_project_jdk,
                custom_jdk,
                workspace_libs,
            } => {
                handle_prepare_and_run(
                    instance_id,
                    preflight,
                    workspace_project_jdk,
                    custom_jdk,
                    workspace_libs,
                    &shared,
                    &waker,
                );
            }
            WorkerCommand::RunSnapshot {
                instance_id,
                snapshot,
                workspace_project_jdk,
                custom_jdk,
            } => {
                handle_run_snapshot(
                    instance_id,
                    snapshot,
                    workspace_project_jdk,
                    custom_jdk,
                    &shared,
                    &waker,
                );
            }
            WorkerCommand::Shutdown => break,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_discover_snapshot(
    generation: u64,
    project_key: ProjectKey,
    main_source_hint: Option<String>,
    active_doc_path: Option<PathBuf>,
    open_java_docs: Vec<SourceInput>,
    workspace_project_jdk: Option<PathBuf>,
    workspace_jdk_home: Option<PathBuf>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
    discovery_gen: &Arc<AtomicU64>,
) {
    if discovery_gen.load(Ordering::Acquire) != generation {
        return;
    }
    if let Some(cached) = shared
        .lock()
        .ok()
        .and_then(|s| s.last_valid_snapshots.get(&project_key).cloned())
        && cached.classes_dir.is_dir()
        && cached.extra_classpath.iter().all(|p| p.exists())
    {
        push_event(
            shared,
            waker,
            RuntimeEvent::SnapshotDiscovered {
                project_key,
                snapshot: cached,
            },
        );
        return;
    }

    let cancelled = || discovery_gen.load(Ordering::Acquire) != generation;
    let Some(discovered) = discover_last_valid_snapshot_cancellable(
        &project_key,
        main_source_hint.as_deref(),
        active_doc_path.as_deref(),
        &open_java_docs,
        workspace_project_jdk.as_deref(),
        workspace_jdk_home.as_deref(),
        &cancelled,
    ) else {
        return;
    };
    if cancelled() {
        return;
    }

    if let Ok(mut guard) = shared.lock() {
        guard
            .snapshots_by_id
            .insert(discovered.id, discovered.clone());
        guard
            .last_valid_snapshots
            .insert(project_key.clone(), discovered.clone());
    }
    push_event(
        shared,
        waker,
        RuntimeEvent::SnapshotDiscovered {
            project_key,
            snapshot: discovered,
        },
    );
}

fn probe_effective_jdk_and_cache(
    effective_jdk: Option<&Path>,
    workspace_jdk: Option<&Path>,
    shared: &Arc<Mutex<SharedState>>,
) -> Result<JdkInfo, String> {
    if effective_jdk == workspace_jdk {
        if let Ok(guard) = shared.lock()
            && guard.custom_jdk_home.as_deref() == workspace_jdk
            && let Some(Ok(cached)) = &guard.cached_jdk_status
            && cached.java_bin.is_file()
            && cached.javac_bin.is_file()
        {
            return Ok(cached.clone());
        }
        let status = probe_jdk(workspace_jdk);
        if let Ok(mut guard) = shared.lock()
            && guard.custom_jdk_home.as_deref() == workspace_jdk
        {
            guard.cached_jdk_status = Some(status.clone());
        }
        return status;
    }

    let Some(proj_jdk) = effective_jdk else {
        return probe_jdk(None);
    };
    let key = normalized_path_key(proj_jdk);
    if let Ok(guard) = shared.lock()
        && let Some(Ok(cached)) = guard.cached_jdks_by_home.get(&key)
        && cached.java_bin.is_file()
        && cached.javac_bin.is_file()
    {
        return Ok(cached.clone());
    }
    let status = probe_jdk(Some(proj_jdk));
    if let Ok(info) = &status
        && let Ok(mut guard) = shared.lock()
    {
        guard.cached_jdks_by_home.insert(key, Ok(info.clone()));
    }
    status
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_prepare_and_run(
    instance_id: RunInstanceId,
    preflight: RunPreflight,
    workspace_project_jdk: Option<PathBuf>,
    custom_jdk: Option<PathBuf>,
    workspace_libs: Vec<PathBuf>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    push_event(
        shared,
        waker,
        RuntimeEvent::PreparationStarted {
            instance_id,
            project_key: preflight.project_key.clone(),
            display_name: preflight.display_name.clone(),
        },
    );

    let project_config = match resolve_project_runtime_config(
        &preflight.project_key,
        workspace_project_jdk.as_deref(),
        custom_jdk.as_deref(),
    ) {
        Ok(cfg) => cfg,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };

    let jdk = match probe_effective_jdk_and_cache(
        project_config.jdk_home_override.as_deref(),
        custom_jdk.as_deref(),
        shared,
    ) {
        Ok(jdk) => jdk,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };

    let build_mode = match &preflight.project_key {
        ProjectKey::InMemorySample => BuildMode::BaseJavac {
            source_roots: Vec::new(),
            target_source: None,
        },
        ProjectKey::Directory(root) => {
            let active_text = preflight.active_doc_path.as_deref().and_then(|target| {
                preflight
                    .open_java_docs
                    .iter()
                    .find(|doc| {
                        doc.path
                            .as_deref()
                            .is_some_and(|p| same_file_path(p, target))
                    })
                    .map(|doc| doc.text.as_str())
            });
            if let Some((workspace_root, module_dir)) =
                detect_maven_module(root, preflight.active_doc_path.as_deref())
            {
                let source_roots = detect_source_roots_for_path(
                    &module_dir,
                    preflight.active_doc_path.as_deref(),
                    active_text,
                );
                BuildMode::Maven {
                    workspace_root,
                    module_dir,
                    source_roots,
                    target_source: preflight.active_doc_path.clone(),
                }
            } else {
                let source_roots = detect_source_roots_for_path(
                    root,
                    preflight.active_doc_path.as_deref(),
                    active_text,
                );
                BuildMode::BaseJavac {
                    source_roots,
                    target_source: preflight.active_doc_path.clone(),
                }
            }
        }
    };

    let (mut local_disk_cache, needs_preload) = if let Ok(guard) = shared.lock() {
        (
            guard.disk_source_cache.clone(),
            !guard
                .preloaded_source_cache_projects
                .contains(&preflight.project_key),
        )
    } else {
        (HashMap::new(), true)
    };
    if needs_preload {
        preload_disk_source_cache_from_latest_snapshot(
            &preflight.project_key,
            &mut local_disk_cache,
        );
    }

    let sources = match collect_project_sources_from_inputs_cached(
        &preflight.project_key,
        &build_mode,
        &preflight.open_java_docs,
        &mut local_disk_cache,
    ) {
        Ok(sources) if !sources.is_empty() => {
            if let Ok(mut guard) = shared.lock() {
                guard.disk_source_cache = local_disk_cache;
                guard
                    .preloaded_source_cache_projects
                    .insert(preflight.project_key.clone());
            }
            sources
        }
        Ok(_) => {
            fail_instance(
                instance_id,
                format!(
                    "Nenhum arquivo .java encontrado no projeto {}.",
                    preflight.display_name
                ),
                shared,
                waker,
            );
            return;
        }
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };

    let plan = RunTargetPlan {
        project_key: preflight.project_key,
        display_name: preflight.display_name,
        main_source_hint: preflight.main_source_hint,
        sources,
        build_mode,
    };
    execute_build_and_run_with_jdk(
        instance_id,
        plan,
        jdk,
        workspace_libs,
        project_config,
        shared,
        waker,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_build_and_run(
    instance_id: RunInstanceId,
    plan: RunTargetPlan,
    workspace_project_jdk: Option<PathBuf>,
    custom_jdk: Option<PathBuf>,
    workspace_libs: Vec<PathBuf>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    push_event(
        shared,
        waker,
        RuntimeEvent::PreparationStarted {
            instance_id,
            project_key: plan.project_key.clone(),
            display_name: plan.display_name.clone(),
        },
    );

    let project_config = match resolve_project_runtime_config(
        &plan.project_key,
        workspace_project_jdk.as_deref(),
        custom_jdk.as_deref(),
    ) {
        Ok(cfg) => cfg,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };

    let jdk = match probe_effective_jdk_and_cache(
        project_config.jdk_home_override.as_deref(),
        custom_jdk.as_deref(),
        shared,
    ) {
        Ok(jdk) => jdk,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };
    execute_build_and_run_with_jdk(
        instance_id,
        plan,
        jdk,
        workspace_libs,
        project_config,
        shared,
        waker,
    );
}

pub(super) fn handle_run_snapshot(
    instance_id: RunInstanceId,
    mut snapshot: SnapshotSummary,
    workspace_project_jdk: Option<PathBuf>,
    custom_jdk: Option<PathBuf>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    if let Some(handle) = get_instance_handle(shared, instance_id)
        && let Ok(mut out) = handle.output.lock()
    {
        out.push_line(
            StreamKind::System,
            format!(
                "Executando compilação válida preservada (Build #{}) de {}…",
                snapshot.build_number, snapshot.project_name
            ),
        );
    }
    push_event(
        shared,
        waker,
        RuntimeEvent::PreparationStarted {
            instance_id,
            project_key: snapshot.project_key.clone(),
            display_name: snapshot.project_name.clone(),
        },
    );

    let project_config = match resolve_project_runtime_config(
        &snapshot.project_key,
        workspace_project_jdk.as_deref(),
        custom_jdk.as_deref(),
    ) {
        Ok(cfg) => cfg,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };

    let jdk = match probe_effective_jdk_and_cache(
        project_config.jdk_home_override.as_deref(),
        custom_jdk.as_deref(),
        shared,
    ) {
        Ok(jdk) => jdk,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };
    if !snapshot.classes_dir.is_dir() {
        if let Ok(mut guard) = shared.lock() {
            guard.snapshots_by_id.remove(&snapshot.id);
            if guard
                .last_valid_snapshots
                .get(&snapshot.project_key)
                .is_some_and(|cached| {
                    cached.id == snapshot.id || cached.classes_dir == snapshot.classes_dir
                })
            {
                guard.last_valid_snapshots.remove(&snapshot.project_key);
            }
        }
        fail_instance(
            instance_id,
            format!(
                "O diretório do snapshot #{} não existe mais em {}.",
                snapshot.build_number,
                snapshot.classes_dir.display()
            ),
            shared,
            waker,
        );
        return;
    }
    if snapshot.extra_classpath.is_empty() {
        let log_line = |msg: String| {
            push_system_line(shared, waker, instance_id, msg);
        };
        if let Some(deps) = resolve_maven_cp_for_snapshot_run(&snapshot, &jdk, &log_line) {
            snapshot.extra_classpath = deps;
        }
    }
    spawn_java_instance(instance_id, &jdk, snapshot, shared, waker);
}

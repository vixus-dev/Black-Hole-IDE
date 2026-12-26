use super::build::{
    BuildError, SnapshotCacheMeta, collect_source_disk_meta, compile_project_snapshot,
    compute_pom_hash, compute_resources_hash, compute_source_hashes,
};
use super::coordinator::{
    SharedState, fail_instance, get_instance_handle, push_event, push_system_line,
};
use super::java_source::resolve_main_class_from_inputs;
use super::launcher::spawn_java_instance;
use super::next_sequence;
use super::project_config::{
    ResolvedProjectRuntimeConfig, compute_workspace_libs_hash, sanitize_workspace_libs,
};
use super::snapshot_cache::{
    find_reusable_black_hole_snapshot, has_valid_main_class_in_classpath,
    import_reusable_external_build, jdk_max_class_major, load_latest_snapshot_for_incremental,
    source_hashes_match,
};
use super::types::{
    BuildMode, JdkInfo, RunInstanceId, RunState, RunTargetPlan, RuntimeEvent, SnapshotSummary,
    StreamKind, WakeCallback,
};
use crate::documents::same_file_path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[allow(clippy::too_many_arguments)]
fn register_and_launch_snapshot(
    instance_id: RunInstanceId,
    plan: &RunTargetPlan,
    jdk: &JdkInfo,
    snapshot: SnapshotSummary,
    cache_meta: SnapshotCacheMeta,
    maven_cp: Option<Vec<PathBuf>>,
    message: String,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    if let Ok(mut guard) = shared.lock() {
        guard
            .last_valid_snapshots
            .insert(plan.project_key.clone(), snapshot.clone());
        guard.snapshots_by_id.insert(snapshot.id, snapshot.clone());
        guard.snapshot_meta.insert(snapshot.id, cache_meta);
        if let (BuildMode::Maven { module_dir, .. }, Some(pom_h), Some(deps)) = (
            &plan.build_mode,
            compute_pom_hash(&plan.build_mode),
            maven_cp,
        ) && !deps.is_empty()
        {
            guard
                .maven_cp_cache
                .insert((module_dir.clone(), pom_h), deps);
        }
    }
    push_system_line(shared, waker, instance_id, message);
    push_event(
        shared,
        waker,
        RuntimeEvent::BuildSucceeded {
            instance_id,
            snapshot: snapshot.clone(),
        },
    );
    spawn_java_instance(instance_id, jdk, snapshot, shared, waker);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_build_and_run_with_jdk(
    instance_id: RunInstanceId,
    plan: RunTargetPlan,
    jdk: JdkInfo,
    workspace_libs: Vec<PathBuf>,
    project_config: ResolvedProjectRuntimeConfig,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    let workspace_libs = sanitize_workspace_libs(&workspace_libs);
    let current_workspace_libs_hash = compute_workspace_libs_hash(&workspace_libs);
    let current_java_release = project_config.java_release_major();
    let current_project_cp_hash = project_config.project_classpath_hash;
    let current_hashes = compute_source_hashes(&plan.sources);
    let current_file_meta = collect_source_disk_meta(&plan.sources);
    let current_pom_hash = compute_pom_hash(&plan.build_mode);
    let current_resources_hash = compute_resources_hash(&plan.project_key, &plan.build_mode);

    let (mut preserved_snapshot, mut preserved_meta, cached_maven_cp) =
        if let Ok(guard) = shared.lock() {
            let snap = guard.last_valid_snapshots.get(&plan.project_key).cloned();
            let meta = snap
                .as_ref()
                .and_then(|s| guard.snapshot_meta.get(&s.id).cloned());
            let maven_cp = match (&plan.build_mode, current_pom_hash) {
                (BuildMode::Maven { module_dir, .. }, Some(pom_h)) => guard
                    .maven_cp_cache
                    .get(&(module_dir.clone(), pom_h))
                    .cloned(),
                _ => None,
            };
            (snap, meta, maven_cp)
        } else {
            (None, None, None)
        };

    // Caminho instantâneo (0 ms): nenhuma alteração desde o último build válido em memória.
    let max_major = jdk_max_class_major(&jdk);
    if let (Some(prev_snap), Some(prev_meta)) = (&preserved_snapshot, &preserved_meta)
        && prev_snap.classes_dir.is_dir()
        && same_file_path(&prev_meta.jdk_home, &jdk.home)
        && prev_meta.java_release == current_java_release
        && prev_meta.pom_hash == current_pom_hash
        && prev_meta.resources_hash == current_resources_hash
        && prev_meta.workspace_libs_hash == current_workspace_libs_hash
        && prev_meta.project_classpath_hash == current_project_cp_hash
        && prev_snap.extra_classpath.iter().all(|p| p.exists())
        && project_config.project_classpath.iter().all(|cp| {
            prev_snap
                .extra_classpath
                .iter()
                .any(|existing| same_file_path(existing, cp))
        })
        && workspace_libs.iter().all(|lib| {
            prev_snap
                .extra_classpath
                .iter()
                .any(|cp| same_file_path(cp, lib))
        })
        && source_hashes_match(&prev_meta.file_hashes, &current_hashes)
        && let Ok(resolved_main) =
            resolve_main_class_from_inputs(&plan.sources, plan.main_source_hint.as_deref())
        && has_valid_main_class_in_classpath(
            &prev_snap.classes_dir,
            &prev_snap.extra_classpath,
            &resolved_main,
            max_major,
        )
    {
        let reused = if resolved_main == prev_snap.main_class {
            prev_snap.clone()
        } else {
            let mut updated = prev_snap.clone();
            updated.id = next_sequence();
            updated.main_class = resolved_main;
            updated
        };
        let msg = format!(
            "Cache válido (Build #{}): nenhuma alteração detectada — iniciando instantaneamente.",
            reused.build_number
        );
        register_and_launch_snapshot(
            instance_id,
            &plan,
            &jdk,
            reused,
            prev_meta.clone(),
            None,
            msg,
            shared,
            waker,
        );
        return;
    }

    let log_line = |msg: String| {
        push_system_line(shared, waker, instance_id, msg);
    };

    // Reaproveita snapshot da Black Hole já compilado no disco (inclusive versões antigas sem snapshot.meta).
    if let Some(reused) = find_reusable_black_hole_snapshot(
        &plan,
        &jdk,
        &current_hashes,
        &current_file_meta,
        current_pom_hash,
        current_resources_hash,
        &workspace_libs,
        current_workspace_libs_hash,
        &project_config,
        cached_maven_cp.as_deref(),
        &log_line,
    ) {
        register_and_launch_snapshot(
            instance_id,
            &plan,
            &jdk,
            reused.summary,
            reused.cache_meta,
            reused.maven_cp,
            reused.message,
            shared,
            waker,
        );
        return;
    }

    // Reaproveita compilação prévia feita por outras IDEs/ferramentas.
    match import_reusable_external_build(
        &plan,
        &jdk,
        &current_hashes,
        &current_file_meta,
        current_pom_hash,
        current_resources_hash,
        current_workspace_libs_hash,
        &project_config,
        cached_maven_cp.as_deref(),
        &log_line,
    ) {
        Ok(Some(reused)) => {
            register_and_launch_snapshot(
                instance_id,
                &plan,
                &jdk,
                reused.summary,
                reused.cache_meta,
                reused.maven_cp,
                reused.message,
                shared,
                waker,
            );
            return;
        }
        Ok(None) => {}
        Err(BuildError::Infrastructure(reason)) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
        Err(BuildError::CompileFailed { .. }) => {}
    }

    // Caso exista snapshot anterior no disco (e ainda não estava em memória), recupera para
    // compilação incremental e preservação em caso de erro.
    if preserved_snapshot.is_none()
        && let Some((disk_snap, disk_meta)) =
            load_latest_snapshot_for_incremental(&plan.project_key, &plan.display_name, &jdk)
    {
        if let Ok(mut guard) = shared.lock() {
            guard
                .snapshots_by_id
                .insert(disk_snap.id, disk_snap.clone());
            guard
                .last_valid_snapshots
                .insert(plan.project_key.clone(), disk_snap.clone());
            guard.snapshot_meta.insert(disk_snap.id, disk_meta.clone());
        }
        preserved_snapshot = Some(disk_snap);
        preserved_meta = Some(disk_meta);
    }

    let start_msg = match &plan.build_mode {
        BuildMode::Maven { module_dir, .. } => format!(
            "Projeto Maven detectado (pom.xml em {}). Preparando build…",
            module_dir
                .file_name()
                .unwrap_or(module_dir.as_os_str())
                .to_string_lossy()
        ),
        BuildMode::BaseJavac { .. } => format!(
            "Compilando {} arquivo(s) Java em {} (motor base)…",
            plan.sources.len(),
            plan.display_name
        ),
    };
    push_system_line(shared, waker, instance_id, start_msg);

    let prev_for_incremental = match (&preserved_snapshot, &preserved_meta) {
        (Some(snap), Some(meta))
            if snap.classes_dir.is_dir()
                && same_file_path(&meta.jdk_home, &jdk.home)
                && meta.java_release == current_java_release
                && meta.workspace_libs_hash == current_workspace_libs_hash
                && meta.project_classpath_hash == current_project_cp_hash
                && meta.resources_hash == current_resources_hash
                && !meta.file_hashes.is_empty() =>
        {
            Some((snap, meta))
        }
        _ => None,
    };

    match compile_project_snapshot(
        &jdk,
        &plan,
        &current_hashes,
        &current_file_meta,
        current_pom_hash,
        current_resources_hash,
        &workspace_libs,
        current_workspace_libs_hash,
        &project_config,
        prev_for_incremental,
        cached_maven_cp,
        &log_line,
    ) {
        Ok(compiled) => {
            let snapshot = compiled.summary;
            if let Ok(mut guard) = shared.lock() {
                guard
                    .last_valid_snapshots
                    .insert(plan.project_key.clone(), snapshot.clone());
                guard.snapshots_by_id.insert(snapshot.id, snapshot.clone());
                guard.snapshot_meta.insert(
                    snapshot.id,
                    SnapshotCacheMeta {
                        jdk_home: jdk.home.clone(),
                        java_release: current_java_release,
                        pom_hash: current_pom_hash,
                        resources_hash: current_resources_hash,
                        workspace_libs_hash: current_workspace_libs_hash,
                        project_classpath_hash: current_project_cp_hash,
                        file_hashes: current_hashes,
                        file_meta: current_file_meta,
                    },
                );
                if let (BuildMode::Maven { module_dir, .. }, Some(pom_h), Some(deps)) =
                    (&plan.build_mode, current_pom_hash, compiled.maven_cp)
                {
                    guard
                        .maven_cp_cache
                        .insert((module_dir.clone(), pom_h), deps);
                }
            }
            push_event(
                shared,
                waker,
                RuntimeEvent::BuildSucceeded {
                    instance_id,
                    snapshot: snapshot.clone(),
                },
            );
            spawn_java_instance(instance_id, &jdk, snapshot, shared, waker);
        }
        Err(BuildError::CompileFailed {
            diagnostics,
            raw_stderr,
        }) => {
            if let Some(handle) = get_instance_handle(shared, instance_id) {
                if let Ok(mut out) = handle.output.lock() {
                    out.push_line(
                        StreamKind::System,
                        "Compilação falhou. Nenhum bytecode antigo foi iniciado.",
                    );
                    out.push_chunk(StreamKind::Stderr, &raw_stderr);
                }
                if let Ok(mut st) = handle.state.lock() {
                    *st = RunState::Failed {
                        reason: "Falha de compilação Java.".to_owned(),
                    };
                }
            }
            push_event(
                shared,
                waker,
                RuntimeEvent::BuildFailed {
                    instance_id,
                    project_key: plan.project_key,
                    diagnostics,
                    raw_stderr,
                    preserved_snapshot,
                },
            );
            push_event(
                shared,
                waker,
                RuntimeEvent::StateChanged {
                    instance_id,
                    state: RunState::Failed {
                        reason: "Falha de compilação Java.".to_owned(),
                    },
                },
            );
        }
        Err(BuildError::Infrastructure(reason)) => {
            fail_instance(instance_id, reason, shared, waker);
        }
    }
}

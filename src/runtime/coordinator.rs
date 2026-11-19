use super::build::{
    BuildError, SnapshotCacheMeta, compile_project_snapshot, compute_pom_hash,
    compute_source_hashes,
};
use super::java_source::{
    StagedSource, collect_project_sources, detect_maven_module, detect_source_roots,
    doc_belongs_to_project, resolve_main_class, resolve_project_key,
};
use super::jdk::{jvm_safe_path, probe_jdk};
use super::launcher::spawn_java_instance;
use super::output::InstanceOutputBuffer;
use super::process_job::RunningInstanceHandle;
use super::timing::InstanceTimingSnapshot;
use super::types::{
    BuildMode, JdkInfo, ProjectKey, RunInstanceId, RunState, RunTargetPlan, RuntimeEvent,
    SnapshotId, SnapshotSummary, StreamKind, WakeCallback,
};
use super::{next_instance_id, next_sequence};
use crate::documents::{Document, FileNode};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

enum WorkerCommand {
    BuildAndRun {
        instance_id: RunInstanceId,
        plan: RunTargetPlan,
        custom_jdk: Option<PathBuf>,
    },
    RunSnapshot {
        instance_id: RunInstanceId,
        snapshot: SnapshotSummary,
        custom_jdk: Option<PathBuf>,
    },
    Shutdown,
}

pub(super) struct SharedState {
    custom_jdk_home: Option<PathBuf>,
    last_valid_snapshots: HashMap<ProjectKey, SnapshotSummary>,
    snapshots_by_id: HashMap<SnapshotId, SnapshotSummary>,
    snapshot_meta: HashMap<SnapshotId, SnapshotCacheMeta>,
    maven_cp_cache: HashMap<(PathBuf, u64), Vec<PathBuf>>,
    instances: HashMap<RunInstanceId, Arc<RunningInstanceHandle>>,
    events: VecDeque<RuntimeEvent>,
}

pub struct ExecutionCoordinator {
    shared: Arc<Mutex<SharedState>>,
    worker_tx: Option<mpsc::Sender<WorkerCommand>>,
    worker_join: Option<thread::JoinHandle<()>>,
    waker: WakeCallback,
}

impl ExecutionCoordinator {
    pub fn new(waker: WakeCallback) -> Self {
        let shared = Arc::new(Mutex::new(SharedState {
            custom_jdk_home: None,
            last_valid_snapshots: HashMap::new(),
            snapshots_by_id: HashMap::new(),
            snapshot_meta: HashMap::new(),
            maven_cp_cache: HashMap::new(),
            instances: HashMap::new(),
            events: VecDeque::new(),
        }));
        let (tx, rx) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let worker_waker = Arc::clone(&waker);
        let handle = thread::Builder::new()
            .name("black-hole-launcher".to_owned())
            .spawn(move || launcher_worker_loop(rx, worker_shared, worker_waker))
            .expect("failed to spawn launcher worker thread");

        Self {
            shared,
            worker_tx: Some(tx),
            worker_join: Some(handle),
            waker,
        }
    }

    pub fn jdk_status(&self) -> Result<JdkInfo, String> {
        let custom = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.custom_jdk_home.clone());
        probe_jdk(custom.as_deref())
    }

    pub fn custom_jdk_home(&self) -> Option<PathBuf> {
        self.shared
            .lock()
            .ok()
            .and_then(|s| s.custom_jdk_home.clone())
    }

    pub fn set_custom_jdk_home(&self, path: Option<PathBuf>) -> Result<JdkInfo, String> {
        if let Ok(mut guard) = self.shared.lock() {
            guard.custom_jdk_home = path.clone();
        }
        probe_jdk(path.as_deref())
    }

    pub fn last_valid_snapshot(&self, project_key: &ProjectKey) -> Option<SnapshotSummary> {
        self.shared
            .lock()
            .ok()
            .and_then(|s| s.last_valid_snapshots.get(project_key).cloned())
    }

    pub fn plan_run(
        &self,
        active_doc: &Document,
        all_docs: &[Document],
        projects: &[FileNode],
    ) -> Result<RunTargetPlan, String> {
        let project_key = resolve_project_key(active_doc, projects);
        let display_name = project_key.display_name();
        let mut dirty_doc_ids = Vec::new();
        let mut dirty_doc_names = Vec::new();

        for doc in all_docs {
            if doc.is_dirty() && doc_belongs_to_project(doc, &project_key) {
                dirty_doc_ids.push(doc.id);
                dirty_doc_names.push(doc.name.clone());
            }
        }

        let target_source = if active_doc.language() == "java" {
            active_doc.path.as_deref().map(jvm_safe_path)
        } else {
            None
        };

        let build_mode = match &project_key {
            ProjectKey::InMemorySample => BuildMode::BaseJavac {
                source_roots: Vec::new(),
                target_source: None,
            },
            ProjectKey::Directory(root) => {
                if let Some((workspace_root, module_dir)) =
                    detect_maven_module(root, active_doc.path.as_deref())
                {
                    let source_roots = detect_source_roots(&module_dir, active_doc);
                    BuildMode::Maven {
                        workspace_root,
                        module_dir,
                        source_roots,
                        target_source,
                    }
                } else {
                    let source_roots = detect_source_roots(root, active_doc);
                    BuildMode::BaseJavac {
                        source_roots,
                        target_source,
                    }
                }
            }
        };

        let sources = collect_project_sources(&project_key, &build_mode, all_docs)?;
        if sources.is_empty() {
            return Err(format!(
                "Nenhum arquivo .java encontrado no projeto {}.",
                display_name
            ));
        }

        let main_source_hint = if active_doc.language() == "java" {
            Some(active_doc.name.clone())
        } else {
            None
        };

        let last_valid_snapshot = self.last_valid_snapshot(&project_key);

        Ok(RunTargetPlan {
            project_key,
            display_name,
            dirty_doc_ids,
            dirty_doc_names,
            last_valid_snapshot,
            main_source_hint,
            sources,
            build_mode,
        })
    }

    pub fn start_build_and_run(&self, plan: RunTargetPlan) -> RunInstanceId {
        let instance_id = next_instance_id();
        let handle = Arc::new(RunningInstanceHandle::new_preparing());

        let custom_jdk = if let Ok(mut guard) = self.shared.lock() {
            guard.instances.insert(instance_id, handle);
            guard.custom_jdk_home.clone()
        } else {
            None
        };

        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::BuildAndRun {
                instance_id,
                plan,
                custom_jdk,
            });
        }
        instance_id
    }

    pub fn start_snapshot_run(&self, snapshot_id: SnapshotId) -> Result<RunInstanceId, String> {
        let (snapshot, custom_jdk) = {
            let guard = self
                .shared
                .lock()
                .map_err(|_| "Estado interno indisponível.".to_owned())?;
            let Some(snapshot) = guard.snapshots_by_id.get(&snapshot_id).cloned() else {
                return Err(
                    "Snapshot de compilação solicitado não está mais disponível.".to_owned(),
                );
            };
            (snapshot, guard.custom_jdk_home.clone())
        };

        let instance_id = next_instance_id();
        let handle = Arc::new(RunningInstanceHandle::new_preparing());

        if let Ok(mut guard) = self.shared.lock() {
            guard.instances.insert(instance_id, handle);
        }

        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::RunSnapshot {
                instance_id,
                snapshot,
                custom_jdk,
            });
        }
        Ok(instance_id)
    }

    pub fn send_stdin_line(
        &self,
        instance_id: RunInstanceId,
        line: impl Into<String>,
    ) -> Result<(), String> {
        let line = line.into();
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())
            .ok_or_else(|| "Instância de execução não encontrada.".to_owned())?;

        let mut stdin_guard = handle
            .stdin
            .lock()
            .map_err(|_| "Canal de entrada padrão indisponível.".to_owned())?;
        let stdin = stdin_guard.as_mut().ok_or_else(|| {
            "O processo já encerrou ou não aceita mais entrada padrão.".to_owned()
        })?;

        let clean_line = line.trim_end_matches(['\r', '\n']);
        let payload = format!("{clean_line}\n");
        stdin
            .write_all(payload.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|error| {
                format!("Não foi possível enviar entrada ao processo Java: {error}.")
            })?;

        if let Ok(mut out) = handle.output.lock() {
            out.push_chunk(StreamKind::StdinEcho, clean_line);
        }
        push_event(
            &self.shared,
            &self.waker,
            RuntimeEvent::OutputUpdated { instance_id },
        );
        Ok(())
    }

    pub fn stop_instance(&self, instance_id: RunInstanceId) {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned());
        if let Some(handle) = handle {
            handle.stop();
            if let Ok(mut out) = handle.output.lock() {
                out.push_line(StreamKind::System, "Execução interrompida pelo usuário.");
            }
            if let Ok(mut state) = handle.state.lock() {
                *state = RunState::StoppedByUser;
            }
            push_event(
                &self.shared,
                &self.waker,
                RuntimeEvent::StateChanged {
                    instance_id,
                    state: RunState::StoppedByUser,
                },
            );
        }
    }

    pub fn instance_output(&self, instance_id: RunInstanceId) -> Option<InstanceOutputBuffer> {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())?;
        let guard = handle.output.lock().ok()?;
        Some(guard.clone())
    }

    pub fn clear_instance_output(&self, instance_id: RunInstanceId) {
        if let Some(handle) = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())
            && let Ok(mut out) = handle.output.lock()
        {
            out.clear();
        }
    }

    pub fn instance_state(&self, instance_id: RunInstanceId) -> Option<RunState> {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())?;
        let guard = handle.state.lock().ok()?;
        Some(guard.clone())
    }

    pub fn instance_timing(&self, instance_id: RunInstanceId) -> Option<InstanceTimingSnapshot> {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())?;
        let guard = handle.timing.lock().ok()?;
        Some(guard.snapshot())
    }

    pub fn poll_events(&self) -> Vec<RuntimeEvent> {
        let Ok(mut guard) = self.shared.lock() else {
            return Vec::new();
        };
        guard.events.drain(..).collect()
    }

    pub fn shutdown_all(&mut self) {
        if let Some(tx) = self.worker_tx.take() {
            let _ = tx.send(WorkerCommand::Shutdown);
        }
        let initial_handles: Vec<Arc<RunningInstanceHandle>> =
            if let Ok(guard) = self.shared.lock() {
                guard.instances.values().cloned().collect()
            } else {
                Vec::new()
            };
        for handle in initial_handles {
            handle.stop();
        }
        if let Some(join) = self.worker_join.take() {
            let _ = join.join();
        }
        let final_handles: Vec<Arc<RunningInstanceHandle>> = if let Ok(guard) = self.shared.lock() {
            guard.instances.values().cloned().collect()
        } else {
            Vec::new()
        };
        for handle in final_handles {
            handle.stop();
        }
    }
}

impl Drop for ExecutionCoordinator {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}

pub(super) fn push_event(
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
    event: RuntimeEvent,
) {
    if let Ok(mut guard) = shared.lock() {
        if let RuntimeEvent::OutputUpdated { instance_id } = &event
            && guard.events.iter().any(
                |existing| matches!(existing, RuntimeEvent::OutputUpdated { instance_id: id } if id == instance_id),
            )
        {
            waker();
            return;
        }
        guard.events.push_back(event);
    }
    waker();
}

fn launcher_worker_loop(
    rx: mpsc::Receiver<WorkerCommand>,
    shared: Arc<Mutex<SharedState>>,
    waker: WakeCallback,
) {
    while let Ok(command) = rx.recv() {
        match command {
            WorkerCommand::BuildAndRun {
                instance_id,
                plan,
                custom_jdk,
            } => {
                handle_build_and_run(instance_id, plan, custom_jdk, &shared, &waker);
            }
            WorkerCommand::RunSnapshot {
                instance_id,
                snapshot,
                custom_jdk,
            } => {
                handle_run_snapshot(instance_id, snapshot, custom_jdk, &shared, &waker);
            }
            WorkerCommand::Shutdown => break,
        }
    }
}

fn push_system_line(
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
    instance_id: RunInstanceId,
    line: impl Into<String>,
) {
    if let Some(handle) = get_instance_handle(shared, instance_id)
        && let Ok(mut out) = handle.output.lock()
    {
        out.push_line(StreamKind::System, line);
    }
    push_event(shared, waker, RuntimeEvent::OutputUpdated { instance_id });
}

fn handle_build_and_run(
    instance_id: RunInstanceId,
    plan: RunTargetPlan,
    custom_jdk: Option<PathBuf>,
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

    let jdk = match probe_jdk(custom_jdk.as_deref()) {
        Ok(jdk) => jdk,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };

    let current_hashes = compute_source_hashes(&plan.sources);
    let current_pom_hash = compute_pom_hash(&plan.build_mode);

    let (preserved_snapshot, preserved_meta, cached_maven_cp) = if let Ok(guard) = shared.lock() {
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

    // Caminho instantâneo (0 ms): nenhuma alteração desde o último build válido.
    if let (Some(prev_snap), Some(prev_meta)) = (&preserved_snapshot, &preserved_meta)
        && prev_snap.classes_dir.is_dir()
        && prev_meta.jdk_home == jdk.home
        && prev_meta.pom_hash == current_pom_hash
        && prev_meta.file_hashes == current_hashes
    {
        let staged_for_main: Vec<StagedSource> = plan
            .sources
            .iter()
            .map(|s| StagedSource {
                file_path: s.path.clone().unwrap_or_default(),
                name: s.name.clone(),
                text: s.text.clone(),
            })
            .collect();
        if let Ok(resolved_main) =
            resolve_main_class(&staged_for_main, plan.main_source_hint.as_deref())
        {
            let reused = if resolved_main == prev_snap.main_class {
                prev_snap.clone()
            } else {
                let mut updated = prev_snap.clone();
                updated.id = next_sequence();
                updated.main_class = resolved_main;
                if let Ok(mut guard) = shared.lock() {
                    guard.snapshots_by_id.insert(updated.id, updated.clone());
                    guard.snapshot_meta.insert(updated.id, prev_meta.clone());
                }
                updated
            };
            push_system_line(
                shared,
                waker,
                instance_id,
                format!(
                    "Cache válido (Build #{}): nenhuma alteração detectada — iniciando instantaneamente.",
                    reused.build_number
                ),
            );
            push_event(
                shared,
                waker,
                RuntimeEvent::BuildSucceeded {
                    instance_id,
                    snapshot: reused.clone(),
                },
            );
            spawn_java_instance(instance_id, &jdk, reused, shared, waker);
            return;
        }
    }

    let start_msg = match &plan.build_mode {
        BuildMode::Maven { module_dir, .. } => format!(
            "Projeto Maven detectado (pom.xml em {}). Executando build oficial…",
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
        (Some(snap), Some(meta)) if snap.classes_dir.is_dir() && meta.jdk_home == jdk.home => {
            Some((snap, meta))
        }
        _ => None,
    };

    let log_line = |msg: String| {
        push_system_line(shared, waker, instance_id, msg);
    };
    match compile_project_snapshot(
        &jdk,
        &plan,
        &current_hashes,
        prev_for_incremental,
        cached_maven_cp,
        &log_line,
    ) {
        Ok(snapshot) => {
            if let Ok(mut guard) = shared.lock() {
                guard
                    .last_valid_snapshots
                    .insert(plan.project_key.clone(), snapshot.clone());
                guard.snapshots_by_id.insert(snapshot.id, snapshot.clone());
                guard.snapshot_meta.insert(
                    snapshot.id,
                    SnapshotCacheMeta {
                        jdk_home: jdk.home.clone(),
                        pom_hash: current_pom_hash,
                        file_hashes: current_hashes,
                    },
                );
                if let (BuildMode::Maven { module_dir, .. }, Some(pom_h)) =
                    (&plan.build_mode, current_pom_hash)
                {
                    guard
                        .maven_cp_cache
                        .insert((module_dir.clone(), pom_h), snapshot.extra_classpath.clone());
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

fn handle_run_snapshot(
    instance_id: RunInstanceId,
    snapshot: SnapshotSummary,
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
    let jdk = match probe_jdk(custom_jdk.as_deref()) {
        Ok(jdk) => jdk,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };
    if !snapshot.classes_dir.is_dir() {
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
    spawn_java_instance(instance_id, &jdk, snapshot, shared, waker);
}

pub(super) fn fail_instance(
    instance_id: RunInstanceId,
    reason: String,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    if let Some(handle) = get_instance_handle(shared, instance_id) {
        if let Ok(mut out) = handle.output.lock() {
            out.push_line(StreamKind::System, &reason);
        }
        if let Ok(mut st) = handle.state.lock() {
            *st = RunState::Failed {
                reason: reason.clone(),
            };
        }
    }
    push_event(
        shared,
        waker,
        RuntimeEvent::StateChanged {
            instance_id,
            state: RunState::Failed { reason },
        },
    );
}

pub(super) fn get_instance_handle(
    shared: &Arc<Mutex<SharedState>>,
    instance_id: RunInstanceId,
) -> Option<Arc<RunningInstanceHandle>> {
    shared
        .lock()
        .ok()
        .and_then(|s| s.instances.get(&instance_id).cloned())
}

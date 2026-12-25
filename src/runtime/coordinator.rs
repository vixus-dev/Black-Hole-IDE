use super::build::{
    BuildError, SnapshotCacheMeta, collect_source_disk_meta, compile_project_snapshot,
    compute_pom_hash, compute_resources_hash, compute_source_hashes, compute_workspace_libs_hash,
    sanitize_workspace_libs,
};
use super::java_source::{
    DiskSourceCacheEntry, collect_open_java_sources, collect_project_sources,
    collect_project_sources_from_inputs_cached, detect_maven_module, detect_source_roots,
    detect_source_roots_for_path, doc_belongs_to_project, resolve_main_class_from_inputs,
    resolve_project_key,
};
use super::jdk::{jvm_safe_path, probe_jdk};
use super::launcher::spawn_java_instance;
use super::output::InstanceOutputBuffer;
use super::process_job::RunningInstanceHandle;
use super::snapshot_cache::{
    discover_last_valid_snapshot_cancellable, discover_last_valid_snapshot_fast,
    find_reusable_black_hole_snapshot, has_valid_main_class_in_classpath,
    import_reusable_external_build, jdk_max_class_major, load_latest_snapshot_for_incremental,
    preload_disk_source_cache_from_latest_snapshot, resolve_maven_cp_for_snapshot_run,
    source_hashes_match,
};
use super::timing::InstanceTimingSnapshot;
use super::types::{
    BuildMode, JdkInfo, ProjectKey, RunInstanceId, RunPreflight, RunState, RunTargetPlan,
    RuntimeEvent, SnapshotId, SnapshotSummary, SourceInput, StreamKind, WakeCallback,
};
use super::{next_instance_id, next_sequence};
use crate::documents::{Document, FileNode, same_file_path};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;

enum WorkerCommand {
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
    },
    #[cfg_attr(not(test), allow(dead_code))]
    BuildAndRun {
        instance_id: RunInstanceId,
        plan: RunTargetPlan,
        custom_jdk: Option<PathBuf>,
        workspace_libs: Vec<PathBuf>,
    },
    PrepareAndRun {
        instance_id: RunInstanceId,
        preflight: RunPreflight,
        custom_jdk: Option<PathBuf>,
        workspace_libs: Vec<PathBuf>,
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
    workspace_libs: Vec<PathBuf>,
    cached_jdk_status: Option<Result<JdkInfo, String>>,
    last_valid_snapshots: HashMap<ProjectKey, SnapshotSummary>,
    snapshots_by_id: HashMap<SnapshotId, SnapshotSummary>,
    snapshot_meta: HashMap<SnapshotId, SnapshotCacheMeta>,
    maven_cp_cache: HashMap<(PathBuf, u64), Vec<PathBuf>>,
    disk_source_cache: HashMap<String, DiskSourceCacheEntry>,
    preloaded_source_cache_projects: HashSet<ProjectKey>,
    instances: HashMap<RunInstanceId, Arc<RunningInstanceHandle>>,
    events: VecDeque<RuntimeEvent>,
}

pub struct ExecutionCoordinator {
    shared: Arc<Mutex<SharedState>>,
    worker_tx: Option<mpsc::Sender<WorkerCommand>>,
    worker_join: Option<thread::JoinHandle<()>>,
    waker: WakeCallback,
    jdk_probe_seq: AtomicU64,
    jdk_probe_done: Arc<(Mutex<u64>, Condvar)>,
    discovery_gen: Arc<AtomicU64>,
    #[cfg(test)]
    output_clone_count: std::sync::atomic::AtomicUsize,
}

impl ExecutionCoordinator {
    pub fn new(waker: WakeCallback) -> Self {
        let shared = Arc::new(Mutex::new(SharedState {
            custom_jdk_home: None,
            workspace_libs: Vec::new(),
            cached_jdk_status: None,
            last_valid_snapshots: HashMap::new(),
            snapshots_by_id: HashMap::new(),
            snapshot_meta: HashMap::new(),
            maven_cp_cache: HashMap::new(),
            disk_source_cache: HashMap::new(),
            preloaded_source_cache_projects: HashSet::new(),
            instances: HashMap::new(),
            events: VecDeque::new(),
        }));
        let jdk_probe_done = Arc::new((Mutex::new(0u64), Condvar::new()));
        let discovery_gen = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let worker_waker = Arc::clone(&waker);
        let worker_probe_done = Arc::clone(&jdk_probe_done);
        let worker_discovery_gen = Arc::clone(&discovery_gen);
        let handle = thread::Builder::new()
            .name("black-hole-launcher".to_owned())
            .spawn(move || {
                launcher_worker_loop(
                    rx,
                    worker_shared,
                    worker_waker,
                    worker_probe_done,
                    worker_discovery_gen,
                )
            })
            .expect("failed to spawn launcher worker thread");

        let _ = tx.send(WorkerCommand::ProbeJdk {
            seq: 1,
            custom_jdk: None,
            is_custom: false,
        });

        Self {
            shared,
            worker_tx: Some(tx),
            worker_join: Some(handle),
            waker,
            jdk_probe_seq: AtomicU64::new(1),
            jdk_probe_done,
            discovery_gen,
            #[cfg(test)]
            output_clone_count: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Retorna o status do JDK apenas a partir do cache em memória, sem bloquear a thread de UI
    /// nem disparar subprocessos (`javac -version`).
    pub fn cached_jdk_status(&self) -> Option<Result<JdkInfo, String>> {
        self.shared
            .lock()
            .ok()
            .and_then(|guard| guard.cached_jdk_status.clone())
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn jdk_status(&self) -> Result<JdkInfo, String> {
        if let Some(status) = self.cached_jdk_status() {
            return status;
        }
        let target_seq = self.jdk_probe_seq.load(Ordering::Acquire);
        if self.worker_tx.is_some() {
            let (lock, cvar) = &*self.jdk_probe_done;
            if let Ok(mut done) = lock.lock() {
                while *done < target_seq {
                    done = match cvar.wait(done) {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                }
            }
            if let Some(status) = self.cached_jdk_status() {
                return status;
            }
        }
        let custom = self.custom_jdk_home();
        let status = probe_jdk(custom.as_deref());
        if let Ok(mut guard) = self.shared.lock() {
            guard.cached_jdk_status = Some(status.clone());
        }
        status
    }

    pub fn custom_jdk_home(&self) -> Option<PathBuf> {
        self.shared
            .lock()
            .ok()
            .and_then(|s| s.custom_jdk_home.clone())
    }

    pub fn set_custom_jdk_home_async(&self, path: Option<PathBuf>) {
        let is_custom = path.is_some();
        if let Ok(mut guard) = self.shared.lock() {
            if guard.custom_jdk_home == path && guard.cached_jdk_status.is_some() {
                return;
            }
            guard.custom_jdk_home = path.clone();
            guard.cached_jdk_status = None;
        }
        let seq = self.jdk_probe_seq.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(tx) = &self.worker_tx
            && tx
                .send(WorkerCommand::ProbeJdk {
                    seq,
                    custom_jdk: path,
                    is_custom,
                })
                .is_err()
        {
            let (lock, cvar) = &*self.jdk_probe_done;
            if let Ok(mut done) = lock.lock() {
                *done = u64::MAX;
                cvar.notify_all();
            }
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_workspace_libs(&self, libs: Vec<PathBuf>) {
        let sanitized = sanitize_workspace_libs(&libs);
        if let Ok(mut guard) = self.shared.lock() {
            guard.workspace_libs = sanitized;
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn workspace_libs(&self) -> Vec<PathBuf> {
        self.shared
            .lock()
            .ok()
            .map(|s| s.workspace_libs.clone())
            .unwrap_or_default()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn last_valid_snapshot(&self, project_key: &ProjectKey) -> Option<SnapshotSummary> {
        if let Some(cached) = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.last_valid_snapshots.get(project_key).cloned())
            && cached.classes_dir.is_dir()
            && cached.extra_classpath.iter().all(|p| p.exists())
        {
            return Some(cached);
        }
        let discovered = discover_last_valid_snapshot_fast(project_key, None, None, &[])?;
        if let Ok(mut guard) = self.shared.lock() {
            guard
                .snapshots_by_id
                .insert(discovered.id, discovered.clone());
            guard
                .last_valid_snapshots
                .insert(project_key.clone(), discovered.clone());
        }
        Some(discovered)
    }

    /// Retorna apenas o snapshot já em cache na memória (sem qualquer I/O em disco).
    pub fn cached_last_valid_snapshot(&self, project_key: &ProjectKey) -> Option<SnapshotSummary> {
        self.shared
            .lock()
            .ok()
            .and_then(|s| s.last_valid_snapshots.get(project_key).cloned())
    }

    /// Retorna apenas os IDs de documentos sujos pertencentes ao projeto do documento ativo
    /// (operação estritamente em memória).
    pub fn dirty_project_doc_ids(
        &self,
        active_doc: &Document,
        all_docs: &[Document],
        projects: &[FileNode],
    ) -> Vec<u64> {
        let project_key = resolve_project_key(active_doc, projects);
        all_docs
            .iter()
            .filter(|doc| doc.is_dirty() && doc_belongs_to_project(doc, &project_key))
            .map(|doc| doc.id)
            .collect()
    }

    /// Monta apenas os metadados em memória para a thread de UI decidir sobre salvamento/modal,
    /// sem varrer o disco, ler `.class` ou validar classpath na thread de UI.
    pub fn prepare_run_preflight(
        &self,
        active_doc: &Document,
        all_docs: &[Document],
        projects: &[FileNode],
    ) -> RunPreflight {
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

        let main_source_hint = if active_doc.language() == "java" {
            Some(active_doc.name.clone())
        } else {
            None
        };
        let active_doc_path = if active_doc.language() == "java" {
            active_doc.path.as_deref().map(jvm_safe_path)
        } else {
            None
        };
        let open_java_docs = collect_open_java_sources(&project_key, all_docs);
        let last_valid_snapshot = self.cached_last_valid_snapshot(&project_key);

        RunPreflight {
            project_key,
            display_name,
            dirty_doc_ids,
            dirty_doc_names,
            last_valid_snapshot,
            main_source_hint,
            active_doc_path,
            open_java_docs,
        }
    }

    /// Solicita ao worker em background (`black-hole-launcher`) a descoberta de snapshot válido
    /// em disco (`.black-hole/build/snapshots` ou builds externos como `target/classes`), emitindo
    /// `RuntimeEvent::SnapshotDiscovered` quando encontrado.
    pub fn request_snapshot_discovery(&self, preflight: &RunPreflight) {
        if !matches!(preflight.project_key, ProjectKey::Directory(_)) {
            return;
        }
        if self
            .cached_last_valid_snapshot(&preflight.project_key)
            .is_some()
        {
            return;
        }
        let generation = self.discovery_gen.load(Ordering::Acquire);
        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::DiscoverSnapshot {
                generation,
                project_key: preflight.project_key.clone(),
                main_source_hint: preflight.main_source_hint.clone(),
                active_doc_path: preflight.active_doc_path.clone(),
                open_java_docs: preflight.open_java_docs.clone(),
            });
        }
    }

    /// Pré-aquece em background o cache de snapshot para um projeto aberto no explorador.
    pub fn prewarm_project_snapshot(
        &self,
        project_root: PathBuf,
        main_source_hint: Option<String>,
        active_doc_path: Option<PathBuf>,
        open_java_docs: Vec<SourceInput>,
    ) {
        let project_key = ProjectKey::Directory(jvm_safe_path(&project_root));
        if self.cached_last_valid_snapshot(&project_key).is_some() {
            return;
        }
        let generation = self.discovery_gen.load(Ordering::Acquire);
        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::DiscoverSnapshot {
                generation,
                project_key,
                main_source_hint,
                active_doc_path: active_doc_path.as_deref().map(jvm_safe_path),
                open_java_docs,
            });
        }
    }

    pub fn start_background_build_and_run(&self, preflight: RunPreflight) -> RunInstanceId {
        self.discovery_gen.fetch_add(1, Ordering::AcqRel);
        let instance_id = next_instance_id();
        let handle = Arc::new(RunningInstanceHandle::new_preparing());

        let (custom_jdk, workspace_libs) = if let Ok(mut guard) = self.shared.lock() {
            guard.instances.insert(instance_id, handle);
            (guard.custom_jdk_home.clone(), guard.workspace_libs.clone())
        } else {
            (None, Vec::new())
        };

        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::PrepareAndRun {
                instance_id,
                preflight,
                custom_jdk,
                workspace_libs,
            });
        }
        instance_id
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn plan_run(
        &self,
        active_doc: &Document,
        all_docs: &[Document],
        projects: &[FileNode],
    ) -> Result<RunTargetPlan, String> {
        let project_key = resolve_project_key(active_doc, projects);
        let display_name = project_key.display_name();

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

        Ok(RunTargetPlan {
            project_key,
            display_name,
            main_source_hint,
            sources,
            build_mode,
        })
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn start_build_and_run(&self, plan: RunTargetPlan) -> RunInstanceId {
        let instance_id = next_instance_id();
        let handle = Arc::new(RunningInstanceHandle::new_preparing());

        let (custom_jdk, workspace_libs) = if let Ok(mut guard) = self.shared.lock() {
            guard.instances.insert(instance_id, handle);
            (guard.custom_jdk_home.clone(), guard.workspace_libs.clone())
        } else {
            (None, Vec::new())
        };

        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::BuildAndRun {
                instance_id,
                plan,
                custom_jdk,
                workspace_libs,
            });
        }
        instance_id
    }

    pub fn start_snapshot_run(&self, snapshot_id: SnapshotId) -> Result<RunInstanceId, String> {
        self.discovery_gen.fetch_add(1, Ordering::AcqRel);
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
        #[cfg(test)]
        self.output_clone_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(guard.clone())
    }

    pub fn instance_output_if_changed(
        &self,
        instance_id: RunInstanceId,
        known_revision: Option<u64>,
    ) -> Option<InstanceOutputBuffer> {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())?;
        let guard = handle.output.lock().ok()?;
        if known_revision == Some(guard.revision()) {
            return None;
        }
        #[cfg(test)]
        self.output_clone_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(guard.clone())
    }

    #[cfg(test)]
    pub(crate) fn output_clone_count(&self) -> usize {
        self.output_clone_count
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn register_test_instance(&self) -> RunInstanceId {
        let instance_id = next_instance_id();
        let handle = Arc::new(RunningInstanceHandle::new_preparing());
        if let Ok(mut guard) = self.shared.lock() {
            guard.instances.insert(instance_id, handle);
        }
        instance_id
    }

    #[cfg(test)]
    pub(crate) fn push_test_output_line(
        &self,
        instance_id: RunInstanceId,
        stream: StreamKind,
        line: &str,
    ) {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned());
        if let Some(handle) = handle
            && let Ok(mut out) = handle.output.lock()
        {
            out.push_line(stream, line);
        }
    }

    pub fn instance_has_stdout(&self, instance_id: RunInstanceId) -> bool {
        let Some(handle) = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())
        else {
            return false;
        };
        handle
            .output
            .lock()
            .ok()
            .is_some_and(|out| out.has_stream(StreamKind::Stdout) && !out.is_empty())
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
        let initial_handles: Vec<Arc<RunningInstanceHandle>> = if let Ok(guard) = self.shared.lock()
        {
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
        let (lock, cvar) = &*self.jdk_probe_done;
        if let Ok(mut done) = lock.lock() {
            *done = u64::MAX;
            cvar.notify_all();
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
            } => {
                handle_discover_snapshot(
                    generation,
                    project_key,
                    main_source_hint,
                    active_doc_path,
                    open_java_docs,
                    &shared,
                    &waker,
                    &discovery_gen,
                );
            }
            WorkerCommand::BuildAndRun {
                instance_id,
                plan,
                custom_jdk,
                workspace_libs,
            } => {
                handle_build_and_run(
                    instance_id,
                    plan,
                    custom_jdk,
                    workspace_libs,
                    &shared,
                    &waker,
                );
            }
            WorkerCommand::PrepareAndRun {
                instance_id,
                preflight,
                custom_jdk,
                workspace_libs,
            } => {
                handle_prepare_and_run(
                    instance_id,
                    preflight,
                    custom_jdk,
                    workspace_libs,
                    &shared,
                    &waker,
                );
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

#[allow(clippy::too_many_arguments)]
fn handle_discover_snapshot(
    generation: u64,
    project_key: ProjectKey,
    main_source_hint: Option<String>,
    active_doc_path: Option<PathBuf>,
    open_java_docs: Vec<SourceInput>,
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

fn probe_jdk_and_cache(
    custom_jdk: Option<&std::path::Path>,
    shared: &Arc<Mutex<SharedState>>,
) -> Result<JdkInfo, String> {
    if let Ok(guard) = shared.lock()
        && guard.custom_jdk_home.as_deref() == custom_jdk
        && let Some(Ok(cached)) = &guard.cached_jdk_status
        && cached.java_bin.is_file()
        && cached.javac_bin.is_file()
    {
        return Ok(cached.clone());
    }
    let status = probe_jdk(custom_jdk);
    if let Ok(mut guard) = shared.lock()
        && guard.custom_jdk_home.as_deref() == custom_jdk
    {
        guard.cached_jdk_status = Some(status.clone());
    }
    status
}

fn handle_prepare_and_run(
    instance_id: RunInstanceId,
    preflight: RunPreflight,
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

    let jdk = match probe_jdk_and_cache(custom_jdk.as_deref(), shared) {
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
    execute_build_and_run_with_jdk(instance_id, plan, jdk, workspace_libs, shared, waker);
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

    let jdk = match probe_jdk_and_cache(custom_jdk.as_deref(), shared) {
        Ok(jdk) => jdk,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };
    execute_build_and_run_with_jdk(instance_id, plan, jdk, workspace_libs, shared, waker);
}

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

fn execute_build_and_run_with_jdk(
    instance_id: RunInstanceId,
    plan: RunTargetPlan,
    jdk: JdkInfo,
    workspace_libs: Vec<PathBuf>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    let workspace_libs = sanitize_workspace_libs(&workspace_libs);
    let current_workspace_libs_hash = compute_workspace_libs_hash(&workspace_libs);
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
        && prev_meta.pom_hash == current_pom_hash
        && prev_meta.resources_hash == current_resources_hash
        && prev_meta.workspace_libs_hash == current_workspace_libs_hash
        && prev_snap.extra_classpath.iter().all(|p| p.exists())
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

    // Reaproveita compilação prévia feita por outras IDEs/ferramentas (Maven, Gradle, IntelliJ, Eclipse/VS Code, NetBeans, javac).
    match import_reusable_external_build(
        &plan,
        &jdk,
        &current_hashes,
        &current_file_meta,
        current_pom_hash,
        current_resources_hash,
        current_workspace_libs_hash,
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
                && meta.jdk_home == jdk.home
                && meta.workspace_libs_hash == current_workspace_libs_hash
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
                        pom_hash: current_pom_hash,
                        resources_hash: current_resources_hash,
                        workspace_libs_hash: current_workspace_libs_hash,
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

fn handle_run_snapshot(
    instance_id: RunInstanceId,
    mut snapshot: SnapshotSummary,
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
    let jdk = match probe_jdk_and_cache(custom_jdk.as_deref(), shared) {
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

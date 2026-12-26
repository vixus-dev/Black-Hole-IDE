use super::build::SnapshotCacheMeta;
use super::java_source::{
    DiskSourceCacheEntry, collect_open_java_sources, collect_project_sources, detect_maven_module,
    detect_source_roots, doc_belongs_to_project, normalized_path_key, resolve_project_key,
};
use super::jdk::{jvm_safe_path, probe_jdk};
use super::next_instance_id;
use super::output::InstanceOutputBuffer;
use super::process_job::RunningInstanceHandle;
use super::project_config::sanitize_workspace_libs;
use super::snapshot_cache::discover_last_valid_snapshot_fast;
use super::timing::InstanceTimingSnapshot;
use super::types::{
    BuildMode, JdkInfo, ProjectKey, RunInstanceId, RunPreflight, RunState, RunTargetPlan,
    RuntimeEvent, SnapshotId, SnapshotSummary, SourceInput, StreamKind, WakeCallback,
};
use super::worker::{
    handle_build_and_run, handle_discover_snapshot, handle_prepare_and_run, handle_run_snapshot,
};
use crate::documents::{Document, FileNode};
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

pub(super) struct SharedState {
    pub(super) custom_jdk_home: Option<PathBuf>,
    pub(super) project_jdk_homes: HashMap<String, PathBuf>,
    pub(super) workspace_libs: Vec<PathBuf>,
    pub(super) cached_jdk_status: Option<Result<JdkInfo, String>>,
    pub(super) cached_jdks_by_home: HashMap<String, Result<JdkInfo, String>>,
    pub(super) last_valid_snapshots: HashMap<ProjectKey, SnapshotSummary>,
    pub(super) snapshots_by_id: HashMap<SnapshotId, SnapshotSummary>,
    pub(super) snapshot_meta: HashMap<SnapshotId, SnapshotCacheMeta>,
    pub(super) maven_cp_cache: HashMap<(PathBuf, u64), Vec<PathBuf>>,
    pub(super) disk_source_cache: HashMap<String, DiskSourceCacheEntry>,
    pub(super) preloaded_source_cache_projects: HashSet<ProjectKey>,
    pub(super) instances: HashMap<RunInstanceId, Arc<RunningInstanceHandle>>,
    pub(super) events: VecDeque<RuntimeEvent>,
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
            project_jdk_homes: HashMap::new(),
            workspace_libs: Vec::new(),
            cached_jdk_status: None,
            cached_jdks_by_home: HashMap::new(),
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

    pub fn set_project_jdk_homes(&self, entries: Vec<(PathBuf, Option<PathBuf>)>) {
        let mut map = HashMap::new();
        for (project_path, jdk_home) in entries {
            if let Some(jdk) = jdk_home {
                let raw = jdk.to_string_lossy();
                if !raw.trim().is_empty()
                    && !raw.contains('\0')
                    && !raw.contains('\r')
                    && !raw.contains('\n')
                {
                    map.insert(
                        normalized_path_key(&jvm_safe_path(&project_path)),
                        jvm_safe_path(&jdk),
                    );
                }
            }
        }
        if let Ok(mut guard) = self.shared.lock() {
            guard.project_jdk_homes = map;
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn project_jdk_home(&self, project_key: &ProjectKey) -> Option<PathBuf> {
        self.shared
            .lock()
            .ok()
            .and_then(|s| project_jdk_override(&s, project_key))
    }

    pub fn has_project_jdk_override(&self, active_doc: &Document, projects: &[FileNode]) -> bool {
        let project_key = resolve_project_key(active_doc, projects);
        self.project_jdk_home(&project_key).is_some()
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
        let (cached_snap, workspace_project_jdk, workspace_jdk_home) = self
            .shared
            .lock()
            .ok()
            .map(|s| {
                (
                    s.last_valid_snapshots.get(project_key).cloned(),
                    project_jdk_override(&s, project_key),
                    s.custom_jdk_home.clone(),
                )
            })
            .unwrap_or((None, None, None));
        if let Some(cached) = cached_snap
            && cached.classes_dir.is_dir()
            && cached.extra_classpath.iter().all(|p| p.exists())
        {
            return Some(cached);
        }
        let discovered = discover_last_valid_snapshot_fast(
            project_key,
            None,
            None,
            &[],
            workspace_project_jdk.as_deref(),
            workspace_jdk_home.as_deref(),
        )?;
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
        let (workspace_project_jdk, workspace_jdk_home) = self
            .shared
            .lock()
            .ok()
            .map(|s| {
                (
                    project_jdk_override(&s, &preflight.project_key),
                    s.custom_jdk_home.clone(),
                )
            })
            .unwrap_or((None, None));
        let generation = self.discovery_gen.load(Ordering::Acquire);
        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::DiscoverSnapshot {
                generation,
                project_key: preflight.project_key.clone(),
                main_source_hint: preflight.main_source_hint.clone(),
                active_doc_path: preflight.active_doc_path.clone(),
                open_java_docs: preflight.open_java_docs.clone(),
                workspace_project_jdk,
                workspace_jdk_home,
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
        let (workspace_project_jdk, workspace_jdk_home) = self
            .shared
            .lock()
            .ok()
            .map(|s| {
                (
                    project_jdk_override(&s, &project_key),
                    s.custom_jdk_home.clone(),
                )
            })
            .unwrap_or((None, None));
        let generation = self.discovery_gen.load(Ordering::Acquire);
        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::DiscoverSnapshot {
                generation,
                project_key,
                main_source_hint,
                active_doc_path: active_doc_path.as_deref().map(jvm_safe_path),
                open_java_docs,
                workspace_project_jdk,
                workspace_jdk_home,
            });
        }
    }

    pub fn start_background_build_and_run(&self, preflight: RunPreflight) -> RunInstanceId {
        self.discovery_gen.fetch_add(1, Ordering::AcqRel);
        let instance_id = next_instance_id();
        let handle = Arc::new(RunningInstanceHandle::new_preparing());

        let (workspace_project_jdk, custom_jdk, workspace_libs) =
            if let Ok(mut guard) = self.shared.lock() {
                let proj_jdk = project_jdk_override(&guard, &preflight.project_key);
                guard.instances.insert(instance_id, handle);
                (
                    proj_jdk,
                    guard.custom_jdk_home.clone(),
                    guard.workspace_libs.clone(),
                )
            } else {
                (None, None, Vec::new())
            };

        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::PrepareAndRun {
                instance_id,
                preflight,
                workspace_project_jdk,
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

        let (workspace_project_jdk, custom_jdk, workspace_libs) =
            if let Ok(mut guard) = self.shared.lock() {
                let proj_jdk = project_jdk_override(&guard, &plan.project_key);
                guard.instances.insert(instance_id, handle);
                (
                    proj_jdk,
                    guard.custom_jdk_home.clone(),
                    guard.workspace_libs.clone(),
                )
            } else {
                (None, None, Vec::new())
            };

        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::BuildAndRun {
                instance_id,
                plan,
                workspace_project_jdk,
                custom_jdk,
                workspace_libs,
            });
        }
        instance_id
    }

    pub fn start_snapshot_run(&self, snapshot_id: SnapshotId) -> Result<RunInstanceId, String> {
        self.discovery_gen.fetch_add(1, Ordering::AcqRel);
        let (snapshot, workspace_project_jdk, custom_jdk) = {
            let guard = self
                .shared
                .lock()
                .map_err(|_| "Estado interno indisponível.".to_owned())?;
            let Some(snapshot) = guard.snapshots_by_id.get(&snapshot_id).cloned() else {
                return Err(
                    "Snapshot de compilação solicitado não está mais disponível.".to_owned(),
                );
            };
            let proj_jdk = project_jdk_override(&guard, &snapshot.project_key);
            (snapshot, proj_jdk, guard.custom_jdk_home.clone())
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
                workspace_project_jdk,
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

fn project_jdk_override(shared: &SharedState, project_key: &ProjectKey) -> Option<PathBuf> {
    match project_key {
        ProjectKey::Directory(root) => shared
            .project_jdk_homes
            .get(&normalized_path_key(&jvm_safe_path(root)))
            .cloned(),
        ProjectKey::InMemorySample => None,
    }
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

pub(super) fn push_system_line(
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

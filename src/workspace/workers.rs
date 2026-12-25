use super::fs_utils::validate_manifest;
use super::{
    DEFAULT_PERSIST_DEBOUNCE, MountedProject, WorkspaceManifest, WorkspaceProjectRef,
    WorkspaceStore,
};
use crate::documents::{ProjectTreeFilter, read_project_tree_with_options_cancellable};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

struct PersistQueueState {
    pending: BTreeMap<String, WorkspaceManifest>,
    debounce_until: Option<Instant>,
    flush_requested: u64,
    flush_completed: u64,
    last_flush_error: Option<String>,
    async_errors: Vec<String>,
    enqueued_count: u64,
    writes_completed: u64,
    flushes_completed: u64,
    shutdown: bool,
}

/// Worker dedicado para gravação assíncrona, coalescida e com debounce de `workspace.dat`.
///
/// Garante que a thread de UI nunca execute `file.sync_all()` durante interações frequentes
/// (abrir/trocar/fechar abas, alternar painéis), mantendo escrita atômica e flush síncrono
/// garantido em [`WorkspacePersistenceWorker::flush`] e [`Drop`].
pub struct WorkspacePersistenceWorker {
    store: WorkspaceStore,
    shared: Arc<(Mutex<PersistQueueState>, Condvar)>,
    debounce: Duration,
    thread: Option<JoinHandle<()>>,
}

impl WorkspacePersistenceWorker {
    pub fn new(store: WorkspaceStore, on_notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::with_debounce(store, DEFAULT_PERSIST_DEBOUNCE, on_notify)
    }

    pub fn with_debounce(
        store: WorkspaceStore,
        debounce: Duration,
        on_notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let shared = Arc::new((
            Mutex::new(PersistQueueState {
                pending: BTreeMap::new(),
                debounce_until: None,
                flush_requested: 0,
                flush_completed: 0,
                last_flush_error: None,
                async_errors: Vec::new(),
                enqueued_count: 0,
                writes_completed: 0,
                flushes_completed: 0,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let worker_shared = Arc::clone(&shared);
        let worker_store = store.clone();
        let thread = std::thread::Builder::new()
            .name("black-hole-workspace-persist".to_owned())
            .spawn(move || {
                let (lock, cvar) = &*worker_shared;
                loop {
                    let (batch, flush_target, is_shutdown) = {
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            let flush_pending = guard.flush_requested > guard.flush_completed;
                            if guard.shutdown {
                                let batch = std::mem::take(&mut guard.pending);
                                let target = guard.flush_requested;
                                guard.debounce_until = None;
                                break (batch, Some(target), true);
                            }
                            if flush_pending {
                                let batch = std::mem::take(&mut guard.pending);
                                let target = guard.flush_requested;
                                guard.debounce_until = None;
                                break (batch, Some(target), false);
                            }
                            if !guard.pending.is_empty() {
                                if let Some(deadline) = guard.debounce_until {
                                    let now = Instant::now();
                                    if now < deadline {
                                        let (new_guard, _) = cvar
                                            .wait_timeout(guard, deadline - now)
                                            .unwrap_or_else(|e| e.into_inner());
                                        guard = new_guard;
                                        continue;
                                    }
                                }
                                let batch = std::mem::take(&mut guard.pending);
                                guard.debounce_until = None;
                                break (batch, None, false);
                            }
                            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
                        }
                    };

                    let mut batch_err: Option<String> = None;
                    for (_id, manifest) in batch {
                        match worker_store.save_workspace(&manifest) {
                            Ok(()) => {
                                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                                guard.writes_completed += 1;
                            }
                            Err(err) => {
                                if batch_err.is_none() {
                                    batch_err = Some(err.clone());
                                }
                                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                                guard.async_errors.push(err);
                            }
                        }
                    }

                    if let Some(target) = flush_target {
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        guard.flush_completed = guard.flush_completed.max(target);
                        if !is_shutdown {
                            guard.flushes_completed += 1;
                        }
                        if let Some(err) = batch_err {
                            guard.last_flush_error = Some(err);
                        }
                        cvar.notify_all();
                    } else if batch_err.is_some() {
                        on_notify();
                    }

                    if is_shutdown {
                        break;
                    }
                }
            })
            .ok();

        Self {
            store,
            shared,
            debounce,
            thread,
        }
    }

    /// Agenda gravação assíncrona do manifesto, coalescendo múltiplas atualizações do mesmo workspace.
    /// Nunca executa I/O de disco ou `file.sync_all()` na thread chamadora (exceto fallback se a thread worker não pôde ser criada).
    pub fn schedule(&self, manifest: WorkspaceManifest) -> Result<(), String> {
        validate_manifest(&manifest)?;
        if self.thread.is_none() {
            self.store.save_workspace(&manifest)?;
            let (lock, _cvar) = &*self.shared;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.enqueued_count += 1;
            guard.writes_completed += 1;
            return Ok(());
        }
        let (lock, cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending.insert(manifest.id.clone(), manifest);
        guard.enqueued_count += 1;
        guard.debounce_until = Some(Instant::now() + self.debounce);
        cvar.notify_all();
        Ok(())
    }

    /// Remove uma gravação pendente na fila (ex.: antes de excluir o workspace).
    pub fn cancel_pending(&self, workspace_id: &str) {
        let (lock, _cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending.remove(workspace_id);
    }

    /// Descarrega sincronamente todas as gravações pendentes e em curso no worker antes de retornar.
    pub fn flush(&self) -> Result<(), String> {
        if self.thread.is_none() {
            return Ok(());
        }
        let (lock, cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.shutdown {
            return Ok(());
        }
        guard.flush_requested += 1;
        let target = guard.flush_requested;
        guard.debounce_until = None;
        cvar.notify_all();
        while guard.flush_completed < target && !guard.shutdown {
            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        guard.last_flush_error.take().map_or(Ok(()), Err)
    }

    /// Drena erros assíncronos ocorridos em gravações de fundo para exibição na UI.
    pub fn take_async_errors(&self) -> Vec<String> {
        let (lock, _cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut guard.async_errors)
    }

    pub fn enqueued_count(&self) -> u64 {
        let (lock, _cvar) = &*self.shared;
        lock.lock()
            .unwrap_or_else(|e| e.into_inner())
            .enqueued_count
    }

    pub fn writes_completed(&self) -> u64 {
        let (lock, _cvar) = &*self.shared;
        lock.lock()
            .unwrap_or_else(|e| e.into_inner())
            .writes_completed
    }

    pub fn flushes_completed(&self) -> u64 {
        let (lock, _cvar) = &*self.shared;
        lock.lock()
            .unwrap_or_else(|e| e.into_inner())
            .flushes_completed
    }

    pub fn has_pending(&self) -> bool {
        let (lock, _cvar) = &*self.shared;
        !lock
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending
            .is_empty()
    }
}

impl Drop for WorkspacePersistenceWorker {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.shared;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.shutdown = true;
            guard.debounce_until = None;
            cvar.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// Tipo de varredura de árvore executada pelo [`WorkspaceTreeWorker`].
#[derive(Clone, Debug)]
pub enum TreeScanJobKind {
    MountWorkspace {
        workspace_id: String,
        workspace_name: String,
        projects: Vec<WorkspaceProjectRef>,
        prune_missing: bool,
        show_refresh_notification: bool,
        show_missing_notification: bool,
    },
    SyncNewProjects {
        workspace_id: String,
        projects_to_scan: Vec<WorkspaceProjectRef>,
    },
    RefreshStandalone {
        paths: Vec<PathBuf>,
        prune_missing: bool,
        show_refresh_notification: bool,
    },
    AddStandaloneProject {
        path: PathBuf,
    },
}

#[derive(Clone)]
struct TreeScanRequest {
    generation: u64,
    filter: ProjectTreeFilter,
    kind: TreeScanJobKind,
    expand_after_scan: Option<PathBuf>,
}

/// Resultado de uma varredura de árvore concluída em background.
#[derive(Debug)]
pub struct TreeScanResponse {
    pub generation: u64,
    pub kind: TreeScanJobKind,
    pub results: Vec<MountedProject>,
    pub expand_after_scan: Option<PathBuf>,
}

/// Worker dedicado para leitura e atualização assíncrona das árvores de projetos no disco.
///
/// Usa controle de geração (`AtomicU64`) para cancelar cooperativamente varreduras obsoletas
/// sem congelar a thread de UI.
pub struct WorkspaceTreeWorker {
    latest_generation: Arc<AtomicU64>,
    tx: Option<mpsc::Sender<TreeScanRequest>>,
    fallback_res_tx: mpsc::Sender<TreeScanResponse>,
    rx: mpsc::Receiver<TreeScanResponse>,
    thread: Option<JoinHandle<()>>,
}

fn execute_tree_scan_request(
    request: &TreeScanRequest,
    is_cancelled: &dyn Fn() -> bool,
) -> Option<Vec<MountedProject>> {
    let refs_to_scan: Vec<WorkspaceProjectRef> = match &request.kind {
        TreeScanJobKind::MountWorkspace { projects, .. } => projects.clone(),
        TreeScanJobKind::SyncNewProjects {
            projects_to_scan, ..
        } => projects_to_scan.clone(),
        TreeScanJobKind::RefreshStandalone { paths, .. } => paths
            .iter()
            .map(|path| WorkspaceProjectRef {
                id: String::new(),
                path: path.clone(),
                label: None,
                jdk_home: None,
            })
            .collect(),
        TreeScanJobKind::AddStandaloneProject { path } => vec![WorkspaceProjectRef {
            id: String::new(),
            path: path.clone(),
            label: None,
            jdk_home: None,
        }],
    };

    let mut results = Vec::with_capacity(refs_to_scan.len());
    for reference in refs_to_scan {
        if is_cancelled() {
            return None;
        }
        match read_project_tree_with_options_cancellable(
            &reference.path,
            request.filter,
            Some(is_cancelled),
        ) {
            Ok(Some(root)) => {
                results.push(MountedProject::Loaded { reference, root });
            }
            Ok(None) => return None,
            Err(reason) => {
                results.push(MountedProject::Missing { reference, reason });
            }
        }
    }
    if is_cancelled() {
        return None;
    }
    Some(results)
}

impl WorkspaceTreeWorker {
    pub fn new(on_notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<TreeScanRequest>();
        let (res_tx, res_rx) = mpsc::channel::<TreeScanResponse>();
        let fallback_res_tx = res_tx.clone();
        let latest_generation = Arc::new(AtomicU64::new(0));
        let worker_gen = Arc::clone(&latest_generation);

        let thread = std::thread::Builder::new()
            .name("black-hole-tree-scan".to_owned())
            .spawn(move || {
                while let Ok(request) = req_rx.recv() {
                    let target_gen = request.generation;
                    if worker_gen.load(Ordering::Acquire) != target_gen {
                        continue;
                    }
                    let is_cancelled = || worker_gen.load(Ordering::Acquire) != target_gen;
                    let Some(results) = execute_tree_scan_request(&request, &is_cancelled) else {
                        continue;
                    };
                    let _ = res_tx.send(TreeScanResponse {
                        generation: target_gen,
                        kind: request.kind,
                        results,
                        expand_after_scan: request.expand_after_scan,
                    });
                    on_notify();
                }
            })
            .ok();

        Self {
            latest_generation,
            tx: Some(req_tx),
            fallback_res_tx,
            rx: res_rx,
            thread,
        }
    }

    pub fn submit(
        &self,
        filter: ProjectTreeFilter,
        kind: TreeScanJobKind,
        expand_after_scan: Option<PathBuf>,
    ) -> u64 {
        let generation = self.latest_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let request = TreeScanRequest {
            generation,
            filter,
            kind,
            expand_after_scan,
        };
        if self.thread.is_some()
            && let Some(tx) = &self.tx
            && tx.send(request.clone()).is_ok()
        {
            return generation;
        }
        // Fallback síncrono caso a thread worker não tenha sido criada pelo SO.
        if let Some(results) = execute_tree_scan_request(&request, &|| false) {
            let _ = self.fallback_res_tx.send(TreeScanResponse {
                generation,
                kind: request.kind,
                results,
                expand_after_scan: request.expand_after_scan,
            });
        }
        generation
    }

    pub fn latest_generation(&self) -> u64 {
        self.latest_generation.load(Ordering::Acquire)
    }

    pub fn cancel_current(&self) -> u64 {
        self.latest_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn try_recv(&self) -> Option<TreeScanResponse> {
        self.rx.try_recv().ok()
    }

    #[cfg(test)]
    pub fn recv_timeout(&self, timeout: Duration) -> Option<TreeScanResponse> {
        self.rx.recv_timeout(timeout).ok()
    }
}

impl Drop for WorkspaceTreeWorker {
    fn drop(&mut self) {
        self.latest_generation.store(u64::MAX, Ordering::Release);
        self.tx.take();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

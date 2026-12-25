//! Persistência e gerenciamento de Workspaces locais do Black Hole IDE.
//!
//! Layout em disco sob `<root>` (por padrão `%LOCALAPPDATA%\.blackhole` no Windows):
//! - `state.dat`: `schema_version=1`, `last_workspace_id`, `recent_workspace_ids` ordenados.
//! - `workspaces/<workspace-id>/workspace.dat`: manifesto do workspace (projetos e preferências).
//! - `workspaces/<workspace-id>/exports/<workspace-id>.zip`: artefato ZIP exportado do workspace.
//! - `workspaces/<workspace-id>/libs/*.jar`: bibliotecas `.jar` externas do workspace.
//!
//! Este módulo nunca inicia processos Java, nunca persiste sessões/PIDs de JVM ativos
//! (`CA-EP-09`) e nunca apaga pastas de projetos do usuário em disco ao remover projetos
//! ou excluir workspaces.

#![allow(dead_code)]

use crate::documents::{
    FileNode, ProjectTreeFilter, read_project_tree_with_options,
    read_project_tree_with_options_cancellable, same_file_path,
};
use crate::settings::{IdePreferences, ShortcutAction, ShortcutBinding, ThemeId, UiDensity};
#[cfg(test)]
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: u32 = 1;
const MAX_WORKSPACE_ID_LEN: usize = 64;
const MAX_SLUG_BASE_LEN: usize = 48;
const MAX_RECENT_WORKSPACES: usize = 32;
const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const DEFAULT_FONT_SIZE: f32 = 15.0;

static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
thread_local! {
    static THREAD_SYNC_ALL_COUNT: Cell<u64> = const { Cell::new(0) };
}

/// Retorna quantas vezes `file.sync_all()` foi executado na thread atual por `workspace.rs`.
#[cfg(test)]
pub fn sync_all_count_on_current_thread() -> u64 {
    THREAD_SYNC_ALL_COUNT.with(Cell::get)
}

pub const DEFAULT_PERSIST_DEBOUNCE: Duration = Duration::from_millis(120);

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceGlobalState {
    pub schema_version: u32,
    pub last_workspace_id: Option<String>,
    pub recent_workspace_ids: Vec<String>,
}

impl Default for WorkspaceGlobalState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            last_workspace_id: None,
            recent_workspace_ids: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClusterColorPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub bg_color: [u8; 4],
    pub accent_color: [u8; 4],
}

pub const CLUSTER_COLOR_PRESETS: &[ClusterColorPreset] = &[
    ClusterColorPreset {
        id: "nebula-cyan",
        name: "Ciano",
        bg_color: [20, 46, 58, 220],
        accent_color: [79, 209, 232, 255],
    },
    ClusterColorPreset {
        id: "cosmic-violet",
        name: "Violeta",
        bg_color: [38, 28, 64, 220],
        accent_color: [167, 139, 250, 255],
    },
    ClusterColorPreset {
        id: "solar-amber",
        name: "Âmbar",
        bg_color: [56, 42, 22, 220],
        accent_color: [245, 178, 72, 255],
    },
    ClusterColorPreset {
        id: "emerald-pulse",
        name: "Verde",
        bg_color: [20, 50, 42, 220],
        accent_color: [74, 222, 168, 255],
    },
    ClusterColorPreset {
        id: "crimson-nova",
        name: "Carmim",
        bg_color: [58, 26, 36, 220],
        accent_color: [248, 113, 133, 255],
    },
    ClusterColorPreset {
        id: "rose-quartz",
        name: "Rosa",
        bg_color: [54, 28, 52, 220],
        accent_color: [240, 132, 208, 255],
    },
    ClusterColorPreset {
        id: "white",
        name: "Branco",
        bg_color: [56, 62, 72, 220],
        accent_color: [248, 250, 252, 255],
    },
    ClusterColorPreset {
        id: "light-gray",
        name: "Cinza Claro",
        bg_color: [42, 48, 56, 220],
        accent_color: [203, 213, 225, 255],
    },
];

pub fn find_cluster_preset(id: &str) -> Option<&'static ClusterColorPreset> {
    CLUSTER_COLOR_PRESETS.iter().find(|preset| preset.id == id)
}

pub fn default_cluster_colors() -> ([u8; 4], [u8; 4]) {
    let first = &CLUSTER_COLOR_PRESETS[0];
    (first.bg_color, first.accent_color)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cluster {
    pub id: String,
    pub name: String,
    pub project_paths: Vec<PathBuf>,
    pub bg_color: [u8; 4],
    pub accent_color: [u8; 4],
    pub preset_id: Option<String>,
    /// `None` = cluster Global (importável e exportável); `Some(ws_id)` = cluster Local do workspace.
    pub local_workspace_id: Option<String>,
}

impl Cluster {
    pub fn is_local(&self) -> bool {
        self.local_workspace_id.is_some()
    }

    pub fn is_global(&self) -> bool {
        self.local_workspace_id.is_none()
    }

    pub fn can_export(&self) -> bool {
        self.is_global()
    }

    pub fn is_visible_in_workspace(&self, workspace_id: &str) -> bool {
        self.is_global() || self.local_workspace_id.as_deref() == Some(workspace_id)
    }

    pub fn is_importable_into_workspace(&self, _workspace_id: &str) -> bool {
        self.is_global()
    }

    pub fn contains_project(&self, path: &Path) -> bool {
        self.project_paths
            .iter()
            .any(|existing| same_clean_path(existing, path))
    }

    pub fn add_project_path(&mut self, path: &Path) -> bool {
        let clean = normalize_project_ref_path(path);
        if self.contains_project(&clean) {
            return false;
        }
        self.project_paths.push(clean);
        true
    }

    pub fn remove_project_path(&mut self, path: &Path) -> bool {
        let before = self.project_paths.len();
        self.project_paths
            .retain(|existing| !same_clean_path(existing, path));
        self.project_paths.len() != before
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredProject {
    pub path: PathBuf,
    pub name: String,
    pub kind_label: Option<String>,
    pub source_folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceProjectRef {
    pub id: String,
    pub path: PathBuf,
    pub label: Option<String>,
    pub jdk_home: Option<PathBuf>,
}

impl WorkspaceProjectRef {
    pub fn display_name(&self) -> String {
        if let Some(label) = self.label.as_deref().map(str::trim)
            && !label.is_empty()
        {
            return label.to_owned();
        }
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSettings {
    pub auto_save_run: bool,
    pub jdk_home: Option<PathBuf>,
    pub font_size: f32,
    pub explorer_open: bool,
    pub console_open: bool,
    pub show_sample_demo: bool,
    pub open_files: Vec<PathBuf>,
    pub active_file: Option<PathBuf>,
    pub split_layout: Option<String>,
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            auto_save_run: false,
            jdk_home: None,
            font_size: DEFAULT_FONT_SIZE,
            explorer_open: true,
            console_open: true,
            show_sample_demo: false,
            open_files: Vec::new(),
            active_file: None,
            split_layout: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub created_at_epoch_secs: u64,
    pub updated_at_epoch_secs: u64,
    pub projects: Vec<WorkspaceProjectRef>,
    pub cluster_ids: Vec<String>,
    pub settings: WorkspaceSettings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSummary {
    pub id: String,
    pub name: String,
    pub project_count: usize,
    pub cluster_count: usize,
    pub created_at_epoch_secs: u64,
    pub updated_at_epoch_secs: u64,
}

#[derive(Clone, Debug)]
pub enum MountedProject {
    Loaded {
        reference: WorkspaceProjectRef,
        root: FileNode,
    },
    Missing {
        reference: WorkspaceProjectRef,
        reason: String,
    },
}

impl MountedProject {
    pub fn reference(&self) -> &WorkspaceProjectRef {
        match self {
            Self::Loaded { reference, .. } | Self::Missing { reference, .. } => reference,
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { .. })
    }
}

#[derive(Clone, Debug)]
pub struct MountedWorkspace {
    pub workspace_id: String,
    pub workspace_name: String,
    pub projects: Vec<MountedProject>,
}

impl MountedWorkspace {
    pub fn loaded_projects(&self) -> impl Iterator<Item = (&WorkspaceProjectRef, &FileNode)> {
        self.projects.iter().filter_map(|project| match project {
            MountedProject::Loaded { reference, root } => Some((reference, root)),
            MountedProject::Missing { .. } => None,
        })
    }

    pub fn missing_projects(&self) -> impl Iterator<Item = (&WorkspaceProjectRef, &str)> {
        self.projects.iter().filter_map(|project| match project {
            MountedProject::Missing { reference, reason } => Some((reference, reason.as_str())),
            MountedProject::Loaded { .. } => None,
        })
    }

    pub fn loaded_count(&self) -> usize {
        self.projects
            .iter()
            .filter(|project| !project.is_missing())
            .count()
    }

    pub fn missing_count(&self) -> usize {
        self.projects
            .iter()
            .filter(|project| project.is_missing())
            .count()
    }
}

#[derive(Clone, Debug)]
pub struct WorkspaceStore {
    root: PathBuf,
}

impl WorkspaceStore {
    /// Cria um armazenamento apontando para um diretório raiz explícito.
    /// Em testes, sempre use um diretório temporário isolado.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Cria o armazenamento no diretório padrão do usuário:
    /// `%LOCALAPPDATA%\.blackhole` no Windows (com fallback para `$HOME/.blackhole` ou temp dir).
    pub fn default_local() -> Self {
        Self::new(default_workspace_root())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn state_file_path(&self) -> PathBuf {
        self.root.join("state.dat")
    }

    pub fn clusters_file_path(&self) -> PathBuf {
        self.root.join("clusters.dat")
    }

    pub fn preferences_file_path(&self) -> PathBuf {
        self.root.join("preferences.dat")
    }

    pub fn workspaces_dir(&self) -> PathBuf {
        self.root.join("workspaces")
    }

    pub fn workspace_dir(&self, id: &str) -> Result<PathBuf, String> {
        validate_workspace_id(id)?;
        Ok(self.workspaces_dir().join(id))
    }

    pub fn workspace_manifest_path(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("workspace.dat"))
    }

    pub fn workspace_exports_dir(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("exports"))
    }

    pub fn workspace_libs_dir(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("libs"))
    }

    pub fn workspace_artifact_zip_path(
        &self,
        manifest: &WorkspaceManifest,
    ) -> Result<PathBuf, String> {
        let exports_dir = self.workspace_exports_dir(&manifest.id)?;
        Ok(exports_dir.join(format!("{}.zip", manifest.id)))
    }

    pub fn load_state(&self) -> Result<WorkspaceGlobalState, String> {
        let path = self.state_file_path();
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "O arquivo de estado do workspace não pode ser um link simbólico: {}.",
                        path.display()
                    ));
                }
                if !meta.is_file() {
                    return Err(format!(
                        "O caminho de estado do workspace não é um arquivo regular: {}.",
                        path.display()
                    ));
                }
                if meta.len() > MAX_MANIFEST_BYTES {
                    return Err(format!(
                        "O arquivo de estado excede o tamanho máximo suportado: {}.",
                        path.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(WorkspaceGlobalState::default());
            }
            Err(error) => {
                return Err(format!(
                    "Não foi possível consultar {}: {error}.",
                    path.display()
                ));
            }
        }
        let content = fs::read_to_string(&path)
            .map_err(|error| format!("Não foi possível ler {}: {error}.", path.display()))?;
        deserialize_state(&content)
    }

    pub fn save_state(&self, state: &WorkspaceGlobalState) -> Result<(), String> {
        if state.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "Versão de schema não suportada para state.dat: {}.",
                state.schema_version
            ));
        }
        if let Some(last_id) = state.last_workspace_id.as_deref() {
            validate_workspace_id(last_id)?;
        }
        for recent_id in &state.recent_workspace_ids {
            validate_workspace_id(recent_id)?;
        }
        ensure_safe_dir(&self.root)?;
        let serialized = serialize_state(state);
        atomic_write_bytes(&self.state_file_path(), serialized.as_bytes())
    }

    pub fn load_preferences(&self) -> Result<IdePreferences, String> {
        let path = self.preferences_file_path();
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "O arquivo de preferências não pode ser um link simbólico: {}.",
                        path.display()
                    ));
                }
                if !meta.is_file() {
                    return Err(format!(
                        "O caminho de preferências não é um arquivo regular: {}.",
                        path.display()
                    ));
                }
                if meta.len() > MAX_MANIFEST_BYTES {
                    return Err(format!(
                        "O arquivo de preferências excede o tamanho máximo suportado: {}.",
                        path.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(IdePreferences::default());
            }
            Err(error) => {
                return Err(format!(
                    "Não foi possível consultar {}: {error}.",
                    path.display()
                ));
            }
        }
        let content = fs::read_to_string(&path)
            .map_err(|error| format!("Não foi possível ler {}: {error}.", path.display()))?;
        deserialize_preferences(&content)
    }

    pub fn save_preferences(&self, prefs: &IdePreferences) -> Result<(), String> {
        ensure_safe_dir(&self.root)?;
        let serialized = serialize_preferences(prefs);
        atomic_write_bytes(&self.preferences_file_path(), serialized.as_bytes())
    }

    pub fn create_workspace(&self, name: &str) -> Result<WorkspaceManifest, String> {
        let trimmed = validate_workspace_name(name)?;
        ensure_safe_dir(&self.root)?;
        let workspaces_dir = self.workspaces_dir();
        ensure_safe_dir(&workspaces_dir)?;

        let id = self.allocate_unique_id(trimmed)?;
        let ws_dir = self.workspace_dir(&id)?;
        ensure_safe_dir(&ws_dir)?;
        ensure_safe_dir(&ws_dir.join("exports"))?;
        ensure_safe_dir(&ws_dir.join("libs"))?;

        let now = current_epoch_secs();
        let manifest = WorkspaceManifest {
            schema_version: SCHEMA_VERSION,
            id,
            name: trimmed.to_owned(),
            created_at_epoch_secs: now,
            updated_at_epoch_secs: now,
            projects: Vec::new(),
            cluster_ids: Vec::new(),
            settings: WorkspaceSettings::default(),
        };
        self.save_workspace(&manifest)?;
        self.set_last_workspace(&manifest.id)?;
        Ok(manifest)
    }

    pub fn list_workspaces(&self) -> Vec<WorkspaceSummary> {
        let workspaces_dir = self.workspaces_dir();
        let Ok(dir_meta) = fs::symlink_metadata(&workspaces_dir) else {
            return Vec::new();
        };
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(&workspaces_dir) else {
            return Vec::new();
        };

        let recent_rank: HashMap<String, usize> = self
            .load_state()
            .map(|state| {
                state
                    .recent_workspace_ids
                    .into_iter()
                    .enumerate()
                    .map(|(index, id)| (id, index))
                    .collect()
            })
            .unwrap_or_default();

        let mut summaries = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_link_or_reparse(&meta) || !meta.is_dir() {
                continue;
            }
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if validate_workspace_id(&id).is_err() {
                continue;
            }
            if let Ok(manifest) = self.load_workspace(&id) {
                summaries.push(WorkspaceSummary {
                    id: manifest.id,
                    name: manifest.name,
                    project_count: manifest.projects.len(),
                    cluster_count: manifest.cluster_ids.len(),
                    created_at_epoch_secs: manifest.created_at_epoch_secs,
                    updated_at_epoch_secs: manifest.updated_at_epoch_secs,
                });
            }
        }

        summaries.sort_by(|a, b| {
            let rank_a = recent_rank.get(&a.id).copied().unwrap_or(usize::MAX);
            let rank_b = recent_rank.get(&b.id).copied().unwrap_or(usize::MAX);
            rank_a
                .cmp(&rank_b)
                .then_with(|| b.updated_at_epoch_secs.cmp(&a.updated_at_epoch_secs))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });

        summaries
    }

    pub fn load_workspace(&self, id: &str) -> Result<WorkspaceManifest, String> {
        validate_workspace_id(id)?;
        let ws_dir = self.workspace_dir(id)?;
        let dir_meta = fs::symlink_metadata(&ws_dir).map_err(|error| {
            format!(
                "Workspace '{}' não encontrado em {}: {error}.",
                id,
                ws_dir.display()
            )
        })?;
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return Err(format!(
                "A pasta do workspace '{}' é inválida ou um link simbólico: {}.",
                id,
                ws_dir.display()
            ));
        }

        let manifest_path = ws_dir.join("workspace.dat");
        let file_meta = fs::symlink_metadata(&manifest_path).map_err(|error| {
            format!(
                "Manifesto do workspace '{}' não encontrado em {}: {error}.",
                id,
                manifest_path.display()
            )
        })?;
        if is_link_or_reparse(&file_meta) || !file_meta.is_file() {
            return Err(format!(
                "O manifesto do workspace '{}' é inválido ou um link simbólico: {}.",
                id,
                manifest_path.display()
            ));
        }
        if file_meta.len() > MAX_MANIFEST_BYTES {
            return Err(format!(
                "O manifesto do workspace '{}' excede o limite de tamanho suportado.",
                id
            ));
        }

        let content = fs::read_to_string(&manifest_path).map_err(|error| {
            format!(
                "Não foi possível ler o manifesto {}: {error}.",
                manifest_path.display()
            )
        })?;
        let manifest = deserialize_manifest(&content)?;
        if manifest.id != id {
            return Err(format!(
                "O manifesto em {} declara id '{}', diferente do esperado '{}'.",
                manifest_path.display(),
                manifest.id,
                id
            ));
        }
        Ok(manifest)
    }

    pub fn save_workspace(&self, manifest: &WorkspaceManifest) -> Result<(), String> {
        validate_manifest(manifest)?;
        ensure_safe_dir(&self.root)?;
        ensure_safe_dir(&self.workspaces_dir())?;
        let ws_dir = self.workspace_dir(&manifest.id)?;
        ensure_safe_dir(&ws_dir)?;
        ensure_safe_dir(&ws_dir.join("exports"))?;
        ensure_safe_dir(&ws_dir.join("libs"))?;

        let serialized = serialize_manifest(manifest)?;
        let manifest_path = ws_dir.join("workspace.dat");
        atomic_write_bytes(&manifest_path, serialized.as_bytes())
    }

    pub fn rename_workspace(&self, id: &str, new_name: &str) -> Result<WorkspaceManifest, String> {
        let trimmed = validate_workspace_name(new_name)?;
        let mut manifest = self.load_workspace(id)?;
        manifest.name = trimmed.to_owned();
        manifest.updated_at_epoch_secs = current_epoch_secs();
        self.save_workspace(&manifest)?;
        Ok(manifest)
    }

    /// Atualiza o nome e/ou identificador (`id`) de um workspace existente,
    /// movendo sua pasta sob `workspaces/` e atualizando referências em `state.dat`.
    pub fn update_workspace_identity(
        &self,
        old_id: &str,
        new_id: &str,
        new_name: &str,
    ) -> Result<WorkspaceManifest, String> {
        validate_workspace_id(old_id)?;
        let trimmed_id = new_id.trim();
        validate_workspace_id(trimmed_id)?;
        let trimmed_name = validate_workspace_name(new_name)?;

        let mut manifest = self.load_workspace(old_id)?;
        if trimmed_id == old_id {
            manifest.name = trimmed_name.to_owned();
            manifest.updated_at_epoch_secs = current_epoch_secs();
            self.save_workspace(&manifest)?;
            return Ok(manifest);
        }

        let old_dir = self.workspace_dir(old_id)?;
        let new_dir = self.workspace_dir(trimmed_id)?;
        let case_only_rename = cfg!(windows) && old_id.eq_ignore_ascii_case(trimmed_id);

        if !case_only_rename && fs::symlink_metadata(&new_dir).is_ok() {
            return Err(format!(
                "Já existe um workspace com o identificador '{trimmed_id}'."
            ));
        }

        if case_only_rename {
            let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let temp_dir = self
                .workspaces_dir()
                .join(format!(".ws-rename-{}-{seq}", std::process::id()));
            fs::rename(&old_dir, &temp_dir).map_err(|error| {
                format!("Não foi possível preparar a renomeação do workspace '{old_id}': {error}.")
            })?;
            if let Err(error) = fs::rename(&temp_dir, &new_dir) {
                let _ = fs::rename(&temp_dir, &old_dir);
                return Err(format!(
                    "Não foi possível renomear o workspace '{old_id}' para '{trimmed_id}': {error}."
                ));
            }
        } else {
            fs::rename(&old_dir, &new_dir).map_err(|error| {
                format!(
                    "Não foi possível mover a pasta do workspace '{old_id}' para '{trimmed_id}': {error}."
                )
            })?;
        }

        // Se existir artefato ZIP com o ID antigo, renomeia em melhor esforço.
        let old_zip = new_dir.join("exports").join(format!("{old_id}.zip"));
        let new_zip = new_dir.join("exports").join(format!("{trimmed_id}.zip"));
        if fs::symlink_metadata(&old_zip).is_ok_and(|m| !is_link_or_reparse(&m) && m.is_file()) {
            let _ = fs::rename(&old_zip, &new_zip);
        }

        manifest.id = trimmed_id.to_owned();
        manifest.name = trimmed_name.to_owned();
        manifest.updated_at_epoch_secs = current_epoch_secs();
        self.save_workspace(&manifest)?;

        let mut state = self.load_state().unwrap_or_default();
        if state.last_workspace_id.as_deref() == Some(old_id) {
            state.last_workspace_id = Some(trimmed_id.to_owned());
        }
        let mut updated_recents = Vec::with_capacity(state.recent_workspace_ids.len());
        let mut seen = HashSet::new();
        for recent in state.recent_workspace_ids {
            let mapped = if recent == old_id {
                trimmed_id.to_owned()
            } else {
                recent
            };
            if seen.insert(mapped.clone()) {
                updated_recents.push(mapped);
            }
        }
        state.recent_workspace_ids = updated_recents;
        self.save_state(&state)?;

        // Atualiza `local_workspace_id` de clusters locais vinculados ao workspace renomeado.
        if let Ok(mut clusters) = self.load_clusters() {
            let mut changed = false;
            for cluster in &mut clusters {
                if cluster.local_workspace_id.as_deref() == Some(old_id) {
                    cluster.local_workspace_id = Some(trimmed_id.to_owned());
                    changed = true;
                }
            }
            if changed {
                self.save_clusters(&clusters)?;
            }
        }

        Ok(manifest)
    }

    pub fn load_clusters(&self) -> Result<Vec<Cluster>, String> {
        let path = self.clusters_file_path();
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "O arquivo de clusters não pode ser um link simbólico: {}.",
                        path.display()
                    ));
                }
                if !meta.is_file() {
                    return Err(format!(
                        "O caminho de clusters não é um arquivo regular: {}.",
                        path.display()
                    ));
                }
                if meta.len() > MAX_MANIFEST_BYTES {
                    return Err(format!(
                        "O arquivo de clusters excede o tamanho máximo suportado: {}.",
                        path.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Vec::new());
            }
            Err(error) => {
                return Err(format!(
                    "Não foi possível consultar {}: {error}.",
                    path.display()
                ));
            }
        }
        let content = fs::read_to_string(&path)
            .map_err(|error| format!("Não foi possível ler {}: {error}.", path.display()))?;
        deserialize_clusters(&content)
    }

    pub fn list_clusters(&self) -> Vec<Cluster> {
        self.load_clusters().unwrap_or_default()
    }

    pub fn save_clusters(&self, clusters: &[Cluster]) -> Result<(), String> {
        let mut seen_ids = HashSet::new();
        for cluster in clusters {
            validate_cluster_id(&cluster.id)?;
            validate_cluster_name(&cluster.name)?;
            if let Some(ws_id) = cluster.local_workspace_id.as_deref() {
                validate_workspace_id(ws_id)?;
            }
            if !seen_ids.insert(cluster.id.clone()) {
                return Err(format!(
                    "Identificador de cluster duplicado: '{}'.",
                    cluster.id
                ));
            }
        }
        ensure_safe_dir(&self.root)?;
        let serialized = serialize_clusters(clusters)?;
        atomic_write_bytes(&self.clusters_file_path(), serialized.as_bytes())
    }

    pub fn create_cluster(
        &self,
        name: &str,
        bg_color: [u8; 4],
        accent_color: [u8; 4],
        preset_id: Option<String>,
        project_paths: Vec<PathBuf>,
    ) -> Result<Cluster, String> {
        self.create_cluster_with_scope(
            name,
            bg_color,
            accent_color,
            preset_id,
            project_paths,
            None,
            &[],
        )
    }

    /// Cria um cluster Global (`local_workspace_id = None`) ou Local (`Some(ws_id)`).
    /// Quando `workspace_cluster_ids` é informado, garante a invariante de um único cluster
    /// por projeto dentro do workspace removendo os caminhos selecionados dos demais clusters.
    #[allow(clippy::too_many_arguments)]
    pub fn create_cluster_with_scope(
        &self,
        name: &str,
        bg_color: [u8; 4],
        accent_color: [u8; 4],
        preset_id: Option<String>,
        project_paths: Vec<PathBuf>,
        local_workspace_id: Option<String>,
        workspace_cluster_ids: &[String],
    ) -> Result<Cluster, String> {
        let trimmed = validate_cluster_name(name)?;
        if let Some(ws_id) = local_workspace_id.as_deref() {
            validate_workspace_id(ws_id)?;
        }
        let mut clusters = self.load_clusters()?;
        let id = allocate_unique_cluster_id(trimmed, &clusters)?;
        let mut clean_paths = Vec::new();
        for path in project_paths {
            let clean = normalize_project_ref_path(&path);
            if !clean_paths
                .iter()
                .any(|existing: &PathBuf| same_clean_path(existing, &clean))
            {
                clean_paths.push(clean);
            }
        }
        // Invariante: um projeto só pode pertencer a um cluster por workspace.
        strip_paths_from_other_workspace_clusters(
            &mut clusters,
            workspace_cluster_ids,
            local_workspace_id.as_deref(),
            None,
            &clean_paths,
        );
        let cluster = Cluster {
            id,
            name: trimmed.to_owned(),
            project_paths: clean_paths,
            bg_color,
            accent_color,
            preset_id: preset_id.and_then(|p| {
                let t = p.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_owned())
                }
            }),
            local_workspace_id,
        };
        clusters.push(cluster.clone());
        self.save_clusters(&clusters)?;
        Ok(cluster)
    }

    pub fn save_cluster(&self, cluster: &Cluster) -> Result<Cluster, String> {
        validate_cluster_id(&cluster.id)?;
        let trimmed_name = validate_cluster_name(&cluster.name)?;
        if let Some(ws_id) = cluster.local_workspace_id.as_deref() {
            validate_workspace_id(ws_id)?;
        }
        let mut normalized = cluster.clone();
        normalized.name = trimmed_name.to_owned();
        let mut deduped_paths = Vec::new();
        for path in &cluster.project_paths {
            let clean = normalize_project_ref_path(path);
            if !deduped_paths
                .iter()
                .any(|existing: &PathBuf| same_clean_path(existing, &clean))
            {
                deduped_paths.push(clean);
            }
        }
        normalized.project_paths = deduped_paths;

        let mut clusters = self.load_clusters()?;
        if let Some(existing) = clusters.iter_mut().find(|c| c.id == normalized.id) {
            *existing = normalized.clone();
        } else {
            clusters.push(normalized.clone());
        }
        self.save_clusters(&clusters)?;

        if let Some(owner_ws_id) = normalized.local_workspace_id.as_deref() {
            self.detach_cluster_from_other_workspaces(&normalized.id, owner_ws_id);
        }
        Ok(normalized)
    }

    /// Salva um cluster no contexto de um workspace específico, garantindo:
    /// - Se o cluster for Local, ele pertence a `workspace_id` e é desvinculado de todos os outros workspaces.
    /// - Nenhum projeto em `cluster.project_paths` permanece em outro cluster do mesmo workspace.
    pub fn save_cluster_for_workspace(
        &self,
        cluster: &Cluster,
        workspace_id: &str,
        workspace_cluster_ids: &[String],
    ) -> Result<Cluster, String> {
        validate_workspace_id(workspace_id)?;
        validate_cluster_id(&cluster.id)?;
        let trimmed_name = validate_cluster_name(&cluster.name)?;
        if let Some(owner_ws) = cluster.local_workspace_id.as_deref() {
            validate_workspace_id(owner_ws)?;
            if owner_ws != workspace_id {
                return Err(format!(
                    "O cluster local '{}' pertence ao workspace '{}' e não pode ser salvo como local em '{}'.",
                    cluster.name, owner_ws, workspace_id
                ));
            }
        }

        let mut normalized = cluster.clone();
        normalized.name = trimmed_name.to_owned();
        let mut deduped_paths = Vec::new();
        for path in &cluster.project_paths {
            let clean = normalize_project_ref_path(path);
            if !deduped_paths
                .iter()
                .any(|existing: &PathBuf| same_clean_path(existing, &clean))
            {
                deduped_paths.push(clean);
            }
        }
        normalized.project_paths = deduped_paths;

        let mut clusters = self.load_clusters()?;
        strip_paths_from_other_workspace_clusters(
            &mut clusters,
            workspace_cluster_ids,
            Some(workspace_id),
            Some(&normalized.id),
            &normalized.project_paths,
        );
        if let Some(existing) = clusters.iter_mut().find(|c| c.id == normalized.id) {
            *existing = normalized.clone();
        } else {
            clusters.push(normalized.clone());
        }
        self.save_clusters(&clusters)?;

        if normalized.is_local() {
            self.detach_cluster_from_other_workspaces(&normalized.id, workspace_id);
        }
        Ok(normalized)
    }

    fn detach_cluster_from_other_workspaces(&self, cluster_id: &str, owner_workspace_id: &str) {
        for summary in self.list_workspaces() {
            if summary.id == owner_workspace_id {
                continue;
            }
            if let Ok(mut manifest) = self.load_workspace(&summary.id)
                && detach_cluster(&mut manifest, cluster_id)
            {
                let _ = self.save_workspace(&manifest);
            }
        }
    }

    pub fn delete_cluster(&self, cluster_id: &str) -> Result<bool, String> {
        validate_cluster_id(cluster_id)?;
        let mut clusters = self.load_clusters()?;
        let before = clusters.len();
        clusters.retain(|c| c.id != cluster_id);
        let removed = clusters.len() != before;
        if removed {
            self.save_clusters(&clusters)?;
        }
        // Remove referências pendentes em todos os workspaces salvos.
        for summary in self.list_workspaces() {
            if let Ok(mut manifest) = self.load_workspace(&summary.id)
                && detach_cluster(&mut manifest, cluster_id)
            {
                let _ = self.save_workspace(&manifest);
            }
        }
        Ok(removed)
    }

    pub fn assign_project_to_cluster(
        &self,
        cluster_id: &str,
        project_path: &Path,
    ) -> Result<Cluster, String> {
        validate_cluster_id(cluster_id)?;
        let mut clusters = self.load_clusters()?;
        let Some(cluster) = clusters.iter_mut().find(|c| c.id == cluster_id) else {
            return Err(format!("Cluster '{cluster_id}' não encontrado."));
        };
        cluster.add_project_path(project_path);
        let updated = cluster.clone();
        self.save_clusters(&clusters)?;
        Ok(updated)
    }

    pub fn remove_project_from_cluster(
        &self,
        cluster_id: &str,
        project_path: &Path,
    ) -> Result<Cluster, String> {
        validate_cluster_id(cluster_id)?;
        let mut clusters = self.load_clusters()?;
        let Some(cluster) = clusters.iter_mut().find(|c| c.id == cluster_id) else {
            return Err(format!("Cluster '{cluster_id}' não encontrado."));
        };
        cluster.remove_project_path(project_path);
        let updated = cluster.clone();
        self.save_clusters(&clusters)?;
        Ok(updated)
    }

    /// Move um projeto entre clusters dentro do escopo informado (`scope_cluster_ids`),
    /// removendo-o dos outros clusters do escopo e adicionando ao `target_cluster_id` (se `Some`).
    pub fn move_project_to_cluster(
        &self,
        project_path: &Path,
        target_cluster_id: Option<&str>,
        scope_cluster_ids: &[String],
    ) -> Result<Vec<Cluster>, String> {
        if let Some(target) = target_cluster_id {
            validate_cluster_id(target)?;
        }
        let mut clusters = self.load_clusters()?;
        if let Some(target) = target_cluster_id
            && !clusters.iter().any(|c| c.id == target)
        {
            return Err(format!("Cluster '{target}' não encontrado."));
        }
        for cluster in &mut clusters {
            let in_scope = scope_cluster_ids.is_empty()
                || scope_cluster_ids.iter().any(|id| id == &cluster.id);
            if in_scope && target_cluster_id != Some(cluster.id.as_str()) {
                cluster.remove_project_path(project_path);
            }
            if target_cluster_id == Some(cluster.id.as_str()) {
                cluster.add_project_path(project_path);
            }
        }
        self.save_clusters(&clusters)?;
        Ok(clusters)
    }

    /// Remove exclusivamente os metadados do workspace sob `<root>/workspaces/<id>`.
    /// Nunca apaga pastas de projetos em disco.
    pub fn delete_workspace(&self, id: &str) -> Result<(), String> {
        validate_workspace_id(id)?;
        let ws_dir = self.workspace_dir(id)?;
        let meta = fs::symlink_metadata(&ws_dir).map_err(|error| {
            format!(
                "Não foi possível localizar o workspace '{}' para exclusão: {error}.",
                id
            )
        })?;
        if is_link_or_reparse(&meta) {
            return Err(format!(
                "Recusando excluir link simbólico ou ponto de junção: {}.",
                ws_dir.display()
            ));
        }
        if !meta.is_dir() {
            return Err(format!(
                "O caminho do workspace '{}' não é uma pasta: {}.",
                id,
                ws_dir.display()
            ));
        }
        fs::remove_dir_all(&ws_dir).map_err(|error| {
            format!(
                "Não foi possível remover os metadados do workspace '{}' em {}: {error}.",
                id,
                ws_dir.display()
            )
        })?;

        let mut state = self.load_state().unwrap_or_default();
        state.recent_workspace_ids.retain(|recent| recent != id);
        if state.last_workspace_id.as_deref() == Some(id) {
            state.last_workspace_id = state
                .recent_workspace_ids
                .iter()
                .find(|candidate| {
                    self.workspace_manifest_path(candidate)
                        .ok()
                        .and_then(|path| fs::symlink_metadata(path).ok())
                        .is_some_and(|m| !is_link_or_reparse(&m) && m.is_file())
                })
                .cloned();
        }
        self.save_state(&state)?;

        // Remove clusters locais que pertenciam exclusivamente ao workspace excluído.
        if let Ok(mut clusters) = self.load_clusters() {
            let before = clusters.len();
            clusters.retain(|c| c.local_workspace_id.as_deref() != Some(id));
            if clusters.len() != before {
                let _ = self.save_clusters(&clusters);
            }
        }
        Ok(())
    }

    pub fn set_last_workspace(&self, id: &str) -> Result<(), String> {
        validate_workspace_id(id)?;
        let manifest_path = self.workspace_manifest_path(id)?;
        let meta = fs::symlink_metadata(&manifest_path).map_err(|error| {
            format!(
                "Workspace '{}' não existe em {}: {error}.",
                id,
                manifest_path.display()
            )
        })?;
        if is_link_or_reparse(&meta) || !meta.is_file() {
            return Err(format!(
                "Manifesto inválido para o workspace '{}': {}.",
                id,
                manifest_path.display()
            ));
        }

        let mut state = self.load_state().unwrap_or_default();
        state.last_workspace_id = Some(id.to_owned());
        state.recent_workspace_ids.retain(|existing| existing != id);
        state.recent_workspace_ids.insert(0, id.to_owned());
        state.recent_workspace_ids.truncate(MAX_RECENT_WORKSPACES);
        self.save_state(&state)
    }

    pub fn load_last_workspace(&self) -> Result<Option<WorkspaceManifest>, String> {
        let state = self.load_state()?;
        let Some(last_id) = state.last_workspace_id else {
            return Ok(None);
        };
        let manifest_path = self.workspace_manifest_path(&last_id)?;
        match fs::symlink_metadata(&manifest_path) {
            Ok(_) => self.load_workspace(&last_id).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!(
                "Não foi possível consultar o último workspace '{}': {error}.",
                last_id
            )),
        }
    }

    /// Lista todos os arquivos `.jar` regulares dentro de `workspaces/<id>/libs/`,
    /// ignorando symlinks, pontos de junção e subpastas.
    pub fn list_workspace_lib_jars(&self, id: &str) -> Vec<PathBuf> {
        let Ok(libs_dir) = self.workspace_libs_dir(id) else {
            return Vec::new();
        };
        let Ok(dir_meta) = fs::symlink_metadata(&libs_dir) else {
            return Vec::new();
        };
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(&libs_dir) else {
            return Vec::new();
        };

        let mut jars = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_link_or_reparse(&meta) || !meta.is_file() {
                continue;
            }
            if !has_jar_extension(&path) {
                continue;
            }
            let normalized = fs::canonicalize(&path)
                .map(|p| strip_verbatim_prefix(&p))
                .unwrap_or(path);
            jars.push(normalized);
        }

        jars.sort_by(|a, b| {
            let name_a = a
                .file_name()
                .unwrap_or(a.as_os_str())
                .to_string_lossy()
                .to_lowercase();
            let name_b = b
                .file_name()
                .unwrap_or(b.as_os_str())
                .to_string_lossy()
                .to_lowercase();
            name_a.cmp(&name_b).then_with(|| a.cmp(b))
        });
        jars
    }

    /// Importa um arquivo `.jar` externo para `workspaces/<id>/libs/<arquivo>.jar`
    /// com gravação atômica, rejeitando symlinks/reparse points e arquivos não-JAR.
    pub fn import_lib_jar(&self, id: &str, src_jar: &Path) -> Result<PathBuf, String> {
        validate_workspace_id(id)?;
        let ws_dir = self.workspace_dir(id)?;
        let ws_meta = fs::symlink_metadata(&ws_dir).map_err(|error| {
            format!(
                "Workspace '{}' não encontrado em {}: {error}.",
                id,
                ws_dir.display()
            )
        })?;
        if is_link_or_reparse(&ws_meta) || !ws_meta.is_dir() {
            return Err(format!("Pasta do workspace '{}' inválida.", id));
        }

        let src_meta = fs::symlink_metadata(src_jar).map_err(|error| {
            format!(
                "Não foi possível acessar a biblioteca {}: {error}.",
                src_jar.display()
            )
        })?;
        if is_link_or_reparse(&src_meta) {
            return Err(format!(
                "Links simbólicos ou pontos de junção não são permitidos em libs/: {}.",
                src_jar.display()
            ));
        }
        if !src_meta.is_file() {
            return Err(format!(
                "A origem informada não é um arquivo .jar regular: {}.",
                src_jar.display()
            ));
        }
        if !has_jar_extension(src_jar) {
            return Err(format!(
                "Apenas arquivos com extensão .jar podem ser importados em libs/: {}.",
                src_jar.display()
            ));
        }

        let jar_name = src_jar
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                format!(
                    "Nome de arquivo .jar inválido ou não-UTF-8: {}.",
                    src_jar.display()
                )
            })?;
        validate_jar_filename(jar_name)?;

        let libs_dir = self.workspace_libs_dir(id)?;
        ensure_safe_dir(&libs_dir)?;
        let destination = libs_dir.join(jar_name);

        if same_clean_path(src_jar, &destination) {
            let normalized = fs::canonicalize(&destination)
                .map(|p| strip_verbatim_prefix(&p))
                .unwrap_or(destination);
            return Ok(normalized);
        }

        let bytes = fs::read(src_jar)
            .map_err(|error| format!("Não foi possível ler {}: {error}.", src_jar.display()))?;
        atomic_write_bytes(&destination, &bytes)?;

        let normalized = fs::canonicalize(&destination)
            .map(|p| strip_verbatim_prefix(&p))
            .unwrap_or(destination);
        Ok(normalized)
    }

    /// Remove um arquivo `.jar` específico de `workspaces/<id>/libs/<jar_name>`.
    pub fn remove_lib_jar(&self, id: &str, jar_name: &str) -> Result<(), String> {
        validate_workspace_id(id)?;
        validate_jar_filename(jar_name)?;

        let libs_dir = self.workspace_libs_dir(id)?;
        let dir_meta = fs::symlink_metadata(&libs_dir).map_err(|error| {
            format!(
                "Pasta libs do workspace '{}' inacessível ({}): {error}.",
                id,
                libs_dir.display()
            )
        })?;
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return Err(format!(
                "A pasta libs do workspace '{}' é inválida ou um link simbólico.",
                id
            ));
        }

        let target = libs_dir.join(jar_name);
        let meta = fs::symlink_metadata(&target).map_err(|error| {
            format!(
                "Biblioteca '{}' não encontrada em {}: {error}.",
                jar_name,
                libs_dir.display()
            )
        })?;
        if is_link_or_reparse(&meta) {
            return Err(format!(
                "Recusando remover link simbólico ou ponto de junção: {}.",
                target.display()
            ));
        }
        if !meta.is_file() {
            return Err(format!(
                "O item '{}' em libs/ não é um arquivo regular.",
                jar_name
            ));
        }
        fs::remove_file(&target)
            .map_err(|error| format!("Não foi possível remover {}: {error}.", target.display()))
    }

    /// Empacota todos os projetos carregados do workspace em
    /// `workspaces/<id>/exports/<id>.zip` com substituição atômica.
    pub fn export_workspace_zip(
        &self,
        manifest: &WorkspaceManifest,
        mounted: &MountedWorkspace,
    ) -> Result<PathBuf, String> {
        validate_workspace_id(&manifest.id)?;
        if mounted.workspace_id != manifest.id {
            return Err(format!(
                "O workspace montado ('{}') não corresponde ao manifesto ('{}').",
                mounted.workspace_id, manifest.id
            ));
        }

        let loaded: Vec<(&WorkspaceProjectRef, &FileNode)> = mounted.loaded_projects().collect();
        if loaded.is_empty() {
            return Err(
                "Não há projetos carregados no workspace para exportar como ZIP.".to_owned(),
            );
        }

        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        let mut used_prefixes: HashSet<String> = HashSet::new();

        for (reference, root) in loaded {
            let meta = fs::symlink_metadata(&root.path).map_err(|error| {
                format!(
                    "Não foi possível acessar o projeto {} para exportar: {error}.",
                    root.path.display()
                )
            })?;
            if is_link_or_reparse(&meta) || !meta.is_dir() {
                return Err(format!(
                    "A pasta do projeto não é um diretório regular exportável: {}.",
                    root.path.display()
                ));
            }
            let raw_label = reference
                .label
                .as_deref()
                .map(str::trim)
                .filter(|label| !label.is_empty())
                .unwrap_or(&root.name);
            let prefix = unique_archive_prefix(raw_label, &mut used_prefixes);
            collect_dir_for_archive(&root.path, &prefix, &mut entries)?;
        }

        let exports_dir = self.workspace_exports_dir(&manifest.id)?;
        ensure_safe_dir(&self.root)?;
        ensure_safe_dir(&self.workspaces_dir())?;
        ensure_safe_dir(&self.workspace_dir(&manifest.id)?)?;
        ensure_safe_dir(&exports_dir)?;

        let zip_path = self.workspace_artifact_zip_path(manifest)?;
        ensure_not_link_or_dir(&zip_path)?;

        let staged = StagedFile::create_empty(&zip_path)?;
        write_zip_file(&staged.path, &entries).map_err(|error| {
            format!(
                "Não foi possível gravar o ZIP do workspace em {}: {error}.",
                zip_path.display()
            )
        })?;
        fs::rename(&staged.path, &zip_path).map_err(|error| {
            format!(
                "Não foi possível publicar o ZIP do workspace em {}: {error}.",
                zip_path.display()
            )
        })?;
        Ok(zip_path)
    }

    fn allocate_unique_id(&self, name: &str) -> Result<String, String> {
        let base = slugify_workspace_id(name);
        let workspaces_dir = self.workspaces_dir();
        if fs::symlink_metadata(workspaces_dir.join(&base)).is_err() {
            validate_workspace_id(&base)?;
            return Ok(base);
        }
        for suffix in 2..10_000u32 {
            let candidate = format!("{base}-{suffix}");
            if fs::symlink_metadata(workspaces_dir.join(&candidate)).is_err() {
                validate_workspace_id(&candidate)?;
                return Ok(candidate);
            }
        }
        Err("Não foi possível alocar um identificador único para o workspace.".to_owned())
    }
}

/// Resolve o diretório raiz padrão de workspaces do usuário.
pub fn default_workspace_root() -> PathBuf {
    resolve_default_root(
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
        std::env::temp_dir(),
    )
}

fn resolve_default_root(
    local_app_data: Option<OsString>,
    home: Option<OsString>,
    temp_dir: PathBuf,
) -> PathBuf {
    if let Some(local) = local_app_data.filter(|value| !value.to_string_lossy().trim().is_empty()) {
        return PathBuf::from(local).join(".blackhole");
    }
    if let Some(home) = home.filter(|value| !value.to_string_lossy().trim().is_empty()) {
        return PathBuf::from(home).join(".blackhole");
    }
    temp_dir.join(".blackhole")
}

/// Valida se um ID de workspace é seguro para uso como nome de pasta no Windows e Unix.
pub fn validate_workspace_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("O identificador do workspace não pode estar vazio.".to_owned());
    }
    if id.len() > MAX_WORKSPACE_ID_LEN {
        return Err(format!(
            "O identificador do workspace excede {MAX_WORKSPACE_ID_LEN} bytes."
        ));
    }
    if id.trim() != id || id.starts_with('.') || id.ends_with('.') {
        return Err(format!(
            "Identificador de workspace inválido (espaços ou pontos nas extremidades): '{id}'."
        ));
    }
    if id == "." || id == ".." || id.contains("..") {
        return Err(format!(
            "Identificador de workspace inválido (sequência de navegação '..'): '{id}'."
        ));
    }
    for ch in id.chars() {
        if ch == '\0'
            || ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            return Err(format!(
                "Identificador de workspace contém caractere proibido: '{id}'."
            ));
        }
    }
    let mut components = Path::new(id).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(format!(
                "Identificador de workspace deve ser um único segmento de caminho: '{id}'."
            ));
        }
    }
    if is_reserved_windows_name(id) {
        return Err(format!(
            "Identificador de workspace usa nome reservado do Windows: '{id}'."
        ));
    }
    Ok(())
}

/// Gera um slug ASCII seguro e válido para sistema de arquivos a partir do nome do workspace.
pub fn slugify_workspace_id(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;

    for ch in name.chars() {
        if let Some(ascii) = fold_to_ascii_alnum(ch) {
            slug.push(ascii);
            last_dash = false;
        } else if (ch.is_whitespace() || matches!(ch, '-' | '_' | '.' | '/' | '\\'))
            && !slug.is_empty()
            && !last_dash
        {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= MAX_SLUG_BASE_LEN {
            break;
        }
    }

    let trimmed = slug.trim_matches('-').to_owned();
    let base = if trimmed.is_empty() {
        "workspace".to_owned()
    } else {
        trimmed
    };

    if is_reserved_windows_name(&base) {
        format!("ws-{base}")
    } else {
        base
    }
}

/// Valida um identificador de projeto dentro de um workspace.
pub fn validate_project_id(id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("O identificador do projeto não pode estar vazio.".to_owned());
    }
    if trimmed != id {
        return Err(format!(
            "O identificador do projeto não pode ter espaços nas extremidades: '{id}'."
        ));
    }
    if id.len() > MAX_WORKSPACE_ID_LEN {
        return Err(format!(
            "O identificador do projeto excede {MAX_WORKSPACE_ID_LEN} bytes."
        ));
    }
    for ch in id.chars() {
        if ch == '\0'
            || ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            return Err(format!(
                "Identificador de projeto contém caractere proibido: '{id}'."
            ));
        }
    }
    Ok(())
}

/// Valida um identificador global de cluster.
pub fn validate_cluster_id(id: &str) -> Result<(), String> {
    validate_workspace_id(id).map_err(|err| err.replace("workspace", "cluster"))
}

/// Valida um nome de cluster.
pub fn validate_cluster_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("O nome do cluster não pode estar vazio.".to_owned());
    }
    if trimmed.contains('\0') {
        return Err("O nome do cluster contém caractere NUL inválido.".to_owned());
    }
    Ok(trimmed)
}

/// Gera o identificador padrão de um projeto a partir do nome da pasta.
pub fn default_project_id(path: &Path) -> String {
    let raw = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let slug = slugify_workspace_id(&raw);
    if slug == "workspace" {
        "projeto".to_owned()
    } else {
        slug
    }
}

fn allocate_unique_project_id(existing: &[WorkspaceProjectRef], path: &Path) -> String {
    let base = default_project_id(path);
    if !existing.iter().any(|p| p.id == base) {
        return base;
    }
    for suffix in 2..10_000u32 {
        let candidate = format!("{base}-{suffix}");
        if !existing.iter().any(|p| p.id == candidate) {
            return candidate;
        }
    }
    format!("{base}-extra")
}

fn allocate_unique_cluster_id(name: &str, existing: &[Cluster]) -> Result<String, String> {
    let raw = slugify_workspace_id(name);
    let base = if raw == "workspace" {
        "cluster".to_owned()
    } else {
        raw
    };
    if !existing.iter().any(|c| c.id == base) {
        validate_cluster_id(&base)?;
        return Ok(base);
    }
    for suffix in 2..10_000u32 {
        let candidate = format!("{base}-{suffix}");
        if !existing.iter().any(|c| c.id == candidate) {
            validate_cluster_id(&candidate)?;
            return Ok(candidate);
        }
    }
    Err("Não foi possível alocar um identificador único para o cluster.".to_owned())
}

fn normalize_project_ref_path(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .map(|p| strip_verbatim_prefix(&p))
        .unwrap_or_else(|_| strip_verbatim_prefix(path))
}

/// Adiciona uma pasta de projeto existente ao manifesto do workspace, convertendo para
/// caminho absoluto e deduplicando via `crate::documents::same_file_path`.
/// Retorna `Ok(true)` quando adicionado e `Ok(false)` se já fazia parte do workspace.
pub fn add_project(manifest: &mut WorkspaceManifest, path: &Path) -> Result<bool, String> {
    let canonical = normalize_existing_dir(path)?;
    if manifest
        .projects
        .iter()
        .any(|existing| same_clean_path(&existing.path, &canonical))
    {
        return Ok(false);
    }
    let project_id = allocate_unique_project_id(&manifest.projects, &canonical);
    manifest.projects.push(WorkspaceProjectRef {
        id: project_id,
        path: canonical,
        label: None,
        jdk_home: None,
    });
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(true)
}

/// Renomeia o rótulo de exibição de um projeto no manifesto do workspace.
/// Passar `None` ou string vazia limpa o rótulo e volta a usar o nome da pasta.
pub fn rename_project(
    manifest: &mut WorkspaceManifest,
    path: &Path,
    new_label: Option<&str>,
) -> Result<(), String> {
    let Some(project) = manifest
        .projects
        .iter_mut()
        .find(|existing| same_clean_path(&existing.path, path))
    else {
        return Err(format!(
            "Projeto não encontrado no workspace: {}.",
            path.display()
        ));
    };
    let normalized_label = match new_label.map(str::trim) {
        Some(trimmed) if !trimmed.is_empty() => {
            if trimmed.contains('\0') {
                return Err("O nome do projeto contém caractere NUL inválido.".to_owned());
            }
            Some(trimmed.to_owned())
        }
        _ => None,
    };
    project.label = normalized_label;
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(())
}

/// Atualiza o identificador (`id`) e o rótulo de exibição (`label`) de um projeto no manifesto.
pub fn update_project_identity(
    manifest: &mut WorkspaceManifest,
    path: &Path,
    new_id: &str,
    new_label: Option<&str>,
) -> Result<(), String> {
    let trimmed_id = new_id.trim();
    validate_project_id(trimmed_id)?;
    let Some(target_idx) = manifest
        .projects
        .iter()
        .position(|existing| same_clean_path(&existing.path, path))
    else {
        return Err(format!(
            "Projeto não encontrado no workspace: {}.",
            path.display()
        ));
    };
    if manifest
        .projects
        .iter()
        .enumerate()
        .any(|(idx, existing)| idx != target_idx && existing.id == trimmed_id)
    {
        return Err(format!(
            "Já existe outro projeto com o identificador '{trimmed_id}' neste workspace."
        ));
    }
    let normalized_label = match new_label.map(str::trim) {
        Some(trimmed) if !trimmed.is_empty() => {
            if trimmed.contains('\0') {
                return Err("O nome do projeto contém caractere NUL inválido.".to_owned());
            }
            Some(trimmed.to_owned())
        }
        _ => None,
    };
    manifest.projects[target_idx].id = trimmed_id.to_owned();
    manifest.projects[target_idx].label = normalized_label;
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(())
}

/// Vincula um cluster global (por `id`) ao manifesto do workspace.
/// Retorna `Ok(true)` se adicionado, `Ok(false)` se já estava vinculado.
pub fn attach_cluster(manifest: &mut WorkspaceManifest, cluster_id: &str) -> Result<bool, String> {
    validate_cluster_id(cluster_id)?;
    if manifest.cluster_ids.iter().any(|id| id == cluster_id) {
        return Ok(false);
    }
    manifest.cluster_ids.push(cluster_id.to_owned());
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(true)
}

/// Desvincula um cluster global do manifesto do workspace (sem apagar o cluster global nem arquivos em disco).
pub fn detach_cluster(manifest: &mut WorkspaceManifest, cluster_id: &str) -> bool {
    let before = manifest.cluster_ids.len();
    manifest.cluster_ids.retain(|id| id != cluster_id);
    let removed = manifest.cluster_ids.len() != before;
    if removed {
        manifest.updated_at_epoch_secs = current_epoch_secs();
    }
    removed
}

/// Importa um cluster para o workspace: vincula seu `id` em `cluster_ids` e
/// adiciona ao workspace todas as pastas de projetos válidas pertencentes ao cluster.
/// Rejeita clusters locais pertencentes a outro workspace.
/// Retorna a quantidade de projetos novos adicionados ao workspace.
pub fn import_cluster_into_workspace(
    manifest: &mut WorkspaceManifest,
    cluster: &Cluster,
) -> Result<usize, String> {
    if cluster.is_local() && cluster.local_workspace_id.as_deref() != Some(manifest.id.as_str()) {
        return Err(format!(
            "O cluster local '{}' pertence a outro workspace e não pode ser importado.",
            cluster.name
        ));
    }
    attach_cluster(manifest, &cluster.id)?;
    let mut added = 0;
    for path in &cluster.project_paths {
        if let Ok(true) = add_project(manifest, path) {
            added += 1;
        }
    }
    Ok(added)
}

/// Retorna o conjunto de caminhos normalizados de projetos que já pertencem a OUTROS
/// clusters vinculados ao workspace (excluindo `editing_cluster_id`, quando em edição).
pub fn occupied_project_paths_in_other_clusters(
    clusters: &[Cluster],
    workspace_cluster_ids: &[String],
    editing_cluster_id: Option<&str>,
) -> HashSet<PathBuf> {
    let mut occupied = HashSet::new();
    for cluster in clusters {
        if editing_cluster_id == Some(cluster.id.as_str()) {
            continue;
        }
        if !workspace_cluster_ids.iter().any(|id| id == &cluster.id) {
            continue;
        }
        for path in &cluster.project_paths {
            occupied.insert(normalize_project_ref_path(path));
        }
    }
    occupied
}

/// Retorna `true` se `project_path` já pertence a algum outro cluster vinculado ao workspace
/// (ignorando `editing_cluster_id`), usando comparação segura/case-insensitive no Windows.
pub fn is_project_in_other_cluster(
    clusters: &[Cluster],
    workspace_cluster_ids: &[String],
    editing_cluster_id: Option<&str>,
    project_path: &Path,
) -> bool {
    clusters.iter().any(|cluster| {
        editing_cluster_id != Some(cluster.id.as_str())
            && workspace_cluster_ids.iter().any(|id| id == &cluster.id)
            && cluster.contains_project(project_path)
    })
}

fn strip_paths_from_other_workspace_clusters(
    clusters: &mut [Cluster],
    workspace_cluster_ids: &[String],
    workspace_id: Option<&str>,
    current_cluster_id: Option<&str>,
    paths_to_claim: &[PathBuf],
) {
    if paths_to_claim.is_empty() {
        return;
    }
    for cluster in clusters {
        if current_cluster_id == Some(cluster.id.as_str()) {
            continue;
        }
        let in_workspace = workspace_cluster_ids.iter().any(|id| id == &cluster.id)
            || workspace_id
                .is_some_and(|ws_id| cluster.local_workspace_id.as_deref() == Some(ws_id));
        if !in_workspace {
            continue;
        }
        for path in paths_to_claim {
            cluster.remove_project_path(path);
        }
    }
}

/// Escaneia uma pasta selecionada pelo usuário e retorna os projetos/subpastas encontrados
/// para seleção em checkboxes no Assistente de Novo Workspace e no Editor de Workspace.
pub fn discover_projects_in_folder(dir: &Path) -> Result<Vec<DiscoveredProject>, String> {
    let canonical = normalize_existing_dir(dir)?;
    let entries = fs::read_dir(&canonical).map_err(|error| {
        format!(
            "Não foi possível listar a pasta {}: {error}.",
            canonical.display()
        )
    })?;

    let mut child_dirs: Vec<(PathBuf, String)> = Vec::new();
    let mut has_direct_java = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link_or_reparse(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.is_file() {
            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("java"))
            {
                has_direct_java = true;
            }
            continue;
        }
        if !meta.is_dir() {
            continue;
        }
        if name.starts_with('.') || is_ignored_discovery_dir(&name) {
            continue;
        }
        let clean = fs::canonicalize(&path)
            .map(|p| strip_verbatim_prefix(&p))
            .unwrap_or(path);
        child_dirs.push((clean, name));
    }

    let root_build_kind = detect_build_marker(&canonical);
    let only_internal_project_dirs = !child_dirs.is_empty()
        && child_dirs.iter().all(|(_, name)| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "src" | "resources" | "lib" | "libs" | "docs" | "test" | "tests"
            )
        });

    if root_build_kind.is_some()
        || child_dirs.is_empty()
        || (only_internal_project_dirs && (has_direct_java || canonical.join("src").is_dir()))
    {
        let root_name = canonical
            .file_name()
            .unwrap_or(canonical.as_os_str())
            .to_string_lossy()
            .into_owned();
        let kind_label = detect_project_kind(&canonical);
        return Ok(vec![DiscoveredProject {
            path: canonical.clone(),
            name: root_name,
            kind_label,
            source_folder: canonical,
        }]);
    }

    child_dirs.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then(a.0.cmp(&b.0))
    });
    let discovered = child_dirs
        .into_iter()
        .map(|(path, name)| {
            let kind_label = detect_project_kind(&path);
            DiscoveredProject {
                path,
                name,
                kind_label,
                source_folder: canonical.clone(),
            }
        })
        .collect();
    Ok(discovered)
}

fn is_ignored_discovery_dir(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "target" | "node_modules" | "build" | "out" | "bin" | "dist" | "__pycache__"
    )
}

fn detect_build_marker(dir: &Path) -> Option<String> {
    if dir.join("pom.xml").is_file() {
        return Some("Maven".to_owned());
    }
    if dir.join("build.gradle").is_file() || dir.join("build.gradle.kts").is_file() {
        return Some("Gradle".to_owned());
    }
    if dir.join("Cargo.toml").is_file() {
        return Some("Rust".to_owned());
    }
    if dir.join("package.json").is_file() {
        return Some("Node".to_owned());
    }
    None
}

fn detect_project_kind(dir: &Path) -> Option<String> {
    if let Some(marker) = detect_build_marker(dir) {
        return Some(marker);
    }
    if dir.join("src").is_dir() {
        return Some("Java".to_owned());
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("java"))
            {
                return Some("Java".to_owned());
            }
        }
    }
    None
}

/// Remove apenas a referência do projeto do manifesto, sem tocar nos arquivos em disco.
/// Retorna `true` se alguma referência correspondente foi removida.
pub fn remove_project(manifest: &mut WorkspaceManifest, path: &Path) -> bool {
    let before = manifest.projects.len();
    manifest
        .projects
        .retain(|existing| !same_clean_path(&existing.path, path));
    let removed = manifest.projects.len() != before;
    if removed {
        manifest.updated_at_epoch_secs = current_epoch_secs();
    }
    removed
}

/// Substitui a referência de um projeto (por exemplo, ausente/movido) por uma pasta válida,
/// deduplicando via `crate::documents::same_file_path`. Nunca apaga arquivos em disco.
pub fn relocate_project(
    manifest: &mut WorkspaceManifest,
    old_path: &Path,
    new_path: &Path,
) -> Result<(), String> {
    let canonical_new = normalize_existing_dir(new_path)?;
    let Some(old_index) = manifest
        .projects
        .iter()
        .position(|existing| same_clean_path(&existing.path, old_path))
    else {
        return Err(format!(
            "Projeto não encontrado no workspace para realocação: {}.",
            old_path.display()
        ));
    };

    let duplicate_index = manifest
        .projects
        .iter()
        .enumerate()
        .find(|(idx, existing)| {
            *idx != old_index && same_clean_path(&existing.path, &canonical_new)
        })
        .map(|(idx, _)| idx);

    if let Some(dup_idx) = duplicate_index {
        let removed = manifest.projects.remove(old_index);
        let adjusted_dup_idx = if old_index < dup_idx {
            dup_idx - 1
        } else {
            dup_idx
        };
        if let Some(target) = manifest.projects.get_mut(adjusted_dup_idx) {
            if target.label.is_none() {
                target.label = removed.label;
            }
            if target.jdk_home.is_none() {
                target.jdk_home = removed.jdk_home;
            }
        }
    } else {
        manifest.projects[old_index].path = canonical_new;
    }

    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(())
}

/// Monta todos os projetos declarados no manifesto usando `read_project_tree`.
/// Uma pasta ausente ou movida produz `MountedProject::Missing` sem impedir a montagem
/// dos demais projetos válidos (`CA-EP-01`, `CA-EP-10`).
pub fn mount_workspace(manifest: &WorkspaceManifest) -> MountedWorkspace {
    mount_workspace_with_filter(manifest, ProjectTreeFilter::default())
}

/// Monta todos os projetos declarados no manifesto aplicando o filtro de visibilidade informado.
pub fn mount_workspace_with_filter(
    manifest: &WorkspaceManifest,
    filter: ProjectTreeFilter,
) -> MountedWorkspace {
    let projects = manifest
        .projects
        .iter()
        .map(
            |reference| match read_project_tree_with_options(&reference.path, filter) {
                Ok(root) => MountedProject::Loaded {
                    reference: reference.clone(),
                    root,
                },
                Err(reason) => MountedProject::Missing {
                    reference: reference.clone(),
                    reason,
                },
            },
        )
        .collect();

    MountedWorkspace {
        workspace_id: manifest.id.clone(),
        workspace_name: manifest.name.clone(),
        projects,
    }
}

fn validate_workspace_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("O nome do workspace não pode estar vazio.".to_owned());
    }
    if trimmed.contains('\0') {
        return Err("O nome do workspace contém caractere NUL inválido.".to_owned());
    }
    Ok(trimmed)
}

fn validate_manifest(manifest: &WorkspaceManifest) -> Result<(), String> {
    if manifest.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada para workspace.dat: {}.",
            manifest.schema_version
        ));
    }
    validate_workspace_id(&manifest.id)?;
    validate_workspace_name(&manifest.name)?;
    for cluster_id in &manifest.cluster_ids {
        validate_cluster_id(cluster_id)?;
    }
    for project in &manifest.projects {
        if !project.id.is_empty() {
            validate_project_id(&project.id)?;
        }
    }
    if !manifest.settings.font_size.is_finite() || manifest.settings.font_size <= 0.0 {
        return Err(format!(
            "Tamanho de fonte inválido no workspace: {}.",
            manifest.settings.font_size
        ));
    }
    Ok(())
}

fn validate_jar_filename(name: &str) -> Result<(), String> {
    if name.is_empty() || name.trim() != name || name.starts_with('.') || name.ends_with('.') {
        return Err(format!("Nome de arquivo .jar inválido: '{name}'."));
    }
    if name == "." || name == ".." || name.contains("..") {
        return Err(format!(
            "Nome de arquivo .jar contém navegação de diretório: '{name}'."
        ));
    }
    for ch in name.chars() {
        if ch == '\0'
            || ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            return Err(format!(
                "Nome de arquivo .jar contém caractere proibido: '{name}'."
            ));
        }
    }
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(format!(
                "Nome de arquivo .jar deve ser um único nome de arquivo: '{name}'."
            ));
        }
    }
    if is_reserved_windows_name(name) {
        return Err(format!(
            "Nome de arquivo .jar usa nome reservado do Windows: '{name}'."
        ));
    }
    if !has_jar_extension(Path::new(name)) {
        return Err(format!(
            "O nome de biblioteca deve terminar com '.jar': '{name}'."
        ));
    }
    Ok(())
}

fn has_jar_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
}

fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn fold_to_ascii_alnum(ch: char) -> Option<char> {
    if ch.is_ascii_alphanumeric() {
        return Some(ch.to_ascii_lowercase());
    }
    match ch {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' | 'Å' => {
            Some('a')
        }
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => Some('e'),
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => Some('i'),
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => Some('o'),
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => Some('u'),
        'ç' | 'Ç' => Some('c'),
        'ñ' | 'Ñ' => Some('n'),
        'ý' | 'ÿ' | 'Ý' => Some('y'),
        _ => None,
    }
}

fn normalize_existing_dir(path: &Path) -> Result<PathBuf, String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') {
        return Err("O caminho do projeto contém caractere NUL inválido.".to_owned());
    }
    let meta = fs::symlink_metadata(path).map_err(|error| {
        format!(
            "Não foi possível localizar a pasta do projeto {}: {error}.",
            path.display()
        )
    })?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "A pasta do projeto é um link simbólico ou ponto de junção e não pode ser adicionada: {}.",
            path.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "O caminho informado não é uma pasta de projeto: {}.",
            path.display()
        ));
    }
    let canonical = fs::canonicalize(path).map_err(|error| {
        format!(
            "Não foi possível resolver o caminho absoluto da pasta {}: {error}.",
            path.display()
        )
    })?;
    let clean = strip_verbatim_prefix(&canonical);
    if clean.to_str().is_none() {
        return Err(format!(
            "O caminho do projeto contém caracteres Unicode inválidos: {}.",
            clean.display()
        ));
    }
    Ok(clean)
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

fn same_clean_path(first: &Path, second: &Path) -> bool {
    let first_clean = strip_verbatim_prefix(first);
    let second_clean = strip_verbatim_prefix(second);
    same_file_path(&first_clean, &second_clean)
}

fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn ensure_safe_dir(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "O diretório é um link simbólico ou ponto de junção e não será usado: {}.",
                    dir.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "O caminho existe mas não é uma pasta: {}.",
                    dir.display()
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(dir).map_err(|create_err| {
                format!(
                    "Não foi possível criar a pasta {}: {create_err}.",
                    dir.display()
                )
            })
        }
        Err(error) => Err(format!(
            "Não foi possível consultar a pasta {}: {error}.",
            dir.display()
        )),
    }
}

fn ensure_not_link_or_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "Recusando sobrescrever link simbólico ou ponto de junção: {}.",
                    path.display()
                ));
            }
            if meta.is_dir() {
                return Err(format!(
                    "O destino é uma pasta e não pode ser sobrescrito como arquivo: {}.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "Não foi possível consultar o destino {}: {error}.",
            path.display()
        )),
    }
}

struct StagedFile {
    path: PathBuf,
}

impl StagedFile {
    fn create_empty(destination: &Path) -> Result<Self, String> {
        let parent = destination
            .parent()
            .ok_or_else(|| "O arquivo de destino precisa ter uma pasta pai válida.".to_owned())?;
        ensure_safe_dir(parent)?;
        for _ in 0..32 {
            let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".black-hole-ws-{}-{seq}.tmp", std::process::id()));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    drop(file);
                    return Ok(Self { path: candidate });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "Não foi possível criar arquivo temporário para {}: {error}.",
                        destination.display()
                    ));
                }
            }
        }
        Err(format!(
            "Não foi possível alocar arquivo temporário exclusivo para {}.",
            destination.display()
        ))
    }

    fn write_all_synced(destination: &Path, bytes: &[u8]) -> Result<Self, String> {
        let staged = Self::create_empty(destination)?;
        let mut file = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&staged.path)
            .map_err(|error| {
                format!(
                    "Não foi possível abrir arquivo temporário para {}: {error}.",
                    destination.display()
                )
            })?;
        file.write_all(bytes)
            .and_then(|()| {
                #[cfg(test)]
                THREAD_SYNC_ALL_COUNT.with(|counter| counter.set(counter.get() + 1));
                file.sync_all()
            })
            .map_err(|error| {
                format!(
                    "Não foi possível gravar dados temporários para {}: {error}.",
                    destination.display()
                )
            })?;
        drop(file);
        Ok(staged)
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn atomic_write_bytes(destination: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_not_link_or_dir(destination)?;
    let staged = StagedFile::write_all_synced(destination, bytes)?;
    fs::rename(&staged.path, destination).map_err(|error| {
        format!(
            "Não foi possível gravar {} de forma atômica: {error}.",
            destination.display()
        )
    })
}

fn path_to_utf8(path: &Path) -> Result<&str, String> {
    let text = path.to_str().ok_or_else(|| {
        format!(
            "O caminho contém caracteres não-UTF-8 e não pode ser serializado: {}.",
            path.display()
        )
    })?;
    if text.contains('\0') {
        return Err(format!(
            "O caminho contém byte NUL inválido: {}.",
            path.display()
        ));
    }
    Ok(text)
}

fn escape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            '\0' => out.push_str(r"\0"),
            c if c.is_control() => {
                out.push_str(&format!(r"\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn unescape_value(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(next) = chars.next() else {
            return Err("Sequência de escape incompleta no arquivo de workspace.".to_owned());
        };
        match next {
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            'u' => {
                if chars.next() != Some('{') {
                    return Err("Sequência de escape Unicode malformada (esperado '{').".to_owned());
                }
                let mut hex = String::new();
                let mut closed = false;
                for hc in chars.by_ref() {
                    if hc == '}' {
                        closed = true;
                        break;
                    }
                    hex.push(hc);
                }
                if !closed || hex.is_empty() {
                    return Err("Sequência de escape Unicode incompleta.".to_owned());
                }
                let code = u32::from_str_radix(&hex, 16).map_err(|_| {
                    format!("Código hexadecimal inválido em escape Unicode: '{hex}'.")
                })?;
                let decoded = char::from_u32(code).ok_or_else(|| {
                    format!("Ponto de código Unicode inválido em escape: U+{code:X}.")
                })?;
                out.push(decoded);
            }
            other => {
                return Err(format!(
                    "Sequência de escape desconhecida '\\{other}' no arquivo de workspace."
                ));
            }
        }
    }
    Ok(out)
}

fn serialize_state(state: &WorkspaceGlobalState) -> String {
    let mut out = String::new();
    out.push_str(&format!("schema_version={}\n", state.schema_version));
    if let Some(last_id) = state.last_workspace_id.as_deref() {
        out.push_str(&format!("last_workspace_id={}\n", escape_value(last_id)));
    }
    for recent_id in &state.recent_workspace_ids {
        out.push_str(&format!(
            "recent_workspace_id={}\n",
            escape_value(recent_id)
        ));
    }
    out
}

fn deserialize_state(input: &str) -> Result<WorkspaceGlobalState, String> {
    let mut schema_version: Option<u32> = None;
    let mut last_workspace_id: Option<String> = None;
    let mut recent_workspace_ids: Vec<String> = Vec::new();
    let mut seen_recent: HashSet<String> = HashSet::new();

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em state.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };
        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em state.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            "last_workspace_id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                last_workspace_id = Some(decoded);
            }
            "recent_workspace_id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                if seen_recent.insert(decoded.clone()) {
                    recent_workspace_ids.push(decoded);
                }
            }
            _ => {
                // Ignora chaves desconhecidas de versões compatíveis futuras? Não: schema_version=1 é estrito.
                return Err(format!(
                    "Chave desconhecida em state.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em state.dat.".to_owned())?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em state.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }

    Ok(WorkspaceGlobalState {
        schema_version: version,
        last_workspace_id,
        recent_workspace_ids,
    })
}

fn serialize_preferences(prefs: &IdePreferences) -> String {
    let mut out = String::new();
    out.push_str(&format!("schema_version={SCHEMA_VERSION}\n"));
    out.push_str(&format!("theme_id={}\n", prefs.theme_id.as_str()));
    if let Some(version) = prefs.last_seen_changelog_version.as_deref() {
        out.push_str(&format!(
            "last_seen_changelog_version={}\n",
            escape_value(version)
        ));
    }
    out.push_str(&format!(
        "restore_last_workspace={}\n",
        prefs.restore_last_workspace
    ));
    out.push_str(&format!(
        "confirm_before_exit={}\n",
        prefs.confirm_before_exit
    ));
    out.push_str(&format!(
        "auto_check_updates={}\n",
        prefs.auto_check_updates
    ));
    out.push_str(&format!(
        "auto_save_on_focus_loss={}\n",
        prefs.auto_save_on_focus_loss
    ));
    out.push_str(&format!(
        "show_execution_notifications={}\n",
        prefs.show_execution_notifications
    ));
    out.push_str(&format!("hide_class_files={}\n", prefs.hide_class_files));
    out.push_str(&format!(
        "hide_black_hole_dir={}\n",
        prefs.hide_black_hole_dir
    ));
    out.push_str(&format!(
        "hide_build_and_ide_dirs={}\n",
        prefs.hide_build_and_ide_dirs
    ));
    out.push_str(&format!("tab_size={}\n", prefs.tab_size));
    out.push_str(&format!("insert_spaces={}\n", prefs.insert_spaces));
    out.push_str(&format!("word_wrap={}\n", prefs.word_wrap));
    out.push_str(&format!("show_line_numbers={}\n", prefs.show_line_numbers));
    out.push_str(&format!(
        "highlight_current_line={}\n",
        prefs.highlight_current_line
    ));
    out.push_str(&format!(
        "auto_close_brackets={}\n",
        prefs.auto_close_brackets
    ));
    out.push_str(&format!(
        "trim_trailing_whitespace={}\n",
        prefs.trim_trailing_whitespace
    ));
    out.push_str(&format!("format_on_save={}\n", prefs.format_on_save));
    out.push_str(&format!("glass_popups={}\n", prefs.glass_popups));
    out.push_str(&format!("accent_glow={}\n", prefs.accent_glow));
    out.push_str(&format!("ui_density={}\n", prefs.ui_density.as_str()));
    for action in ShortcutAction::ALL {
        let binding = prefs.shortcuts.get(action);
        out.push_str(&format!(
            "shortcut.{}={}\n",
            action.key_id(),
            escape_value(&binding.serialize())
        ));
    }
    out
}

fn deserialize_preferences(input: &str) -> Result<IdePreferences, String> {
    let mut prefs = IdePreferences::default();
    let mut schema_version: Option<u32> = None;

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em preferences.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };
        match key {
            "schema_version" => {
                let parsed = value.parse::<u32>().map_err(|_| {
                    format!("schema_version inválido em preferences.dat: '{value}'.")
                })?;
                schema_version = Some(parsed);
            }
            "theme_id" => {
                prefs.theme_id = ThemeId::from_str_lossy(value);
            }
            "last_seen_changelog_version" => {
                let decoded = unescape_value(value)?;
                if !decoded.trim().is_empty() {
                    prefs.last_seen_changelog_version = Some(decoded);
                }
            }
            "restore_last_workspace" => {
                prefs.restore_last_workspace = parse_bool(value, key)?;
            }
            "confirm_before_exit" => {
                prefs.confirm_before_exit = parse_bool(value, key)?;
            }
            "auto_check_updates" => {
                prefs.auto_check_updates = parse_bool(value, key)?;
            }
            "auto_save_on_focus_loss" => {
                prefs.auto_save_on_focus_loss = parse_bool(value, key)?;
            }
            "show_execution_notifications" => {
                prefs.show_execution_notifications = parse_bool(value, key)?;
            }
            "hide_class_files" => {
                prefs.hide_class_files = parse_bool(value, key)?;
            }
            "hide_black_hole_dir" => {
                prefs.hide_black_hole_dir = parse_bool(value, key)?;
            }
            "hide_build_and_ide_dirs" => {
                prefs.hide_build_and_ide_dirs = parse_bool(value, key)?;
            }
            "tab_size" => {
                if let Ok(parsed) = value.parse::<u8>()
                    && matches!(parsed, 2 | 4 | 8)
                {
                    prefs.tab_size = parsed;
                }
            }
            "insert_spaces" => {
                prefs.insert_spaces = parse_bool(value, key)?;
            }
            "word_wrap" => {
                prefs.word_wrap = parse_bool(value, key)?;
            }
            "show_line_numbers" => {
                prefs.show_line_numbers = parse_bool(value, key)?;
            }
            "highlight_current_line" => {
                prefs.highlight_current_line = parse_bool(value, key)?;
            }
            "auto_close_brackets" => {
                prefs.auto_close_brackets = parse_bool(value, key)?;
            }
            "trim_trailing_whitespace" => {
                prefs.trim_trailing_whitespace = parse_bool(value, key)?;
            }
            "format_on_save" => {
                prefs.format_on_save = parse_bool(value, key)?;
            }
            "glass_popups" => {
                prefs.glass_popups = parse_bool(value, key)?;
            }
            "accent_glow" => {
                prefs.accent_glow = parse_bool(value, key)?;
            }
            "ui_density" => {
                prefs.ui_density = UiDensity::from_str_lossy(value);
            }
            other if other.starts_with("shortcut.") => {
                let id = &other["shortcut.".len()..];
                if let Some(action) = ShortcutAction::from_key_id(id) {
                    let decoded = unescape_value(value)?;
                    if let Some(binding) = ShortcutBinding::parse(&decoded) {
                        prefs.shortcuts.set(action, binding);
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(version) = schema_version
        && version != SCHEMA_VERSION
    {
        return Err(format!(
            "Versão de schema não suportada em preferences.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }

    Ok(prefs)
}

fn serialize_manifest(manifest: &WorkspaceManifest) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("schema_version={}\n", manifest.schema_version));
    out.push_str(&format!("id={}\n", escape_value(&manifest.id)));
    out.push_str(&format!("name={}\n", escape_value(&manifest.name)));
    out.push_str(&format!(
        "created_at_epoch_secs={}\n",
        manifest.created_at_epoch_secs
    ));
    out.push_str(&format!(
        "updated_at_epoch_secs={}\n",
        manifest.updated_at_epoch_secs
    ));

    let s = &manifest.settings;
    out.push_str(&format!("setting.auto_save_run={}\n", s.auto_save_run));
    if let Some(jdk_home) = s.jdk_home.as_deref() {
        out.push_str(&format!(
            "setting.jdk_home={}\n",
            escape_value(path_to_utf8(jdk_home)?)
        ));
    }
    out.push_str(&format!("setting.font_size={}\n", s.font_size));
    out.push_str(&format!("setting.explorer_open={}\n", s.explorer_open));
    out.push_str(&format!("setting.console_open={}\n", s.console_open));
    out.push_str(&format!(
        "setting.show_sample_demo={}\n",
        s.show_sample_demo
    ));
    if let Some(active_file) = s.active_file.as_deref() {
        out.push_str(&format!(
            "setting.active_file={}\n",
            escape_value(path_to_utf8(active_file)?)
        ));
    }
    for open_file in &s.open_files {
        out.push_str(&format!(
            "setting.open_file={}\n",
            escape_value(path_to_utf8(open_file)?)
        ));
    }
    if let Some(split_layout) = s.split_layout.as_deref() {
        out.push_str(&format!(
            "setting.split_layout={}\n",
            escape_value(split_layout)
        ));
    }

    for cluster_id in &manifest.cluster_ids {
        out.push_str(&format!("cluster_id={}\n", escape_value(cluster_id)));
    }

    for project in &manifest.projects {
        out.push_str("project.start\n");
        if !project.id.is_empty() {
            out.push_str(&format!("project.id={}\n", escape_value(&project.id)));
        }
        out.push_str(&format!(
            "project.path={}\n",
            escape_value(path_to_utf8(&project.path)?)
        ));
        if let Some(label) = project.label.as_deref() {
            out.push_str(&format!("project.label={}\n", escape_value(label)));
        }
        if let Some(jdk_home) = project.jdk_home.as_deref() {
            out.push_str(&format!(
                "project.jdk_home={}\n",
                escape_value(path_to_utf8(jdk_home)?)
            ));
        }
        out.push_str("project.end\n");
    }

    Ok(out)
}

#[derive(Default)]
struct PendingProject {
    id: Option<String>,
    path: Option<PathBuf>,
    label: Option<String>,
    jdk_home: Option<PathBuf>,
}

fn deserialize_manifest(input: &str) -> Result<WorkspaceManifest, String> {
    let mut schema_version: Option<u32> = None;
    let mut id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut created_at_epoch_secs: u64 = 0;
    let mut updated_at_epoch_secs: u64 = 0;
    let mut settings = WorkspaceSettings::default();
    let mut projects: Vec<WorkspaceProjectRef> = Vec::new();
    let mut cluster_ids: Vec<String> = Vec::new();
    let mut seen_clusters: HashSet<String> = HashSet::new();
    let mut current_project: Option<PendingProject> = None;

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "project.start" {
            if current_project.is_some() {
                return Err(format!(
                    "Bloco 'project.start' aninhado sem 'project.end' (linha {}).",
                    line_idx + 1
                ));
            }
            current_project = Some(PendingProject::default());
            continue;
        }
        if line == "project.end" {
            let pending = current_project.take().ok_or_else(|| {
                format!(
                    "'project.end' encontrado sem 'project.start' (linha {}).",
                    line_idx + 1
                )
            })?;
            let path = pending.path.ok_or_else(|| {
                format!(
                    "Bloco de projeto sem 'project.path' (linha {}).",
                    line_idx + 1
                )
            })?;
            let proj_id = match pending.id {
                Some(explicit) => explicit,
                None => allocate_unique_project_id(&projects, &path),
            };
            projects.push(WorkspaceProjectRef {
                id: proj_id,
                path,
                label: pending.label,
                jdk_home: pending.jdk_home,
            });
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em workspace.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };

        if let Some(pending) = current_project.as_mut() {
            match key {
                "project.id" => {
                    let decoded = unescape_value(value)?;
                    validate_project_id(&decoded)?;
                    pending.id = Some(decoded);
                }
                "project.path" => {
                    let decoded = decode_path_value(value, "project.path")?;
                    pending.path = Some(decoded);
                }
                "project.label" => {
                    let decoded = unescape_value(value)?;
                    if decoded.contains('\0') {
                        return Err("Rótulo de projeto contém byte NUL inválido.".to_owned());
                    }
                    pending.label = Some(decoded);
                }
                "project.jdk_home" => {
                    let decoded = decode_path_value(value, "project.jdk_home")?;
                    pending.jdk_home = Some(decoded);
                }
                _ => {
                    return Err(format!(
                        "Chave inesperada dentro de bloco de projeto (linha {}): '{key}'.",
                        line_idx + 1
                    ));
                }
            }
            continue;
        }

        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em workspace.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            "id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                id = Some(decoded);
            }
            "name" => {
                let decoded = unescape_value(value)?;
                validate_workspace_name(&decoded)?;
                name = Some(decoded);
            }
            "created_at_epoch_secs" => {
                created_at_epoch_secs = value.parse::<u64>().map_err(|_| {
                    format!("created_at_epoch_secs inválido em workspace.dat: '{value}'.")
                })?;
            }
            "updated_at_epoch_secs" => {
                updated_at_epoch_secs = value.parse::<u64>().map_err(|_| {
                    format!("updated_at_epoch_secs inválido em workspace.dat: '{value}'.")
                })?;
            }
            "cluster_id" => {
                let decoded = unescape_value(value)?;
                validate_cluster_id(&decoded)?;
                if seen_clusters.insert(decoded.clone()) {
                    cluster_ids.push(decoded);
                }
            }
            "setting.auto_save_run" => {
                settings.auto_save_run = parse_bool(value, "setting.auto_save_run")?;
            }
            "setting.jdk_home" => {
                settings.jdk_home = Some(decode_path_value(value, "setting.jdk_home")?);
            }
            "setting.font_size" => {
                let parsed = value.parse::<f32>().map_err(|_| {
                    format!("setting.font_size inválido em workspace.dat: '{value}'.")
                })?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    return Err(format!(
                        "setting.font_size fora do intervalo válido: '{value}'."
                    ));
                }
                settings.font_size = parsed;
            }
            "setting.explorer_open" => {
                settings.explorer_open = parse_bool(value, "setting.explorer_open")?;
            }
            "setting.console_open" => {
                settings.console_open = parse_bool(value, "setting.console_open")?;
            }
            "setting.show_sample_demo" => {
                settings.show_sample_demo = parse_bool(value, "setting.show_sample_demo")?;
            }
            "setting.active_file" => {
                settings.active_file = Some(decode_path_value(value, "setting.active_file")?);
            }
            "setting.open_file" => {
                settings
                    .open_files
                    .push(decode_path_value(value, "setting.open_file")?);
            }
            "setting.split_layout" => {
                let decoded = unescape_value(value)?;
                if decoded.contains('\0') {
                    return Err("setting.split_layout contém byte NUL inválido.".to_owned());
                }
                settings.split_layout = if decoded.trim().is_empty() {
                    None
                } else {
                    Some(decoded)
                };
            }
            _ => {
                return Err(format!(
                    "Chave desconhecida em workspace.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    if current_project.is_some() {
        return Err("Bloco 'project.start' não foi encerrado com 'project.end'.".to_owned());
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em workspace.dat.".to_owned())?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em workspace.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }
    let id = id.ok_or_else(|| "Campo obrigatório 'id' ausente em workspace.dat.".to_owned())?;
    let name =
        name.ok_or_else(|| "Campo obrigatório 'name' ausente em workspace.dat.".to_owned())?;

    let manifest = WorkspaceManifest {
        schema_version: version,
        id,
        name,
        created_at_epoch_secs,
        updated_at_epoch_secs,
        projects,
        cluster_ids,
        settings,
    };
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn format_rgba(rgba: [u8; 4]) -> String {
    format!("{},{},{},{}", rgba[0], rgba[1], rgba[2], rgba[3])
}

fn parse_rgba(value: &str, field: &str) -> Result<[u8; 4], String> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() != 4 {
        return Err(format!(
            "Cor RGBA inválida em '{field}': esperado 'r,g,b,a', encontrado '{value}'."
        ));
    }
    let mut out = [0u8; 4];
    for (idx, part) in parts.iter().enumerate() {
        out[idx] = part
            .trim()
            .parse::<u8>()
            .map_err(|_| format!("Componente de cor inválido em '{field}': '{value}'."))?;
    }
    Ok(out)
}

fn serialize_clusters(clusters: &[Cluster]) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("schema_version={SCHEMA_VERSION}\n"));
    for cluster in clusters {
        out.push_str("cluster.start\n");
        out.push_str(&format!("cluster.id={}\n", escape_value(&cluster.id)));
        out.push_str(&format!("cluster.name={}\n", escape_value(&cluster.name)));
        out.push_str(&format!(
            "cluster.bg_color={}\n",
            format_rgba(cluster.bg_color)
        ));
        out.push_str(&format!(
            "cluster.accent_color={}\n",
            format_rgba(cluster.accent_color)
        ));
        if let Some(preset_id) = cluster.preset_id.as_deref() {
            out.push_str(&format!("cluster.preset_id={}\n", escape_value(preset_id)));
        }
        if let Some(local_ws_id) = cluster.local_workspace_id.as_deref() {
            out.push_str(&format!(
                "cluster.local_workspace_id={}\n",
                escape_value(local_ws_id)
            ));
        }
        for path in &cluster.project_paths {
            out.push_str(&format!(
                "cluster.project_path={}\n",
                escape_value(path_to_utf8(path)?)
            ));
        }
        out.push_str("cluster.end\n");
    }
    Ok(out)
}

#[derive(Default)]
struct PendingCluster {
    id: Option<String>,
    name: Option<String>,
    bg_color: Option<[u8; 4]>,
    accent_color: Option<[u8; 4]>,
    preset_id: Option<String>,
    local_workspace_id: Option<String>,
    project_paths: Vec<PathBuf>,
}

fn deserialize_clusters(input: &str) -> Result<Vec<Cluster>, String> {
    let mut schema_version: Option<u32> = None;
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut current: Option<PendingCluster> = None;
    let (default_bg, default_accent) = default_cluster_colors();

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "cluster.start" {
            if current.is_some() {
                return Err(format!(
                    "Bloco 'cluster.start' aninhado sem 'cluster.end' (linha {}).",
                    line_idx + 1
                ));
            }
            current = Some(PendingCluster::default());
            continue;
        }
        if line == "cluster.end" {
            let pending = current.take().ok_or_else(|| {
                format!(
                    "'cluster.end' encontrado sem 'cluster.start' (linha {}).",
                    line_idx + 1
                )
            })?;
            let id = pending.id.ok_or_else(|| {
                format!(
                    "Bloco de cluster sem 'cluster.id' (linha {}).",
                    line_idx + 1
                )
            })?;
            let name = pending.name.ok_or_else(|| {
                format!(
                    "Bloco de cluster sem 'cluster.name' (linha {}).",
                    line_idx + 1
                )
            })?;
            validate_cluster_id(&id)?;
            validate_cluster_name(&name)?;
            if seen_ids.insert(id.clone()) {
                clusters.push(Cluster {
                    id,
                    name,
                    project_paths: pending.project_paths,
                    bg_color: pending.bg_color.unwrap_or(default_bg),
                    accent_color: pending.accent_color.unwrap_or(default_accent),
                    preset_id: pending.preset_id,
                    local_workspace_id: pending.local_workspace_id,
                });
            }
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em clusters.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };

        if let Some(pending) = current.as_mut() {
            match key {
                "cluster.id" => {
                    let decoded = unescape_value(value)?;
                    validate_cluster_id(&decoded)?;
                    pending.id = Some(decoded);
                }
                "cluster.name" => {
                    let decoded = unescape_value(value)?;
                    validate_cluster_name(&decoded)?;
                    pending.name = Some(decoded);
                }
                "cluster.bg_color" => {
                    pending.bg_color = Some(parse_rgba(value, "cluster.bg_color")?);
                }
                "cluster.accent_color" => {
                    pending.accent_color = Some(parse_rgba(value, "cluster.accent_color")?);
                }
                "cluster.preset_id" => {
                    let decoded = unescape_value(value)?;
                    if !decoded.trim().is_empty() {
                        pending.preset_id = Some(decoded);
                    }
                }
                "cluster.local_workspace_id" => {
                    let decoded = unescape_value(value)?;
                    if !decoded.trim().is_empty() {
                        validate_workspace_id(&decoded)?;
                        pending.local_workspace_id = Some(decoded);
                    }
                }
                "cluster.project_path" => {
                    let decoded = decode_path_value(value, "cluster.project_path")?;
                    if !pending
                        .project_paths
                        .iter()
                        .any(|existing| same_clean_path(existing, &decoded))
                    {
                        pending.project_paths.push(decoded);
                    }
                }
                _ => {
                    return Err(format!(
                        "Chave inesperada dentro de bloco de cluster (linha {}): '{key}'.",
                        line_idx + 1
                    ));
                }
            }
            continue;
        }

        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em clusters.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            _ => {
                return Err(format!(
                    "Chave desconhecida em clusters.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    if current.is_some() {
        return Err("Bloco 'cluster.start' não foi encerrado com 'cluster.end'.".to_owned());
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em clusters.dat.".to_owned())?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em clusters.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }

    Ok(clusters)
}

fn decode_path_value(raw: &str, field: &str) -> Result<PathBuf, String> {
    let decoded = unescape_value(raw)?;
    if decoded.is_empty() || decoded.contains('\0') {
        return Err(format!("Caminho inválido no campo '{field}'."));
    }
    Ok(PathBuf::from(decoded))
}

fn parse_bool(value: &str, field: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("Valor booleano inválido em '{field}': '{value}'.")),
    }
}

fn unique_archive_prefix(raw_name: &str, used: &mut HashSet<String>) -> String {
    let sanitized = sanitize_archive_segment(raw_name);
    let key = sanitized.to_lowercase();
    if used.insert(key) {
        return sanitized;
    }
    for index in 2..10_000u32 {
        let candidate = format!("{sanitized}-{index}");
        if used.insert(candidate.to_lowercase()) {
            return candidate;
        }
    }
    format!("{sanitized}-extra")
}

fn sanitize_archive_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "projeto".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn collect_dir_for_archive(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut dir_entries: Vec<_> = fs::read_dir(dir)
        .map_err(|error| format!("Não foi possível ler a pasta {}: {error}.", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Erro ao listar {}: {error}.", dir.display()))?;
    dir_entries.sort_by_key(|entry| entry.file_name());

    for entry in dir_entries {
        if out.len() >= MAX_ARCHIVE_ENTRIES {
            return Err(format!(
                "Limite de {MAX_ARCHIVE_ENTRIES} arquivos atingido na exportação do workspace."
            ));
        }
        let name = entry.file_name();
        if matches!(
            name.to_str(),
            Some(".git" | ".tools" | ".black-hole" | "node_modules")
        ) {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|error| format!("Não foi possível consultar {}: {error}.", path.display()))?;
        if is_link_or_reparse(&meta) {
            continue;
        }
        let rel = if prefix.is_empty() {
            name.to_string_lossy().into_owned()
        } else {
            format!("{prefix}/{}", name.to_string_lossy())
        };
        if meta.is_dir() {
            collect_dir_for_archive(&path, &rel, out)?;
        } else if meta.is_file() {
            let bytes = fs::read(&path)
                .map_err(|error| format!("Não foi possível ler {}: {error}.", path.display()))?;
            out.push((rel, bytes));
        }
    }
    Ok(())
}

/// Escreve um arquivo ZIP/JAR compatível com `explorer_ops.rs` (método Store,
/// bit 11 UTF-8 e CRC-32 IEEE).
fn write_zip_file(dest: &Path, entries: &[(String, Vec<u8>)]) -> io::Result<()> {
    let mut file = File::create(dest)?;
    let mut central_dir = Vec::new();
    let mut offset: u32 = 0;

    const UTF8_FLAG: u16 = 0x0800;
    const VERSION: u16 = 20;
    const METHOD_STORE: u16 = 0;

    for (name, data) in entries {
        let normalized_name = name.replace('\\', "/");
        let name_bytes = normalized_name.as_bytes();
        let crc = crc32_ieee(data);
        let size = u32::try_from(data.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Arquivo muito grande para formato ZIP/JAR clássico: {normalized_name}"),
            )
        })?;
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Nome de entrada muito longo para ZIP/JAR.",
            )
        })?;

        // Local File Header (30 bytes + name)
        file.write_all(&0x0403_4b50u32.to_le_bytes())?;
        file.write_all(&VERSION.to_le_bytes())?;
        file.write_all(&UTF8_FLAG.to_le_bytes())?;
        file.write_all(&METHOD_STORE.to_le_bytes())?;
        file.write_all(&0u16.to_le_bytes())?;
        file.write_all(&0x0021u16.to_le_bytes())?;
        file.write_all(&crc.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&name_len.to_le_bytes())?;
        file.write_all(&0u16.to_le_bytes())?;
        file.write_all(name_bytes)?;
        file.write_all(data)?;

        // Central Directory Header (46 bytes + name)
        central_dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central_dir.extend_from_slice(&VERSION.to_le_bytes());
        central_dir.extend_from_slice(&VERSION.to_le_bytes());
        central_dir.extend_from_slice(&UTF8_FLAG.to_le_bytes());
        central_dir.extend_from_slice(&METHOD_STORE.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0x0021u16.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&name_len.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u32.to_le_bytes());
        central_dir.extend_from_slice(&offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);

        let entry_total = 30u32
            .checked_add(u32::from(name_len))
            .and_then(|v| v.checked_add(size))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Arquivo JAR excede 4 GiB.")
            })?;
        offset = offset.checked_add(entry_total).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Arquivo JAR excede 4 GiB.")
        })?;
    }

    let cd_offset = offset;
    let cd_size = u32::try_from(central_dir.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Diretório central excede 4 GiB.",
        )
    })?;
    let entry_count = u16::try_from(entries.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Muitas entradas para JAR clássico.",
        )
    })?;

    file.write_all(&central_dir)?;

    // End of Central Directory Record (22 bytes)
    file.write_all(&0x0605_4b50u32.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.write_all(&entry_count.to_le_bytes())?;
    file.write_all(&entry_count.to_le_bytes())?;
    file.write_all(&cd_size.to_le_bytes())?;
    file.write_all(&cd_offset.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.sync_all()?;
    Ok(())
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

    fn temp_fixture(label: &str) -> PathBuf {
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join("workspace-tests")
            .join(format!(
                "{label}-{}-{}",
                std::process::id(),
                NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn default_root_resolution_prefers_localappdata_then_home_then_temp() {
        let with_local = resolve_default_root(
            Some(OsString::from(r"C:\Users\dev\AppData\Local")),
            Some(OsString::from(r"C:\Users\dev")),
            PathBuf::from(r"C:\Temp"),
        );
        assert_eq!(
            with_local,
            PathBuf::from(r"C:\Users\dev\AppData\Local\.blackhole")
        );

        let with_home = resolve_default_root(
            None,
            Some(OsString::from("/home/dev")),
            PathBuf::from("/tmp"),
        );
        assert_eq!(with_home, PathBuf::from("/home/dev/.blackhole"));

        let empty_env = resolve_default_root(
            Some(OsString::new()),
            Some(OsString::new()),
            PathBuf::from("/tmp/fallback"),
        );
        assert_eq!(empty_env, PathBuf::from("/tmp/fallback/.blackhole"));
    }

    #[test]
    fn roundtrip_unicode_settings_open_files_and_multi_directory_projects() {
        let root = temp_fixture("roundtrip-unicode");
        let store = WorkspaceStore::new(root.join("store"));

        let proj_a = root.join("externo-alpha").join("Projeto Órbita");
        let proj_b = root.join("externo-beta").join("Serviço Café");
        let jdk_dir = root.join("jdk-21");
        fs::create_dir_all(proj_a.join("src")).unwrap();
        fs::create_dir_all(proj_b.join("src")).unwrap();
        fs::create_dir_all(&jdk_dir).unwrap();
        let file_a = proj_a.join("src").join("Olá.java");
        let file_b = proj_b.join("src").join("Café.java");
        fs::write(&file_a, "public class Olá {}\n").unwrap();
        fs::write(&file_b, "public class Café {}\n").unwrap();

        let mut manifest = store
            .create_workspace("Estação Órbita — São Paulo\t(v1)")
            .unwrap();
        assert_eq!(manifest.schema_version, SCHEMA_VERSION);
        assert!(add_project(&mut manifest, &proj_a).unwrap());
        assert!(add_project(&mut manifest, &proj_b).unwrap());
        manifest.projects[0].label = Some("Núcleo\nPrincipal\\A".to_owned());
        manifest.projects[0].jdk_home = Some(jdk_dir.clone());

        manifest.settings = WorkspaceSettings {
            auto_save_run: true,
            jdk_home: Some(jdk_dir.clone()),
            font_size: 16.5,
            explorer_open: false,
            console_open: true,
            show_sample_demo: true,
            open_files: vec![file_a.clone(), file_b.clone()],
            active_file: Some(file_b.clone()),
            split_layout: Some("H:250:(C|E*:1:0,1)".to_owned()),
        };

        store.save_workspace(&manifest).unwrap();
        let reloaded = store.load_workspace(&manifest.id).unwrap();
        assert_eq!(reloaded, manifest);

        let renamed = store
            .rename_workspace(&manifest.id, "Estação Final 🚀")
            .unwrap();
        assert_eq!(renamed.id, manifest.id);
        assert_eq!(renamed.name, "Estação Final 🚀");
        assert_eq!(
            store.load_workspace(&manifest.id).unwrap().name,
            "Estação Final 🚀"
        );

        // Verifica escaping determinístico com caracteres especiais e Unicode.
        let sample = "linha 1\nlinha 2\r\tbarra\\fim 😀";
        assert_eq!(unescape_value(&escape_value(sample)).unwrap(), sample);
    }

    #[test]
    fn last_workspace_tracking_recent_ordering_and_safe_deletion() {
        let root = temp_fixture("last-and-recents");
        let store = WorkspaceStore::new(root.join("store"));
        assert!(store.load_last_workspace().unwrap().is_none());
        assert!(store.list_workspaces().is_empty());

        let project_dir = root.join("meu-projeto-real");
        fs::create_dir_all(&project_dir).unwrap();
        let source_file = project_dir.join("Main.java");
        fs::write(&source_file, "public class Main {}").unwrap();

        let mut ws1 = store.create_workspace("Alpha").unwrap();
        add_project(&mut ws1, &project_dir).unwrap();
        store.save_workspace(&ws1).unwrap();

        let ws2 = store.create_workspace("Beta").unwrap();
        let ws3 = store.create_workspace("Gamma").unwrap();

        assert_eq!(store.load_last_workspace().unwrap().unwrap().id, ws3.id);
        let ordered_ids: Vec<String> = store
            .list_workspaces()
            .into_iter()
            .map(|summary| summary.id)
            .collect();
        assert_eq!(
            ordered_ids,
            vec![ws3.id.clone(), ws2.id.clone(), ws1.id.clone()]
        );

        // Seleciona Alpha como último workspace e valida reordenação dos recentes.
        store.set_last_workspace(&ws1.id).unwrap();
        let state = store.load_state().unwrap();
        assert_eq!(state.last_workspace_id.as_deref(), Some(ws1.id.as_str()));
        assert_eq!(
            state.recent_workspace_ids,
            vec![ws1.id.clone(), ws3.id.clone(), ws2.id.clone()]
        );
        let ordered_ids: Vec<String> = store
            .list_workspaces()
            .into_iter()
            .map(|summary| summary.id)
            .collect();
        assert_eq!(
            ordered_ids,
            vec![ws1.id.clone(), ws3.id.clone(), ws2.id.clone()]
        );

        // Excluir workspace remove apenas metadados e NUNCA toca no projeto em disco.
        store.delete_workspace(&ws1.id).unwrap();
        assert!(store.load_workspace(&ws1.id).is_err());
        assert!(project_dir.is_dir());
        assert_eq!(
            fs::read_to_string(&source_file).unwrap(),
            "public class Main {}"
        );

        let after_delete = store.load_last_workspace().unwrap().unwrap();
        assert_eq!(after_delete.id, ws3.id);

        store.delete_workspace(&ws3.id).unwrap();
        store.delete_workspace(&ws2.id).unwrap();
        assert!(store.load_last_workspace().unwrap().is_none());
        assert!(store.list_workspaces().is_empty());
    }

    #[test]
    fn missing_project_mounts_gracefully_and_relocate_remove_preserve_disk() {
        let root = temp_fixture("missing-and-relocate");
        let store = WorkspaceStore::new(root.join("store"));

        let valid_dir = root.join("valid-service");
        let moved_orig = root.join("moved-original");
        let moved_dest = root.join("moved-new-home");
        fs::create_dir_all(valid_dir.join("src")).unwrap();
        fs::write(valid_dir.join("src/Valid.java"), "class Valid {}").unwrap();
        fs::create_dir_all(moved_orig.join("src")).unwrap();
        fs::write(moved_orig.join("src/Moved.java"), "class Moved {}").unwrap();

        let mut manifest = store.create_workspace("Multi Projeto").unwrap();
        assert!(add_project(&mut manifest, &valid_dir).unwrap());
        assert!(add_project(&mut manifest, &moved_orig).unwrap());
        manifest.projects[1].label = Some("Serviço Movido".to_owned());
        store.save_workspace(&manifest).unwrap();

        // Simula pasta movida fora da IDE (CA-EP-01 / CA-EP-10).
        fs::rename(&moved_orig, &moved_dest).unwrap();

        let mounted = mount_workspace(&manifest);
        assert_eq!(mounted.loaded_count(), 1);
        assert_eq!(mounted.missing_count(), 1);
        assert!(matches!(mounted.projects[0], MountedProject::Loaded { .. }));
        assert!(matches!(
            mounted.projects[1],
            MountedProject::Missing { .. }
        ));

        // Realoca o projeto ausente para o novo caminho e remonta com sucesso.
        let stored_missing_path = manifest.projects[1].path.clone();
        relocate_project(&mut manifest, &stored_missing_path, &moved_dest).unwrap();
        assert_eq!(
            manifest.projects[1].label.as_deref(),
            Some("Serviço Movido")
        );
        store.save_workspace(&manifest).unwrap();

        let remounted = mount_workspace(&manifest);
        assert_eq!(remounted.loaded_count(), 2);
        assert_eq!(remounted.missing_count(), 0);

        // Remover projeto do workspace remove apenas a referência, preservando os arquivos em disco.
        assert!(remove_project(&mut manifest, &moved_dest));
        assert_eq!(manifest.projects.len(), 1);
        assert!(moved_dest.join("src/Moved.java").is_file());

        // Realocar apontando para projeto já existente deduplica sem duplicar entrada.
        let extra = root.join("extra-temp");
        fs::create_dir_all(&extra).unwrap();
        assert!(add_project(&mut manifest, &extra).unwrap());
        assert_eq!(manifest.projects.len(), 2);
        relocate_project(&mut manifest, &extra, &valid_dir).unwrap();
        assert_eq!(manifest.projects.len(), 1);
        assert!(same_clean_path(&manifest.projects[0].path, &valid_dir));
    }

    #[test]
    fn deduplication_and_security_validation_for_workspace_ids_and_libs() {
        let root = temp_fixture("dedup-and-security");
        let store = WorkspaceStore::new(root.join("store"));

        // Valida rejeição de path traversal, NUL e nomes reservados do Windows.
        for bad_id in [
            "",
            " ",
            ".",
            "..",
            "../escape",
            "..\\escape",
            "a/b",
            "a\\b",
            "foo..bar",
            "abc\0def",
            "CON",
            "con",
            "NUL",
            "AUX",
            "PRN",
            "COM1",
            "com9",
            "LPT1",
            "lpt9.dat",
            "trailing.",
            ".leading",
            "bad:name",
        ] {
            assert!(
                validate_workspace_id(bad_id).is_err(),
                "esperado erro para workspace id inválido: {bad_id:?}"
            );
            assert!(store.load_workspace(bad_id).is_err());
            assert!(store.delete_workspace(bad_id).is_err());
        }

        // Nomes reservados ao criar workspace geram IDs seguros prefixados e únicos.
        let ws_con1 = store.create_workspace("CON").unwrap();
        let ws_con2 = store.create_workspace("CON").unwrap();
        assert_eq!(ws_con1.id, "ws-con");
        assert_eq!(ws_con2.id, "ws-con-2");
        assert!(validate_workspace_id(&ws_con1.id).is_ok());

        // Deduplicação de projetos via same_file_path (incluindo segmentos `.` e caixa no Windows).
        let proj = root.join("OrbitApp");
        fs::create_dir_all(&proj).unwrap();
        let mut manifest = store.load_workspace(&ws_con1.id).unwrap();
        assert!(add_project(&mut manifest, &proj).unwrap());
        assert!(!add_project(&mut manifest, &proj.join(".")).unwrap());
        #[cfg(windows)]
        {
            let upper = PathBuf::from(proj.to_string_lossy().to_uppercase());
            assert!(!add_project(&mut manifest, &upper).unwrap());
        }
        assert_eq!(manifest.projects.len(), 1);

        // Rejeita adicionar arquivo (não diretório) ou pasta inexistente.
        let regular_file = root.join("not-a-dir.java");
        fs::write(&regular_file, "class X {}").unwrap();
        assert!(add_project(&mut manifest, &regular_file).is_err());
        assert!(add_project(&mut manifest, &root.join("does-not-exist")).is_err());

        // Rejeita path traversal em remove_lib_jar.
        assert!(
            store
                .remove_lib_jar(&ws_con1.id, "../workspace.dat")
                .is_err()
        );
        assert!(store.remove_lib_jar(&ws_con1.id, "sub/lib.jar").is_err());
        assert!(store.remove_lib_jar(&ws_con1.id, "notes.txt").is_err());
    }

    #[test]
    fn workspace_libs_import_list_remove_and_workspace_zip_export() {
        let root = temp_fixture("libs-and-jar");
        let store = WorkspaceStore::new(root.join("store"));

        let proj_a = root.join("app-core");
        let proj_b = root.join("app-cli");
        fs::create_dir_all(proj_a.join("src")).unwrap();
        fs::create_dir_all(proj_b.join("src")).unwrap();
        fs::write(proj_a.join("src/Core.java"), "public class Core {}").unwrap();
        fs::write(proj_b.join("src/Cli.java"), "public class Cli {}").unwrap();

        let mut manifest = store.create_workspace("Workspace Export").unwrap();
        add_project(&mut manifest, &proj_a).unwrap();
        add_project(&mut manifest, &proj_b).unwrap();
        store.save_workspace(&manifest).unwrap();

        // Importação e listagem em libs/.
        let external_libs = root.join("external-libs");
        fs::create_dir_all(&external_libs).unwrap();
        let jar1_src = external_libs.join("helper-lib.jar");
        let jar2_src = external_libs.join("AlphaLib.JAR");
        let not_jar = external_libs.join("readme.txt");
        fs::write(&jar1_src, b"PK\x03\x04helper-v1").unwrap();
        fs::write(&jar2_src, b"PK\x03\x04alpha-v1").unwrap();
        fs::write(&not_jar, b"text").unwrap();

        let imported1 = store.import_lib_jar(&manifest.id, &jar1_src).unwrap();
        let imported2 = store.import_lib_jar(&manifest.id, &jar2_src).unwrap();
        assert!(store.import_lib_jar(&manifest.id, &not_jar).is_err());

        // Cria um diretório falso com extensão .jar dentro de libs/ — deve ser ignorado.
        let fake_jar_dir = store
            .workspace_libs_dir(&manifest.id)
            .unwrap()
            .join("dir.jar");
        fs::create_dir_all(&fake_jar_dir).unwrap();

        let listed = store.list_workspace_lib_jars(&manifest.id);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].file_name().unwrap(), "AlphaLib.JAR");
        assert_eq!(listed[1].file_name().unwrap(), "helper-lib.jar");
        assert!(same_clean_path(&listed[0], &imported2));
        assert!(same_clean_path(&listed[1], &imported1));

        // Remoção limpa de uma biblioteca.
        store
            .remove_lib_jar(&manifest.id, "helper-lib.jar")
            .unwrap();
        let listed_after = store.list_workspace_lib_jars(&manifest.id);
        assert_eq!(listed_after.len(), 1);
        assert_eq!(listed_after[0].file_name().unwrap(), "AlphaLib.JAR");

        // Exportação do ZIP do workspace em workspaces/<id>/exports/<id>.zip.
        let mounted = mount_workspace(&manifest);
        let zip_path = store.export_workspace_zip(&manifest, &mounted).unwrap();
        assert_eq!(
            zip_path,
            store.workspace_artifact_zip_path(&manifest).unwrap()
        );
        assert_eq!(zip_path.file_name().unwrap(), "workspace-export.zip");

        let zip_bytes = fs::read(&zip_path).unwrap();
        assert_eq!(&zip_bytes[0..4], &0x0403_4b50u32.to_le_bytes());
        assert!(
            !zip_bytes
                .windows(b"META-INF/MANIFEST.MF".len())
                .any(|w| w == b"META-INF/MANIFEST.MF")
        );
        assert!(
            zip_bytes
                .windows(b"app-core/src/Core.java".len())
                .any(|w| w == b"app-core/src/Core.java")
        );
        assert!(
            zip_bytes
                .windows(b"app-cli/src/Cli.java".len())
                .any(|w| w == b"app-cli/src/Cli.java")
        );

        // Re-exportação sobrescreve o mesmo artefato de forma atômica, sem arquivos extras.
        fs::write(
            proj_a.join("src/Core.java"),
            "public class Core { int v = 2; }",
        )
        .unwrap();
        let zip_path_2 = store.export_workspace_zip(&manifest, &mounted).unwrap();
        assert_eq!(zip_path_2, zip_path);
        let zip_bytes_2 = fs::read(&zip_path_2).unwrap();
        assert!(
            zip_bytes_2
                .windows(b"int v = 2;".len())
                .any(|w| w == b"int v = 2;")
        );
        let exports_dir_entries: Vec<_> =
            fs::read_dir(store.workspace_exports_dir(&manifest.id).unwrap())
                .unwrap()
                .collect();
        assert_eq!(exports_dir_entries.len(), 1);

        // Exportar com um projeto ausente ainda empacota os carregados.
        fs::remove_dir_all(&proj_b).unwrap();
        let partial_mounted = mount_workspace(&manifest);
        assert_eq!(partial_mounted.loaded_count(), 1);
        assert_eq!(partial_mounted.missing_count(), 1);
        let partial_zip = store
            .export_workspace_zip(&manifest, &partial_mounted)
            .unwrap();
        assert_eq!(partial_zip, zip_path);

        // Se todos os projetos estiverem ausentes, export falha e preserva o ZIP anterior.
        fs::remove_dir_all(&proj_a).unwrap();
        let empty_mounted = mount_workspace(&manifest);
        assert_eq!(empty_mounted.loaded_count(), 0);
        assert!(
            store
                .export_workspace_zip(&manifest, &empty_mounted)
                .is_err()
        );
        assert!(zip_path.is_file());
    }

    #[test]
    fn rejects_corrupt_or_unsupported_schema_versions() {
        let root = temp_fixture("schema-validation");
        let store = WorkspaceStore::new(root.join("store"));
        let ws = store.create_workspace("Schema Test").unwrap();

        let state_path = store.state_file_path();
        fs::write(&state_path, "schema_version=99\n").unwrap();
        assert!(store.load_state().is_err());

        let manifest_path = store.workspace_manifest_path(&ws.id).unwrap();
        fs::write(
            &manifest_path,
            format!("schema_version=99\nid={}\nname=Schema Test\n", ws.id),
        )
        .unwrap();
        assert!(store.load_workspace(&ws.id).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn reparse_point_junction_is_rejected_for_projects_and_libs() {
        let root = temp_fixture("junction-guard");
        let store = WorkspaceStore::new(root.join("store"));
        let mut manifest = store.create_workspace("Junction Guard").unwrap();

        let real_dir = root.join("real-target");
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(real_dir.join("secret.jar"), b"PK\x03\x04secret").unwrap();

        let junction_proj = root.join("junction-proj");
        let output = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction_proj.to_string_lossy(),
                &real_dir.to_string_lossy(),
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "mklink /J deve funcionar sem elevação"
        );

        assert!(add_project(&mut manifest, &junction_proj).is_err());

        // Testa também uma junção dentro de libs/ terminando com .jar.
        let libs_dir = store.workspace_libs_dir(&manifest.id).unwrap();
        let junction_jar = libs_dir.join("evil.jar");
        let output2 = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction_jar.to_string_lossy(),
                &real_dir.to_string_lossy(),
            ])
            .output()
            .unwrap();
        assert!(output2.status.success());

        assert!(store.list_workspace_lib_jars(&manifest.id).is_empty());
        assert!(store.remove_lib_jar(&manifest.id, "evil.jar").is_err());

        // Limpa as junções com remove_dir (remove apenas a junção, nunca o alvo).
        let _ = fs::remove_dir(&junction_proj);
        let _ = fs::remove_dir(&junction_jar);
        assert!(real_dir.join("secret.jar").is_file());
    }

    #[test]
    fn global_clusters_crud_colors_workspace_import_and_cleanup() {
        let root = temp_fixture("global-clusters");
        let store = WorkspaceStore::new(root.join("store"));

        let proj_ex1 = root.join("exercicios-1");
        let proj_ex2 = root.join("exercicios-2");
        fs::create_dir_all(&proj_ex1).unwrap();
        fs::create_dir_all(&proj_ex2).unwrap();

        let preset = find_cluster_preset("cosmic-violet").unwrap();
        let created = store
            .create_cluster(
                "Exercícios Faculdade",
                preset.bg_color,
                preset.accent_color,
                Some(preset.id.to_owned()),
                vec![proj_ex1.clone()],
            )
            .unwrap();
        assert_eq!(created.id, "exercicios-faculdade");
        assert_eq!(created.bg_color, preset.bg_color);
        assert_eq!(created.accent_color, preset.accent_color);
        assert_eq!(created.preset_id.as_deref(), Some("cosmic-violet"));
        assert!(created.contains_project(&proj_ex1));

        // Atualiza cores customizadas e adiciona segundo projeto
        let mut custom = created.clone();
        custom.preset_id = None;
        custom.bg_color = [12, 34, 56, 210];
        custom.accent_color = [200, 120, 255, 255];
        custom.add_project_path(&proj_ex2);
        store.save_cluster(&custom).unwrap();

        let reloaded = store.list_clusters();
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].bg_color, [12, 34, 56, 210]);
        assert_eq!(reloaded[0].accent_color, [200, 120, 255, 255]);
        assert_eq!(reloaded[0].project_paths.len(), 2);

        // Importa cluster global em um workspace novo -> traz cluster_id + projetos
        let mut ws = store.create_workspace("SPTech").unwrap();
        let added_count = import_cluster_into_workspace(&mut ws, &reloaded[0]).unwrap();
        assert_eq!(added_count, 2);
        assert_eq!(ws.cluster_ids, vec!["exercicios-faculdade"]);
        assert_eq!(ws.projects.len(), 2);
        store.save_workspace(&ws).unwrap();

        let summaries = store.list_workspaces();
        assert_eq!(summaries[0].cluster_count, 1);

        let ws_reloaded = store.load_workspace(&ws.id).unwrap();
        assert_eq!(ws_reloaded.cluster_ids, vec!["exercicios-faculdade"]);

        // Mover projeto para outro cluster dentro do escopo
        let (bg2, acc2) = default_cluster_colors();
        let aulas = store
            .create_cluster(
                "Aulas Faculdade",
                bg2,
                acc2,
                Some("nebula-cyan".into()),
                vec![],
            )
            .unwrap();
        let scope = vec![created.id.clone(), aulas.id.clone()];
        let after_move = store
            .move_project_to_cluster(&proj_ex2, Some(&aulas.id), &scope)
            .unwrap();
        let c1 = after_move.iter().find(|c| c.id == created.id).unwrap();
        let c2 = after_move.iter().find(|c| c.id == aulas.id).unwrap();
        assert!(!c1.contains_project(&proj_ex2));
        assert!(c2.contains_project(&proj_ex2));

        // Excluir cluster global remove também o cluster_id do workspace salvo
        assert!(store.delete_cluster(&created.id).unwrap());
        let ws_after_delete = store.load_workspace(&ws.id).unwrap();
        assert!(ws_after_delete.cluster_ids.is_empty());
        assert_eq!(ws_after_delete.projects.len(), 2);
    }

    #[test]
    fn workspace_and_project_identity_editing_and_legacy_deserialization() {
        let root = temp_fixture("identity-edit");
        let store = WorkspaceStore::new(root.join("store"));
        let proj_a = root.join("proj-a");
        let proj_b = root.join("proj-b");
        fs::create_dir_all(&proj_a).unwrap();
        fs::create_dir_all(&proj_b).unwrap();

        let mut ws = store.create_workspace("Antigo").unwrap();
        let old_id = ws.id.clone();
        add_project(&mut ws, &proj_a).unwrap();
        add_project(&mut ws, &proj_b).unwrap();
        assert_eq!(ws.projects[0].id, "proj-a");
        assert_eq!(ws.projects[1].id, "proj-b");

        // Editar ID e nome do projeto + rejeitar duplicado
        update_project_identity(&mut ws, &proj_a, "core-api", Some("API Principal")).unwrap();
        assert_eq!(ws.projects[0].id, "core-api");
        assert_eq!(ws.projects[0].display_name(), "API Principal");
        assert!(update_project_identity(&mut ws, &proj_b, "core-api", None).is_err());
        store.save_workspace(&ws).unwrap();

        // Alterar ID e nome do workspace atualiza diretório e state.dat
        let updated = store
            .update_workspace_identity(&old_id, "sptech-2026", "SPTech 2026")
            .unwrap();
        assert_eq!(updated.id, "sptech-2026");
        assert_eq!(updated.name, "SPTech 2026");
        assert!(store.load_workspace(&old_id).is_err());
        let reloaded = store.load_workspace("sptech-2026").unwrap();
        assert_eq!(reloaded.projects[0].id, "core-api");
        assert_eq!(reloaded.projects[0].display_name(), "API Principal");
        let state = store.load_state().unwrap();
        assert_eq!(state.last_workspace_id.as_deref(), Some("sptech-2026"));
        assert!(
            state
                .recent_workspace_ids
                .contains(&"sptech-2026".to_owned())
        );
        assert!(!state.recent_workspace_ids.contains(&old_id));

        // Retrocompatibilidade: workspace.dat legado sem project.id nem cluster_id
        let legacy = format!(
            "schema_version=1\nid=legacy-ws\nname=Legado\ncreated_at_epoch_secs=1\nupdated_at_epoch_secs=1\nproject.start\nproject.path={}\nproject.end\n",
            escape_value(path_to_utf8(&proj_a).unwrap())
        );
        let parsed = deserialize_manifest(&legacy).unwrap();
        assert_eq!(parsed.projects.len(), 1);
        assert_eq!(parsed.projects[0].id, "proj-a");
        assert!(parsed.cluster_ids.is_empty());
    }

    #[test]
    fn discover_projects_in_folder_handles_multi_project_and_single_project_dirs() {
        let root = temp_fixture("discover-projects");
        let parent = root.join("faculdade");
        fs::create_dir_all(parent.join("aula-01/src")).unwrap();
        fs::create_dir_all(parent.join("maven-api")).unwrap();
        fs::write(parent.join("maven-api/pom.xml"), "<project/>").unwrap();
        fs::create_dir_all(parent.join("gradle-lib")).unwrap();
        fs::write(parent.join("gradle-lib/build.gradle.kts"), "").unwrap();
        fs::create_dir_all(parent.join("notas-simples")).unwrap();
        // Pastas ocultas e de build devem ser ignoradas
        fs::create_dir_all(parent.join(".git")).unwrap();
        fs::create_dir_all(parent.join("target")).unwrap();
        fs::create_dir_all(parent.join("node_modules")).unwrap();

        let found = discover_projects_in_folder(&parent).unwrap();
        let names: Vec<(&str, Option<&str>)> = found
            .iter()
            .map(|p| (p.name.as_str(), p.kind_label.as_deref()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("aula-01", Some("Java")),
                ("gradle-lib", Some("Gradle")),
                ("maven-api", Some("Maven")),
                ("notas-simples", None),
            ]
        );

        // Escanear diretamente uma pasta que já é um projeto Maven retorna ela mesma
        let single = discover_projects_in_folder(&parent.join("maven-api")).unwrap();
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].name, "maven-api");
        assert_eq!(single[0].kind_label.as_deref(), Some("Maven"));
    }

    #[test]
    fn cluster_scope_global_vs_local_single_cluster_invariant_and_new_presets() {
        // Verifica 8 paletas incluindo Branco e Cinza Claro
        assert_eq!(CLUSTER_COLOR_PRESETS.len(), 8);
        let white = find_cluster_preset("white").expect("white preset");
        assert_eq!(white.name, "Branco");
        let light_gray = find_cluster_preset("light-gray").expect("light-gray preset");
        assert_eq!(light_gray.name, "Cinza Claro");

        let root = temp_fixture("cluster-scope-and-invariant");
        let store = WorkspaceStore::new(root.join("store"));
        let proj_a = root.join("proj-a");
        let proj_b = root.join("proj-b");
        fs::create_dir_all(&proj_a).unwrap();
        fs::create_dir_all(&proj_b).unwrap();

        let mut ws1 = store.create_workspace("WS One").unwrap();
        let mut ws2 = store.create_workspace("WS Two").unwrap();
        add_project(&mut ws1, &proj_a).unwrap();
        add_project(&mut ws1, &proj_b).unwrap();
        store.save_workspace(&ws1).unwrap();
        store.save_workspace(&ws2).unwrap();

        // Cria cluster Global com proj_a e vincula em ws1 e ws2
        let mut global_c = store
            .create_cluster_with_scope(
                "Compartilhado",
                white.bg_color,
                white.accent_color,
                Some(white.id.to_owned()),
                vec![proj_a.clone()],
                None,
                &ws1.cluster_ids,
            )
            .unwrap();
        assert!(global_c.is_global());
        assert!(!global_c.is_local());
        assert!(global_c.can_export());
        assert!(global_c.is_visible_in_workspace(&ws1.id));
        assert!(global_c.is_visible_in_workspace(&ws2.id));
        assert!(global_c.is_importable_into_workspace(&ws2.id));

        import_cluster_into_workspace(&mut ws1, &global_c).unwrap();
        import_cluster_into_workspace(&mut ws2, &global_c).unwrap();
        store.save_workspace(&ws1).unwrap();
        store.save_workspace(&ws2).unwrap();

        // Cria segundo cluster em ws1 (Local) reivindicando proj_a -> strip de global_c!
        let local_c = store
            .create_cluster_with_scope(
                "Só WS1",
                light_gray.bg_color,
                light_gray.accent_color,
                Some(light_gray.id.to_owned()),
                vec![proj_a.clone(), proj_b.clone()],
                Some(ws1.id.clone()),
                &ws1.cluster_ids,
            )
            .unwrap();
        assert!(local_c.is_local());
        assert!(!local_c.is_global());
        assert!(!local_c.can_export());
        assert!(local_c.is_visible_in_workspace(&ws1.id));
        assert!(!local_c.is_visible_in_workspace(&ws2.id));
        assert!(!local_c.is_importable_into_workspace(&ws2.id));

        attach_cluster(&mut ws1, &local_c.id).unwrap();
        store.save_workspace(&ws1).unwrap();

        // Invariante de 1 cluster por projeto: proj_a foi removido de global_c
        let all_clusters = store.list_clusters();
        let reloaded_global = all_clusters.iter().find(|c| c.id == global_c.id).unwrap();
        assert!(!reloaded_global.contains_project(&proj_a));
        assert!(is_project_in_other_cluster(
            &all_clusters,
            &ws1.cluster_ids,
            Some(&global_c.id),
            &proj_a
        ));
        assert!(!is_project_in_other_cluster(
            &all_clusters,
            &ws1.cluster_ids,
            Some(&local_c.id),
            &proj_a
        ));
        let occupied = occupied_project_paths_in_other_clusters(
            &all_clusters,
            &ws1.cluster_ids,
            Some(&global_c.id),
        );
        assert_eq!(occupied.len(), 2);

        // Importar cluster local de ws1 em ws2 deve ser rejeitado
        assert!(import_cluster_into_workspace(&mut ws2, &local_c).is_err());

        // Converter global_c de Global -> Local em ws1 desvincula de ws2!
        global_c.local_workspace_id = Some(ws1.id.clone());
        store
            .save_cluster_for_workspace(&global_c, &ws1.id, &ws1.cluster_ids)
            .unwrap();
        let ws2_after = store.load_workspace(&ws2.id).unwrap();
        assert!(!ws2_after.cluster_ids.contains(&global_c.id));

        // Converter de volta para Global torna importável novamente
        global_c.local_workspace_id = None;
        store
            .save_cluster_for_workspace(&global_c, &ws1.id, &ws1.cluster_ids)
            .unwrap();
        assert!(
            store
                .list_clusters()
                .iter()
                .find(|c| c.id == global_c.id)
                .unwrap()
                .is_global()
        );

        // Renomear ID de ws1 migra local_workspace_id de local_c
        let renamed_ws1 = store
            .update_workspace_identity(&ws1.id, "ws-one-renamed", "WS One Renamed")
            .unwrap();
        let local_after_rename = store
            .list_clusters()
            .into_iter()
            .find(|c| c.id == local_c.id)
            .unwrap();
        assert_eq!(
            local_after_rename.local_workspace_id.as_deref(),
            Some(renamed_ws1.id.as_str())
        );

        // Excluir ws1 remove clusters locais dele e preserva globais
        store.delete_workspace(&renamed_ws1.id).unwrap();
        let remaining = store.list_clusters();
        assert!(!remaining.iter().any(|c| c.id == local_c.id));
        assert!(remaining.iter().any(|c| c.id == global_c.id));

        // Retrocompatibilidade: clusters.dat legado sem cluster.local_workspace_id -> Global (None)
        let legacy = "schema_version=1\ncluster.start\ncluster.id=legado\ncluster.name=Legado\ncluster.bg_color=20,46,58,220\ncluster.accent_color=79,209,232,255\ncluster.end\n";
        let parsed = deserialize_clusters(legacy).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].is_global());
        assert_eq!(parsed[0].local_workspace_id, None);
    }

    #[test]
    fn preferences_roundtrip_and_missing_file_fallback() {
        let dir = temp_fixture("prefs-roundtrip");
        let store = WorkspaceStore::new(dir);

        let initial = store.load_preferences().unwrap();
        assert_eq!(initial, IdePreferences::default());

        let mut prefs = IdePreferences {
            last_seen_changelog_version: Some("0.6.9".to_owned()),
            tab_size: 2,
            word_wrap: true,
            ui_density: UiDensity::Compact,
            ..IdePreferences::default()
        };
        prefs.shortcuts.set(
            ShortcutAction::Run,
            ShortcutBinding::new(false, false, false, eframe::egui::Key::F11),
        );

        store.save_preferences(&prefs).unwrap();
        let reloaded = store.load_preferences().unwrap();
        assert_eq!(reloaded, prefs);
    }

    #[test]
    fn persistence_worker_coalesces_writes_without_sync_all_on_caller_and_flushes_on_drop() {
        let dir = temp_fixture("persist-worker-coalesce");
        let store = WorkspaceStore::new(dir);
        let mut manifest = store.create_workspace("Async Persist").unwrap();
        let ws_id = manifest.id.clone();

        // 1. Múltiplos agendamentos rápidos na thread chamadora não executam sync_all localmente
        //    e coalescem em muito menos escritas em disco no worker.
        {
            let worker = WorkspacePersistenceWorker::with_debounce(
                store.clone(),
                Duration::from_millis(80),
                Arc::new(|| {}),
            );
            let syncs_before = sync_all_count_on_current_thread();
            for step in 1..=25u32 {
                manifest.settings.font_size = 12.0 + (step % 10) as f32;
                manifest.settings.explorer_open = step % 2 == 0;
                manifest.settings.console_open = step % 3 == 0;
                worker.schedule(manifest.clone()).unwrap();
            }
            assert_eq!(
                sync_all_count_on_current_thread(),
                syncs_before,
                "schedule() não pode chamar file.sync_all() na thread chamadora"
            );
            assert_eq!(worker.enqueued_count(), 25);

            // Flush explícito grava o estado final consolidado em disco.
            worker.flush().unwrap();
            assert_eq!(
                sync_all_count_on_current_thread(),
                syncs_before,
                "flush() delega sync_all() ao worker em vez de executar na thread chamadora"
            );
            assert!(
                worker.writes_completed() >= 1 && worker.writes_completed() <= 3,
                "25 updates rápidos devem coalescer (writes_completed={})",
                worker.writes_completed()
            );

            let after_flush = store.load_workspace(&ws_id).unwrap();
            assert!((after_flush.settings.font_size - 17.0).abs() < f32::EPSILON);
            assert!(!after_flush.settings.explorer_open);
            assert!(!after_flush.settings.console_open);

            // 2. Agenda alteração final com debounce longo e solta o worker sem flush explícito:
            //    Drop deve descarregar e preservar o manifesto antes de encerrar.
            manifest.settings.font_size = 21.0;
            manifest.settings.auto_save_run = true;
            worker.schedule(manifest.clone()).unwrap();
        }

        let after_drop = store.load_workspace(&ws_id).unwrap();
        assert!((after_drop.settings.font_size - 21.0).abs() < f32::EPSILON);
        assert!(after_drop.settings.auto_save_run);
    }

    #[test]
    fn tree_worker_scans_in_background_and_drops_obsolete_generations() {
        let proj = temp_fixture("tree-worker-bg");
        fs::create_dir_all(proj.join(".gradle/caches")).unwrap();
        fs::write(proj.join(".gradle/caches/entry.bin"), b"0").unwrap();
        fs::create_dir_all(proj.join(".idea")).unwrap();
        fs::write(proj.join(".idea/misc.xml"), "<project/>").unwrap();
        fs::create_dir_all(proj.join("src/main/java")).unwrap();
        fs::write(proj.join("src/main/java/App.java"), "class App {}").unwrap();

        let notified = Arc::new(AtomicU64::new(0));
        let notified_clone = Arc::clone(&notified);
        let worker = WorkspaceTreeWorker::new(Arc::new(move || {
            notified_clone.fetch_add(1, Ordering::Relaxed);
        }));

        let reference = WorkspaceProjectRef {
            id: "proj".to_owned(),
            path: proj.clone(),
            label: Some("Projeto BG".to_owned()),
            jdk_home: None,
        };
        let gen1 = worker.submit(
            ProjectTreeFilter::default(),
            TreeScanJobKind::MountWorkspace {
                workspace_id: "ws-1".to_owned(),
                workspace_name: "WS 1".to_owned(),
                projects: vec![reference.clone()],
                prune_missing: false,
                show_refresh_notification: false,
                show_missing_notification: false,
            },
            None,
        );
        let gen2 = worker.submit(
            ProjectTreeFilter::default(),
            TreeScanJobKind::MountWorkspace {
                workspace_id: "ws-1".to_owned(),
                workspace_name: "WS 1".to_owned(),
                projects: vec![reference],
                prune_missing: false,
                show_refresh_notification: false,
                show_missing_notification: false,
            },
            None,
        );
        assert!(gen2 > gen1);

        let mut latest = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(resp) = worker.recv_timeout(Duration::from_millis(50))
                && resp.generation == gen2
            {
                latest = Some(resp);
                break;
            }
        }
        let resp = latest.expect("worker deve entregar resposta da geração mais recente");
        assert_eq!(resp.results.len(), 1);
        match &resp.results[0] {
            MountedProject::Loaded { root, .. } => {
                let names: Vec<&str> = root.children.iter().map(|c| c.name.as_str()).collect();
                assert!(names.contains(&"src"));
                assert!(!names.contains(&".gradle"));
                assert!(!names.contains(&".idea"));
            }
            MountedProject::Missing { reason, .. } => {
                panic!("projeto válido não deve vir como Missing: {reason}");
            }
        }
        assert!(notified.load(Ordering::Relaxed) >= 1);
    }
}

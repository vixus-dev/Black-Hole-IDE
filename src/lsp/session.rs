//! Estado de sessão ativa, handshake LSP e sincronização de documentos/workspace.

use super::jdtls_config::{
    LspWorkspaceConfig, WorkspaceLspSettingsSnapshot, normalize_uri_key, same_path_ci,
};
use super::protocol::{
    ClientInfo, CompletionItem, CompletionList, CompletionResponse, Diagnostic,
    DidChangeConfigurationParams, DidChangeWorkspaceFoldersParams, DidOpenTextDocumentParams,
    InitializeParams, InitializeResult, JsonRpcError, TextDocumentItem, WorkspaceFolder,
    WorkspaceFoldersChangeEvent,
};
use super::session_events::{build_client_capabilities, spawn_reap_process};
use super::spawner::{LspProcessHandle, LspSpawner};
use super::transport::LspTransport;
use crate::runtime::{WakeCallback, jvm_safe_path};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(1500);
const EXIT_GRACE_POLL_INTERVAL: Duration = Duration::from_millis(5);
const EXIT_GRACE_MAX_WAIT: Duration = Duration::from_millis(150);

/// Estado operacional visível do servidor Eclipse JDT LS na HUD.
#[derive(Clone, Debug, PartialEq)]
pub enum LspServerStatus {
    Installing {
        message: Option<String>,
        fraction: Option<f32>,
    },
    Initializing,
    Indexing {
        message: Option<String>,
        percentage: Option<u32>,
    },
    Ready,
    Unavailable {
        reason: String,
    },
}

impl LspServerStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Installing { .. } => "Instalando",
            Self::Initializing => "Inicializando",
            Self::Indexing { .. } => "Indexando",
            Self::Ready => "Pronto",
            Self::Unavailable { .. } => "Indisponível",
        }
    }
}

/// Eventos assíncronos emitidos pelo [`super::coordinator::LspCoordinator`] para consumo não bloqueante na UI/IDE.
#[derive(Clone, Debug, PartialEq)]
pub enum LspEvent {
    StatusChanged {
        generation: u64,
        status: LspServerStatus,
    },
    DiagnosticsPublished {
        uri: String,
        path: Option<PathBuf>,
        version: Option<i32>,
        diagnostics: Vec<Diagnostic>,
    },
    CompletionResult {
        request_id: u64,
        uri: String,
        result: Result<CompletionList, String>,
    },
    CompletionItemResolved {
        request_id: u64,
        result: Result<Box<CompletionItem>, String>,
    },
    ServerLog {
        message: String,
    },
}

/// Documento sincronizado via `textDocument/didOpen` / `didChange` / `didSave` / `didClose`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspOpenDocument {
    pub uri: String,
    pub language_id: String,
    pub version: i32,
    pub text: String,
}

pub(super) struct SessionSyncState {
    pub(super) initialized: bool,
    pub(super) synced_uris: HashSet<String>,
    pub(super) pending_snapshot: Option<WorkspaceLspSettingsSnapshot>,
}

impl SessionSyncState {
    pub(super) fn new() -> Self {
        Self {
            initialized: false,
            synced_uris: HashSet::new(),
            pending_snapshot: None,
        }
    }
}

pub(super) struct ActiveSession {
    pub(super) generation: u64,
    pub(super) workspace_id: String,
    pub(super) jdtls_home: PathBuf,
    pub(super) server_jdk_home: PathBuf,
    pub(super) max_heap_mb: u32,
    pub(super) initialized: AtomicBool,
    pub(super) terminated: AtomicBool,
    pub(super) transport: LspTransport,
    pub(super) process: Box<dyn LspProcessHandle>,
    pub(super) settings_snapshot: Arc<Mutex<WorkspaceLspSettingsSnapshot>>,
    pub(super) sync_state: Mutex<SessionSyncState>,
    pub(super) server_capabilities: Mutex<Option<InitializeResult>>,
    pub(super) in_flight_requests: Mutex<HashMap<u64, i64>>,
    pub(super) stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl ActiveSession {
    pub(super) fn is_compatible_with(&self, config: &LspWorkspaceConfig) -> bool {
        self.workspace_id == config.workspace_id
            && same_path_ci(
                &jvm_safe_path(&self.jdtls_home),
                &jvm_safe_path(&config.jdtls.home),
            )
            && same_path_ci(
                &jvm_safe_path(&self.server_jdk_home),
                &jvm_safe_path(&config.server_jdk.home),
            )
            && self.max_heap_mb == config.effective_max_heap_mb()
            && !self.transport.is_closed()
    }
}

pub(super) struct CoordinatorInner {
    pub(super) current_generation: u64,
    pub(super) status: LspServerStatus,
    pub(super) service_ready: bool,
    pub(super) active_progress_tokens: HashSet<String>,
    pub(super) last_config: Option<LspWorkspaceConfig>,
    pub(super) session: Option<Arc<ActiveSession>>,
    pub(super) open_docs: HashMap<String, LspOpenDocument>,
}

pub(super) struct CoordinatorShared {
    pub(super) spawner: Arc<dyn LspSpawner>,
    pub(super) waker: Option<WakeCallback>,
    pub(super) event_tx: mpsc::Sender<LspEvent>,
    pub(super) async_op_seq: AtomicU64,
    pub(super) inner: Mutex<CoordinatorInner>,
}

impl CoordinatorShared {
    pub(super) fn emit(&self, event: LspEvent) {
        let _ = self.event_tx.send(event);
        if let Some(wake) = &self.waker {
            wake();
        }
    }

    pub(super) fn update_status_for_generation(
        &self,
        generation: u64,
        new_status: LspServerStatus,
    ) {
        let changed = {
            let Ok(mut guard) = self.inner.lock() else {
                return;
            };
            let blocked_recovery = matches!(guard.status, LspServerStatus::Unavailable { .. })
                && !matches!(new_status, LspServerStatus::Unavailable { .. });
            if guard.current_generation != generation
                || guard.status == new_status
                || blocked_recovery
            {
                false
            } else {
                guard.status = new_status.clone();
                true
            }
        };
        if changed {
            self.emit(LspEvent::StatusChanged {
                generation,
                status: new_status,
            });
        }
    }
}

/// Encerra a sessão LSP seguindo o handshake `shutdown` (timeout 1.5s) -> `exit`
/// e garantindo `process.terminate()` ANTES de `close_writer()`/`shutdown()` para evitar deadlock.
pub(super) fn terminate_session(session: &ActiveSession) {
    if session.terminated.swap(true, Ordering::SeqCst) {
        return;
    }

    let mut shutdown_acked = false;
    if !session.transport.is_closed() {
        let (tx, rx) = mpsc::channel::<()>();
        if session
            .transport
            .send_request_async(
                "shutdown",
                None,
                Box::new(move |_| {
                    let _ = tx.send(());
                }),
            )
            .is_ok()
        {
            shutdown_acked = rx.recv_timeout(SHUTDOWN_TIMEOUT).is_ok();
        }

        if !session.transport.is_closed() {
            let _ = session.transport.send_notification("exit", None);
        }

        // Quando o servidor respondeu ao `shutdown`, concede breve janela para drenar `exit`.
        if shutdown_acked {
            let deadline = Instant::now() + EXIT_GRACE_MAX_WAIT;
            while !session.transport.is_closed() && Instant::now() < deadline {
                thread::sleep(EXIT_GRACE_POLL_INTERVAL);
            }
        }
    }

    // Termina o processo ANTES de fechar/juntar o writer/reader para desbloquear pipes cheios.
    session.process.terminate();
    session.transport.close_writer();
    session.transport.shutdown();
}

pub(super) fn send_initialize_request(
    session: &Arc<ActiveSession>,
    snapshot: &WorkspaceLspSettingsSnapshot,
    shared: Arc<CoordinatorShared>,
) -> Result<(), String> {
    let root_uri = snapshot.workspace_folders.first().map(|f| f.uri.clone());
    let params = InitializeParams {
        process_id: Some(std::process::id()),
        client_info: Some(ClientInfo {
            name: "Black Hole IDE".to_owned(),
            version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        }),
        root_uri,
        capabilities: build_client_capabilities(),
        initialization_options: Some(json!({
            "settings": snapshot.global_settings
        })),
        workspace_folders: Some(snapshot.workspace_folders.clone()),
    };
    let params_val = serde_json::to_value(params)
        .map_err(|err| format!("Erro ao serializar initialize: {err}"))?;

    let sess_weak = Arc::downgrade(session);
    let generation = session.generation;
    session.transport.send_request_async(
        "initialize",
        Some(params_val),
        Box::new(move |resp| match resp {
            Ok(val) => {
                let Some(sess) = sess_weak.upgrade() else {
                    return;
                };
                on_initialize_succeeded(&sess, generation, val, &shared);
            }
            Err(err) => {
                let sess_to_reap = shared.inner.lock().ok().and_then(|mut guard| {
                    if guard.current_generation == generation {
                        guard.session.take()
                    } else {
                        None
                    }
                });
                shared.update_status_for_generation(
                    generation,
                    LspServerStatus::Unavailable {
                        reason: format!("Falha ao inicializar Eclipse JDT LS: {}", err.message),
                    },
                );
                if let Some(sess) = sess_to_reap
                    && !sess.terminated.swap(true, Ordering::SeqCst)
                {
                    spawn_reap_process(sess);
                }
            }
        }),
    )?;
    Ok(())
}

fn on_initialize_succeeded(
    sess: &Arc<ActiveSession>,
    generation: u64,
    val: Value,
    shared: &CoordinatorShared,
) {
    let init_result = serde_json::from_value::<InitializeResult>(val).unwrap_or_default();
    if let Ok(mut caps) = sess.server_capabilities.lock() {
        *caps = Some(init_result);
    }

    if let Err(err) = sess
        .transport
        .send_notification("initialized", Some(json!({})))
    {
        shared
            .update_status_for_generation(generation, LspServerStatus::Unavailable { reason: err });
        return;
    }

    let status_to_emit = {
        let Ok(mut guard) = shared.inner.lock() else {
            return;
        };
        if guard.current_generation != generation
            || matches!(guard.status, LspServerStatus::Unavailable { .. })
        {
            return;
        }
        let Ok(mut sync_state) = sess.sync_state.lock() else {
            return;
        };

        // Serializa a transição `initialized = true` junto com `didOpen` e `pending_snapshot`
        // para impedir que `didChange`/`didSave`/`didClose` cheguem antes de `didOpen`.
        sync_state.initialized = true;
        sess.initialized.store(true, Ordering::SeqCst);

        let docs: Vec<LspOpenDocument> = guard.open_docs.values().cloned().collect();
        for doc in &docs {
            let _ = send_did_open_locked(sess, &mut sync_state, doc);
        }

        if let Some(pending_snap) = sync_state.pending_snapshot.take() {
            let _ = apply_incremental_workspace_update_locked(sess, pending_snap);
        }

        let next_status = if guard.service_ready && guard.active_progress_tokens.is_empty() {
            LspServerStatus::Ready
        } else {
            LspServerStatus::Indexing {
                message: Some("Importando e indexando projetos Java...".to_owned()),
                percentage: None,
            }
        };
        if guard.status != next_status {
            guard.status = next_status.clone();
            Some(next_status)
        } else {
            None
        }
    };

    if let Some(status) = status_to_emit {
        shared.emit(LspEvent::StatusChanged { generation, status });
    }
}

pub(super) fn send_did_open_locked(
    session: &ActiveSession,
    sync_state: &mut SessionSyncState,
    doc: &LspOpenDocument,
) -> Result<(), String> {
    if !sync_state.synced_uris.insert(doc.uri.clone()) {
        return Ok(());
    }
    let params = DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: doc.uri.clone(),
            language_id: doc.language_id.clone(),
            version: doc.version,
            text: doc.text.clone(),
        },
    };
    let val = match serde_json::to_value(params) {
        Ok(v) => v,
        Err(err) => {
            sync_state.synced_uris.remove(&doc.uri);
            return Err(format!("Erro ao serializar didOpen: {err}"));
        }
    };
    if let Err(err) = session
        .transport
        .send_notification("textDocument/didOpen", Some(val))
    {
        sync_state.synced_uris.remove(&doc.uri);
        return Err(err);
    }
    Ok(())
}

pub(super) fn apply_incremental_workspace_update_locked(
    session: &ActiveSession,
    new_snapshot: WorkspaceLspSettingsSnapshot,
) -> Result<(), String> {
    let (added, removed) = {
        let mut snap_guard = session
            .settings_snapshot
            .lock()
            .map_err(|_| "Snapshot de configuração LSP corrompido.".to_owned())?;
        let diff = diff_workspace_folders(
            &snap_guard.workspace_folders,
            &new_snapshot.workspace_folders,
        );
        *snap_guard = new_snapshot.clone();
        diff
    };

    if !session.transport.is_closed() {
        if !added.is_empty() || !removed.is_empty() {
            let folders_params = DidChangeWorkspaceFoldersParams {
                event: WorkspaceFoldersChangeEvent { added, removed },
            };
            let val = serde_json::to_value(folders_params)
                .map_err(|err| format!("Erro ao serializar didChangeWorkspaceFolders: {err}"))?;
            session
                .transport
                .send_notification("workspace/didChangeWorkspaceFolders", Some(val))?;
        }

        let cfg_params = DidChangeConfigurationParams {
            settings: new_snapshot.global_settings,
        };
        let cfg_val = serde_json::to_value(cfg_params)
            .map_err(|err| format!("Erro ao serializar didChangeConfiguration: {err}"))?;
        session
            .transport
            .send_notification("workspace/didChangeConfiguration", Some(cfg_val))?;
    }
    Ok(())
}

pub(super) fn parse_completion_response(
    resp: Result<Value, JsonRpcError>,
) -> Result<CompletionList, String> {
    let val = resp.map_err(|err| format!("Erro LSP ({}): {}", err.code, err.message))?;
    if val.is_null() {
        return Ok(CompletionList::default());
    }
    serde_json::from_value::<CompletionResponse>(val)
        .map(CompletionResponse::into_list)
        .map_err(|err| format!("Resposta inválida de textDocument/completion: {err}"))
}

pub(super) fn diff_workspace_folders(
    old_folders: &[WorkspaceFolder],
    new_folders: &[WorkspaceFolder],
) -> (Vec<WorkspaceFolder>, Vec<WorkspaceFolder>) {
    let old_keys: HashSet<String> = old_folders
        .iter()
        .map(|f| normalize_uri_key(&f.uri))
        .collect();
    let new_keys: HashSet<String> = new_folders
        .iter()
        .map(|f| normalize_uri_key(&f.uri))
        .collect();

    let added = new_folders
        .iter()
        .filter(|new_f| !old_keys.contains(&normalize_uri_key(&new_f.uri)))
        .cloned()
        .collect();
    let removed = old_folders
        .iter()
        .filter(|old_f| !new_keys.contains(&normalize_uri_key(&old_f.uri)))
        .cloned()
        .collect();
    (added, removed)
}

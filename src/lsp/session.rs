//! Estado de sessão ativa e despacho de mensagens recebidas do servidor Eclipse JDT LS.

use super::jdtls_config::{LspWorkspaceConfig, WorkspaceLspSettingsSnapshot};
use super::protocol::{
    ClientCapabilities, ClientInfo, CompletionClientCapabilities, CompletionItem,
    CompletionItemClientCapabilities, CompletionList, CompletionResolveSupport, CompletionResponse,
    ConfigurationParams, Diagnostic, DidOpenTextDocumentParams, InitializeParams, JsonRpcError,
    LanguageStatusParams, ProgressParams, PublishDiagnosticsClientCapabilities,
    PublishDiagnosticsParams, SynchronizationClientCapabilities, TextDocumentClientCapabilities,
    TextDocumentItem, WindowClientCapabilities, WorkspaceClientCapabilities, WorkspaceFolder,
};
use super::spawner::{LspProcessHandle, LspSpawner};
use super::transport::{LspTransport, TransportIncomingEvent};
use super::utf16::file_uri_to_path;
use crate::runtime::WakeCallback;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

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

pub(super) struct ActiveSession {
    pub(super) generation: u64,
    pub(super) workspace_id: String,
    pub(super) jdtls_home: PathBuf,
    pub(super) server_jdk_home: PathBuf,
    pub(super) max_heap_mb: u32,
    pub(super) initialized: AtomicBool,
    pub(super) transport: LspTransport,
    pub(super) process: Box<dyn LspProcessHandle>,
    pub(super) settings_snapshot: Arc<Mutex<WorkspaceLspSettingsSnapshot>>,
    pub(super) synced_uris: Mutex<HashSet<String>>,
}

pub(super) struct CoordinatorInner {
    pub(super) current_generation: u64,
    pub(super) status: LspServerStatus,
    pub(super) last_config: Option<LspWorkspaceConfig>,
    pub(super) session: Option<Arc<ActiveSession>>,
    pub(super) open_docs: HashMap<String, LspOpenDocument>,
}

pub(super) struct CoordinatorShared {
    pub(super) spawner: Arc<dyn LspSpawner>,
    pub(super) waker: Option<WakeCallback>,
    pub(super) event_tx: mpsc::Sender<LspEvent>,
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
            if guard.current_generation != generation || guard.status == new_status {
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

pub(super) fn terminate_session(session: &ActiveSession) {
    if !session.transport.is_closed() {
        let _ = session.transport.send_notification("exit", None);
    }
    session.transport.close_writer();
    session.process.terminate();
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
            Ok(_) => {
                let Some(sess) = sess_weak.upgrade() else {
                    return;
                };
                if let Err(err) = sess
                    .transport
                    .send_notification("initialized", Some(json!({})))
                {
                    shared.update_status_for_generation(
                        generation,
                        LspServerStatus::Unavailable { reason: err },
                    );
                    return;
                }
                sess.initialized.store(true, Ordering::SeqCst);
                shared.update_status_for_generation(
                    generation,
                    LspServerStatus::Indexing {
                        message: Some("Importando e indexando projetos Java...".to_owned()),
                        percentage: None,
                    },
                );
                flush_open_docs_to_session(&sess, &shared);
            }
            Err(err) => {
                shared.update_status_for_generation(
                    generation,
                    LspServerStatus::Unavailable {
                        reason: format!("Falha ao inicializar Eclipse JDT LS: {}", err.message),
                    },
                );
            }
        }),
    )?;
    Ok(())
}

pub(super) fn flush_open_docs_to_session(session: &ActiveSession, shared: &CoordinatorShared) {
    let docs: Vec<LspOpenDocument> = {
        let Ok(guard) = shared.inner.lock() else {
            return;
        };
        if guard.current_generation != session.generation {
            return;
        }
        guard.open_docs.values().cloned().collect()
    };

    for doc in docs {
        let _ = send_did_open(session, &doc);
    }
}

pub(super) fn send_did_open(session: &ActiveSession, doc: &LspOpenDocument) -> Result<(), String> {
    if let Ok(mut synced) = session.synced_uris.lock()
        && !synced.insert(doc.uri.clone())
    {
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
    let val =
        serde_json::to_value(params).map_err(|err| format!("Erro ao serializar didOpen: {err}"))?;
    session
        .transport
        .send_notification("textDocument/didOpen", Some(val))
}

pub(super) fn handle_transport_event(
    event: TransportIncomingEvent,
    generation: u64,
    shared: &CoordinatorShared,
    snapshot: &Mutex<WorkspaceLspSettingsSnapshot>,
    session_holder: &Mutex<Option<Arc<ActiveSession>>>,
) {
    match event {
        TransportIncomingEvent::ServerRequest { id, method, params } => {
            let result = handle_server_request(&method, params, snapshot);
            if let Ok(guard) = session_holder.lock()
                && let Some(sess) = guard.as_ref()
            {
                let _ = sess.transport.send_response(id, result);
            }
        }
        TransportIncomingEvent::Notification { method, params } => {
            handle_server_notification(&method, params, generation, shared);
        }
        TransportIncomingEvent::Closed { reason } => {
            let msg = reason.unwrap_or_else(|| {
                "Conexão com o servidor Eclipse JDT LS foi encerrada inesperadamente.".to_owned()
            });
            shared.update_status_for_generation(
                generation,
                LspServerStatus::Unavailable { reason: msg },
            );
        }
    }
}

fn handle_server_request(
    method: &str,
    params: Option<Value>,
    snapshot: &Mutex<WorkspaceLspSettingsSnapshot>,
) -> Result<Value, JsonRpcError> {
    match method {
        "workspace/configuration" => {
            let cfg_params: ConfigurationParams = params
                .map(serde_json::from_value)
                .transpose()
                .map_err(|err| JsonRpcError {
                    code: -32602,
                    message: format!("Parâmetros inválidos em workspace/configuration: {err}"),
                    data: None,
                })?
                .unwrap_or(ConfigurationParams { items: Vec::new() });
            let guard = snapshot.lock().map_err(|_| JsonRpcError {
                code: -32603,
                message: "Snapshot de configuração indisponível.".to_owned(),
                data: None,
            })?;
            let results: Vec<Value> = cfg_params
                .items
                .iter()
                .map(|item| {
                    guard.resolve_configuration_item(
                        item.scope_uri.as_deref(),
                        item.section.as_deref(),
                    )
                })
                .collect();
            Ok(Value::Array(results))
        }
        "workspace/workspaceFolders" => {
            let guard = snapshot.lock().map_err(|_| JsonRpcError {
                code: -32603,
                message: "Snapshot de configuração indisponível.".to_owned(),
                data: None,
            })?;
            serde_json::to_value(&guard.workspace_folders).map_err(|err| JsonRpcError {
                code: -32603,
                message: err.to_string(),
                data: None,
            })
        }
        "client/registerCapability" | "window/workDoneProgress/create" => Ok(Value::Null),
        _ => Err(JsonRpcError {
            code: -32601,
            message: format!("Método não implementado pelo cliente LSP: {method}"),
            data: None,
        }),
    }
}

fn handle_server_notification(
    method: &str,
    params: Option<Value>,
    generation: u64,
    shared: &CoordinatorShared,
) {
    match method {
        "textDocument/publishDiagnostics" => {
            if let Some(val) = params
                && let Ok(parsed) = serde_json::from_value::<PublishDiagnosticsParams>(val)
            {
                let path = file_uri_to_path(&parsed.uri);
                shared.emit(LspEvent::DiagnosticsPublished {
                    uri: parsed.uri,
                    path,
                    version: parsed.version,
                    diagnostics: parsed.diagnostics,
                });
            }
        }
        "language/status" => {
            if let Some(val) = params
                && let Ok(status_msg) = serde_json::from_value::<LanguageStatusParams>(val)
            {
                let next_status = match status_msg.status_type.as_str() {
                    "Started" | "ServiceReady" => LspServerStatus::Ready,
                    "Starting" => LspServerStatus::Indexing {
                        message: non_empty_string(&status_msg.message),
                        percentage: None,
                    },
                    "Error" => LspServerStatus::Unavailable {
                        reason: if status_msg.message.trim().is_empty() {
                            "Erro interno relatado pelo Eclipse JDT LS.".to_owned()
                        } else {
                            status_msg.message
                        },
                    },
                    _ => return,
                };
                shared.update_status_for_generation(generation, next_status);
            }
        }
        "$/progress" => {
            if let Some(val) = params
                && let Ok(prog) = serde_json::from_value::<ProgressParams>(val)
                && let Some(kind) = prog.value.get("kind").and_then(Value::as_str)
            {
                let message = prog
                    .value
                    .get("message")
                    .or_else(|| prog.value.get("title"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let percentage = prog
                    .value
                    .get("percentage")
                    .and_then(Value::as_u64)
                    .map(|p| p.min(100) as u32);
                match kind {
                    "begin" | "report" => {
                        shared.update_status_for_generation(
                            generation,
                            LspServerStatus::Indexing {
                                message,
                                percentage,
                            },
                        );
                    }
                    "end" => {
                        shared.update_status_for_generation(generation, LspServerStatus::Ready);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

pub(super) fn spawn_stderr_drain(
    stderr: Box<dyn Read + Send>,
    shared: Arc<CoordinatorShared>,
    generation: u64,
) {
    let _ = thread::Builder::new()
        .name("black-hole-lsp-stderr".to_owned())
        .spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                let active_gen = shared
                    .inner
                    .lock()
                    .map(|g| g.current_generation)
                    .unwrap_or(0);
                if active_gen != generation {
                    break;
                }
                if !line.trim().is_empty() {
                    shared.emit(LspEvent::ServerLog { message: line });
                }
            }
        });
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
    let added = new_folders
        .iter()
        .filter(|new_f| !old_folders.iter().any(|old_f| old_f.uri == new_f.uri))
        .cloned()
        .collect();
    let removed = old_folders
        .iter()
        .filter(|old_f| !new_folders.iter().any(|new_f| new_f.uri == old_f.uri))
        .cloned()
        .collect();
    (added, removed)
}

fn build_client_capabilities() -> ClientCapabilities {
    ClientCapabilities {
        workspace: Some(WorkspaceClientCapabilities {
            workspace_folders: Some(true),
            configuration: Some(true),
        }),
        text_document: Some(TextDocumentClientCapabilities {
            synchronization: Some(SynchronizationClientCapabilities {
                did_save: Some(true),
            }),
            completion: Some(CompletionClientCapabilities {
                completion_item: Some(CompletionItemClientCapabilities {
                    snippet_support: Some(true),
                    deprecated_support: Some(true),
                    documentation_format: Some(vec!["markdown".to_owned(), "plaintext".to_owned()]),
                    label_details_support: Some(true),
                    resolve_support: Some(CompletionResolveSupport {
                        properties: vec![
                            "documentation".to_owned(),
                            "detail".to_owned(),
                            "additionalTextEdits".to_owned(),
                        ],
                    }),
                }),
            }),
            publish_diagnostics: Some(PublishDiagnosticsClientCapabilities {
                related_information: Some(true),
                version_support: Some(true),
            }),
        }),
        window: Some(WindowClientCapabilities {
            work_done_progress: Some(true),
        }),
    }
}

fn non_empty_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

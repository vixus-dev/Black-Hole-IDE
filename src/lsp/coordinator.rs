//! Coordenador assíncrono de ciclo de vida do Eclipse JDT LS (1 processo multi-root por workspace).

use super::async_worker::{AsyncLifecycleWorker, LifecycleCommand};
use super::jdtls_config::LspWorkspaceConfig;
use super::lifecycle::{run_restart, run_start_or_update_workspace, run_stop_with_status};
use super::protocol::{
    CompletionContext, CompletionItem, CompletionParams, DidChangeTextDocumentParams,
    DidCloseTextDocumentParams, DidSaveTextDocumentParams, InitializeResult, LspPosition,
    TextDocumentContentChangeEvent, TextDocumentIdentifier, VersionedTextDocumentIdentifier,
};
use super::session::{
    ActiveSession, CoordinatorInner, CoordinatorShared, LspEvent, LspOpenDocument, LspServerStatus,
    parse_completion_response, send_did_open_locked,
};
use super::spawner::{LspSpawner, SystemJdtlsSpawner};
use crate::runtime::WakeCallback;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};

static NEXT_CALLER_REQ_ID: AtomicU64 = AtomicU64::new(1);

/// Coordenador único do ciclo de vida do Eclipse JDT LS por workspace.
pub struct LspCoordinator {
    shared: Arc<CoordinatorShared>,
    event_rx: Mutex<mpsc::Receiver<LspEvent>>,
    async_worker: Mutex<Option<AsyncLifecycleWorker>>,
}

impl LspCoordinator {
    /// Cria o coordenador usando o spawner padrão de processos do sistema operacional.
    pub fn new(waker: Option<WakeCallback>) -> Self {
        Self::with_spawner(Arc::new(SystemJdtlsSpawner), waker)
    }

    /// Cria o coordenador com spawner injetável (para testes unitários/integração em memória).
    pub fn with_spawner(spawner: Arc<dyn LspSpawner>, waker: Option<WakeCallback>) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        let initial_status = LspServerStatus::Unavailable {
            reason: "Servidor Eclipse JDT LS ainda não iniciado.".to_owned(),
        };
        let shared = Arc::new(CoordinatorShared {
            spawner,
            waker,
            event_tx,
            async_op_seq: AtomicU64::new(0),
            inner: Mutex::new(CoordinatorInner {
                current_generation: 0,
                status: initial_status,
                service_ready: false,
                active_progress_tokens: HashSet::new(),
                last_config: None,
                session: None,
                open_docs: HashMap::new(),
            }),
        });
        Self {
            shared,
            event_rx: Mutex::new(event_rx),
            async_worker: Mutex::new(None),
        }
    }

    pub fn status(&self) -> LspServerStatus {
        self.shared
            .inner
            .lock()
            .map(|g| g.status.clone())
            .unwrap_or_else(|_| LspServerStatus::Unavailable {
                reason: "Estado interno do LSP indisponível.".to_owned(),
            })
    }

    /// Retorna o [`InitializeResult`] negociado com o servidor ativo, quando disponível.
    pub fn server_capabilities(&self) -> Option<InitializeResult> {
        let session = self.shared.inner.lock().ok()?.session.clone()?;
        session.server_capabilities.lock().ok()?.clone()
    }

    /// Drena todos os eventos pendentes sem bloquear a thread chamadora.
    pub fn poll_events(&self) -> Vec<LspEvent> {
        let Ok(rx) = self.event_rx.lock() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            events.push(ev);
        }
        events
    }

    /// Atualiza o estado visível como `Instalando` enquanto o `ToolManager` baixa/extrai o JDT LS.
    pub fn set_installing_status(&self, message: Option<String>, fraction: Option<f32>) {
        self.bump_async_op_seq();
        run_stop_with_status(
            &self.shared,
            LspServerStatus::Installing { message, fraction },
        );
    }

    /// Define o estado explícito como `Indisponível` (ex.: ausência de JDK 21+ ou falha de download).
    pub fn set_unavailable(&self, reason: impl Into<String>) {
        self.bump_async_op_seq();
        run_stop_with_status(
            &self.shared,
            LspServerStatus::Unavailable {
                reason: reason.into(),
            },
        );
    }

    /// Inicia o servidor para o workspace ou atualiza pastas/configurações se já estiver compatível.
    pub fn start_or_update_workspace(&self, config: LspWorkspaceConfig) -> Result<(), String> {
        self.bump_async_op_seq();
        run_start_or_update_workspace(&self.shared, config)
    }

    /// Versão assíncrona não bloqueante de [`Self::start_or_update_workspace`] para uso pela UI.
    pub fn start_or_update_workspace_async(&self, config: LspWorkspaceConfig) {
        let seq = self.bump_async_op_seq();
        self.dispatch_async(LifecycleCommand::StartOrUpdate {
            seq,
            config: Box::new(config),
        });
    }

    /// Reinicia manualmente o servidor usando a última configuração de workspace conhecida.
    pub fn restart(&self) -> Result<(), String> {
        self.bump_async_op_seq();
        run_restart(&self.shared)
    }

    /// Versão assíncrona não bloqueante de [`Self::restart`] para uso pela UI.
    pub fn restart_async(&self) {
        let seq = self.bump_async_op_seq();
        self.dispatch_async(LifecycleCommand::Restart { seq });
    }

    /// Encerra imediatamente a sessão ativa e limpa recursos do processo filho.
    pub fn stop(&self) {
        self.bump_async_op_seq();
        run_stop_with_status(
            &self.shared,
            LspServerStatus::Unavailable {
                reason: "Servidor Eclipse JDT LS encerrado.".to_owned(),
            },
        );
    }

    /// Versão assíncrona não bloqueante de [`Self::stop`] para uso pela UI.
    pub fn stop_async(&self) {
        let seq = self.bump_async_op_seq();
        self.dispatch_async(LifecycleCommand::Stop { seq });
    }

    /// Registra e envia `textDocument/didOpen` para o servidor ativo.
    pub fn did_open(&self, doc: LspOpenDocument) -> Result<(), String> {
        let mut guard = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
        guard.open_docs.insert(doc.uri.clone(), doc.clone());

        let is_alive = !matches!(guard.status, LspServerStatus::Unavailable { .. });
        if is_alive
            && let Some(sess) = guard.session.as_ref()
            && !sess.transport.is_closed()
            && let Ok(mut sync_state) = sess.sync_state.lock()
            && sync_state.initialized
        {
            send_did_open_locked(sess, &mut sync_state, &doc)?;
        }
        Ok(())
    }

    /// Atualiza o buffer rastreado e envia `textDocument/didChange` apenas para documentos sincronizados.
    pub fn did_change(
        &self,
        uri: &str,
        version: i32,
        new_full_text: String,
        changes: Vec<TextDocumentContentChangeEvent>,
    ) -> Result<(), String> {
        let mut guard = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
        let Some(doc) = guard.open_docs.get_mut(uri) else {
            return Ok(());
        };
        doc.version = version;
        doc.text = new_full_text;

        let is_alive = !matches!(guard.status, LspServerStatus::Unavailable { .. });
        if is_alive
            && let Some(sess) = guard.session.as_ref()
            && !sess.transport.is_closed()
            && let Ok(sync_state) = sess.sync_state.lock()
            && sync_state.initialized
            && sync_state.synced_uris.contains(uri)
        {
            let params = DidChangeTextDocumentParams {
                text_document: VersionedTextDocumentIdentifier {
                    uri: uri.to_owned(),
                    version,
                },
                content_changes: changes,
            };
            let val = serde_json::to_value(params)
                .map_err(|err| format!("Erro ao serializar didChange: {err}"))?;
            sess.transport
                .send_notification("textDocument/didChange", Some(val))?;
        }
        Ok(())
    }

    /// Envia `textDocument/didSave` quando o documento está aberto e sincronizado na sessão ativa.
    pub fn did_save(&self, uri: &str, text: Option<String>) -> Result<(), String> {
        let mut guard = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
        let Some(doc) = guard.open_docs.get_mut(uri) else {
            return Ok(());
        };
        if let Some(saved_text) = &text {
            doc.text = saved_text.clone();
        }

        let is_alive = !matches!(guard.status, LspServerStatus::Unavailable { .. });
        if is_alive
            && let Some(sess) = guard.session.as_ref()
            && !sess.transport.is_closed()
            && let Ok(sync_state) = sess.sync_state.lock()
            && sync_state.initialized
            && sync_state.synced_uris.contains(uri)
        {
            let params = DidSaveTextDocumentParams {
                text_document: TextDocumentIdentifier {
                    uri: uri.to_owned(),
                },
                text,
            };
            let val = serde_json::to_value(params)
                .map_err(|err| format!("Erro ao serializar didSave: {err}"))?;
            sess.transport
                .send_notification("textDocument/didSave", Some(val))?;
        }
        Ok(())
    }

    /// Remove o documento do rastreamento e envia `textDocument/didClose` quando sincronizado.
    pub fn did_close(&self, uri: &str) -> Result<(), String> {
        let mut guard = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
        if guard.open_docs.remove(uri).is_none() {
            return Ok(());
        }

        let is_alive = !matches!(guard.status, LspServerStatus::Unavailable { .. });
        if is_alive
            && let Some(sess) = guard.session.as_ref()
            && !sess.transport.is_closed()
            && let Ok(mut sync_state) = sess.sync_state.lock()
            && sync_state.initialized
            && sync_state.synced_uris.contains(uri)
        {
            let params = DidCloseTextDocumentParams {
                text_document: TextDocumentIdentifier {
                    uri: uri.to_owned(),
                },
            };
            let val = serde_json::to_value(params)
                .map_err(|err| format!("Erro ao serializar didClose: {err}"))?;
            sess.transport
                .send_notification("textDocument/didClose", Some(val))?;
            sync_state.synced_uris.remove(uri);
        }
        Ok(())
    }

    /// Solicita `textDocument/completion` de forma assíncrona (resposta entregue via [`LspEvent::CompletionResult`]).
    pub fn request_completion(
        &self,
        uri: impl Into<String>,
        position: LspPosition,
        context: Option<CompletionContext>,
    ) -> Result<u64, String> {
        let uri = uri.into();
        let session = self.require_initialized_session()?;
        let request_id = NEXT_CALLER_REQ_ID.fetch_add(1, Ordering::Relaxed);
        let params = CompletionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            position,
            context,
        };
        let params_val = serde_json::to_value(params)
            .map_err(|err| format!("Erro ao serializar completion: {err}"))?;

        let shared = Arc::clone(&self.shared);
        let sess_weak = Arc::downgrade(&session);
        let done_flag = Arc::new(AtomicBool::new(false));
        let done_for_cb = Arc::clone(&done_flag);
        let uri_for_cb = uri;
        let jsonrpc_id = session.transport.send_request_async(
            "textDocument/completion",
            Some(params_val),
            Box::new(move |resp| {
                mark_request_finished(&sess_weak, &done_for_cb, request_id);
                let result = parse_completion_response(resp);
                shared.emit(LspEvent::CompletionResult {
                    request_id,
                    uri: uri_for_cb,
                    result,
                });
            }),
        )?;

        track_in_flight_request(&session, &done_flag, request_id, jsonrpc_id);
        Ok(request_id)
    }

    /// Solicita `completionItem/resolve` assíncrono para carregar Javadoc/assinatura completa.
    pub fn resolve_completion_item(&self, item: CompletionItem) -> Result<u64, String> {
        let session = self.require_initialized_session()?;
        let request_id = NEXT_CALLER_REQ_ID.fetch_add(1, Ordering::Relaxed);
        let params_val = serde_json::to_value(item)
            .map_err(|err| format!("Erro ao serializar completionItem/resolve: {err}"))?;

        let shared = Arc::clone(&self.shared);
        let sess_weak = Arc::downgrade(&session);
        let done_flag = Arc::new(AtomicBool::new(false));
        let done_for_cb = Arc::clone(&done_flag);
        let jsonrpc_id = session.transport.send_request_async(
            "completionItem/resolve",
            Some(params_val),
            Box::new(move |resp| {
                mark_request_finished(&sess_weak, &done_for_cb, request_id);
                let result = match resp {
                    Ok(val) => serde_json::from_value::<CompletionItem>(val)
                        .map(Box::new)
                        .map_err(|err| {
                            format!("Resposta inválida de completionItem/resolve: {err}")
                        }),
                    Err(err) => Err(format!("Erro LSP ({}): {}", err.code, err.message)),
                };
                shared.emit(LspEvent::CompletionItemResolved { request_id, result });
            }),
        )?;

        track_in_flight_request(&session, &done_flag, request_id, jsonrpc_id);
        Ok(request_id)
    }

    /// Cancela uma requisição assíncrona pendente enviando `$/cancelRequest` via notificação LSP.
    pub fn cancel_request(&self, request_id: u64) -> Result<(), String> {
        let session = {
            let guard = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
            guard.session.clone()
        };
        let Some(sess) = session else {
            return Ok(());
        };
        let jsonrpc_id = sess
            .in_flight_requests
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&request_id));
        let Some(id) = jsonrpc_id else {
            return Ok(());
        };
        if sess.transport.is_closed() {
            return Ok(());
        }
        sess.transport
            .send_notification("$/cancelRequest", Some(json!({ "id": id })))
    }

    fn require_initialized_session(&self) -> Result<Arc<ActiveSession>, String> {
        let guard = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
        if let LspServerStatus::Unavailable { reason } = &guard.status {
            return Err(format!("Servidor Eclipse JDT LS indisponível: {reason}"));
        }
        if matches!(guard.status, LspServerStatus::Installing { .. }) {
            return Err("Servidor Eclipse JDT LS está em instalação.".to_owned());
        }
        let Some(session) = guard.session.as_ref() else {
            return Err("Servidor Eclipse JDT LS indisponível no momento.".to_owned());
        };
        if session.transport.is_closed() {
            return Err("Conexão com o servidor Eclipse JDT LS está fechada.".to_owned());
        }
        if !session.initialized.load(Ordering::SeqCst) {
            return Err("Servidor Eclipse JDT LS ainda está inicializando.".to_owned());
        }
        Ok(Arc::clone(session))
    }

    fn bump_async_op_seq(&self) -> u64 {
        self.shared
            .async_op_seq
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1)
    }

    fn dispatch_async(&self, cmd: LifecycleCommand) {
        let Ok(mut worker_guard) = self.async_worker.lock() else {
            return;
        };
        if worker_guard.is_none() {
            match AsyncLifecycleWorker::spawn(Arc::clone(&self.shared)) {
                Ok(worker) => *worker_guard = Some(worker),
                Err(err) => {
                    drop(worker_guard);
                    self.shared.emit(LspEvent::ServerLog {
                        message: err.clone(),
                    });
                    run_stop_with_status(
                        &self.shared,
                        LspServerStatus::Unavailable { reason: err },
                    );
                    return;
                }
            }
        }
        if let Some(worker) = worker_guard.as_ref()
            && let Err(err) = worker.send(cmd)
        {
            *worker_guard = None;
            drop(worker_guard);
            self.shared.emit(LspEvent::ServerLog {
                message: err.clone(),
            });
            run_stop_with_status(&self.shared, LspServerStatus::Unavailable { reason: err });
        }
    }
}

impl Drop for LspCoordinator {
    fn drop(&mut self) {
        self.bump_async_op_seq();
        if let Ok(mut worker) = self.async_worker.lock() {
            *worker = None;
        }
        self.stop();
    }
}

fn track_in_flight_request(
    session: &ActiveSession,
    done_flag: &AtomicBool,
    request_id: u64,
    jsonrpc_id: i64,
) {
    if let Ok(mut map) = session.in_flight_requests.lock()
        && !done_flag.load(Ordering::SeqCst)
    {
        map.insert(request_id, jsonrpc_id);
    }
}

fn mark_request_finished(sess_weak: &Weak<ActiveSession>, done_flag: &AtomicBool, request_id: u64) {
    if let Some(sess) = sess_weak.upgrade()
        && let Ok(mut map) = sess.in_flight_requests.lock()
    {
        done_flag.store(true, Ordering::SeqCst);
        map.remove(&request_id);
    } else {
        done_flag.store(true, Ordering::SeqCst);
    }
}

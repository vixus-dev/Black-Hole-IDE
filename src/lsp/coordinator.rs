//! Coordenador assíncrono de ciclo de vida do Eclipse JDT LS (1 processo multi-root por workspace).

use super::jdtls_config::{
    LspWorkspaceConfig, WorkspaceLspSettingsSnapshot, build_jdtls_launch_spec,
    build_workspace_lsp_snapshot, ensure_isolated_jdtls_data_dir,
};
use super::protocol::{
    CompletionContext, CompletionItem, CompletionParams, DidChangeConfigurationParams,
    DidChangeTextDocumentParams, DidChangeWorkspaceFoldersParams, DidCloseTextDocumentParams,
    DidSaveTextDocumentParams, LspPosition, TextDocumentContentChangeEvent, TextDocumentIdentifier,
    VersionedTextDocumentIdentifier, WorkspaceFoldersChangeEvent,
};
use super::session::{
    ActiveSession, CoordinatorInner, CoordinatorShared, LspEvent, LspOpenDocument, LspServerStatus,
    diff_workspace_folders, handle_transport_event, parse_completion_response, send_did_open,
    send_initialize_request, spawn_stderr_drain, terminate_session,
};
use super::spawner::{LspSpawner, SystemJdtlsSpawner};
use super::transport::LspTransport;
use crate::runtime::WakeCallback;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};

static NEXT_SESSION_GEN: AtomicU64 = AtomicU64::new(1);
static NEXT_CALLER_REQ_ID: AtomicU64 = AtomicU64::new(1);

/// Coordenador único do ciclo de vida do Eclipse JDT LS por workspace.
pub struct LspCoordinator {
    shared: Arc<CoordinatorShared>,
    event_rx: Mutex<mpsc::Receiver<LspEvent>>,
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
            inner: Mutex::new(CoordinatorInner {
                current_generation: 0,
                status: initial_status,
                last_config: None,
                session: None,
                open_docs: HashMap::new(),
            }),
        });
        Self {
            shared,
            event_rx: Mutex::new(event_rx),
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
        self.stop_with_status(LspServerStatus::Installing { message, fraction });
    }

    /// Define o estado explícito como `Indisponível` (ex.: ausência de JDK 21+ ou falha de download).
    pub fn set_unavailable(&self, reason: impl Into<String>) {
        self.stop_with_status(LspServerStatus::Unavailable {
            reason: reason.into(),
        });
    }

    /// Inicia o servidor para o workspace ou atualiza pastas/configurações se já estiver compatível.
    pub fn start_or_update_workspace(&self, config: LspWorkspaceConfig) -> Result<(), String> {
        if config.projects.is_empty() {
            if let Ok(mut guard) = self.shared.inner.lock() {
                guard.last_config = Some(config);
            }
            self.stop_with_status(LspServerStatus::Unavailable {
                reason: "Nenhum projeto Java/Maven em disco no workspace ativo.".to_owned(),
            });
            return Ok(());
        }

        let snapshot = build_workspace_lsp_snapshot(&config)?;
        let existing_match = {
            let Ok(guard) = self.shared.inner.lock() else {
                return Err("Estado interno do coordenador LSP corrompido.".to_owned());
            };
            let is_alive = !matches!(guard.status, LspServerStatus::Unavailable { .. });
            guard
                .session
                .as_ref()
                .filter(|s| {
                    is_alive
                        && s.initialized.load(Ordering::SeqCst)
                        && s.workspace_id == config.workspace_id
                        && s.jdtls_home == config.jdtls.home
                        && s.server_jdk_home == config.server_jdk.home
                        && s.max_heap_mb == config.effective_max_heap_mb()
                        && !s.transport.is_closed()
                })
                .cloned()
        };

        if let Some(session) = existing_match {
            if let Ok(mut guard) = self.shared.inner.lock() {
                guard.last_config = Some(config);
            }
            self.apply_incremental_workspace_update(&session, snapshot)?;
            return Ok(());
        }

        self.start_fresh_session(config, snapshot)
    }

    /// Reinicia manualmente o servidor usando a última configuração de workspace conhecida.
    pub fn restart(&self) -> Result<(), String> {
        let last_config = self
            .shared
            .inner
            .lock()
            .ok()
            .and_then(|g| g.last_config.clone())
            .ok_or_else(|| {
                "Nenhuma configuração de workspace registrada para reiniciar.".to_owned()
            })?;

        if last_config.projects.is_empty() {
            self.stop_with_status(LspServerStatus::Unavailable {
                reason: "Nenhum projeto Java/Maven em disco no workspace ativo.".to_owned(),
            });
            return Ok(());
        }

        let snapshot = build_workspace_lsp_snapshot(&last_config)?;
        self.start_fresh_session(last_config, snapshot)
    }

    /// Encerra imediatamente a sessão ativa e limpa recursos do processo filho.
    pub fn stop(&self) {
        self.stop_with_status(LspServerStatus::Unavailable {
            reason: "Servidor Eclipse JDT LS encerrado.".to_owned(),
        });
    }

    /// Registra e envia `textDocument/didOpen` para o servidor ativo.
    pub fn did_open(&self, doc: LspOpenDocument) -> Result<(), String> {
        let session = {
            let mut guard = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
            guard.open_docs.insert(doc.uri.clone(), doc.clone());
            guard.session.clone()
        };

        if let Some(sess) = session
            && sess.initialized.load(Ordering::SeqCst)
            && !sess.transport.is_closed()
        {
            send_did_open(&sess, &doc)?;
        }
        Ok(())
    }

    /// Atualiza o buffer rastreado e envia `textDocument/didChange`.
    pub fn did_change(
        &self,
        uri: &str,
        version: i32,
        new_full_text: String,
        changes: Vec<TextDocumentContentChangeEvent>,
    ) -> Result<(), String> {
        let session = {
            let mut guard = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
            if let Some(doc) = guard.open_docs.get_mut(uri) {
                doc.version = version;
                doc.text = new_full_text;
            }
            guard.session.clone()
        };

        if let Some(sess) = session
            && sess.initialized.load(Ordering::SeqCst)
            && !sess.transport.is_closed()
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

    /// Envia `textDocument/didSave` quando o documento está aberto na sessão ativa.
    pub fn did_save(&self, uri: &str, text: Option<String>) -> Result<(), String> {
        let session = {
            let mut guard = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
            if let Some(saved_text) = &text
                && let Some(doc) = guard.open_docs.get_mut(uri)
            {
                doc.text = saved_text.clone();
            }
            guard.session.clone()
        };

        if let Some(sess) = session
            && sess.initialized.load(Ordering::SeqCst)
            && !sess.transport.is_closed()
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

    /// Remove o documento do rastreamento e envia `textDocument/didClose`.
    pub fn did_close(&self, uri: &str) -> Result<(), String> {
        let session = {
            let mut guard = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
            guard.open_docs.remove(uri);
            guard.session.clone()
        };

        if let Some(sess) = session
            && sess.initialized.load(Ordering::SeqCst)
            && !sess.transport.is_closed()
        {
            if let Ok(mut synced) = sess.synced_uris.lock() {
                synced.remove(uri);
            }
            let params = DidCloseTextDocumentParams {
                text_document: TextDocumentIdentifier {
                    uri: uri.to_owned(),
                },
            };
            let val = serde_json::to_value(params)
                .map_err(|err| format!("Erro ao serializar didClose: {err}"))?;
            sess.transport
                .send_notification("textDocument/didClose", Some(val))?;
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
        let uri_for_cb = uri;
        session.transport.send_request_async(
            "textDocument/completion",
            Some(params_val),
            Box::new(move |resp| {
                let result = parse_completion_response(resp);
                shared.emit(LspEvent::CompletionResult {
                    request_id,
                    uri: uri_for_cb,
                    result,
                });
            }),
        )?;

        Ok(request_id)
    }

    /// Solicita `completionItem/resolve` assíncrono para carregar Javadoc/assinatura completa.
    pub fn resolve_completion_item(&self, item: CompletionItem) -> Result<u64, String> {
        let session = self.require_initialized_session()?;
        let request_id = NEXT_CALLER_REQ_ID.fetch_add(1, Ordering::Relaxed);
        let params_val = serde_json::to_value(item)
            .map_err(|err| format!("Erro ao serializar completionItem/resolve: {err}"))?;

        let shared = Arc::clone(&self.shared);
        session.transport.send_request_async(
            "completionItem/resolve",
            Some(params_val),
            Box::new(move |resp| {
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

        Ok(request_id)
    }

    fn require_initialized_session(&self) -> Result<Arc<ActiveSession>, String> {
        let guard = self
            .shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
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

    fn stop_with_status(&self, status: LspServerStatus) {
        let (old_session, new_gen, changed) = {
            let Ok(mut guard) = self.shared.inner.lock() else {
                return;
            };
            let new_gen = NEXT_SESSION_GEN.fetch_add(1, Ordering::Relaxed);
            guard.current_generation = new_gen;
            let changed = guard.status != status;
            guard.status = status.clone();
            (guard.session.take(), new_gen, changed)
        };

        if let Some(sess) = old_session {
            terminate_session(&sess);
        }
        if changed {
            self.shared.emit(LspEvent::StatusChanged {
                generation: new_gen,
                status,
            });
        }
    }

    fn apply_incremental_workspace_update(
        &self,
        session: &Arc<ActiveSession>,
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

        if session.initialized.load(Ordering::SeqCst) && !session.transport.is_closed() {
            if !added.is_empty() || !removed.is_empty() {
                let folders_params = DidChangeWorkspaceFoldersParams {
                    event: WorkspaceFoldersChangeEvent { added, removed },
                };
                let val = serde_json::to_value(folders_params).map_err(|err| {
                    format!("Erro ao serializar didChangeWorkspaceFolders: {err}")
                })?;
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

    fn start_fresh_session(
        &self,
        config: LspWorkspaceConfig,
        snapshot: WorkspaceLspSettingsSnapshot,
    ) -> Result<(), String> {
        let data_dir =
            ensure_isolated_jdtls_data_dir(&config.resolved_data_root(), &config.workspace_id)?;
        let spec = build_jdtls_launch_spec(
            &config.jdtls,
            &config.server_jdk,
            &data_dir,
            config.effective_max_heap_mb(),
        );

        let generation = NEXT_SESSION_GEN.fetch_add(1, Ordering::Relaxed);
        let old_session = {
            let mut guard = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
            guard.current_generation = generation;
            guard.last_config = Some(config.clone());
            guard.status = LspServerStatus::Initializing;
            guard.session.take()
        };
        if let Some(old) = old_session {
            terminate_session(&old);
        }
        self.shared.emit(LspEvent::StatusChanged {
            generation,
            status: LspServerStatus::Initializing,
        });

        let spawned = match self.shared.spawner.spawn(&spec) {
            Ok(proc_io) => proc_io,
            Err(err) => {
                self.shared.update_status_for_generation(
                    generation,
                    LspServerStatus::Unavailable {
                        reason: err.clone(),
                    },
                );
                return Err(err);
            }
        };

        if let Some(stderr_stream) = spawned.stderr {
            spawn_stderr_drain(stderr_stream, Arc::clone(&self.shared), generation);
        }

        let settings_snapshot = Arc::new(Mutex::new(snapshot.clone()));
        let session_holder: Arc<Mutex<Option<Arc<ActiveSession>>>> = Arc::new(Mutex::new(None));

        let shared_for_events = Arc::clone(&self.shared);
        let snap_for_events = Arc::clone(&settings_snapshot);
        let holder_for_events = Arc::clone(&session_holder);
        let transport = LspTransport::start(
            spawned.stdout,
            spawned.stdin,
            Arc::new(move |ev| {
                handle_transport_event(
                    ev,
                    generation,
                    &shared_for_events,
                    &snap_for_events,
                    &holder_for_events,
                );
            }),
        );

        let max_heap_mb = config.effective_max_heap_mb();
        let session = Arc::new(ActiveSession {
            generation,
            workspace_id: config.workspace_id,
            jdtls_home: config.jdtls.home,
            server_jdk_home: config.server_jdk.home,
            max_heap_mb,
            initialized: AtomicBool::new(false),
            transport,
            process: spawned.handle,
            settings_snapshot,
            synced_uris: Mutex::new(HashSet::new()),
        });

        if let Ok(mut holder) = session_holder.lock() {
            *holder = Some(Arc::clone(&session));
        }

        {
            let mut guard = self
                .shared
                .inner
                .lock()
                .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
            if guard.current_generation != generation {
                drop(guard);
                terminate_session(&session);
                return Ok(());
            }
            guard.session = Some(Arc::clone(&session));
        }

        send_initialize_request(&session, &snapshot, Arc::clone(&self.shared))
    }
}

impl Drop for LspCoordinator {
    fn drop(&mut self) {
        self.stop();
    }
}

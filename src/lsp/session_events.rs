//! Despacho de requisições/notificações do servidor LSP, drenagem de `stderr` e capabilities.

use super::jdtls_config::WorkspaceLspSettingsSnapshot;
use super::protocol::{
    ClientCapabilities, CompletionClientCapabilities, CompletionItemClientCapabilities,
    CompletionResolveSupport, ConfigurationParams, JsonRpcError, LanguageStatusParams,
    ProgressParams, PublishDiagnosticsClientCapabilities, PublishDiagnosticsParams,
    SynchronizationClientCapabilities, TextDocumentClientCapabilities, WindowClientCapabilities,
    WorkspaceClientCapabilities,
};
use super::session::{ActiveSession, CoordinatorShared, LspEvent, LspServerStatus};
use super::transport::TransportIncomingEvent;
use super::utf16::file_uri_to_path;
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, Weak};
use std::thread;

const MAX_STDERR_LINE_BYTES: usize = 8 * 1024;
const STDERR_RING_CAPACITY: usize = 20;

pub(super) fn handle_transport_event(
    event: TransportIncomingEvent,
    generation: u64,
    shared: &CoordinatorShared,
    snapshot: &Mutex<WorkspaceLspSettingsSnapshot>,
    session_holder: &Mutex<Option<Weak<ActiveSession>>>,
    stderr_tail: &Mutex<VecDeque<String>>,
) {
    match event {
        TransportIncomingEvent::ServerRequest { id, method, params } => {
            let result = handle_server_request(&method, params, snapshot, shared);
            if let Ok(guard) = session_holder.lock()
                && let Some(sess) = guard.as_ref().and_then(Weak::upgrade)
            {
                let _ = sess.transport.send_response(id, result);
            }
        }
        TransportIncomingEvent::Notification { method, params } => {
            handle_server_notification(&method, params, generation, shared);
        }
        TransportIncomingEvent::Closed { reason } => {
            handle_transport_closed(reason, generation, shared, session_holder, stderr_tail);
        }
    }
}

fn handle_transport_closed(
    reason: Option<String>,
    generation: u64,
    shared: &CoordinatorShared,
    session_holder: &Mutex<Option<Weak<ActiveSession>>>,
    stderr_tail: &Mutex<VecDeque<String>>,
) {
    let base_msg = reason.unwrap_or_else(|| {
        "Conexão com o servidor Eclipse JDT LS foi encerrada inesperadamente.".to_owned()
    });
    let tail_lines: Vec<String> = stderr_tail
        .lock()
        .map(|q| q.iter().cloned().collect())
        .unwrap_or_default();
    let full_reason = if tail_lines.is_empty() {
        base_msg
    } else {
        format!(
            "{base_msg}\nÚltimas linhas de stderr do JDT LS:\n{}",
            tail_lines.join("\n")
        )
    };

    let sess_from_inner = shared.inner.lock().ok().and_then(|mut guard| {
        if guard.current_generation == generation {
            guard.session.take()
        } else {
            None
        }
    });
    let sess_to_reap = sess_from_inner.or_else(|| {
        session_holder
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().and_then(Weak::upgrade))
    });

    shared.update_status_for_generation(
        generation,
        LspServerStatus::Unavailable {
            reason: full_reason,
        },
    );

    if let Some(sess) = sess_to_reap
        && !sess.terminated.swap(true, Ordering::SeqCst)
    {
        spawn_reap_process(sess);
    }
}

pub(super) fn spawn_reap_process(session: Arc<ActiveSession>) {
    let fallback = Arc::clone(&session);
    let spawned = thread::Builder::new()
        .name("black-hole-lsp-reap".to_owned())
        .spawn(move || {
            session.process.terminate();
        });
    if spawned.is_err() {
        fallback.process.terminate();
    }
}

fn handle_server_request(
    method: &str,
    params: Option<Value>,
    snapshot: &Mutex<WorkspaceLspSettingsSnapshot>,
    shared: &CoordinatorShared,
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
        "window/showMessageRequest" => {
            if let Some(val) = params.as_ref()
                && let Some(msg) = val.get("message").and_then(Value::as_str)
                && !msg.trim().is_empty()
            {
                shared.emit(LspEvent::ServerLog {
                    message: format!("[JDT LS Prompt] {}", msg.trim()),
                });
            }
            Ok(Value::Null)
        }
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create" => Ok(Value::Null),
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
            handle_language_status_notification(params, generation, shared);
        }
        "$/progress" => {
            handle_progress_notification(params, generation, shared);
        }
        "window/showMessage" | "window/logMessage" => {
            if let Some(val) = params
                && let Some(msg) = val.get("message").and_then(Value::as_str)
                && !msg.trim().is_empty()
            {
                let level = match val.get("type").and_then(Value::as_u64) {
                    Some(1) => "ERROR",
                    Some(2) => "WARN",
                    Some(3) => "INFO",
                    Some(4) => "LOG",
                    _ => "MSG",
                };
                shared.emit(LspEvent::ServerLog {
                    message: format!("[JDT LS {level}] {}", msg.trim()),
                });
            }
        }
        _ => {}
    }
}

fn handle_language_status_notification(
    params: Option<Value>,
    generation: u64,
    shared: &CoordinatorShared,
) {
    let Some(val) = params else {
        return;
    };
    let Ok(status_msg) = serde_json::from_value::<LanguageStatusParams>(val) else {
        return;
    };

    match status_msg.status_type.as_str() {
        "Started" | "ServiceReady" => {
            let status_to_emit = {
                let Ok(mut guard) = shared.inner.lock() else {
                    return;
                };
                if guard.current_generation != generation
                    || matches!(guard.status, LspServerStatus::Unavailable { .. })
                {
                    return;
                }
                guard.service_ready = true;
                if guard.active_progress_tokens.is_empty() && guard.status != LspServerStatus::Ready
                {
                    guard.status = LspServerStatus::Ready;
                    Some(LspServerStatus::Ready)
                } else {
                    None
                }
            };
            if let Some(status) = status_to_emit {
                shared.emit(LspEvent::StatusChanged { generation, status });
            }
        }
        "Starting" => {
            let next_status = LspServerStatus::Indexing {
                message: non_empty_string(&status_msg.message),
                percentage: None,
            };
            shared.update_status_for_generation(generation, next_status);
        }
        "Error" => {
            let msg = non_empty_string(&status_msg.message)
                .unwrap_or_else(|| "Erro relatado pelo Eclipse JDT LS.".to_owned());
            shared.emit(LspEvent::ServerLog {
                message: format!("[JDT LS Error] {msg}"),
            });
        }
        _ => {}
    }
}

fn handle_progress_notification(
    params: Option<Value>,
    generation: u64,
    shared: &CoordinatorShared,
) {
    let Some(val) = params else {
        return;
    };
    let Ok(prog) = serde_json::from_value::<ProgressParams>(val) else {
        return;
    };
    let Some(kind) = prog.value.get("kind").and_then(Value::as_str) else {
        return;
    };

    let token_key = progress_token_key(&prog.token);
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

    let status_to_emit = {
        let Ok(mut guard) = shared.inner.lock() else {
            return;
        };
        if guard.current_generation != generation
            || matches!(guard.status, LspServerStatus::Unavailable { .. })
        {
            return;
        }
        match kind {
            "begin" | "report" => {
                guard.active_progress_tokens.insert(token_key);
                let next = LspServerStatus::Indexing {
                    message,
                    percentage,
                };
                if guard.status != next {
                    guard.status = next.clone();
                    Some(next)
                } else {
                    None
                }
            }
            "end" => {
                guard.active_progress_tokens.remove(&token_key);
                if guard.service_ready
                    && guard.active_progress_tokens.is_empty()
                    && guard.status != LspServerStatus::Ready
                {
                    guard.status = LspServerStatus::Ready;
                    Some(LspServerStatus::Ready)
                } else {
                    None
                }
            }
            _ => None,
        }
    };

    if let Some(status) = status_to_emit {
        shared.emit(LspEvent::StatusChanged { generation, status });
    }
}

pub(super) fn spawn_stderr_drain(
    stderr: Box<dyn Read + Send>,
    shared: Arc<CoordinatorShared>,
    generation: u64,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
) {
    let _ = thread::Builder::new()
        .name("black-hole-lsp-stderr".to_owned())
        .spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut buf = Vec::with_capacity(512);
            loop {
                match read_capped_line(&mut reader, &mut buf, MAX_STDERR_LINE_BYTES) {
                    Ok(true) => {
                        let decoded = String::from_utf8_lossy(&buf);
                        let trimmed = decoded.trim_end_matches(['\r', '\n']);
                        if trimmed.trim().is_empty() {
                            continue;
                        }
                        let line = trimmed.to_owned();
                        if let Ok(mut ring) = stderr_tail.lock() {
                            if ring.len() >= STDERR_RING_CAPACITY {
                                ring.pop_front();
                            }
                            ring.push_back(line.clone());
                        }
                        let active_gen = shared
                            .inner
                            .lock()
                            .map(|g| g.current_generation)
                            .unwrap_or(0);
                        if active_gen == generation {
                            shared.emit(LspEvent::ServerLog { message: line });
                        }
                    }
                    Ok(false) => break,
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
}

fn read_capped_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<bool> {
    buf.clear();
    let mut truncated = false;
    let read_bytes = {
        let mut limited = reader.take(max_bytes as u64);
        limited.read_until(b'\n', buf)?
    };
    if read_bytes == 0 {
        return Ok(false);
    }
    if !buf.ends_with(b"\n") && read_bytes == max_bytes {
        truncated = true;
        loop {
            let available = reader.fill_buf()?;
            if available.is_empty() {
                break;
            }
            if let Some(pos) = available.iter().position(|&b| b == b'\n') {
                reader.consume(pos + 1);
                break;
            }
            let len = available.len();
            reader.consume(len);
        }
    }
    if truncated {
        buf.extend_from_slice(b" [truncado]");
    }
    Ok(true)
}

pub(super) fn build_client_capabilities() -> ClientCapabilities {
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

fn progress_token_key(token: &Value) -> String {
    match token {
        Value::String(s) => format!("s:{s}"),
        Value::Number(n) => format!("n:{n}"),
        other => other.to_string(),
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

//! Transporte JSON-RPC 2.0 sobre `stdin`/`stdout` com framing `Content-Length` e despacho assíncrono.

use super::protocol::{
    IncomingJsonRpc, JsonRpcError, JsonRpcId, JsonRpcNotification, JsonRpcRequest, JsonRpcResponse,
    parse_incoming_jsonrpc,
};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

/// Limite máximo aceito para um único frame JSON-RPC (32 MiB).
pub const MAX_LSP_FRAME_BYTES: usize = 32 * 1024 * 1024;

/// Codifica um payload JSON no formato padrão LSP (`Content-Length: <n>\r\n\r\n<payload>`).
pub fn encode_lsp_frame(payload: &[u8]) -> Vec<u8> {
    let header = format!("Content-Length: {}\r\n\r\n", payload.len());
    let mut out = Vec::with_capacity(header.len() + payload.len());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(payload);
    out
}

/// Lê um único frame LSP de `reader`. Retorna `Ok(None)` em EOF limpo antes do próximo cabeçalho.
pub fn read_lsp_frame<R: BufRead>(reader: &mut R) -> Result<Option<Vec<u8>>, String> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();
    let mut saw_any_header = false;

    loop {
        line.clear();
        let read_bytes = reader
            .read_line(&mut line)
            .map_err(|err| format!("Erro de leitura no transporte LSP: {err}"))?;

        if read_bytes == 0 {
            if !saw_any_header {
                return Ok(None);
            }
            return Err("EOF inesperado dentro dos cabeçalhos LSP.".to_owned());
        }

        saw_any_header = true;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }

        if let Some((name, val)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("Content-Length")
        {
            let parsed = val.trim().parse::<usize>().map_err(|_| {
                format!(
                    "Valor Content-Length inválido no cabeçalho LSP: '{}'.",
                    val.trim()
                )
            })?;
            if parsed > MAX_LSP_FRAME_BYTES {
                return Err(format!(
                    "Frame LSP excede o limite de {MAX_LSP_FRAME_BYTES} bytes ({parsed})."
                ));
            }
            content_length = Some(parsed);
        }
    }

    let len = content_length
        .ok_or_else(|| "Cabeçalho LSP obrigatório 'Content-Length' ausente.".to_owned())?;
    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .map_err(|err| format!("EOF ou erro ao ler corpo LSP de {len} bytes: {err}"))?;
    Ok(Some(body))
}

/// Evento emitido pela thread leitora para mensagens iniciadas pelo servidor ou queda do transporte.
#[derive(Clone, Debug)]
pub enum TransportIncomingEvent {
    ServerRequest {
        id: JsonRpcId,
        method: String,
        params: Option<Value>,
    },
    Notification {
        method: String,
        params: Option<Value>,
    },
    Closed {
        reason: Option<String>,
    },
}

type PendingCallback = Box<dyn FnOnce(Result<Value, JsonRpcError>) + Send>;

struct PendingMap {
    next_id: AtomicI64,
    callbacks: Mutex<HashMap<i64, PendingCallback>>,
}

impl PendingMap {
    fn new() -> Self {
        Self {
            next_id: AtomicI64::new(1),
            callbacks: Mutex::new(HashMap::new()),
        }
    }

    fn allocate_and_insert(&self, cb: PendingCallback) -> Result<i64, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut guard = self
            .callbacks
            .lock()
            .map_err(|_| "Mapa de requisições LSP corrompido.".to_owned())?;
        guard.insert(id, cb);
        Ok(id)
    }

    fn remove(&self, id: i64) -> Option<PendingCallback> {
        self.callbacks
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(&id))
    }

    fn fail_all(&self, reason: &str) {
        let Ok(mut guard) = self.callbacks.lock() else {
            return;
        };
        let drained: Vec<(i64, PendingCallback)> = guard.drain().collect();
        drop(guard);

        for (_, cb) in drained {
            cb(Err(JsonRpcError {
                code: -32000,
                message: reason.to_owned(),
                data: None,
            }));
        }
    }
}

/// Canal bidirecional assíncrono JSON-RPC 2.0 com threads dedicadas de escrita e leitura.
pub struct LspTransport {
    outbound_tx: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    pending: Arc<PendingMap>,
    closed: Arc<AtomicBool>,
    writer_join: Mutex<Option<thread::JoinHandle<()>>>,
    reader_join: Mutex<Option<thread::JoinHandle<()>>>,
}

impl LspTransport {
    /// Inicia o transporte sobre streams `reader` (`stdout` do servidor) e `writer` (`stdin`).
    pub fn start<R, W>(
        reader: R,
        writer: W,
        on_event: Arc<dyn Fn(TransportIncomingEvent) + Send + Sync>,
    ) -> Self
    where
        R: Read + Send + 'static,
        W: Write + Send + 'static,
    {
        let (outbound_tx, outbound_rx) = mpsc::channel::<Vec<u8>>();
        let pending = Arc::new(PendingMap::new());
        let closed = Arc::new(AtomicBool::new(false));

        let writer_closed = Arc::clone(&closed);
        let writer_join = thread::Builder::new()
            .name("black-hole-lsp-writer".to_owned())
            .spawn(move || run_writer_loop(writer, outbound_rx, writer_closed))
            .ok();

        let reader_pending = Arc::clone(&pending);
        let reader_closed = Arc::clone(&closed);
        let reader_join = thread::Builder::new()
            .name("black-hole-lsp-reader".to_owned())
            .spawn(move || run_reader_loop(reader, reader_pending, reader_closed, on_event))
            .ok();

        Self {
            outbound_tx: Mutex::new(Some(outbound_tx)),
            pending,
            closed,
            writer_join: Mutex::new(writer_join),
            reader_join: Mutex::new(reader_join),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Envia uma requisição JSON-RPC 2.0 e registra `on_response` para despacho assíncrono.
    pub fn send_request_async(
        &self,
        method: impl Into<String>,
        params: Option<Value>,
        on_response: PendingCallback,
    ) -> Result<i64, String> {
        if self.is_closed() {
            return Err("Transporte LSP já está fechado.".to_owned());
        }

        let id = self.pending.allocate_and_insert(on_response)?;
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: JsonRpcId::Int(id),
            method: method.into(),
            params,
        };
        let payload = match serde_json::to_vec(&req) {
            Ok(bytes) => bytes,
            Err(err) => {
                let _ = self.pending.remove(id);
                return Err(format!("Falha ao serializar requisição LSP: {err}"));
            }
        };

        if let Err(err) = self.send_raw_payload(&payload) {
            let _ = self.pending.remove(id);
            return Err(err);
        }

        Ok(id)
    }

    /// Envia uma notificação JSON-RPC 2.0 (sem esperar resposta).
    pub fn send_notification(
        &self,
        method: impl Into<String>,
        params: Option<Value>,
    ) -> Result<(), String> {
        if self.is_closed() {
            return Err("Transporte LSP já está fechado.".to_owned());
        }
        let notif = JsonRpcNotification {
            jsonrpc: "2.0".to_owned(),
            method: method.into(),
            params,
        };
        let payload = serde_json::to_vec(&notif)
            .map_err(|err| format!("Falha ao serializar notificação LSP: {err}"))?;
        self.send_raw_payload(&payload)
    }

    /// Envia uma resposta a uma requisição iniciada pelo servidor (ex.: `workspace/configuration`).
    pub fn send_response(
        &self,
        id: JsonRpcId,
        result: Result<Value, JsonRpcError>,
    ) -> Result<(), String> {
        if self.is_closed() {
            return Err("Transporte LSP já está fechado.".to_owned());
        }
        let response = match result {
            Ok(val) => JsonRpcResponse {
                jsonrpc: "2.0".to_owned(),
                id,
                result: Some(val),
                error: None,
            },
            Err(err) => JsonRpcResponse {
                jsonrpc: "2.0".to_owned(),
                id,
                result: None,
                error: Some(err),
            },
        };
        let payload = serde_json::to_vec(&response)
            .map_err(|err| format!("Falha ao serializar resposta LSP: {err}"))?;
        self.send_raw_payload(&payload)
    }

    fn send_raw_payload(&self, payload: &[u8]) -> Result<(), String> {
        let frame = encode_lsp_frame(payload);
        let guard = self
            .outbound_tx
            .lock()
            .map_err(|_| "Canal de escrita LSP corrompido.".to_owned())?;
        let Some(tx) = guard.as_ref() else {
            return Err("Transporte LSP fechado.".to_owned());
        };
        tx.send(frame)
            .map_err(|_| "Thread de escrita LSP foi encerrada.".to_owned())
    }

    /// Fecha o canal de escrita (fechando `stdin` do processo filho) e aguarda o writer.
    pub fn close_writer(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.outbound_tx.lock() {
            *guard = None;
        }
        if let Ok(mut join) = self.writer_join.lock()
            && let Some(handle) = join.take()
            && handle.thread().id() != thread::current().id()
        {
            let _ = handle.join();
        }
    }

    /// Encerra completamente o transporte, falhando requisições pendentes e juntando threads.
    pub fn shutdown(&self) {
        self.close_writer();
        self.pending
            .fail_all("Transporte LSP encerrado antes da resposta do servidor.");
        if let Ok(mut join) = self.reader_join.lock()
            && let Some(handle) = join.take()
            && handle.thread().id() != thread::current().id()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for LspTransport {
    fn drop(&mut self) {
        self.close_writer();
        self.pending
            .fail_all("Transporte LSP descartado antes da resposta do servidor.");
    }
}

fn run_writer_loop<W: Write>(mut writer: W, rx: mpsc::Receiver<Vec<u8>>, closed: Arc<AtomicBool>) {
    while let Ok(frame) = rx.recv() {
        if writer.write_all(&frame).is_err() || writer.flush().is_err() {
            closed.store(true, Ordering::SeqCst);
            break;
        }
    }
    let _ = writer.flush();
    closed.store(true, Ordering::SeqCst);
}

fn run_reader_loop<R: Read>(
    reader: R,
    pending: Arc<PendingMap>,
    closed: Arc<AtomicBool>,
    on_event: Arc<dyn Fn(TransportIncomingEvent) + Send + Sync>,
) {
    let mut buf_reader = BufReader::new(reader);
    let mut close_reason: Option<String> = None;

    loop {
        match read_lsp_frame(&mut buf_reader) {
            Ok(Some(bytes)) => match parse_incoming_jsonrpc(&bytes) {
                Ok(IncomingJsonRpc::Response { id, result, error }) => {
                    if let JsonRpcId::Int(num_id) = id
                        && let Some(cb) = pending.remove(num_id)
                    {
                        if let Some(err) = error {
                            cb(Err(err));
                        } else {
                            cb(Ok(result.unwrap_or(Value::Null)));
                        }
                    }
                }
                Ok(IncomingJsonRpc::Request { id, method, params }) => {
                    on_event(TransportIncomingEvent::ServerRequest { id, method, params });
                }
                Ok(IncomingJsonRpc::Notification { method, params }) => {
                    on_event(TransportIncomingEvent::Notification { method, params });
                }
                Err(err) => {
                    close_reason = Some(err);
                    break;
                }
            },
            Ok(None) => {
                break;
            }
            Err(err) => {
                close_reason = Some(err);
                break;
            }
        }
    }

    closed.store(true, Ordering::SeqCst);
    pending.fail_all(
        close_reason
            .as_deref()
            .unwrap_or("Servidor LSP encerrou o fluxo de saída."),
    );
    on_event(TransportIncomingEvent::Closed {
        reason: close_reason,
    });
}

/// Método utilitário de `io::Error` para testes em memória quando necessário.
#[allow(dead_code)]
pub(super) fn _io_err(msg: &str) -> io::Error {
    io::Error::other(msg)
}

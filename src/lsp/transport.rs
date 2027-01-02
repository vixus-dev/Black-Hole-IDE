//! Transporte JSON-RPC 2.0 sobre `stdin`/`stdout` com framing `Content-Length` e despacho assíncrono.

use super::protocol::{
    CancelParams, IncomingJsonRpc, JsonRpcError, JsonRpcId, JsonRpcNotification, JsonRpcRequest,
    JsonRpcResponse, parse_incoming_jsonrpc,
};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

/// Limite máximo aceito para um único frame JSON-RPC (32 MiB).
pub const MAX_LSP_FRAME_BYTES: usize = 32 * 1024 * 1024;
/// Limite máximo aceito para uma única linha de cabeçalho LSP (8 KiB).
pub const MAX_LSP_HEADER_LINE_BYTES: usize = 8 * 1024;
/// Número máximo de cabeçalhos aceitos antes do corpo de um frame LSP.
pub const MAX_LSP_HEADER_COUNT: usize = 32;
/// Capacidade máxima da fila de saída para backpressure controlado.
const OUTBOUND_QUEUE_CAPACITY: usize = 512;
/// Capacidade inicial máxima pré-alocada ao ler o corpo de um frame (64 KiB).
const INITIAL_BODY_CAPACITY: usize = 64 * 1024;

/// Codifica um payload JSON no formato padrão LSP (`Content-Length: <n>\r\n\r\n<payload>`).
pub fn encode_lsp_frame(payload: &[u8]) -> Vec<u8> {
    let header = format!("Content-Length: {}\r\n\r\n", payload.len());
    let mut out = Vec::with_capacity(header.len() + payload.len());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(payload);
    out
}

fn read_bounded_header_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> Result<usize, String> {
    buf.clear();
    let max_read = (MAX_LSP_HEADER_LINE_BYTES + 1) as u64;
    let read_bytes = reader
        .by_ref()
        .take(max_read)
        .read_until(b'\n', buf)
        .map_err(|err| format!("Erro de leitura no transporte LSP: {err}"))?;
    if read_bytes > MAX_LSP_HEADER_LINE_BYTES {
        return Err(format!(
            "Linha de cabeçalho LSP excede o limite de {MAX_LSP_HEADER_LINE_BYTES} bytes."
        ));
    }
    Ok(read_bytes)
}

/// Lê um único frame LSP de `reader`. Retorna `Ok(None)` em EOF limpo antes do próximo cabeçalho.
pub fn read_lsp_frame<R: BufRead>(reader: &mut R) -> Result<Option<Vec<u8>>, String> {
    let mut content_length: Option<usize> = None;
    let mut header_buf = Vec::new();
    let mut saw_any_header = false;
    let mut header_count = 0usize;

    loop {
        let read_bytes = read_bounded_header_line(reader, &mut header_buf)?;
        if read_bytes == 0 {
            if !saw_any_header {
                return Ok(None);
            }
            return Err("EOF inesperado dentro dos cabeçalhos LSP.".to_owned());
        }

        saw_any_header = true;
        let line = std::str::from_utf8(&header_buf)
            .map_err(|err| format!("Cabeçalho LSP contém UTF-8 inválido: {err}"))?;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }

        header_count += 1;
        if header_count > MAX_LSP_HEADER_COUNT {
            return Err(format!(
                "Número de cabeçalhos LSP excede o limite de {MAX_LSP_HEADER_COUNT}."
            ));
        }

        if let Some((name, val)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("Content-Length")
        {
            let raw_len = val.trim();
            let parsed = if !raw_len.is_empty() && raw_len.bytes().all(|b| b.is_ascii_digit()) {
                raw_len.parse::<usize>().ok()
            } else {
                None
            }
            .ok_or_else(|| {
                format!("Valor Content-Length inválido no cabeçalho LSP: '{raw_len}'.")
            })?;
            if parsed > MAX_LSP_FRAME_BYTES {
                return Err(format!(
                    "Frame LSP excede o limite de {MAX_LSP_FRAME_BYTES} bytes ({parsed})."
                ));
            }
            if let Some(prev) = content_length
                && prev != parsed
            {
                return Err(format!(
                    "Cabeçalho 'Content-Length' duplicado com valores divergentes ({prev} vs {parsed})."
                ));
            }
            content_length = Some(parsed);
        }
    }

    let len = content_length
        .ok_or_else(|| "Cabeçalho LSP obrigatório 'Content-Length' ausente.".to_owned())?;
    let mut body = Vec::with_capacity(len.min(INITIAL_BODY_CAPACITY));
    reader
        .by_ref()
        .take(len as u64)
        .read_to_end(&mut body)
        .map_err(|err| format!("Erro ao ler corpo LSP de {len} bytes: {err}"))?;
    if body.len() != len {
        return Err(format!(
            "EOF prematuro ao ler corpo LSP: esperado {len} bytes, lido {} bytes.",
            body.len()
        ));
    }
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

struct PendingState {
    closed: bool,
    callbacks: HashMap<i64, PendingCallback>,
}

struct PendingMap {
    next_id: AtomicI64,
    state: Mutex<PendingState>,
}

impl PendingMap {
    fn new() -> Self {
        Self {
            next_id: AtomicI64::new(1),
            state: Mutex::new(PendingState {
                closed: false,
                callbacks: HashMap::new(),
            }),
        }
    }

    fn is_closed(&self) -> bool {
        self.state.lock().map(|g| g.closed).unwrap_or(true)
    }

    fn mark_closed(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.closed = true;
        }
    }

    fn allocate_and_insert(&self, cb: PendingCallback) -> Result<i64, String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "Mapa de requisições LSP corrompido.".to_owned())?;
        if guard.closed {
            return Err("Transporte LSP já está fechado.".to_owned());
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        guard.callbacks.insert(id, cb);
        Ok(id)
    }

    fn remove(&self, id: i64) -> Option<PendingCallback> {
        self.state
            .lock()
            .ok()
            .and_then(|mut guard| guard.callbacks.remove(&id))
    }

    fn fail_all_and_close(&self, reason: &str) {
        let drained: Vec<(i64, PendingCallback)> = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            guard.closed = true;
            guard.callbacks.drain().collect()
        };

        for (_, cb) in drained {
            cb(Err(JsonRpcError {
                code: -32000,
                message: reason.to_owned(),
                data: None,
            }));
        }
    }
}

fn emit_closed_once(
    pending: &PendingMap,
    closed_emitted: &AtomicBool,
    on_event: &(dyn Fn(TransportIncomingEvent) + Send + Sync),
    reason: Option<String>,
    default_pending_msg: &str,
) {
    pending.fail_all_and_close(reason.as_deref().unwrap_or(default_pending_msg));
    if !closed_emitted.swap(true, Ordering::SeqCst) {
        on_event(TransportIncomingEvent::Closed { reason });
    }
}

/// Canal bidirecional assíncrono JSON-RPC 2.0 com threads dedicadas de escrita e leitura.
pub struct LspTransport {
    outbound_tx: Mutex<Option<mpsc::SyncSender<Vec<u8>>>>,
    pending: Arc<PendingMap>,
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
        let (outbound_tx, outbound_rx) = mpsc::sync_channel::<Vec<u8>>(OUTBOUND_QUEUE_CAPACITY);
        let pending = Arc::new(PendingMap::new());
        let closed_emitted = Arc::new(AtomicBool::new(false));

        let writer_pending = Arc::clone(&pending);
        let writer_closed_emitted = Arc::clone(&closed_emitted);
        let writer_on_event = Arc::clone(&on_event);
        let writer_join = match thread::Builder::new()
            .name("black-hole-lsp-writer".to_owned())
            .spawn(move || {
                run_writer_loop(
                    writer,
                    outbound_rx,
                    writer_pending,
                    writer_closed_emitted,
                    writer_on_event,
                )
            }) {
            Ok(handle) => Some(handle),
            Err(err) => {
                drop(outbound_tx);
                emit_closed_once(
                    &pending,
                    &closed_emitted,
                    on_event.as_ref(),
                    Some(format!("Falha ao iniciar thread de escrita LSP: {err}")),
                    "Falha ao iniciar thread de escrita LSP.",
                );
                return Self {
                    outbound_tx: Mutex::new(None),
                    pending,
                    writer_join: Mutex::new(None),
                    reader_join: Mutex::new(None),
                };
            }
        };

        let reader_pending = Arc::clone(&pending);
        let reader_closed_emitted = Arc::clone(&closed_emitted);
        let reader_on_event = Arc::clone(&on_event);
        let reader_join = match thread::Builder::new()
            .name("black-hole-lsp-reader".to_owned())
            .spawn(move || {
                run_reader_loop(
                    reader,
                    reader_pending,
                    reader_closed_emitted,
                    reader_on_event,
                )
            }) {
            Ok(handle) => Some(handle),
            Err(err) => {
                drop(outbound_tx);
                emit_closed_once(
                    &pending,
                    &closed_emitted,
                    on_event.as_ref(),
                    Some(format!("Falha ao iniciar thread de leitura LSP: {err}")),
                    "Falha ao iniciar thread de leitura LSP.",
                );
                return Self {
                    outbound_tx: Mutex::new(None),
                    pending,
                    writer_join: Mutex::new(writer_join),
                    reader_join: Mutex::new(None),
                };
            }
        };

        Self {
            outbound_tx: Mutex::new(Some(outbound_tx)),
            pending,
            writer_join: Mutex::new(writer_join),
            reader_join: Mutex::new(reader_join),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.pending.is_closed()
    }

    /// Envia uma requisição JSON-RPC 2.0 e registra `on_response` para despacho assíncrono.
    pub fn send_request_async(
        &self,
        method: impl Into<String>,
        params: Option<Value>,
        on_response: PendingCallback,
    ) -> Result<i64, String> {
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

    /// Cancela uma requisição pendente removendo seu callback local e enviando `$/cancelRequest`.
    pub(super) fn cancel_request(&self, id: i64) {
        let _ = self.pending.remove(id);
        if let Ok(params) = serde_json::to_value(CancelParams {
            id: JsonRpcId::Int(id),
        }) {
            let _ = self.send_notification("$/cancelRequest", Some(params));
        }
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
        match tx.try_send(frame) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err(
                "Fila de saída LSP cheia (backpressure): servidor não está consumindo stdin."
                    .to_owned(),
            ),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                Err("Thread de escrita LSP foi encerrada.".to_owned())
            }
        }
    }

    /// Fecha o canal de escrita sem bloquear em `join()` das threads de I/O.
    pub(super) fn close_writer_nonblocking(&self) {
        self.pending.mark_closed();
        if let Ok(mut guard) = self.outbound_tx.lock() {
            *guard = None;
        }
    }

    /// Fecha o canal de escrita (fechando `stdin` do processo filho) e aguarda o writer.
    pub fn close_writer(&self) {
        self.close_writer_nonblocking();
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
            .fail_all_and_close("Transporte LSP encerrado antes da resposta do servidor.");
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
        self.close_writer_nonblocking();
        self.pending
            .fail_all_and_close("Transporte LSP descartado antes da resposta do servidor.");
    }
}

fn run_writer_loop<W: Write>(
    mut writer: W,
    rx: mpsc::Receiver<Vec<u8>>,
    pending: Arc<PendingMap>,
    closed_emitted: Arc<AtomicBool>,
    on_event: Arc<dyn Fn(TransportIncomingEvent) + Send + Sync>,
) {
    let mut write_error: Option<String> = None;
    while let Ok(frame) = rx.recv() {
        if let Err(err) = writer.write_all(&frame).and_then(|()| writer.flush()) {
            write_error = Some(format!("Erro de escrita no transporte LSP: {err}"));
            break;
        }
    }
    drop(rx);
    if let Some(err_msg) = write_error {
        emit_closed_once(
            &pending,
            &closed_emitted,
            on_event.as_ref(),
            Some(err_msg),
            "Erro de escrita no transporte LSP.",
        );
    } else {
        let _ = writer.flush();
        pending.mark_closed();
    }
}

fn run_reader_loop<R: Read>(
    reader: R,
    pending: Arc<PendingMap>,
    closed_emitted: Arc<AtomicBool>,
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
                Ok(IncomingJsonRpc::ProtocolError { .. }) | Err(_) => {
                    // O framing `Content-Length` permaneceu sincronizado; mantém a sessão ativa.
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

    emit_closed_once(
        &pending,
        &closed_emitted,
        on_event.as_ref(),
        close_reason,
        "Servidor LSP encerrou o fluxo de saída.",
    );
}

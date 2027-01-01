use super::*;
use crate::lsp::protocol::{
    COMPLETION_ITEM_TAG_DEPRECATED, CancelParams, CodeDescription, CompletionTextEdit,
    DIAGNOSTIC_TAG_DEPRECATED, DIAGNOSTIC_TAG_UNNECESSARY, DiagnosticRelatedInformation,
    INSERT_TEXT_FORMAT_PLAIN_TEXT, INSERT_TEXT_FORMAT_SNIPPET, InsertReplaceEdit, LogMessageParams,
    LspLocation, ShowMessageParams,
};
use crate::lsp::transport::{MAX_LSP_HEADER_COUNT, MAX_LSP_HEADER_LINE_BYTES};
use serde_json::json;
use std::io::{self, BufReader};
use std::sync::mpsc;

#[test]
fn content_length_framing_parses_headers_and_rejects_invalid_frames() {
    let payload = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    let mut stream = Vec::new();
    stream.extend_from_slice(
        format!(
            "content-type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: {}\r\n\r\n",
            payload.len()
        )
        .as_bytes(),
    );
    stream.extend_from_slice(payload);

    let mut reader = BufReader::new(stream.as_slice());
    let first = read_lsp_frame(&mut reader).unwrap().unwrap();
    assert_eq!(first, payload);
    assert!(read_lsp_frame(&mut reader).unwrap().is_none());

    // Frame sem Content-Length deve retornar erro explícito
    let bad_header = b"Content-Type: application/json\r\n\r\n{}";
    let mut bad_reader = BufReader::new(bad_header.as_slice());
    assert!(read_lsp_frame(&mut bad_reader).is_err());

    // Frame acima do teto máximo deve ser rejeitado antes de alocar buffer
    let huge = format!("Content-Length: {}\r\n\r\n", MAX_LSP_FRAME_BYTES + 1);
    let mut huge_reader = BufReader::new(huge.as_bytes());
    assert!(read_lsp_frame(&mut huge_reader).is_err());
}

#[test]
fn read_lsp_frame_rejects_divergent_content_length_giant_header_excess_headers_and_short_body() {
    // Content-Length duplicado com valores divergentes
    let divergent = b"Content-Length: 2\r\nContent-Length: 4\r\n\r\n{}";
    let mut reader = BufReader::new(divergent.as_slice());
    assert!(read_lsp_frame(&mut reader).is_err());

    // Content-Length duplicado com valor idêntico continua válido
    let identical = b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}";
    let mut identical_reader = BufReader::new(identical.as_slice());
    assert_eq!(
        read_lsp_frame(&mut identical_reader).unwrap().unwrap(),
        b"{}"
    );

    // Linha de cabeçalho gigante (> 8 KiB) sem quebra de linha
    let giant = vec![b'A'; MAX_LSP_HEADER_LINE_BYTES + 64];
    let mut giant_reader = BufReader::new(giant.as_slice());
    assert!(read_lsp_frame(&mut giant_reader).is_err());

    // Número de cabeçalhos acima do limite
    let mut many_headers = String::new();
    for i in 0..=MAX_LSP_HEADER_COUNT {
        many_headers.push_str(&format!("X-Extra-{i}: value\r\n"));
    }
    many_headers.push_str("Content-Length: 2\r\n\r\n{}");
    let mut many_reader = BufReader::new(many_headers.as_bytes());
    assert!(read_lsp_frame(&mut many_reader).is_err());

    // EOF prematuro em Content-Length grande sem pré-alocar o tamanho inteiro
    let truncated = b"Content-Length: 16777216\r\n\r\nabc";
    let mut trunc_reader = BufReader::new(truncated.as_slice());
    assert!(read_lsp_frame(&mut trunc_reader).is_err());
}

#[test]
fn protocol_completion_trigger_kind_and_context_serialize_as_lsp_numbers() {
    assert_eq!(
        serde_json::to_value(CompletionTriggerKind::Invoked).unwrap(),
        json!(1)
    );
    assert_eq!(
        serde_json::to_value(CompletionTriggerKind::TriggerCharacter).unwrap(),
        json!(2)
    );
    assert_eq!(
        serde_json::to_value(CompletionTriggerKind::TriggerForIncompleteCompletions).unwrap(),
        json!(3)
    );

    assert_eq!(
        serde_json::from_value::<CompletionTriggerKind>(json!(1)).unwrap(),
        CompletionTriggerKind::Invoked
    );
    assert_eq!(
        serde_json::from_value::<CompletionTriggerKind>(json!(2)).unwrap(),
        CompletionTriggerKind::TriggerCharacter
    );
    assert_eq!(
        serde_json::from_value::<CompletionTriggerKind>(json!(3)).unwrap(),
        CompletionTriggerKind::TriggerForIncompleteCompletions
    );
    assert!(serde_json::from_value::<CompletionTriggerKind>(json!("Invoked")).is_err());
    assert!(serde_json::from_value::<CompletionTriggerKind>(json!(0)).is_err());
    assert!(serde_json::from_value::<CompletionTriggerKind>(json!(4)).is_err());

    let ctx = CompletionContext::from_kind(
        CompletionTriggerKind::TriggerCharacter,
        Some(".".to_owned()),
    );
    assert_eq!(ctx.trigger_kind, 2);
    assert_eq!(
        serde_json::to_value(&ctx).unwrap(),
        json!({ "triggerKind": 2, "triggerCharacter": "." })
    );
}

#[test]
fn protocol_completion_item_supports_insert_replace_edit_tags_and_is_deprecated() {
    assert_eq!(INSERT_TEXT_FORMAT_PLAIN_TEXT, 1);
    assert_eq!(INSERT_TEXT_FORMAT_SNIPPET, 2);
    assert_eq!(DIAGNOSTIC_TAG_UNNECESSARY, 1);
    assert_eq!(DIAGNOSTIC_TAG_DEPRECATED, 2);

    let item: CompletionItem = serde_json::from_value(json!({
        "label": "println",
        "kind": 2,
        "tags": [COMPLETION_ITEM_TAG_DEPRECATED],
        "preselect": true,
        "insertTextFormat": INSERT_TEXT_FORMAT_SNIPPET,
        "insertTextMode": 2,
        "commitCharacters": ["(", ";"],
        "command": { "title": "Trigger", "command": "java.completion.onDidSelect" },
        "textEdit": {
            "newText": "println($1)",
            "insert": {
                "start": { "line": 1, "character": 4 },
                "end": { "line": 1, "character": 6 }
            },
            "replace": {
                "start": { "line": 1, "character": 4 },
                "end": { "line": 1, "character": 10 }
            }
        }
    }))
    .unwrap();

    assert!(item.is_deprecated());
    assert_eq!(item.preselect, Some(true));
    assert_eq!(item.insert_text_mode, Some(2));
    assert_eq!(
        item.commit_characters.as_deref(),
        Some(&["(".to_owned(), ";".to_owned()][..])
    );
    assert!(item.command.is_some());

    let edit = item.text_edit.as_ref().unwrap();
    assert!(edit.as_text_edit().is_none());
    let ir = edit.as_insert_replace().unwrap();
    assert_eq!(
        ir,
        &InsertReplaceEdit {
            new_text: "println($1)".to_owned(),
            insert: LspRange {
                start: LspPosition {
                    line: 1,
                    character: 4
                },
                end: LspPosition {
                    line: 1,
                    character: 6
                },
            },
            replace: LspRange {
                start: LspPosition {
                    line: 1,
                    character: 4
                },
                end: LspPosition {
                    line: 1,
                    character: 10
                },
            },
        }
    );
    assert_eq!(edit.to_replace_text_edit().range, ir.replace);

    let regular: CompletionItem = serde_json::from_value(json!({
        "label": "size",
        "deprecated": true,
        "textEdit": {
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 0, "character": 2 }
            },
            "newText": "size()"
        }
    }))
    .unwrap();
    assert!(regular.is_deprecated());
    assert!(matches!(
        regular.text_edit,
        Some(CompletionTextEdit::TextEdit(_))
    ));
    assert_eq!(
        regular
            .text_edit
            .as_ref()
            .unwrap()
            .as_text_edit()
            .unwrap()
            .new_text,
        "size()"
    );

    let clean = CompletionItem {
        label: "fresh".to_owned(),
        ..Default::default()
    };
    assert!(!clean.is_deprecated());
}

#[test]
fn protocol_handles_null_language_status_process_id_null_diagnostics_and_rpc_edge_cases() {
    let status_null: LanguageStatusParams =
        serde_json::from_value(json!({ "type": "Started", "message": null })).unwrap();
    assert_eq!(status_null.status_type, "Started");
    assert!(status_null.message.is_empty());

    let status_missing: LanguageStatusParams =
        serde_json::from_value(json!({ "type": "ServiceReady" })).unwrap();
    assert!(status_missing.message.is_empty());

    let init = InitializeParams {
        process_id: None,
        client_info: None,
        root_uri: None,
        capabilities: ClientCapabilities::default(),
        initialization_options: None,
        workspace_folders: None,
    };
    let init_val = serde_json::to_value(&init).unwrap();
    let init_obj = init_val.as_object().unwrap();
    assert!(init_obj.contains_key("processId"));
    assert!(init_obj.get("processId").unwrap().is_null());

    let diag: Diagnostic = serde_json::from_value(json!({
        "range": {
            "start": { "line": 2, "character": 0 },
            "end": { "line": 2, "character": 8 }
        },
        "severity": 2,
        "code": "UNUSED_IMPORT",
        "codeDescription": { "href": "https://example.invalid/unused" },
        "source": "Java",
        "message": "Import não utilizado",
        "tags": [DIAGNOSTIC_TAG_UNNECESSARY],
        "relatedInformation": [{
            "location": {
                "uri": "file:///C:/Proj/Main.java",
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 5 }
                }
            },
            "message": "Declarado aqui"
        }],
        "data": { "quickFix": true }
    }))
    .unwrap();
    assert_eq!(diag.severity_kind(), DiagnosticSeverity::Warning);
    assert_eq!(
        diag.code_description,
        Some(CodeDescription {
            href: "https://example.invalid/unused".to_owned()
        })
    );
    assert_eq!(diag.tags, Some(vec![DIAGNOSTIC_TAG_UNNECESSARY]));
    assert_eq!(
        diag.related_information,
        Some(vec![DiagnosticRelatedInformation {
            location: LspLocation {
                uri: "file:///C:/Proj/Main.java".to_owned(),
                range: LspRange {
                    start: LspPosition {
                        line: 0,
                        character: 0
                    },
                    end: LspPosition {
                        line: 0,
                        character: 5
                    },
                },
            },
            message: "Declarado aqui".to_owned(),
        }])
    );
    assert_eq!(diag.data, Some(json!({ "quickFix": true })));

    let show: ShowMessageParams =
        serde_json::from_value(json!({ "type": 1, "message": null })).unwrap();
    assert_eq!(show.message_type, 1);
    assert!(show.message.is_empty());

    let log: LogMessageParams =
        serde_json::from_value(json!({ "type": 3, "message": "info" })).unwrap();
    assert_eq!(log.message, "info");

    let cancel = CancelParams {
        id: JsonRpcId::Int(77),
    };
    assert_eq!(serde_json::to_value(&cancel).unwrap(), json!({ "id": 77 }));

    // Requisição servidor->cliente com id string
    let str_req = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": "uuid-req-1",
        "method": "client/registerCapability",
        "params": { "registrations": [] }
    }))
    .unwrap();
    assert!(matches!(
        parse_incoming_jsonrpc(&str_req).unwrap(),
        IncomingJsonRpc::Request {
            id: JsonRpcId::Str(ref s),
            ref method,
            ..
        } if s == "uuid-req-1" && method == "client/registerCapability"
    ));

    // Erro JSON-RPC com "id": null (-32700 / -32600)
    let null_err = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": null,
        "error": { "code": -32700, "message": "Parse error" }
    }))
    .unwrap();
    assert!(matches!(
        parse_incoming_jsonrpc(&null_err).unwrap(),
        IncomingJsonRpc::ProtocolError { ref error } if error.code == -32700
    ));
}

#[test]
fn transport_dispatches_interleaved_requests_notifications_and_server_calls() {
    let (client_to_server_tx, mut client_to_server_rx) = memory_pipe();
    let (mut server_to_client_tx, server_to_client_rx) = memory_pipe();

    let (incoming_tx, incoming_rx) = mpsc::channel::<TransportIncomingEvent>();
    let transport = LspTransport::start(
        server_to_client_rx,
        client_to_server_tx,
        Arc::new(move |ev| {
            let _ = incoming_tx.send(ev);
        }),
    );

    // Servidor simulado responde fora de ordem, intercala notificação e faz requisição cliente<-servidor
    let server_thread = thread::spawn(move || {
        let mut reader = BufReader::new(&mut client_to_server_rx);
        let req1 = parse_incoming_jsonrpc(&read_lsp_frame(&mut reader).unwrap().unwrap()).unwrap();
        let req2 = parse_incoming_jsonrpc(&read_lsp_frame(&mut reader).unwrap().unwrap()).unwrap();

        let id1 = match req1 {
            IncomingJsonRpc::Request { id, .. } => id,
            other => panic!("esperado Request 1, obtido {other:?}"),
        };
        let id2 = match req2 {
            IncomingJsonRpc::Request { id, .. } => id,
            other => panic!("esperado Request 2, obtido {other:?}"),
        };

        // 1. Notificação intercalada
        let notif = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "method": "language/status",
            "params": { "type": "Started", "message": "Ready" }
        }))
        .unwrap();
        server_to_client_tx
            .write_all(&encode_lsp_frame(&notif))
            .unwrap();

        // 2. Resposta da requisição 2 antes da 1
        let resp2 = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": id2,
            "result": { "ok": 2 }
        }))
        .unwrap();
        server_to_client_tx
            .write_all(&encode_lsp_frame(&resp2))
            .unwrap();

        // 3. Requisição servidor -> cliente com id string
        let srv_req = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": "cfg-99",
            "method": "workspace/configuration",
            "params": { "items": [] }
        }))
        .unwrap();
        server_to_client_tx
            .write_all(&encode_lsp_frame(&srv_req))
            .unwrap();

        // 4. Resposta da requisição 1
        let resp1 = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": id1,
            "result": { "ok": 1 }
        }))
        .unwrap();
        server_to_client_tx
            .write_all(&encode_lsp_frame(&resp1))
            .unwrap();
        server_to_client_tx.flush().unwrap();

        // Aguarda cliente responder à requisição string "cfg-99" antes de fechar
        let resp_srv =
            parse_incoming_jsonrpc(&read_lsp_frame(&mut reader).unwrap().unwrap()).unwrap();
        assert!(matches!(
            resp_srv,
            IncomingJsonRpc::Response {
                id: JsonRpcId::Str(ref s),
                ..
            } if s == "cfg-99"
        ));
    });

    let (r1_tx, r1_rx) = mpsc::channel();
    let (r2_tx, r2_rx) = mpsc::channel();

    transport
        .send_request_async(
            "textDocument/completion",
            Some(json!({"step": 1})),
            Box::new(move |res| {
                let _ = r1_tx.send(res);
            }),
        )
        .unwrap();
    transport
        .send_request_async(
            "completionItem/resolve",
            Some(json!({"step": 2})),
            Box::new(move |res| {
                let _ = r2_tx.send(res);
            }),
        )
        .unwrap();

    assert_eq!(
        r2_rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap(),
        json!({"ok": 2})
    );
    assert_eq!(
        r1_rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap(),
        json!({"ok": 1})
    );

    let ev1 = incoming_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(
        ev1,
        TransportIncomingEvent::Notification { method, .. } if method == "language/status"
    ));

    let ev2 = incoming_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    match ev2 {
        TransportIncomingEvent::ServerRequest { id, method, .. } => {
            assert_eq!(id, JsonRpcId::Str("cfg-99".to_owned()));
            assert_eq!(method, "workspace/configuration");
            transport.send_response(id, Ok(json!([]))).unwrap();
        }
        other => panic!("esperado ServerRequest, obtido {other:?}"),
    }

    server_thread.join().unwrap();
    transport.shutdown();
}

#[test]
fn transport_survives_null_id_error_and_supports_cancel_request() {
    let (client_to_server_tx, mut client_to_server_rx) = memory_pipe();
    let (mut server_to_client_tx, server_to_client_rx) = memory_pipe();

    let (incoming_tx, incoming_rx) = mpsc::channel::<TransportIncomingEvent>();
    let (server_release_tx, server_release_rx) = mpsc::channel::<()>();
    let transport = LspTransport::start(
        server_to_client_rx,
        client_to_server_tx,
        Arc::new(move |ev| {
            let _ = incoming_tx.send(ev);
        }),
    );

    let server_thread = thread::spawn(move || {
        let mut reader = BufReader::new(&mut client_to_server_rx);

        // 1. Recebe req1 e notificação $/cancelRequest
        let req1 = parse_incoming_jsonrpc(&read_lsp_frame(&mut reader).unwrap().unwrap()).unwrap();
        let req1_id = match req1 {
            IncomingJsonRpc::Request {
                id: JsonRpcId::Int(id),
                ..
            } => id,
            other => panic!("esperado Request 1, obtido {other:?}"),
        };
        let cancel_msg =
            parse_incoming_jsonrpc(&read_lsp_frame(&mut reader).unwrap().unwrap()).unwrap();
        assert!(matches!(
            cancel_msg,
            IncomingJsonRpc::Notification {
                ref method,
                params: Some(ref p),
            } if method == "$/cancelRequest" && p.get("id") == Some(&json!(req1_id))
        ));

        // 2. Servidor envia erro com "id": null e payload JSON inválido com framing intacto
        let proto_err = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": { "code": -32600, "message": "Invalid Request" }
        }))
        .unwrap();
        server_to_client_tx
            .write_all(&encode_lsp_frame(&proto_err))
            .unwrap();
        server_to_client_tx
            .write_all(&encode_lsp_frame(b"{corrupted-json"))
            .unwrap();

        // 3. Resposta tardia da requisição cancelada deve ser ignorada
        let late_resp = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": req1_id,
            "result": { "stale": true }
        }))
        .unwrap();
        server_to_client_tx
            .write_all(&encode_lsp_frame(&late_resp))
            .unwrap();
        server_to_client_tx.flush().unwrap();

        // 4. Segunda requisição deve continuar funcionando normalmente na mesma sessão
        let req2 = parse_incoming_jsonrpc(&read_lsp_frame(&mut reader).unwrap().unwrap()).unwrap();
        let req2_id = match req2 {
            IncomingJsonRpc::Request { id, .. } => id,
            other => panic!("esperado Request 2, obtido {other:?}"),
        };
        let resp2 = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": req2_id,
            "result": { "alive": true }
        }))
        .unwrap();
        server_to_client_tx
            .write_all(&encode_lsp_frame(&resp2))
            .unwrap();
        server_to_client_tx.flush().unwrap();

        // Mantém stdout aberto até o cliente validar que a sessão permaneceu viva
        let _ = server_release_rx.recv_timeout(Duration::from_secs(3));
    });

    let (cancelled_tx, cancelled_rx) = mpsc::channel();
    let req1_id = transport
        .send_request_async(
            "textDocument/completion",
            None,
            Box::new(move |res| {
                let _ = cancelled_tx.send(res);
            }),
        )
        .unwrap();
    transport.cancel_request(req1_id);
    // Callback foi removido e descartado imediatamente -> canal desconecta sem receber resposta
    assert!(matches!(
        cancelled_rx.recv_timeout(Duration::from_secs(2)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));

    let (r2_tx, r2_rx) = mpsc::channel();
    transport
        .send_request_async(
            "textDocument/hover",
            None,
            Box::new(move |res| {
                let _ = r2_tx.send(res);
            }),
        )
        .unwrap();
    assert_eq!(
        r2_rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap(),
        json!({ "alive": true })
    );
    assert!(!transport.is_closed());

    let _ = server_release_tx.send(());
    server_thread.join().unwrap();
    transport.shutdown();
    let closed_count = incoming_rx
        .try_iter()
        .filter(|e| matches!(e, TransportIncomingEvent::Closed { .. }))
        .count();
    assert_eq!(closed_count, 1);
}

struct FailingWriter;
impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "pipe quebrado"))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct BlockingWriter {
    entered_tx: Option<mpsc::Sender<()>>,
    release_rx: mpsc::Receiver<()>,
}
impl Write for BlockingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(tx) = self.entered_tx.take() {
            let _ = tx.send(());
        }
        match self.release_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(()) => Ok(buf.len()),
            Err(_) => Err(io::Error::new(io::ErrorKind::BrokenPipe, "released")),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn transport_propagates_write_failure_once_and_drop_does_not_deadlock_blocked_writer() {
    // 1. Falha de escrita deve falhar pendentes e emitir Closed exatamente uma vez
    let (server_tx, server_rx) = memory_pipe();
    let (ev_tx, ev_rx) = mpsc::channel();
    let transport = LspTransport::start(
        server_rx,
        FailingWriter,
        Arc::new(move |ev| {
            let _ = ev_tx.send(ev);
        }),
    );

    let (resp_tx, resp_rx) = mpsc::channel();
    let _ = transport.send_request_async(
        "initialize",
        None,
        Box::new(move |res| {
            let _ = resp_tx.send(res);
        }),
    );

    assert!(
        resp_rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .is_err()
    );
    let first_ev = ev_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(
        first_ev,
        TransportIncomingEvent::Closed { reason: Some(_) }
    ));
    drop(server_tx);
    transport.shutdown();
    assert!(
        !ev_rx
            .try_iter()
            .any(|e| matches!(e, TransportIncomingEvent::Closed { .. }))
    );

    // 2. Backpressure controlado (sync_channel 512) + Drop não bloqueia em writer travado
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (_srv_tx2, srv_rx2) = memory_pipe();
    let transport2 = LspTransport::start(
        srv_rx2,
        BlockingWriter {
            entered_tx: Some(entered_tx),
            release_rx,
        },
        Arc::new(|_| {}),
    );
    transport2.send_notification("initialized", None).unwrap();
    entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();

    let mut hit_backpressure = false;
    for _ in 0..600 {
        if let Err(err) = transport2.send_notification("$/noop", None) {
            assert!(err.contains("backpressure"));
            hit_backpressure = true;
            break;
        }
    }
    assert!(
        hit_backpressure,
        "fila limitada de 512 deveria acionar backpressure"
    );

    let started = Instant::now();
    drop(transport2);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "Drop bloqueou em writer travado"
    );
    drop(release_tx);
}

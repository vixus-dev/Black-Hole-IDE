use super::*;
use serde_json::json;
use std::io::BufReader;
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

        // 3. Requisição servidor -> cliente
        let srv_req = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": 99,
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

        // Aguarda cliente responder à requisição 99 antes de fechar
        let resp_srv =
            parse_incoming_jsonrpc(&read_lsp_frame(&mut reader).unwrap().unwrap()).unwrap();
        assert!(matches!(
            resp_srv,
            IncomingJsonRpc::Response {
                id: JsonRpcId::Int(99),
                ..
            }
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
            assert_eq!(method, "workspace/configuration");
            transport.send_response(id, Ok(json!([]))).unwrap();
        }
        other => panic!("esperado ServerRequest, obtido {other:?}"),
    }

    server_thread.join().unwrap();
    transport.shutdown();
}

use super::*;
use serde_json::json;
use std::io::BufReader;
use std::sync::atomic::AtomicUsize;

struct MockProcessHandle {
    terminated: Arc<AtomicBool>,
    server_close_tx: Mutex<Option<MemoryPipeWriter>>,
}

impl LspProcessHandle for MockProcessHandle {
    fn terminate(&self) {
        self.terminated.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.server_close_tx.lock() {
            *guard = None;
        }
    }
}

#[derive(Clone, Copy)]
enum MockServerMode {
    Normal,
    CrashAfterInitialize,
}

struct MockJdtlsSpawner {
    mode: Arc<Mutex<MockServerMode>>,
    spawn_count: Arc<AtomicUsize>,
    recorded_methods: Arc<Mutex<Vec<String>>>,
}

impl MockJdtlsSpawner {
    fn new(mode: MockServerMode) -> Self {
        Self {
            mode: Arc::new(Mutex::new(mode)),
            spawn_count: Arc::new(AtomicUsize::new(0)),
            recorded_methods: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn set_mode(&self, mode: MockServerMode) {
        if let Ok(mut guard) = self.mode.lock() {
            *guard = mode;
        }
    }
}

impl LspSpawner for MockJdtlsSpawner {
    fn spawn(&self, _spec: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
        let spawn_idx = self.spawn_count.fetch_add(1, Ordering::SeqCst);
        let mode = *self.mode.lock().unwrap();
        let (stdin_writer, mut server_reader) = memory_pipe();
        let (mut server_writer, stdout_reader) = memory_pipe();
        let terminated = Arc::new(AtomicBool::new(false));
        let terminated_flag = Arc::clone(&terminated);
        let recorded = Arc::clone(&self.recorded_methods);

        let _ = thread::Builder::new()
            .name(format!("mock-jdtls-{spawn_idx}"))
            .spawn(move || {
                let mut reader = BufReader::new(&mut server_reader);
                while !terminated_flag.load(Ordering::SeqCst) {
                    let Ok(Some(bytes)) = read_lsp_frame(&mut reader) else {
                        break;
                    };
                    let Ok(msg) = parse_incoming_jsonrpc(&bytes) else {
                        break;
                    };
                    match msg {
                        IncomingJsonRpc::Request { id, method, params } => {
                            recorded.lock().unwrap().push(method.clone());
                            match method.as_str() {
                                "initialize" => {
                                    let resp = serde_json::to_vec(&json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": { "capabilities": { "completionProvider": { "resolveProvider": true } } }
                                    }))
                                    .unwrap();
                                    if server_writer.write_all(&encode_lsp_frame(&resp)).is_err() {
                                        break;
                                    }
                                    let _ = server_writer.flush();
                                }
                                "textDocument/completion" => {
                                    if matches!(mode, MockServerMode::CrashAfterInitialize) {
                                        // Simula queda abrupta sem responder à requisição
                                        break;
                                    }
                                    let resp = serde_json::to_vec(&json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": {
                                            "isIncomplete": false,
                                            "items": [{
                                                "label": "println",
                                                "kind": 2,
                                                "insertText": "println($1)",
                                                "insertTextFormat": 2,
                                                "data": { "id": 42 }
                                            }]
                                        }
                                    }))
                                    .unwrap();
                                    let _ = server_writer.write_all(&encode_lsp_frame(&resp));
                                    let _ = server_writer.flush();
                                }
                                "completionItem/resolve" => {
                                    let mut item = params.unwrap_or(json!({}));
                                    if let Some(obj) = item.as_object_mut() {
                                        obj.insert(
                                            "detail".to_owned(),
                                            json!("void java.io.PrintStream.println(String x)"),
                                        );
                                        obj.insert(
                                            "documentation".to_owned(),
                                            json!({ "kind": "markdown", "value": "Prints a String." }),
                                        );
                                    }
                                    let resp = serde_json::to_vec(&json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": item
                                    }))
                                    .unwrap();
                                    let _ = server_writer.write_all(&encode_lsp_frame(&resp));
                                    let _ = server_writer.flush();
                                }
                                _ => {}
                            }
                        }
                        IncomingJsonRpc::Notification { method, params } => {
                            recorded.lock().unwrap().push(method.clone());
                            if method == "initialized" {
                                // Testa também requisição servidor -> cliente `workspace/configuration`
                                let cfg_req = serde_json::to_vec(&json!({
                                    "jsonrpc": "2.0",
                                    "id": 500,
                                    "method": "workspace/configuration",
                                    "params": {
                                        "items": [{ "section": "java.import.generatesMetadataFilesAtProjectRoot" }]
                                    }
                                }))
                                .unwrap();
                                let _ = server_writer.write_all(&encode_lsp_frame(&cfg_req));
                                let _ = server_writer.flush();

                                let starting = serde_json::to_vec(&json!({
                                    "jsonrpc": "2.0",
                                    "method": "language/status",
                                    "params": { "type": "Starting", "message": "Importando projetos" }
                                }))
                                .unwrap();
                                let ready = serde_json::to_vec(&json!({
                                    "jsonrpc": "2.0",
                                    "method": "language/status",
                                    "params": { "type": "Started", "message": "Ready" }
                                }))
                                .unwrap();
                                let _ = server_writer.write_all(&encode_lsp_frame(&starting));
                                let _ = server_writer.write_all(&encode_lsp_frame(&ready));
                                let _ = server_writer.flush();
                            } else if method == "textDocument/didOpen" {
                                if let Some(uri) = params
                                    .as_ref()
                                    .and_then(|p| p.get("textDocument"))
                                    .and_then(|d| d.get("uri"))
                                    .and_then(|u| u.as_str())
                                {
                                    let diag = serde_json::to_vec(&json!({
                                        "jsonrpc": "2.0",
                                        "method": "textDocument/publishDiagnostics",
                                        "params": {
                                            "uri": uri,
                                            "version": 1,
                                            "diagnostics": [{
                                                "range": {
                                                    "start": { "line": 0, "character": 0 },
                                                    "end": { "line": 0, "character": 5 }
                                                },
                                                "severity": 1,
                                                "source": "Java",
                                                "message": "Syntax error"
                                            }]
                                        }
                                    }))
                                    .unwrap();
                                    let _ = server_writer.write_all(&encode_lsp_frame(&diag));
                                    let _ = server_writer.flush();
                                }
                            } else if method == "exit" {
                                break;
                            }
                        }
                        IncomingJsonRpc::Response { id, result, .. } => {
                            if id == JsonRpcId::Int(500) {
                                assert_eq!(result, Some(json!([false])));
                            }
                        }
                    }
                }
            });

        Ok(SpawnedLspProcess {
            stdout: Box::new(stdout_reader),
            stdin: Box::new(stdin_writer),
            stderr: None,
            handle: Box::new(MockProcessHandle {
                terminated,
                server_close_tx: Mutex::new(None),
            }),
        })
    }
}

#[test]
fn coordinator_full_lifecycle_completion_diagnostics_and_workspace_update() {
    let temp = test_root("coord-lifecycle");
    let proj_a = temp.path.join("proj-a");
    let proj_b = temp.path.join("proj-b");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    fs::create_dir_all(proj_b.join("src")).unwrap();
    let main_java = proj_a.join("src").join("Main.java");
    fs::write(&main_java, "class Main { void run() { System.out. } }").unwrap();

    let (woke, wake_cb) = make_wake_flag();
    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerMode::Normal));
    let coord =
        LspCoordinator::with_spawner(Arc::clone(&spawner) as Arc<dyn LspSpawner>, Some(wake_cb));

    coord.set_installing_status(Some("Baixando JDT LS".to_owned()), Some(0.4));
    assert_eq!(coord.status().label(), "Instalando");

    let mut cfg = make_workspace_config(
        &temp.path,
        "ws-01",
        vec![ProjectLspInput {
            name: "proj-a".to_owned(),
            root: proj_a.clone(),
            jdk_home: None,
        }],
    );
    coord.start_or_update_workspace(cfg.clone()).unwrap();

    assert!(wait_until(Duration::from_secs(3), || {
        coord.status() == LspServerStatus::Ready
    }));
    assert!(woke.load(Ordering::SeqCst));

    let doc_uri = path_to_file_uri(&main_java).unwrap();
    coord
        .did_open(LspOpenDocument {
            uri: doc_uri.clone(),
            language_id: "java".to_owned(),
            version: 1,
            text: "class Main { void run() { System.out. } }".to_owned(),
        })
        .unwrap();

    let mut events = Vec::new();
    assert!(wait_until(Duration::from_secs(3), || {
        events.extend(coord.poll_events());
        events
            .iter()
            .any(|e| matches!(e, LspEvent::DiagnosticsPublished { .. }))
    }));

    let req_id = coord
        .request_completion(
            doc_uri.clone(),
            LspPosition {
                line: 0,
                character: 37,
            },
            Some(CompletionContext {
                trigger_kind: CompletionTriggerKind::TriggerCharacter as u8,
                trigger_character: Some(".".to_owned()),
            }),
        )
        .unwrap();

    let mut resolved_req_id = None;
    assert!(wait_until(Duration::from_secs(3), || {
        events.extend(coord.poll_events());
        for ev in &events {
            if let LspEvent::CompletionResult {
                request_id,
                result: Ok(list),
                ..
            } = ev
                && *request_id == req_id
                && resolved_req_id.is_none()
            {
                let item = list.items.first().unwrap().clone();
                resolved_req_id = Some(coord.resolve_completion_item(item).unwrap());
            }
        }
        resolved_req_id.is_some_and(|rid| {
            events.iter().any(|e| {
                matches!(
                    e,
                    LspEvent::CompletionItemResolved {
                        request_id,
                        result: Ok(_),
                    } if *request_id == rid
                )
            })
        })
    }));

    // Atualização incremental de workspace deve usar didChangeWorkspaceFolders sem respawn
    cfg.projects.push(ProjectLspInput {
        name: "proj-b".to_owned(),
        root: proj_b,
        jdk_home: None,
    });
    coord.start_or_update_workspace(cfg).unwrap();
    assert_eq!(spawner.spawn_count.load(Ordering::SeqCst), 1);
    assert!(wait_until(Duration::from_secs(2), || {
        spawner
            .recorded_methods
            .lock()
            .unwrap()
            .iter()
            .any(|m| m == "workspace/didChangeWorkspaceFolders")
    }));

    coord.did_save(&doc_uri, None).unwrap();
    coord.did_close(&doc_uri).unwrap();
    coord.stop();
    assert_eq!(coord.status().label(), "Indisponível");
}

#[test]
fn coordinator_recovers_cleanly_from_server_crash_and_supports_restart() {
    let temp = test_root("coord-crash-restart");
    let proj_a = temp.path.join("proj-a");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    let main_java = proj_a.join("src").join("Main.java");
    fs::write(&main_java, "class Main {}").unwrap();

    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerMode::CrashAfterInitialize));
    let coord = LspCoordinator::with_spawner(Arc::clone(&spawner) as Arc<dyn LspSpawner>, None);

    let cfg = make_workspace_config(
        &temp.path,
        "ws-crash",
        vec![ProjectLspInput {
            name: "proj-a".to_owned(),
            root: proj_a,
            jdk_home: None,
        }],
    );
    coord.start_or_update_workspace(cfg).unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        coord.status() == LspServerStatus::Ready
    }));

    let doc_uri = path_to_file_uri(&main_java).unwrap();
    coord
        .did_open(LspOpenDocument {
            uri: doc_uri.clone(),
            language_id: "java".to_owned(),
            version: 1,
            text: "class Main {}".to_owned(),
        })
        .unwrap();

    // Completion durante queda do servidor deve falhar sem travar e atualizar status para Indisponível
    let req_id = coord
        .request_completion(doc_uri, LspPosition::default(), None)
        .unwrap();

    let mut events = Vec::new();
    assert!(wait_until(Duration::from_secs(3), || {
        events.extend(coord.poll_events());
        let failed = events.iter().any(|e| {
            matches!(
                e,
                LspEvent::CompletionResult {
                    request_id,
                    result: Err(_),
                    ..
                } if *request_id == req_id
            )
        });
        failed && matches!(coord.status(), LspServerStatus::Unavailable { .. })
    }));

    // Reinício manual após corrigir modo deve voltar a Ready e re-sincronizar documento aberto
    spawner.set_mode(MockServerMode::Normal);
    coord.restart().unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        coord.status() == LspServerStatus::Ready
    }));
    assert_eq!(spawner.spawn_count.load(Ordering::SeqCst), 2);
}

#[test]
fn coordinator_does_not_spawn_when_workspace_has_no_disk_projects() {
    let temp = test_root("coord-empty");
    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerMode::Normal));
    let coord = LspCoordinator::with_spawner(Arc::clone(&spawner) as Arc<dyn LspSpawner>, None);

    let cfg = make_workspace_config(&temp.path, "ws-empty", Vec::new());
    coord.start_or_update_workspace(cfg).unwrap();

    assert_eq!(spawner.spawn_count.load(Ordering::SeqCst), 0);
    assert!(matches!(
        coord.status(),
        LspServerStatus::Unavailable { .. }
    ));
}

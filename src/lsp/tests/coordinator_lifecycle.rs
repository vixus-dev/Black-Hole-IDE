use super::*;
use serde_json::json;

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
    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerOptions::default()));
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

    // InitializeResult deve estar armazenado na sessão ativa
    let caps = coord
        .server_capabilities()
        .expect("server_capabilities deve ser armazenado após initialize");
    assert_eq!(
        caps.capabilities["completionProvider"]["resolveProvider"],
        json!(true)
    );

    // Verifica requisições/notificações do servidor: unregisterCapability, showMessageRequest, showMessage, logMessage
    let inst0 = spawner.instance(0).unwrap();
    inst0.send_json(&json!({
        "jsonrpc": "2.0",
        "id": 601,
        "method": "client/unregisterCapability",
        "params": { "unregisterations": [] }
    }));
    inst0.send_json(&json!({
        "jsonrpc": "2.0",
        "id": 602,
        "method": "window/showMessageRequest",
        "params": { "type": 3, "message": "Importar projeto?" }
    }));
    inst0.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "window/showMessage",
        "params": { "type": 2, "message": "Aviso de classpath" }
    }));
    inst0.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "window/logMessage",
        "params": { "type": 3, "message": "Indexação concluída" }
    }));

    assert!(wait_until(Duration::from_secs(2), || {
        let resps = spawner.recorded_responses.lock().unwrap();
        resps.iter().any(|(id, res, err)| {
            *id == JsonRpcId::Int(601) && *res == Some(json!(null)) && err.is_none()
        }) && resps.iter().any(|(id, res, err)| {
            *id == JsonRpcId::Int(602) && *res == Some(json!(null)) && err.is_none()
        })
    }));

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
        let has_diag = events
            .iter()
            .any(|e| matches!(e, LspEvent::DiagnosticsPublished { .. }));
        let has_show = events
            .iter()
            .any(|e| matches!(e, LspEvent::ServerLog { message } if message.contains("Aviso de classpath")));
        let has_log = events
            .iter()
            .any(|e| matches!(e, LspEvent::ServerLog { message } if message.contains("Indexação concluída")));
        has_diag && has_show && has_log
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
            .methods_for(0)
            .iter()
            .any(|m| m == "workspace/didChangeWorkspaceFolders")
    }));

    coord.did_save(&doc_uri, None).unwrap();
    coord.did_close(&doc_uri).unwrap();
    coord.stop();
    assert_eq!(coord.status().label(), "Indisponível");

    // Mock deve ter recebido `shutdown` ANTES de `exit` ao encerrar
    let methods = spawner.methods_for(0);
    let shutdown_pos = methods
        .iter()
        .position(|m| m == "shutdown")
        .expect("shutdown deve ser enviado antes de exit");
    let exit_pos = methods
        .iter()
        .position(|m| m == "exit")
        .expect("exit deve ser enviado após shutdown");
    assert!(shutdown_pos < exit_pos);
}

#[test]
fn coordinator_recovers_cleanly_from_server_crash_and_supports_restart() {
    let temp = test_root("coord-crash-restart");
    let proj_a = temp.path.join("proj-a");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    let main_java = proj_a.join("src").join("Main.java");
    fs::write(&main_java, "class Main {}").unwrap();

    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerOptions {
        crash_on_completion: true,
        ..MockServerOptions::default()
    }));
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

    let req_id = coord
        .request_completion(doc_uri.clone(), LspPosition::default(), None)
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

    // Em Unavailable, completion e resolve devem ser rejeitados imediatamente
    assert!(
        coord
            .request_completion(doc_uri, LspPosition::default(), None)
            .is_err()
    );
    assert!(
        coord
            .resolve_completion_item(CompletionItem {
                label: "println".to_owned(),
                ..CompletionItem::default()
            })
            .is_err()
    );

    // Reinício manual deve voltar a Ready e comprovar reenvio de `textDocument/didOpen` à 2ª instância
    spawner.update_options(|o| o.crash_on_completion = false);
    coord.restart().unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        coord.status() == LspServerStatus::Ready
    }));
    assert_eq!(spawner.spawn_count.load(Ordering::SeqCst), 2);
    assert!(
        wait_until(Duration::from_secs(2), || {
            spawner
                .methods_for(1)
                .iter()
                .any(|m| m == "textDocument/didOpen")
        }),
        "2ª instância após restart() deve receber textDocument/didOpen reenviado; recebidos: {:?}",
        spawner.methods_for(1)
    );

    // Segundo restart em sessão viva deve enviar shutdown antes de exit na instância anterior
    coord.restart().unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        coord.status() == LspServerStatus::Ready
    }));
    let inst1_methods = spawner.methods_for(1);
    let sd = inst1_methods.iter().position(|m| m == "shutdown").unwrap();
    let ex = inst1_methods.iter().position(|m| m == "exit").unwrap();
    assert!(sd < ex);
}

#[test]
fn coordinator_drains_non_utf8_cp1252_stderr_and_attaches_tail_on_close() {
    let temp = test_root("coord-stderr-cp1252");
    let proj_a = temp.path.join("proj-a");
    fs::create_dir_all(proj_a.join("src")).unwrap();

    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerOptions {
        with_stderr: true,
        ..MockServerOptions::default()
    }));
    let coord = LspCoordinator::with_spawner(Arc::clone(&spawner) as Arc<dyn LspSpawner>, None);

    let cfg = make_workspace_config(
        &temp.path,
        "ws-stderr",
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

    let inst = spawner.instance(0).unwrap();
    // Bytes Cp1252 inválidos em UTF-8 (\xe7 = ç, \xe3 = ã, \xe1 = á) seguidos de linha posterior
    inst.write_stderr_bytes(b"Falha na configura\xe7\xe3o inicial\n");
    inst.write_stderr_bytes(b"Linha posterior continua drenando\n");

    let mut logs = Vec::new();
    assert!(wait_until(Duration::from_secs(2), || {
        for ev in coord.poll_events() {
            if let LspEvent::ServerLog { message } = ev {
                logs.push(message);
            }
        }
        logs.iter().any(|m| m.contains("Falha na configura"))
            && logs
                .iter()
                .any(|m| m.contains("Linha posterior continua drenando"))
    }));

    inst.close_stderr();
    inst.close_stdout();

    assert!(wait_until(Duration::from_secs(2), || {
        matches!(
            coord.status(),
            LspServerStatus::Unavailable { reason }
                if reason.contains("Linha posterior continua drenando")
        )
    }));
}

#[test]
fn coordinator_tracks_concurrent_progress_tokens_service_ready_and_error_status() {
    let temp = test_root("coord-progress");
    let proj_a = temp.path.join("proj-a");
    fs::create_dir_all(proj_a.join("src")).unwrap();

    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerOptions {
        auto_ready_on_initialized: false,
        ..MockServerOptions::default()
    }));
    let coord = LspCoordinator::with_spawner(Arc::clone(&spawner) as Arc<dyn LspSpawner>, None);

    let cfg = make_workspace_config(
        &temp.path,
        "ws-prog",
        vec![ProjectLspInput {
            name: "proj-a".to_owned(),
            root: proj_a,
            jdk_home: None,
        }],
    );
    coord.start_or_update_workspace(cfg).unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        matches!(coord.status(), LspServerStatus::Indexing { .. })
    }));

    let inst = spawner.instance(0).unwrap();
    inst.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "$/progress",
        "params": { "token": "t1", "value": { "kind": "begin", "title": "Build 1" } }
    }));
    inst.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "$/progress",
        "params": { "token": "t2", "value": { "kind": "begin", "title": "Build 2" } }
    }));
    inst.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "$/progress",
        "params": { "token": "t1", "value": { "kind": "end" } }
    }));
    // Mesmo após 1º end e após ServiceReady, ainda resta t2 ativo -> NÃO pode promover para Ready
    inst.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "language/status",
        "params": { "type": "ServiceReady", "message": "ServiceReady" }
    }));
    thread::sleep(Duration::from_millis(80));
    assert!(
        !matches!(coord.status(), LspServerStatus::Ready),
        "1º end com t2 ainda ativo não pode promover para Ready: {:?}",
        coord.status()
    );

    // Somente quando t2 terminar + service_ready == true -> Ready
    inst.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "$/progress",
        "params": { "token": "t2", "value": { "kind": "end" } }
    }));
    assert!(wait_until(Duration::from_secs(2), || {
        coord.status() == LspServerStatus::Ready
    }));

    // language/status: Error deve emitir ServerLog sem matar a sessão viva
    inst.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "language/status",
        "params": { "type": "Error", "message": "Subprojeto quebrado isolado" }
    }));
    assert!(wait_until(Duration::from_secs(2), || {
        coord.poll_events().iter().any(|e| {
            matches!(e, LspEvent::ServerLog { message } if message.contains("Subprojeto quebrado isolado"))
        })
    }));
    assert_eq!(coord.status(), LspServerStatus::Ready);
}

#[test]
fn coordinator_does_not_respawn_during_initializing_and_applies_pending_snapshot() {
    let temp = test_root("coord-init-pending");
    let proj_a = temp.path.join("proj-a");
    let proj_b = temp.path.join("proj-b");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    fs::create_dir_all(proj_b.join("src")).unwrap();

    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerOptions {
        hold_initialize: Some(Arc::clone(&gate)),
        ..MockServerOptions::default()
    }));
    let coord = LspCoordinator::with_spawner(Arc::clone(&spawner) as Arc<dyn LspSpawner>, None);

    let mut cfg = make_workspace_config(
        &temp.path,
        "ws-init",
        vec![ProjectLspInput {
            name: "proj-a".to_owned(),
            root: proj_a,
            jdk_home: None,
        }],
    );
    coord.start_or_update_workspace(cfg.clone()).unwrap();
    assert_eq!(coord.status(), LspServerStatus::Initializing);

    // Atualiza workspace enquanto ainda está em Initializing -> NÃO pode spawnar segunda JVM
    cfg.projects.push(ProjectLspInput {
        name: "proj-b".to_owned(),
        root: proj_b,
        jdk_home: None,
    });
    coord.start_or_update_workspace(cfg).unwrap();
    assert_eq!(spawner.spawn_count.load(Ordering::SeqCst), 1);

    // Libera resposta de initialize -> pending_snapshot deve disparar didChangeWorkspaceFolders
    {
        let (lock, cv) = &*gate;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }

    assert!(wait_until(Duration::from_secs(3), || {
        coord.status() == LspServerStatus::Ready
    }));
    assert_eq!(spawner.spawn_count.load(Ordering::SeqCst), 1);
    assert!(wait_until(Duration::from_secs(2), || {
        let methods = spawner.methods_for(0);
        methods
            .iter()
            .any(|m| m == "workspace/didChangeWorkspaceFolders")
            && methods
                .iter()
                .any(|m| m == "workspace/didChangeConfiguration")
    }));
}

#[test]
fn coordinator_guards_doc_sync_cancel_request_workspace_switch_and_async_ops() {
    let temp = test_root("coord-sync-cancel-async");
    let proj_a = temp.path.join("proj-a");
    let proj_b = temp.path.join("proj-b");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    fs::create_dir_all(proj_b.join("src")).unwrap();
    let main_a = proj_a.join("src").join("A.java");
    fs::write(&main_a, "class A {}").unwrap();

    let (woke, wake_cb) = make_wake_flag();
    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerOptions {
        hold_completion: true,
        ..MockServerOptions::default()
    }));
    let coord =
        LspCoordinator::with_spawner(Arc::clone(&spawner) as Arc<dyn LspSpawner>, Some(wake_cb));

    let cfg_a = make_workspace_config(
        &temp.path,
        "ws-a",
        vec![ProjectLspInput {
            name: "proj-a".to_owned(),
            root: proj_a,
            jdk_home: None,
        }],
    );
    coord.start_or_update_workspace_async(cfg_a);
    assert!(wait_until(Duration::from_secs(3), || {
        coord.status() == LspServerStatus::Ready
    }));
    assert!(woke.load(Ordering::SeqCst));

    // didChange/didSave/didClose em URI não aberto não devem ser enviados ao servidor
    let fake_uri = path_to_file_uri(&temp.path.join("Unopened.java")).unwrap();
    coord
        .did_change(&fake_uri, 2, "class X {}".to_owned(), vec![])
        .unwrap();
    coord.did_save(&fake_uri, None).unwrap();
    coord.did_close(&fake_uri).unwrap();
    thread::sleep(Duration::from_millis(50));
    let m0 = spawner.methods_for(0);
    assert!(!m0.iter().any(|m| m == "textDocument/didChange"));
    assert!(!m0.iter().any(|m| m == "textDocument/didSave"));
    assert!(!m0.iter().any(|m| m == "textDocument/didClose"));

    // Abre documento em ws-a e testa cancel_request enviando $/cancelRequest
    let uri_a = path_to_file_uri(&main_a).unwrap();
    coord
        .did_open(LspOpenDocument {
            uri: uri_a.clone(),
            language_id: "java".to_owned(),
            version: 1,
            text: "class A {}".to_owned(),
        })
        .unwrap();
    let req_id = coord
        .request_completion(uri_a, LspPosition::default(), None)
        .unwrap();
    coord.cancel_request(req_id).unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        spawner
            .recorded_notifications
            .lock()
            .unwrap()
            .iter()
            .any(|(idx, m, params)| {
                *idx == 0
                    && m == "$/cancelRequest"
                    && params.as_ref().and_then(|p| p.get("id")).is_some()
            })
    }));

    // Trocar workspace_id deve limpar open_docs (não reenviar didOpen de ws-a para ws-b)
    let cfg_b = make_workspace_config(
        &temp.path,
        "ws-b",
        vec![ProjectLspInput {
            name: "proj-b".to_owned(),
            root: proj_b,
            jdk_home: None,
        }],
    );
    coord.start_or_update_workspace_async(cfg_b);
    assert!(wait_until(Duration::from_secs(3), || {
        spawner.spawn_count.load(Ordering::SeqCst) == 2 && coord.status() == LspServerStatus::Ready
    }));
    thread::sleep(Duration::from_millis(60));
    assert!(
        !spawner
            .methods_for(1)
            .iter()
            .any(|m| m == "textDocument/didOpen"),
        "open_docs do workspace anterior não pode vazar para ws-b"
    );

    // restart_async e stop_async não bloqueantes
    coord.restart_async();
    assert!(wait_until(Duration::from_secs(3), || {
        spawner.spawn_count.load(Ordering::SeqCst) == 3 && coord.status() == LspServerStatus::Ready
    }));
    coord.stop_async();
    assert!(wait_until(Duration::from_secs(3), || {
        matches!(coord.status(), LspServerStatus::Unavailable { .. })
    }));
}

#[test]
fn coordinator_does_not_spawn_when_workspace_has_no_disk_projects() {
    let temp = test_root("coord-empty");
    let spawner = Arc::new(MockJdtlsSpawner::new(MockServerOptions::default()));
    let coord = LspCoordinator::with_spawner(Arc::clone(&spawner) as Arc<dyn LspSpawner>, None);

    let cfg = make_workspace_config(&temp.path, "ws-empty", Vec::new());
    coord.start_or_update_workspace(cfg).unwrap();

    assert_eq!(spawner.spawn_count.load(Ordering::SeqCst), 0);
    assert!(matches!(
        coord.status(),
        LspServerStatus::Unavailable { .. }
    ));
}

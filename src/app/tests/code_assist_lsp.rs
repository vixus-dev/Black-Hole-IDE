use super::code_editor::cursor::{CursorSelection, EditorViewKey};
use super::*;
use crate::lsp::{
    CompletionItem, CompletionItemLabelDetails, CompletionTextEdit, JdtlsLaunchSpec, LspPosition,
    LspProcessHandle, LspRange, LspSpawner, LspTextEdit, MarkupContent, SpawnedLspProcess,
    encode_lsp_frame, read_lsp_frame,
};
use crate::runtime::JdkInfo;
use crate::settings::{AssistInsertMode, AssistMethodArgMode};
use crate::tools::{JdtlsInstallSource, JdtlsInstallation};
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

struct PipeBuffer {
    bytes: VecDeque<u8>,
    writer_closed: bool,
    reader_closed: bool,
}

struct PipeState {
    buf: Mutex<PipeBuffer>,
    cv: Condvar,
}

struct MemReader {
    state: Arc<PipeState>,
}

struct MemWriter {
    state: Arc<PipeState>,
}

fn mem_pipe() -> (MemWriter, MemReader) {
    let state = Arc::new(PipeState {
        buf: Mutex::new(PipeBuffer {
            bytes: VecDeque::new(),
            writer_closed: false,
            reader_closed: false,
        }),
        cv: Condvar::new(),
    });
    (
        MemWriter {
            state: Arc::clone(&state),
        },
        MemReader { state },
    )
}

impl Read for MemReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let mut guard = self.state.buf.lock().unwrap();
        while guard.bytes.is_empty() && !guard.writer_closed {
            guard = self.state.cv.wait(guard).unwrap();
        }
        let mut n = 0;
        while n < out.len()
            && let Some(b) = guard.bytes.pop_front()
        {
            out[n] = b;
            n += 1;
        }
        Ok(n)
    }
}

impl Drop for MemReader {
    fn drop(&mut self) {
        let mut guard = self.state.buf.lock().unwrap();
        guard.reader_closed = true;
        self.state.cv.notify_all();
    }
}

impl Write for MemWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut guard = self.state.buf.lock().unwrap();
        if guard.reader_closed {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"));
        }
        guard.bytes.extend(data);
        self.state.cv.notify_all();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for MemWriter {
    fn drop(&mut self) {
        let mut guard = self.state.buf.lock().unwrap();
        guard.writer_closed = true;
        self.state.cv.notify_all();
    }
}

struct FakeProcessHandle {
    alive: Arc<AtomicBool>,
}

impl LspProcessHandle for FakeProcessHandle {
    fn terminate(&self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

struct MockAssistLspSpawner {
    items: Vec<CompletionItem>,
    resolved_doc: String,
    resolve_calls: Arc<Mutex<Vec<String>>>,
}

impl LspSpawner for MockAssistLspSpawner {
    fn spawn(&self, _spec: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
        let (in_w, in_r) = mem_pipe();
        let (out_w, out_r) = mem_pipe();
        let (_err_w, err_r) = mem_pipe();
        let alive = Arc::new(AtomicBool::new(true));
        let alive_bg = Arc::clone(&alive);
        let items = self.items.clone();
        let resolved_doc = self.resolved_doc.clone();
        let resolve_calls = Arc::clone(&self.resolve_calls);

        thread::spawn(move || {
            let mut reader = BufReader::new(in_r);
            let mut writer = out_w;
            while alive_bg.load(Ordering::SeqCst) {
                let Ok(Some(frame)) = read_lsp_frame(&mut reader) else {
                    break;
                };
                let Ok(msg) = serde_json::from_slice::<Value>(&frame) else {
                    continue;
                };
                let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
                let id = msg.get("id").cloned();

                match method {
                    "initialize" => {
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "capabilities": {
                                    "completionProvider": { "resolveProvider": true }
                                }
                            }
                        });
                        let _ = writer.write_all(&encode_lsp_frame(resp.to_string().as_bytes()));
                        let ready = json!({
                            "jsonrpc": "2.0",
                            "method": "language/status",
                            "params": { "type": "ServiceReady", "message": "ServiceReady" }
                        });
                        let _ = writer.write_all(&encode_lsp_frame(ready.to_string().as_bytes()));
                    }
                    "textDocument/completion" => {
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "isIncomplete": false,
                                "items": items,
                            }
                        });
                        let _ = writer.write_all(&encode_lsp_frame(resp.to_string().as_bytes()));
                    }
                    "completionItem/resolve" => {
                        let mut item: CompletionItem = serde_json::from_value(
                            msg.get("params").cloned().unwrap_or(Value::Null),
                        )
                        .unwrap_or_default();
                        resolve_calls.lock().unwrap().push(item.label.clone());
                        item.documentation =
                            Some(crate::lsp::CompletionDocumentation::Markup(MarkupContent {
                                kind: "markdown".to_owned(),
                                value: format!("{resolved_doc} ({})", item.label),
                            }));
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": item,
                        });
                        let _ = writer.write_all(&encode_lsp_frame(resp.to_string().as_bytes()));
                    }
                    "shutdown" => {
                        let resp = json!({ "jsonrpc": "2.0", "id": id, "result": null });
                        let _ = writer.write_all(&encode_lsp_frame(resp.to_string().as_bytes()));
                    }
                    "exit" => break,
                    _ => {}
                }
            }
            alive_bg.store(false, Ordering::SeqCst);
        });

        Ok(SpawnedLspProcess {
            stdin: Box::new(in_w),
            stdout: Box::new(out_r),
            stderr: Some(Box::new(err_r)),
            handle: Box::new(FakeProcessHandle { alive }),
        })
    }
}

fn setup_lsp_java_app(
    label: &str,
    code: &str,
    items: Vec<CompletionItem>,
    resolved_doc: &str,
) -> (BlackHoleApp, u64, EditorViewKey, Arc<Mutex<Vec<String>>>) {
    let dir = temp_project_dir(label);
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let java_file = src_dir.join("Main.java");
    fs::write(&java_file, code).unwrap();

    let mut app = new_headless_app_with_store(temp_workspace_store(&format!("{label}-store")));
    let _ = app.create_and_activate_workspace(label, false).unwrap();
    app.add_project_path(&dir);

    let fake_jdk_dir = dir.join("jdk21");
    fs::create_dir_all(fake_jdk_dir.join("bin")).unwrap();
    let java_bin = fake_jdk_dir.join("bin/java.exe");
    let javac_bin = fake_jdk_dir.join("bin/javac.exe");
    fs::write(&java_bin, b"fake").unwrap();
    fs::write(&javac_bin, b"fake").unwrap();
    let jdk = JdkInfo {
        home: fake_jdk_dir.clone(),
        version: "21.0.1".to_owned(),
        major_version: 21,
        vendor: Some("Temurin".to_owned()),
        java_bin,
        javac_bin,
    };
    let jdtls_home = dir.join("jdtls");
    let launcher_jar = jdtls_home.join("plugins/launcher.jar");
    let config_dir = jdtls_home.join("config_win");
    let config_ini = config_dir.join("config.ini");
    fs::create_dir_all(launcher_jar.parent().unwrap()).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(&launcher_jar, b"fake").unwrap();
    fs::write(&config_ini, b"osgi.bundles=fake\n").unwrap();
    let jdtls = JdtlsInstallation {
        home: jdtls_home,
        launcher_jar,
        config_dir,
        config_ini,
        source: JdtlsInstallSource::Managed,
        manifest: None,
        update_available: false,
    };

    let resolve_calls = Arc::new(Mutex::new(Vec::new()));
    let spawner = Arc::new(MockAssistLspSpawner {
        items,
        resolved_doc: resolved_doc.to_owned(),
        resolve_calls: Arc::clone(&resolve_calls),
    });
    app.lsp.install_test_spawner(
        spawner,
        jdtls,
        jdk.clone(),
        vec![jdk],
        Some(dir.join("jdtls-data")),
    );

    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        app.lsp.is_completion_available()
            && matches!(app.lsp.status(), crate::lsp::LspServerStatus::Ready)
    }));

    assert!(app.open_path(java_file));
    app.sync_lsp_and_code_assist();
    let doc_id = app.editor.active;
    let pane_id = app.editor.layout.focused_editor;
    (
        app,
        doc_id,
        EditorViewKey::new(pane_id, doc_id),
        resolve_calls,
    )
}

fn key_ev(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn run_ide(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    time: f64,
    modifiers: Modifiers,
    mut events: Vec<Event>,
) -> egui::FullOutput {
    events.insert(0, Event::ModifiersChanged(modifiers));
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            focused: true,
            time: Some(time),
            events,
            ..Default::default()
        },
        |ui| {
            app.sync_lsp_and_code_assist();
            app.shortcuts(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        },
    );
    out.textures_delta.clear();
    out
}

fn ctrl_cmd() -> Modifiers {
    Modifiers::CTRL | Modifiers::COMMAND
}

fn focus_and_place(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    base_time: f64,
    doc_id: u64,
    key: EditorViewKey,
    offset: usize,
) {
    crate::theme::setup(ctx);
    run_ide(app, ctx, screen, base_time, Modifiers::NONE, vec![]);
    let pos = Pos2::new(220.0, 90.0);
    run_ide(
        app,
        ctx,
        screen,
        base_time + 0.02,
        Modifiers::NONE,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    run_ide(
        app,
        ctx,
        screen,
        base_time + 0.04,
        Modifiers::NONE,
        vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    run_ide(app, ctx, screen, base_time + 0.06, Modifiers::NONE, vec![]);
    let doc = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .clone();
    app.editor
        .code_editor
        .set_cursor(key, &doc, CursorSelection::collapsed(offset));
}

#[test]
fn lsp_popup_javadoc_resolve_and_navigation() {
    let code = "package demo;\npublic class Main {\n    void run() {\n        pri\n    }\n}\n";
    let items = vec![
        CompletionItem {
            label: "println".to_owned(),
            label_details: Some(CompletionItemLabelDetails {
                detail: Some("(String x)".to_owned()),
                description: Some("void".to_owned()),
            }),
            kind: Some(2),
            detail: Some("void java.io.PrintStream.println(String x)".to_owned()),
            sort_text: Some("01".to_owned()),
            ..Default::default()
        },
        CompletionItem {
            label: "printf".to_owned(),
            label_details: Some(CompletionItemLabelDetails {
                detail: Some("(String fmt, Object... args)".to_owned()),
                description: Some("PrintStream".to_owned()),
            }),
            kind: Some(2),
            detail: Some(
                "PrintStream java.io.PrintStream.printf(String fmt, Object... args)".to_owned(),
            ),
            sort_text: Some("02".to_owned()),
            ..Default::default()
        },
    ];
    let (mut app, doc_id, key, resolve_calls) = setup_lsp_java_app(
        "assist-lsp-javadoc",
        code,
        items,
        "Javadoc oficial do metodo",
    );

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let cursor = code.find("pri").unwrap() + 3;
    focus_and_place(&mut app, &ctx, screen, 0.95, doc_id, key, cursor);

    run_ide(
        &mut app,
        &ctx,
        screen,
        1.1,
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    assert!(app.code_assist.has_open_popup(key));

    let texts = wait_until_texts(&mut app, &ctx, screen, 1.2, |texts| {
        texts
            .iter()
            .any(|t| t.contains("Javadoc oficial do metodo (println)"))
    });
    assert!(texts.iter().any(|t| t.contains("println(String x)")));
    assert!(!resolve_calls.lock().unwrap().is_empty());

    // Navega para printf com ArrowDown e verifica resolve da segunda proposta
    run_ide(
        &mut app,
        &ctx,
        screen,
        1.3,
        Modifiers::NONE,
        vec![key_ev(Key::ArrowDown, Modifiers::NONE)],
    );
    let texts2 = wait_until_texts(&mut app, &ctx, screen, 1.4, |texts| {
        texts
            .iter()
            .any(|t| t.contains("Javadoc oficial do metodo (printf)"))
    });
    assert!(texts2.iter().any(|t| t.contains("PrintStream")));
}

#[test]
fn lsp_auto_import_applies_additional_edits_and_atomic_undo() {
    let code = "package demo;\n\npublic class Main {\n    Lis itens;\n}\n";
    let import_edit = LspTextEdit {
        range: LspRange {
            start: LspPosition {
                line: 1,
                character: 0,
            },
            end: LspPosition {
                line: 1,
                character: 0,
            },
        },
        new_text: "import java.util.List;\n".to_owned(),
    };
    let items = vec![CompletionItem {
        label: "List".to_owned(),
        kind: Some(8),
        detail: Some("java.util".to_owned()),
        insert_text: Some("List".to_owned()),
        additional_text_edits: Some(vec![import_edit]),
        ..Default::default()
    }];

    let (mut app, doc_id, key, _) = setup_lsp_java_app("assist-lsp-autoimport", code, items, "Doc");
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let cursor = code.find("Lis").unwrap() + 3;
    focus_and_place(&mut app, &ctx, screen, 0.95, doc_id, key, cursor);

    run_ide(
        &mut app,
        &ctx,
        screen,
        1.1,
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    wait_until_texts(&mut app, &ctx, screen, 1.2, |texts| {
        texts.iter().any(|t| t.contains("java.util"))
    });

    run_ide(
        &mut app,
        &ctx,
        screen,
        1.3,
        Modifiers::NONE,
        vec![key_ev(Key::Enter, Modifiers::NONE)],
    );
    let after = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text
        .clone();
    assert!(
        after.contains("import java.util.List;\n"),
        "esperado auto-import inserido no topo:\n{after}"
    );
    assert!(
        after.contains("    List itens;"),
        "esperado tipo List completado sem deslocar edição:\n{after}"
    );

    // Ctrl+Z desfaz auto-import + inserção da classe em um único passo
    run_ide(
        &mut app,
        &ctx,
        screen,
        1.4,
        ctrl_cmd(),
        vec![key_ev(Key::Z, ctrl_cmd())],
    );
    let undone = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text
        .clone();
    assert_eq!(undone, code);
}

#[test]
fn lsp_method_arguments_linked_edit_parameter_names_and_best_guess() {
    let code = "package demo;\npublic class Main {\n    void run(String titulo, int qtd) {\n        sub\n    }\n}\n";
    let items = vec![CompletionItem {
        label: "submit(String name, int count)".to_owned(),
        label_details: Some(CompletionItemLabelDetails {
            detail: Some("(String name, int count)".to_owned()),
            description: Some("void".to_owned()),
        }),
        kind: Some(2),
        insert_text: Some("submit(${1:name}, ${2:count})".to_owned()),
        insert_text_format: Some(2),
        filter_text: Some("submit".to_owned()),
        ..Default::default()
    }];

    let (mut app, doc_id, key, _) =
        setup_lsp_java_app("assist-lsp-method-args", code, items, "Doc");
    app.ui.preferences.assist_method_arg_mode = AssistMethodArgMode::BestGuess;

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let cursor = code.find("sub").unwrap() + 3;
    focus_and_place(&mut app, &ctx, screen, 0.95, doc_id, key, cursor);

    run_ide(
        &mut app,
        &ctx,
        screen,
        1.1,
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    wait_until_texts(&mut app, &ctx, screen, 1.2, |texts| {
        texts.iter().any(|t| t.contains("submit"))
    });

    run_ide(
        &mut app,
        &ctx,
        screen,
        1.3,
        Modifiers::NONE,
        vec![key_ev(Key::Enter, Modifiers::NONE)],
    );
    let after = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text
        .clone();
    assert!(
        after.contains("submit(titulo, qtd)"),
        "modo BestGuess deve preencher argumentos compatíveis do escopo:\n{after}"
    );
    assert!(
        app.editor.code_editor.has_linked_edit(key),
        "argumentos de método devem abrir sessão LinkedEdit navegável via Tab"
    );
    assert_eq!(
        app.editor
            .code_editor
            .linked_edit(key)
            .unwrap()
            .active_group_idx,
        0
    );
    run_ide(
        &mut app,
        &ctx,
        screen,
        1.4,
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    assert_eq!(
        app.editor
            .code_editor
            .linked_edit(key)
            .unwrap()
            .active_group_idx,
        1
    );
}

#[test]
fn lsp_insert_vs_overwrite_mode_and_ctrl_toggle() {
    let code =
        "package demo;\npublic class Main {\n    void run() {\n        ArrOldSuffix x;\n    }\n}\n";
    let items = vec![CompletionItem {
        label: "ArrayList".to_owned(),
        kind: Some(7),
        detail: Some("java.util".to_owned()),
        text_edit: Some(CompletionTextEdit::TextEdit(LspTextEdit {
            range: LspRange {
                start: LspPosition {
                    line: 3,
                    character: 8,
                },
                end: LspPosition {
                    line: 3,
                    character: 20,
                },
            },
            new_text: "ArrayList".to_owned(),
        })),
        ..Default::default()
    }];

    // 1. Padrão AssistInsertMode::Insert preserva sufixo após o cursor ("OldSuffix")
    let (mut app, doc_id, key, _) =
        setup_lsp_java_app("assist-lsp-insert-mode", code, items.clone(), "Doc");
    app.ui.preferences.assist_insert_mode = AssistInsertMode::Insert;

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let cursor = code.find("ArrOldSuffix").unwrap() + 3; // Arr|OldSuffix
    focus_and_place(&mut app, &ctx, screen, 0.95, doc_id, key, cursor);

    run_ide(
        &mut app,
        &ctx,
        screen,
        1.1,
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    wait_until_texts(&mut app, &ctx, screen, 1.2, |texts| {
        texts.iter().any(|t| t.contains("ArrayList"))
    });
    run_ide(
        &mut app,
        &ctx,
        screen,
        1.3,
        Modifiers::NONE,
        vec![key_ev(Key::Enter, Modifiers::NONE)],
    );
    let inserted = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text
        .clone();
    assert!(
        inserted.contains("ArrayListOldSuffix"),
        "modo Inserir deve preservar sufixo à direita do cursor:\n{inserted}"
    );

    // 2. Desfaz e confirma segurando Ctrl (alterna momentaneamente para Sobrescrever)
    run_ide(
        &mut app,
        &ctx,
        screen,
        1.4,
        ctrl_cmd(),
        vec![key_ev(Key::Z, ctrl_cmd())],
    );
    focus_and_place(&mut app, &ctx, screen, 1.42, doc_id, key, cursor);
    run_ide(
        &mut app,
        &ctx,
        screen,
        1.5,
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    wait_until_texts(&mut app, &ctx, screen, 1.6, |texts| {
        texts.iter().any(|t| t.contains("ArrayList"))
    });
    run_ide(
        &mut app,
        &ctx,
        screen,
        1.7,
        ctrl_cmd(),
        vec![key_ev(Key::Enter, ctrl_cmd())],
    );
    let overwritten = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text
        .clone();
    assert!(
        overwritten.contains("    ArrayList x;"),
        "segurar Ctrl durante confirmação deve sobrescrever o identificador inteiro:\n{overwritten}"
    );
}

fn wait_until_texts(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    base_time: f64,
    pred: impl Fn(&[String]) -> bool,
) -> Vec<String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut step = 0usize;
    loop {
        let out = run_ide(
            app,
            ctx,
            screen,
            base_time + step as f64 * 0.01,
            Modifiers::NONE,
            vec![],
        );
        let texts = collect_all_texts(&out.shapes);
        if pred(&texts) {
            return texts;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timeout esperando atualização assíncrona do Code Assistant; textos: {texts:?}"
        );
        step += 1;
        thread::sleep(Duration::from_millis(15));
    }
}

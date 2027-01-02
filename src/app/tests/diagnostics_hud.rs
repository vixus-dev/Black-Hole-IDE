use super::code_editor::cursor::{CursorSelection, EditorViewKey};
use super::*;
use crate::{
    lsp::{
        Diagnostic, DiagnosticCode, JdtlsLaunchSpec, LspPosition, LspProcessHandle, LspRange,
        LspServerStatus, LspSpawner, SpawnedLspProcess, encode_lsp_frame, path_to_file_uri,
        read_lsp_frame,
    },
    runtime::{CompileDiagnostic, JdkInfo},
    theme::{ACCENT, ERROR, WARNING},
    tools::{
        DownloadProgress, ExtractProgress, JDTLS_PINNED_VERSION, JdtlsInstallSource,
        JdtlsInstallation, JdtlsJdkSelection, JdtlsSearchConfig, ToolArchiveFormat,
        ToolCancelHandle, ToolDownloader, ToolError, ToolExtractor, ToolId, ToolManager,
        ToolProvider, ToolRegistry, ToolSpec, sha256_hex, validate_jdtls_home,
    },
};
use eframe::egui::{
    self, Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, Vec2, text::CCursor,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

struct PipeState {
    buf: Mutex<(VecDeque<u8>, bool)>,
    cv: Condvar,
}

impl PipeState {
    fn new() -> Arc<Self> {
        Arc::new(Self { buf: Mutex::new((VecDeque::new(), false)), cv: Condvar::new() })
    }
    fn close(&self) {
        self.buf.lock().unwrap().1 = true;
        self.cv.notify_all();
    }
    fn push(&self, data: &[u8]) -> io::Result<()> {
        let mut g = self.buf.lock().unwrap();
        if g.1 { return Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed")); }
        g.0.extend(data);
        self.cv.notify_all();
        Ok(())
    }
}

struct PipeReader(Arc<PipeState>);
impl Read for PipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let mut g = self.0.buf.lock().unwrap();
        while g.0.is_empty() && !g.1 { g = self.0.cv.wait(g).unwrap(); }
        let mut n = 0;
        while n < out.len() && let Some(b) = g.0.pop_front() { out[n] = b; n += 1; }
        Ok(n)
    }
}
impl Drop for PipeReader { fn drop(&mut self) { self.0.close(); } }

struct PipeWriter(Arc<PipeState>);
impl Write for PipeWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> { self.0.push(data)?; Ok(data.len()) }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}
impl Drop for PipeWriter { fn drop(&mut self) { self.0.close(); } }

struct FakeHandle(Arc<AtomicBool>, Arc<PipeState>, Arc<PipeState>);
impl LspProcessHandle for FakeHandle {
    fn terminate(&self) {
        self.0.store(false, Ordering::SeqCst);
        self.1.close();
        self.2.close();
    }
}

struct ControllableLspSpawner {
    spawn_count: Arc<AtomicUsize>,
    auto_ready: Arc<AtomicBool>,
    hold_initialize: Arc<AtomicBool>,
    fail_next_spawn: Arc<AtomicBool>,
    out_pipe: Arc<Mutex<Option<Arc<PipeState>>>>,
}

impl ControllableLspSpawner {
    fn new(auto_ready: bool) -> Self {
        Self {
            spawn_count: Arc::new(AtomicUsize::new(0)),
            auto_ready: Arc::new(AtomicBool::new(auto_ready)),
            hold_initialize: Arc::new(AtomicBool::new(false)),
            fail_next_spawn: Arc::new(AtomicBool::new(false)),
            out_pipe: Arc::new(Mutex::new(None)),
        }
    }
    fn send_json(&self, msg: &Value) {
        if let Some(p) = self.out_pipe.lock().unwrap().as_ref() {
            let _ = p.push(&encode_lsp_frame(msg.to_string().as_bytes()));
        }
    }
    fn publish_diagnostics(&self, uri: &str, version: i32, diagnostics: &[Diagnostic]) {
        self.send_json(&json!({
            "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
            "params": { "uri": uri, "version": version, "diagnostics": diagnostics }
        }));
    }
}

impl LspSpawner for ControllableLspSpawner {
    fn spawn(&self, _spec: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
        self.spawn_count.fetch_add(1, Ordering::SeqCst);
        if self.fail_next_spawn.load(Ordering::SeqCst) {
            return Err("Falha simulada ao iniciar JDT LS".to_owned());
        }
        let (in_pipe, out_pipe) = (PipeState::new(), PipeState::new());
        *self.out_pipe.lock().unwrap() = Some(Arc::clone(&out_pipe));
        let alive = Arc::new(AtomicBool::new(true));
        let (a, i, o, ready, hold) = (
            Arc::clone(&alive), Arc::clone(&in_pipe), Arc::clone(&out_pipe),
            Arc::clone(&self.auto_ready), Arc::clone(&self.hold_initialize),
        );
        thread::spawn(move || {
            let mut r = BufReader::new(PipeReader(i));
            while a.load(Ordering::SeqCst) {
                let Ok(Some(frame)) = read_lsp_frame(&mut r) else { break };
                let Ok(msg) = serde_json::from_slice::<Value>(&frame) else { continue };
                let id = msg.get("id").cloned();
                match msg.get("method").and_then(Value::as_str).unwrap_or("") {
                    "initialize" => {
                        while hold.load(Ordering::SeqCst) && a.load(Ordering::SeqCst) {
                            thread::sleep(Duration::from_millis(10));
                        }
                        if !a.load(Ordering::SeqCst) { break; }
                        let _ = o.push(&encode_lsp_frame(json!({"jsonrpc":"2.0","id":id,"result":{"capabilities":{}}}).to_string().as_bytes()));
                        if ready.load(Ordering::SeqCst) {
                            let _ = o.push(&encode_lsp_frame(json!({"jsonrpc":"2.0","method":"language/status","params":{"type":"ServiceReady","message":"ServiceReady"}}).to_string().as_bytes()));
                        }
                    }
                    "shutdown" => { let _ = o.push(&encode_lsp_frame(json!({"jsonrpc":"2.0","id":id,"result":null}).to_string().as_bytes())); }
                    "exit" => break,
                    _ => {}
                }
            }
            a.store(false, Ordering::SeqCst);
            o.close();
        });
        Ok(SpawnedLspProcess {
            stdin: Box::new(PipeWriter(Arc::clone(&in_pipe))),
            stdout: Box::new(PipeReader(Arc::clone(&out_pipe))),
            stderr: None,
            handle: Box::new(FakeHandle(alive, in_pipe, out_pipe)),
        })
    }
}

struct FakeDownloader(Mutex<Result<(Vec<u8>, Duration), String>>);
impl ToolDownloader for FakeDownloader {
    fn download(&self, _: &str, dest: &Path, cancel: &ToolCancelHandle, on_prog: &mut dyn FnMut(DownloadProgress)) -> Result<(), ToolError> {
        let (payload, delay) = self.0.lock().unwrap().clone().map_err(ToolError::DownloadFailed)?;
        let mut written = 0usize;
        for chunk in payload.chunks((payload.len() / 4).max(1)) {
            let mut slept = Duration::ZERO;
            while slept < delay {
                if cancel.is_cancelled() { return Err(ToolError::Cancelled); }
                let step = (delay - slept).min(Duration::from_millis(10));
                thread::sleep(step);
                slept += step;
            }
            if cancel.is_cancelled() { return Err(ToolError::Cancelled); }
            fs::OpenOptions::new().create(true).append(true).open(dest).and_then(|mut f| f.write_all(chunk)).map_err(|e| ToolError::Io(e.to_string()))?;
            written += chunk.len();
            on_prog(DownloadProgress { downloaded_bytes: written as u64, total_bytes: Some(payload.len() as u64) });
        }
        Ok(())
    }
}

struct FakeExtractor;
impl ToolExtractor for FakeExtractor {
    fn extract(&self, _: &Path, dest: &Path, _: &ToolCancelHandle, on_prog: &mut dyn FnMut(ExtractProgress)) -> Result<(), ToolError> {
        let cfg = if cfg!(target_os = "windows") { "config_win" } else { "config_linux" };
        fs::create_dir_all(dest.join("plugins")).unwrap();
        fs::create_dir_all(dest.join(cfg)).unwrap();
        fs::write(dest.join("plugins/org.eclipse.equinox.launcher_1.0.0.jar"), b"jar").unwrap();
        fs::write(dest.join(cfg).join("config.ini"), b"ok=1\n").unwrap();
        on_prog(ExtractProgress { total_entries: Some(2) });
        Ok(())
    }
}

struct FakeJdtlsProvider(ToolSpec);
impl ToolProvider for FakeJdtlsProvider {
    fn id(&self) -> &ToolId { &self.0.id }
    fn spec(&self) -> &ToolSpec { &self.0 }
    fn validate_install_dir(&self, dir: &Path) -> Result<(), String> { validate_jdtls_home(dir).map(|_| ()) }
}

fn make_fake_jdk(dir: &Path) -> JdkInfo {
    let home = dir.join("jdk21");
    fs::create_dir_all(home.join("bin")).unwrap();
    let (java_bin, javac_bin) = (home.join("bin/java.exe"), home.join("bin/javac.exe"));
    fs::write(&java_bin, b"fake").unwrap();
    fs::write(&javac_bin, b"fake").unwrap();
    JdkInfo { home, version: "21.0.2".into(), major_version: 21, vendor: Some("Temurin".into()), java_bin, javac_bin }
}

fn make_fake_jdtls(dir: &Path) -> JdtlsInstallation {
    let cfg = if cfg!(target_os = "windows") { "config_win" } else { "config_linux" };
    let home = dir.join("jdtls");
    let (jar, cdir) = (home.join("plugins/org.eclipse.equinox.launcher_1.0.0.jar"), home.join(cfg));
    let ini = cdir.join("config.ini");
    fs::create_dir_all(jar.parent().unwrap()).unwrap();
    fs::create_dir_all(&cdir).unwrap();
    fs::write(&jar, b"fake").unwrap();
    fs::write(&ini, b"osgi.bundles=fake\n").unwrap();
    JdtlsInstallation { home, launcher_jar: jar, config_dir: cdir, config_ini: ini, source: JdtlsInstallSource::Managed, manifest: None, update_available: false }
}

fn write_files(dir: &Path, files: &[(&str, &str)]) -> Vec<PathBuf> {
    let src = dir.join("src");
    fs::create_dir_all(&src).unwrap();
    files.iter().map(|(n, t)| { let p = src.join(n); fs::write(&p, t).unwrap(); p }).collect()
}

fn setup_diag_ws(label: &str, files: &[(&str, &str)], spawner: Arc<ControllableLspSpawner>) -> (BlackHoleApp, PathBuf, Vec<PathBuf>) {
    let dir = temp_project_dir(label);
    let paths = write_files(&dir, files);
    let mut app = new_headless_app_with_store(temp_workspace_store(&format!("{label}-store")));
    let _ = app.create_and_activate_workspace(label, false).unwrap();
    app.add_project_path(&dir);
    let jdk = make_fake_jdk(&dir);
    app.lsp.install_test_spawner(spawner, make_fake_jdtls(&dir), jdk.clone(), vec![jdk], Some(dir.join("jdtls-data")));
    (app, dir, paths)
}

fn setup_tool_ws(label: &str, files: &[(&str, &str)], dl: Arc<FakeDownloader>, sha: &str, jdk_sel: JdtlsJdkSelection, spawner: Arc<ControllableLspSpawner>) -> (BlackHoleApp, PathBuf, Vec<PathBuf>) {
    let dir = temp_project_dir(label);
    let paths = write_files(&dir, files);
    let mut app = new_headless_app_with_store(temp_workspace_store(&format!("{label}-store")));
    let _ = app.create_and_activate_workspace(label, false).unwrap();
    let mut reg = ToolRegistry::new();
    reg.register(Arc::new(FakeJdtlsProvider(ToolSpec {
        id: ToolId::JDTLS, display_name: "Eclipse JDT LS".into(), version: JDTLS_PINNED_VERSION.into(),
        download_url: "https://example.invalid/jdtls.tar.gz".into(), sha256: sha.into(),
        archive_format: ToolArchiveFormat::TarGz, relative_install_dir: "jdtls".into(),
    })));
    let root = dir.join("tools");
    let mgr = ToolManager::with_backends(root.clone(), reg, dl, Arc::new(FakeExtractor), Some(Arc::clone(&app.notify)));
    let cfg = JdtlsSearchConfig { manual_home: None, managed_tools_root: root, portable_dir: None, jdtls_home_env: None, path_dirs: Vec::new(), standalone_dirs: Vec::new() };
    app.lsp.install_test_tool_harness(Some(spawner), mgr, cfg, jdk_sel, Some(dir.join("jdtls-data")));
    app.add_project_path(&dir);
    (app, dir, paths)
}

fn make_diag(sl: u32, sc: u32, el: u32, ec: u32, sev: u32, msg: &str, src: Option<&str>, code: Option<&str>) -> Diagnostic {
    Diagnostic {
        range: LspRange { start: LspPosition { line: sl, character: sc }, end: LspPosition { line: el, character: ec } },
        severity: Some(sev), code: code.map(|c| DiagnosticCode::Str(c.to_owned())), source: src.map(str::to_owned), message: msg.to_owned(), ..Default::default()
    }
}

fn run_frame(app: &mut BlackHoleApp, ctx: &egui::Context, screen: Rect, time: f64, events: Vec<Event>) -> egui::FullOutput {
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), focused: true, time: Some(time), events, ..Default::default() }, |ui| {
        app.process_runtime_events();
        app.sync_lsp_and_code_assist();
        app.shortcuts(ui.ctx());
        egui::Panel::bottom("test-status").exact_size(28.0).show(ui, |ui| app.status_ui(ui));
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out.textures_delta.clear();
    out
}

fn click_pos(app: &mut BlackHoleApp, ctx: &egui::Context, screen: Rect, t: f64, pos: Pos2) {
    run_frame(app, ctx, screen, t, vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
    run_frame(app, ctx, screen, t + 0.02, vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    run_frame(app, ctx, screen, t + 0.04, vec![]);
}

fn click_label(app: &mut BlackHoleApp, ctx: &egui::Context, screen: Rect, t: f64, shapes: &[egui::epaint::ClippedShape], text: &str) {
    let p = find_text_pos(shapes, text).unwrap_or_else(|| panic!("label `{text}` not found"));
    click_pos(app, ctx, screen, t, Pos2::new(p.x + 8.0, p.y + 4.0));
}

fn key_press(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

fn collect_squiggle_colors(shapes: &[egui::epaint::ClippedShape]) -> Vec<Color32> {
    fn walk(shape: &Shape, out: &mut Vec<Color32>) {
        match shape {
            Shape::Path(p) if !p.closed && p.points.len() >= 3 && (p.stroke.width - 1.25).abs() < 0.01 => {
                if let egui::epaint::ColorMode::Solid(c) = p.stroke.color { out.push(c); }
            }
            Shape::Vec(list) => list.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut colors = Vec::new();
    shapes.iter().for_each(|cs| walk(&cs.shape, &mut colors));
    colors
}

fn find_span_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
    fn walk(shape: &Shape, needle: &str) -> Option<Pos2> {
        match shape {
            Shape::Text(t) => {
                let text = t.galley.text();
                let start = text[..text.find(needle)?].chars().count();
                let end = start + needle.chars().count();
                let (r0, r1) = (t.galley.pos_from_cursor(CCursor::new(start)), t.galley.pos_from_cursor(CCursor::new(end)));
                Some(t.pos + Vec2::new((r0.min.x + r1.min.x) * 0.5, r0.center().y))
            }
            Shape::Vec(list) => list.iter().find_map(|s| walk(s, needle)),
            _ => None,
        }
    }
    shapes.iter().find_map(|cs| walk(&cs.shape, needle))
}

fn assert_editor_and_f5_unblocked(app: &mut BlackHoleApp, ctx: &egui::Context, screen: Rect, t: f64, shapes: &[egui::epaint::ClippedShape], anchor: &str, marker: &str) {
    let pos = find_span_center(shapes, anchor).unwrap();
    click_pos(app, ctx, screen, t, pos);
    run_frame(app, ctx, screen, t + 0.06, vec![Event::Text(marker.to_owned())]);
    assert!(app.editor.documents.iter().find(|d| d.id == app.editor.active).unwrap().text.contains(marker));
    app.ui.auto_save_run = false;
    run_frame(app, ctx, screen, t + 0.08, vec![key_press(Key::F5)]);
    assert!(app.exec.pre_run_modal.is_some() || !app.exec.instances.is_empty(), "F5 must remain responsive");
    app.exec.pre_run_modal = None;
}

#[test]
fn ca_is_01_editor_squiggles_are_virtualized_differentiated_and_show_hover_tooltip() {
    let mut src = String::from("package demo;\npublic class Main {\n    int errorVar = \"bad\";\n    int warnVar = 1;\n    int infoVar = 2;\n");
    for line in 6..=129 { src.push_str(&format!("    int filler_{line:03} = {line};\n")); }
    src.push_str("    int farOffscreenError = \"offscreen\";\n}\n");

    let spawner = Arc::new(ControllableLspSpawner::new(true));
    let (mut app, _dir, paths) = setup_diag_ws("diag-hud-ca01", &[("Main.java", &src)], spawner.clone());
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.status(), LspServerStatus::Ready)
    }));
    assert!(app.open_path(paths[0].clone()));
    let doc_id = app.editor.active;
    spawner.publish_diagnostics(&path_to_file_uri(&paths[0]).unwrap(), 1, &[
        make_diag(2, 8, 2, 16, 1, "Type mismatch: cannot convert from String to int", Some("Java"), Some("536871")),
        make_diag(3, 8, 3, 15, 2, "Local variable warnVar is unused", Some("Java"), None),
        make_diag(4, 8, 4, 15, 3, "Informational note on infoVar", None, None),
        make_diag(129, 8, 129, 25, 1, "Offscreen error on line 130", Some("Java"), None),
    ]);
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        app.diagnostics.counts() == (2, 1, 1)
    }));

    let ctx = egui::Context::default();
    crate::theme::setup(&ctx);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 420.0));
    let out_top = run_frame(&mut app, &ctx, screen, 0.1, vec![]);
    let top_colors = collect_squiggle_colors(&out_top.shapes);
    assert_eq!(top_colors.len(), 3);
    assert!(top_colors.contains(&ERROR) && top_colors.contains(&WARNING) && top_colors.contains(&ACCENT));
    assert_ne!(ERROR, WARNING);
    assert_ne!(WARNING, ACCENT);

    let span_pos = find_span_center(&out_top.shapes, "errorVar").unwrap();
    run_frame(&mut app, &ctx, screen, 0.2, vec![Event::PointerMoved(span_pos)]);
    let hovered = collect_all_texts(&run_frame(&mut app, &ctx, screen, 0.25, vec![Event::PointerMoved(span_pos)]).shapes);
    assert!(hovered.iter().any(|t| t.contains("Type mismatch: cannot convert from String to int")));
    assert!(hovered.iter().any(|t| t.contains("Java (536871)")));
    let unhovered = collect_all_texts(&run_frame(&mut app, &ctx, screen, 0.3, vec![Event::PointerMoved(Pos2::new(920.0, 340.0))]).shapes);
    assert!(!unhovered.iter().any(|t| t.contains("Type mismatch: cannot convert from String to int")));

    app.editor.jump_to(doc_id, 130, 9);
    let mut out_bottom = egui::FullOutput::default();
    for step in 1..=6 { out_bottom = run_frame(&mut app, &ctx, screen, 0.3 + step as f64 * 0.25, vec![]); }
    assert_eq!(collect_squiggle_colors(&out_bottom.shapes), vec![ERROR]);
    assert!(app.editor.metrics_cache.last_gutter_painted_rows() < 40);
    app.lsp.shutdown();
}

#[test]
fn ca_is_02_problems_tab_coexists_jdtls_and_javac_and_clicks_to_jump() {
    let main_src = "package demo;\npublic class Main {\n    int unusedField = 1;\n    int broken = 2\n}\n";
    let helper_src = "package demo;\npublic class Helper {\n    void a() {}\n    void b() {}\n    void c() {}\n    void d() {}\n    void e() {\n        UnknownType ref = null;\n    }\n}\n";
    let spawner = Arc::new(ControllableLspSpawner::new(true));
    let (mut app, _dir, paths) = setup_diag_ws("diag-hud-ca02", &[("Main.java", main_src), ("Helper.java", helper_src)], spawner.clone());
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.status(), LspServerStatus::Ready)
    }));
    assert!(app.open_path(paths[0].clone()));
    spawner.publish_diagnostics(&path_to_file_uri(&paths[1]).unwrap(), 1, &[
        make_diag(7, 20, 7, 23, 1, "UnknownType cannot be resolved to a type", Some("Java"), Some("16777218")),
    ]);
    spawner.publish_diagnostics(&path_to_file_uri(&paths[0]).unwrap(), 1, &[
        make_diag(2, 8, 2, 19, 2, "The value of the field Main.unusedField is not used", Some("Java"), None),
    ]);
    app.exec.diagnostics.push(CompileDiagnostic { file: Some(paths[0].clone()), line: Some(4), column: Some(19), message: "';' expected".to_owned() });
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        app.diagnostics.counts() == (1, 1, 0)
    }));

    (app.ui.console_open, app.ui.problems_open) = (true, true);
    app.editor.layout.ensure_console(true);
    let ctx = egui::Context::default();
    crate::theme::setup(&ctx);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 1080.0));
    run_frame(&mut app, &ctx, screen, 0.1, vec![]);
    let out = run_frame(&mut app, &ctx, screen, 0.15, vec![]);
    let texts = collect_all_texts(&out.shapes);
    assert!(texts.iter().any(|t| t == "Eclipse JDT LS — tempo real (2)"));
    assert!(texts.iter().any(|t| t == "Compilação F5 (javac) — último build (1)"));
    assert!(texts.iter().any(|t| t == "JDT LS: 1 erro(s), 1 aviso(s)  ·  javac: 1 erro(s)"));
    let helper_row = "[JDT LS] [ERRO]  Helper.java:8:21  —  UnknownType cannot be resolved to a type  [Java · 16777218]";
    assert!(texts.iter().any(|t| t == helper_row));
    assert!(texts.iter().any(|t| t == "[javac] [ERRO]  Main.java:4:19  —  ';' expected"));

    click_label(&mut app, &ctx, screen, 0.25, &out.shapes, helper_row);
    run_frame(&mut app, &ctx, screen, 0.35, vec![]);
    assert_eq!(app.editor.documents.iter().find(|d| d.id == app.editor.active).unwrap().name, "Helper.java");
    assert_eq!((app.editor.line, app.editor.column), (8, 21));
    app.lsp.shutdown();
}

#[test]
fn ca_is_03_hud_reflects_lsp_states_restart_and_stays_nonblocking() {
    let spawner = Arc::new(ControllableLspSpawner::new(false));
    spawner.hold_initialize.store(true, Ordering::SeqCst);
    let (mut app, _dir, paths) = setup_diag_ws("diag-hud-ca03-lsp", &[("Main.java", "package demo;\npublic class Main {\n    public static void main(String[] args) {}\n}\n")], spawner.clone());
    assert!(app.open_path(paths[0].clone()));
    let ctx = egui::Context::default();
    crate::theme::setup(&ctx);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));

    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.status(), LspServerStatus::Initializing) && spawner.spawn_count.load(Ordering::SeqCst) == 1
    }));
    assert!(collect_all_texts(&run_frame(&mut app, &ctx, screen, 0.1, vec![]).shapes).iter().any(|t| t == "JDT LS: Inicializando"));

    spawner.hold_initialize.store(false, Ordering::SeqCst);
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.status(), LspServerStatus::Indexing { .. })
    }));
    spawner.send_json(&json!({ "jsonrpc": "2.0", "method": "$/progress", "params": { "token": "idx", "value": { "kind": "begin", "title": "Indexando projeto", "percentage": 42 } } }));
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.status(), LspServerStatus::Indexing { percentage: Some(42), .. })
    }));
    assert!(collect_all_texts(&run_frame(&mut app, &ctx, screen, 0.2, vec![]).shapes).iter().any(|t| t == "JDT LS: Indexando (42%)"));

    spawner.send_json(&json!({ "jsonrpc": "2.0", "method": "$/progress", "params": { "token": "idx", "value": { "kind": "end" } } }));
    spawner.send_json(&json!({ "jsonrpc": "2.0", "method": "language/status", "params": { "type": "ServiceReady", "message": "ServiceReady" } }));
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.status(), LspServerStatus::Ready)
    }));
    let out_ready = run_frame(&mut app, &ctx, screen, 0.3, vec![]);
    assert!(collect_all_texts(&out_ready.shapes).iter().any(|t| t == "JDT LS: Pronto"));

    spawner.fail_next_spawn.store(true, Ordering::SeqCst);
    click_label(&mut app, &ctx, screen, 0.4, &out_ready.shapes, "Reiniciar");
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.status(), LspServerStatus::Unavailable { .. }) && spawner.spawn_count.load(Ordering::SeqCst) == 2
    }));
    let out_unavail = run_frame(&mut app, &ctx, screen, 0.5, vec![]);
    assert!(collect_all_texts(&out_unavail.shapes).iter().any(|t| t == "JDT LS: Indisponível"));
    assert_editor_and_f5_unblocked(&mut app, &ctx, screen, 0.6, &out_unavail.shapes, "main(String[]", "// nonblocking");

    spawner.fail_next_spawn.store(false, Ordering::SeqCst);
    spawner.auto_ready.store(true, Ordering::SeqCst);
    let out_rec = run_frame(&mut app, &ctx, screen, 0.8, vec![]);
    click_label(&mut app, &ctx, screen, 0.9, &out_rec.shapes, "Reiniciar");
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.status(), LspServerStatus::Ready) && spawner.spawn_count.load(Ordering::SeqCst) == 3
    }));
    app.lsp.shutdown();
}

#[test]
fn ca_is_03_tool_install_progress_cancel_retry_and_failure_keep_editor_and_f5_unblocked() {
    let payload = b"jdtls-archive-payload-for-hud-test".to_vec();
    let dl = Arc::new(FakeDownloader(Mutex::new(Ok((payload.clone(), Duration::from_millis(400))))));
    let jdk = make_fake_jdk(&temp_project_dir("diag-hud-tool-jdk"));
    let (mut app, _dir, paths) = setup_tool_ws(
        "diag-hud-ca03-tools",
        &[("Main.java", "package demo;\npublic class Main {\n    void ok() {}\n}\n")],
        dl.clone(),
        &sha256_hex(&payload),
        JdtlsJdkSelection::Selected { jdk, is_manual: false },
        Arc::new(ControllableLspSpawner::new(true)),
    );
    assert!(app.open_path(paths[0].clone()));
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.tool_install_feedback(), super::lsp_bridge::ToolInstallFeedback::InProgress { .. })
    }));

    let ctx = egui::Context::default();
    crate::theme::setup(&ctx);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
    let out_prog = run_frame(&mut app, &ctx, screen, 0.1, vec![]);
    let prog_texts = collect_all_texts(&out_prog.shapes);
    assert!(prog_texts.iter().any(|t| t.starts_with("Instalando dependências: Eclipse JDT LS")));
    assert!(prog_texts.iter().any(|t| t == "Cancelar"));
    assert_editor_and_f5_unblocked(&mut app, &ctx, screen, 0.2, &out_prog.shapes, "void ok()", "// while-installing");

    let out_pre_cancel = run_frame(&mut app, &ctx, screen, 0.35, vec![]);
    click_label(&mut app, &ctx, screen, 0.4, &out_pre_cancel.shapes, "Cancelar");
    let out_cancelled = run_frame(&mut app, &ctx, screen, 0.5, vec![]);
    let cancel_texts = collect_all_texts(&out_cancelled.shapes);
    assert!(cancel_texts.iter().any(|t| t == "Instalação JDT LS cancelada"));

    *dl.0.lock().unwrap() = Err("falha de rede simulada".to_owned());
    click_label(&mut app, &ctx, screen, 0.6, &out_cancelled.shapes, "Tentar novamente");
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.tool_install_feedback(), super::lsp_bridge::ToolInstallFeedback::Failed { .. })
    }));
    let out_failed = run_frame(&mut app, &ctx, screen, 0.7, vec![]);
    assert!(collect_all_texts(&out_failed.shapes).iter().any(|t| t == "Falha ao instalar JDT LS"));

    *dl.0.lock().unwrap() = Ok((payload, Duration::ZERO));
    click_label(&mut app, &ctx, screen, 0.8, &out_failed.shapes, "Tentar novamente");
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(app.lsp.tool_install_feedback(), super::lsp_bridge::ToolInstallFeedback::Installed)
            && matches!(app.lsp.status(), LspServerStatus::Ready)
    }));
    assert!(collect_all_texts(&run_frame(&mut app, &ctx, screen, 0.9, vec![]).shapes).iter().any(|t| t == "JDT LS: Pronto"));
    app.lsp.shutdown();
}

#[test]
fn ca_is_03_missing_jdk21_warns_in_hud_while_editor_templates_and_f5_stay_functional() {
    let payload = b"jdtls-archive-for-missing-jdk21".to_vec();
    let dl = Arc::new(FakeDownloader(Mutex::new(Ok((payload.clone(), Duration::ZERO)))));
    let (mut app, dir, paths) = setup_tool_ws(
        "diag-hud-ca03-nojdk21",
        &[("Main.java", "package demo;\npublic class Main {\n    main\n}\n")],
        dl,
        &sha256_hex(&payload),
        JdtlsJdkSelection::MissingJdk21 { detected_jdks: Vec::new(), reason: "Nenhum JDK 21+ encontrado.".to_owned() },
        Arc::new(ControllableLspSpawner::new(true)),
    );
    assert!(app.open_path(paths[0].clone()));
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        matches!(
            app.lsp.tool_install_feedback(),
            super::lsp_bridge::ToolInstallFeedback::Installed
        ) && app.lsp.missing_jdk21_message().is_some()
            && matches!(app.lsp.status(), LspServerStatus::Unavailable { .. })
    }));

    let ctx = egui::Context::default();
    crate::theme::setup(&ctx);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
    let out = run_frame(&mut app, &ctx, screen, 0.1, vec![]);
    let texts = collect_all_texts(&out.shapes);
    assert!(texts.iter().any(|t| t == "JDK 21+ ausente"));
    assert!(texts.iter().any(|t| t == "JDT LS: Indisponível"));

    click_label(&mut app, &ctx, screen, 0.2, &out.shapes, "JDK 21+ ausente");
    assert!(app.ui.settings_open);
    app.close_settings();

    let doc_id = app.editor.active;
    let key = EditorViewKey::new(app.editor.layout.focused_editor, doc_id);
    click_pos(&mut app, &ctx, screen, 0.3, find_span_center(&out.shapes, "main").unwrap());
    let doc = app.editor.documents.iter().find(|d| d.id == doc_id).unwrap().clone();
    app.editor.code_editor.set_cursor(key, &doc, CursorSelection::collapsed(doc.text.find("main").unwrap() + 4));
    run_frame(&mut app, &ctx, screen, 0.4, vec![key_press(Key::Tab)]);
    assert!(app.editor.documents.iter().find(|d| d.id == doc_id).unwrap().text.contains("public static void main(String[] args)"));

    app.ui.auto_save_run = false;
    run_frame(&mut app, &ctx, screen, 0.5, vec![key_press(Key::F5)]);
    assert!(app.exec.pre_run_modal.is_some() || !app.exec.instances.is_empty());
    app.exec.pre_run_modal = None;

    app.lsp.set_test_jdk_selection(JdtlsJdkSelection::Selected { jdk: make_fake_jdk(&dir), is_manual: false });
    let out2 = run_frame(&mut app, &ctx, screen, 0.6, vec![]);
    click_label(&mut app, &ctx, screen, 0.7, &out2.shapes, "Reiniciar");
    assert!(wait_app_until(&mut app, Duration::from_secs(3), |app| {
        app.sync_lsp_and_code_assist();
        app.lsp.missing_jdk21_message().is_none() && matches!(app.lsp.status(), LspServerStatus::Ready)
    }));
    app.lsp.shutdown();
}

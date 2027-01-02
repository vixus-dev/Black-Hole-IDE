use super::code_editor::cursor::{CursorSelection, EditorViewKey};
use super::lsp_bridge::ToolInstallFeedback as Tif;
use super::*;
use crate::{
    documents::Document,
    lsp::{
        Diagnostic, DiagnosticCode, JdtlsLaunchSpec, LspPosition, LspProcessHandle, LspRange,
        LspServerStatus as Ls, LspSpawner, SpawnedLspProcess, encode_lsp_frame, path_to_file_uri,
        read_lsp_frame,
    },
    runtime::{CompileDiagnostic, JdkInfo},
    theme::{ACCENT, ERROR, WARNING},
    tools::{
        DownloadProgress, ExtractProgress, JDTLS_PINNED_VERSION, JdtlsJdkSelection,
        JdtlsSearchConfig, ToolArchiveFormat, ToolCancelHandle, ToolDownloader, ToolError,
        ToolExtractor, ToolId, ToolManager, ToolProvider, ToolRegistry, ToolSpec, sha256_hex,
        validate_jdtls_home,
    },
};
use eframe::egui::{
    self, Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, Vec2,
    epaint::ClippedShape, text::CCursor,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

struct PipeEnd(Mutex<Option<mpsc::Sender<Vec<u8>>>>);
impl PipeEnd {
    fn pair() -> (Arc<Self>, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel();
        (Arc::new(Self(Mutex::new(Some(tx)))), rx)
    }
    fn close(&self) {
        *self.0.lock().unwrap() = None;
    }
    fn open(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }
    fn push(&self, data: &[u8]) -> io::Result<()> {
        let guard = self.0.lock().unwrap();
        let tx = guard
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "closed"))?;
        tx.send(data.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
    }
}

struct PipeReader(mpsc::Receiver<Vec<u8>>, VecDeque<u8>);
impl Read for PipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.1.is_empty() {
            let Ok(chunk) = self.0.recv() else {
                return Ok(0);
            };
            self.1.extend(chunk);
        }
        let n = out.len().min(self.1.len());
        out[..n]
            .iter_mut()
            .for_each(|b| *b = self.1.pop_front().unwrap());
        Ok(n)
    }
}

struct PipeWriter(Arc<PipeEnd>);
impl Write for PipeWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.push(data)?;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Drop for PipeWriter {
    fn drop(&mut self) {
        self.0.close();
    }
}

struct FakeHandle(Arc<PipeEnd>, Arc<PipeEnd>);
impl LspProcessHandle for FakeHandle {
    fn terminate(&self) {
        self.0.close();
        self.1.close();
    }
}

#[derive(Default)]
struct ControllableLspSpawner {
    spawn_count: Arc<AtomicUsize>,
    auto_ready: Arc<AtomicBool>,
    hold_initialize: Arc<AtomicBool>,
    fail_next_spawn: Arc<AtomicBool>,
    out_tx: Mutex<Option<Arc<PipeEnd>>>,
}

impl ControllableLspSpawner {
    fn new(auto_ready: bool) -> Self {
        Self {
            auto_ready: Arc::new(AtomicBool::new(auto_ready)),
            ..Default::default()
        }
    }
    fn spawns(&self) -> usize {
        self.spawn_count.load(Ordering::SeqCst)
    }
    fn ready_json() -> Value {
        json!({"jsonrpc":"2.0","method":"language/status","params":{"type":"ServiceReady","message":"ServiceReady"}})
    }
    fn send_json(&self, msg: &Value) {
        if let Some(tx) = self.out_tx.lock().unwrap().as_ref() {
            let _ = tx.push(&encode_lsp_frame(msg.to_string().as_bytes()));
        }
    }
    fn pub_diag(&self, path: &Path, diagnostics: &[Diagnostic]) {
        let uri = path_to_file_uri(path).unwrap();
        self.send_json(&json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":uri,"version":1,"diagnostics":diagnostics}}));
    }
}

impl LspSpawner for ControllableLspSpawner {
    fn spawn(&self, _spec: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
        self.spawn_count.fetch_add(1, Ordering::SeqCst);
        if self.fail_next_spawn.load(Ordering::SeqCst) {
            return Err("Falha simulada ao iniciar JDT LS".to_owned());
        }
        let ((in_tx, in_rx), (out_tx, out_rx)) = (PipeEnd::pair(), PipeEnd::pair());
        *self.out_tx.lock().unwrap() = Some(Arc::clone(&out_tx));
        let (i, o, ready, hold) = (
            Arc::clone(&in_tx),
            Arc::clone(&out_tx),
            Arc::clone(&self.auto_ready),
            Arc::clone(&self.hold_initialize),
        );
        thread::spawn(move || {
            let mut r = BufReader::new(PipeReader(in_rx, VecDeque::new()));
            let send = |v: Value| {
                let _ = o.push(&encode_lsp_frame(v.to_string().as_bytes()));
            };
            while let Ok(Some(frame)) = read_lsp_frame(&mut r) {
                let Ok(msg) = serde_json::from_slice::<Value>(&frame) else {
                    continue;
                };
                let id = msg.get("id").cloned();
                match msg.get("method").and_then(Value::as_str).unwrap_or("") {
                    "initialize" => {
                        while hold.load(Ordering::SeqCst) && i.open() {
                            thread::sleep(Duration::from_millis(10));
                        }
                        if !i.open() {
                            break;
                        }
                        send(json!({"jsonrpc":"2.0","id":id,"result":{"capabilities":{}}}));
                        if ready.load(Ordering::SeqCst) {
                            send(Self::ready_json());
                        }
                    }
                    "shutdown" => send(json!({"jsonrpc":"2.0","id":id,"result":null})),
                    "exit" => break,
                    _ => {}
                }
            }
            o.close();
        });
        Ok(SpawnedLspProcess {
            stdin: Box::new(PipeWriter(Arc::clone(&in_tx))),
            stdout: Box::new(PipeReader(out_rx, VecDeque::new())),
            stderr: None,
            handle: Box::new(FakeHandle(in_tx, out_tx)),
        })
    }
}

struct FakeDownloader(Mutex<Result<(Vec<u8>, Duration), String>>);
impl ToolDownloader for FakeDownloader {
    fn download(
        &self,
        _: &str,
        dest: &Path,
        cancel: &ToolCancelHandle,
        on_prog: &mut dyn FnMut(DownloadProgress),
    ) -> Result<(), ToolError> {
        let (payload, delay) = self
            .0
            .lock()
            .unwrap()
            .clone()
            .map_err(ToolError::DownloadFailed)?;
        for _ in 0..(delay.as_millis() / 10) {
            if cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            thread::sleep(Duration::from_millis(10));
        }
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        fs::write(dest, &payload).map_err(|e| ToolError::Io(e.to_string()))?;
        let total = payload.len() as u64;
        on_prog(DownloadProgress {
            downloaded_bytes: total,
            total_bytes: Some(total),
        });
        Ok(())
    }
}

fn write_jdtls_tree(home: &Path) {
    let cfg = if cfg!(target_os = "windows") {
        "config_win"
    } else {
        "config_linux"
    };
    let (jar, ini) = (
        home.join("plugins/org.eclipse.equinox.launcher_1.0.0.jar"),
        home.join(cfg).join("config.ini"),
    );
    for (p, b) in [(&jar, b"jar".as_slice()), (&ini, b"ok=1\n".as_slice())] {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b).unwrap();
    }
}

struct FakeExtractor;
impl ToolExtractor for FakeExtractor {
    fn extract(
        &self,
        _: &Path,
        dest: &Path,
        _: &ToolCancelHandle,
        on_prog: &mut dyn FnMut(ExtractProgress),
    ) -> Result<(), ToolError> {
        write_jdtls_tree(dest);
        on_prog(ExtractProgress {
            total_entries: Some(2),
        });
        Ok(())
    }
}

struct FakeJdtlsProvider(ToolSpec);
impl ToolProvider for FakeJdtlsProvider {
    fn id(&self) -> &ToolId {
        &self.0.id
    }
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    fn validate_install_dir(&self, dir: &Path) -> Result<(), String> {
        validate_jdtls_home(dir).map(|_| ())
    }
}

fn make_fake_jdk(dir: &Path) -> JdkInfo {
    let home = dir.join("jdk21");
    fs::create_dir_all(home.join("bin")).unwrap();
    let (java_bin, javac_bin) = (home.join("bin/java.exe"), home.join("bin/javac.exe"));
    for p in [&java_bin, &javac_bin] {
        fs::write(p, b"fake").unwrap();
    }
    JdkInfo {
        home,
        version: "21.0.2".into(),
        major_version: 21,
        vendor: Some("Temurin".into()),
        java_bin,
        javac_bin,
    }
}

fn make_diag(pos: [u32; 3], sev: u32, msg: &str, src: &str, code: &str) -> Diagnostic {
    Diagnostic {
        range: LspRange {
            start: LspPosition {
                line: pos[0],
                character: pos[1],
            },
            end: LspPosition {
                line: pos[0],
                character: pos[2],
            },
        },
        severity: Some(sev),
        code: (!code.is_empty()).then(|| DiagnosticCode::Str(code.to_owned())),
        source: (!src.is_empty()).then(|| src.to_owned()),
        message: msg.to_owned(),
        ..Default::default()
    }
}

struct HudHarness {
    app: BlackHoleApp,
    ctx: egui::Context,
    screen: Rect,
    t: f64,
}

impl HudHarness {
    fn base(label: &str, files: &[(&str, &str)]) -> (Self, PathBuf, Vec<PathBuf>) {
        let dir = temp_project_dir(label);
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        let paths = files
            .iter()
            .map(|(n, t)| {
                let p = src.join(n);
                fs::write(&p, t).unwrap();
                p
            })
            .collect();
        let mut app = new_headless_app_with_store(temp_workspace_store(&format!("{label}-store")));
        let _ = app.create_and_activate_workspace(label, false).unwrap();
        let ctx = egui::Context::default();
        crate::theme::setup(&ctx);
        (
            Self {
                app,
                ctx,
                screen: Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)),
                t: 0.05,
            },
            dir,
            paths,
        )
    }

    fn diag(
        label: &str,
        files: &[(&str, &str)],
        spawner: Arc<ControllableLspSpawner>,
    ) -> (Self, PathBuf, Vec<PathBuf>) {
        let (mut this, dir, paths) = Self::base(label, files);
        this.app.add_project_path(&dir);
        let jdk = make_fake_jdk(&dir);
        let home = dir.join("jdtls");
        write_jdtls_tree(&home);
        let inst = validate_jdtls_home(&home).unwrap();
        this.app.lsp.install_test_spawner(
            spawner,
            inst,
            jdk.clone(),
            vec![jdk],
            Some(dir.join("jdtls-data")),
        );
        (this, dir, paths)
    }

    fn tool(
        label: &str,
        main_src: &str,
        payload: &[u8],
        delay_ms: u64,
        jdk_sel: JdtlsJdkSelection,
    ) -> (Self, PathBuf, Vec<PathBuf>, Arc<FakeDownloader>) {
        let (mut this, dir, paths) = Self::base(label, &[("Main.java", main_src)]);
        let dl = Arc::new(FakeDownloader(Mutex::new(Ok((
            payload.to_vec(),
            Duration::from_millis(delay_ms),
        )))));
        let mut reg = ToolRegistry::new();
        reg.register(Arc::new(FakeJdtlsProvider(ToolSpec {
            id: ToolId::JDTLS,
            display_name: "Eclipse JDT LS".into(),
            version: JDTLS_PINNED_VERSION.into(),
            download_url: "https://example.invalid/jdtls.tar.gz".into(),
            sha256: sha256_hex(payload),
            archive_format: ToolArchiveFormat::TarGz,
            relative_install_dir: "jdtls".into(),
        })));
        let root = dir.join("tools");
        let mgr = ToolManager::with_backends(
            root.clone(),
            reg,
            dl.clone(),
            Arc::new(FakeExtractor),
            Some(Arc::clone(&this.app.notify)),
        );
        let cfg = JdtlsSearchConfig {
            manual_home: None,
            managed_tools_root: root,
            portable_dir: None,
            jdtls_home_env: None,
            path_dirs: Vec::new(),
            standalone_dirs: Vec::new(),
        };
        this.app.lsp.install_test_tool_harness(
            Some(Arc::new(ControllableLspSpawner::new(true))),
            mgr,
            cfg,
            jdk_sel,
            Some(dir.join("jdtls-data")),
        );
        this.app.add_project_path(&dir);
        (this, dir, paths, dl)
    }

    fn wait(&mut self, mut cond: impl FnMut(&mut BlackHoleApp) -> bool) {
        assert!(wait_app_until(
            &mut self.app,
            Duration::from_secs(3),
            |app| {
                app.sync_lsp_and_code_assist();
                cond(app)
            }
        ));
    }
    fn wait_lsp(&mut self, mut f: impl FnMut(&Ls) -> bool) {
        self.wait(|a| f(a.lsp.status()));
    }
    fn doc(&self) -> &Document {
        self.app
            .editor
            .documents
            .iter()
            .find(|d| d.id == self.app.editor.active)
            .unwrap()
    }

    fn frame(&mut self, dt: f64, events: Vec<Event>) -> egui::FullOutput {
        self.t += dt;
        let mut out = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(self.screen),
                focused: true,
                time: Some(self.t),
                events,
                ..Default::default()
            },
            |ui| {
                self.app.process_runtime_events();
                self.app.sync_lsp_and_code_assist();
                self.app.shortcuts(ui.ctx());
                egui::Panel::bottom("test-status")
                    .exact_size(28.0)
                    .show(ui, |ui| self.app.status_ui(ui));
                egui::CentralPanel::default().show(ui, |ui| self.app.workspace_area_ui(ui));
            },
        );
        out.textures_delta.clear();
        out
    }
    fn step(&mut self) -> Vec<ClippedShape> {
        self.frame(0.05, vec![]).shapes
    }
    fn step_assert(&mut self, expected: &str) -> Vec<ClippedShape> {
        let s = self.step();
        assert!(has_text(&s, expected), "missing `{expected}`");
        s
    }

    fn click_pos(&mut self, pos: Pos2) {
        let btn = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(0.02, vec![Event::PointerMoved(pos), btn(true)]);
        self.frame(0.02, vec![btn(false)]);
        self.frame(0.02, vec![]);
    }

    fn click_step(&mut self, shapes: &[ClippedShape], text: &str) -> Vec<ClippedShape> {
        let p = find_text_pos(shapes, text).unwrap_or_else(|| panic!("label `{text}` not found"));
        self.click_pos(Pos2::new(p.x + 8.0, p.y + 4.0));
        self.step()
    }

    fn assert_f5_ready(&mut self) {
        self.app.ui.auto_save_run = false;
        self.frame(0.05, vec![key_press(Key::F5)]);
        assert!(
            self.app.exec.pre_run_modal.is_some() || !self.app.exec.instances.is_empty(),
            "F5 must remain responsive"
        );
        self.app.exec.pre_run_modal = None;
    }

    fn assert_unblocked(&mut self, shapes: &[ClippedShape], anchor: &str, marker: &str) {
        self.click_pos(find_span_center(shapes, anchor).unwrap());
        self.frame(0.05, vec![Event::Text(marker.to_owned())]);
        assert!(self.doc().text.contains(marker));
        self.assert_f5_ready();
    }
}

fn has_text(shapes: &[ClippedShape], needle: &str) -> bool {
    collect_all_texts(shapes).iter().any(|t| t == needle)
}

fn key_press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn collect_squiggle_colors(shapes: &[ClippedShape]) -> Vec<Color32> {
    fn walk(shape: &Shape, out: &mut Vec<Color32>) {
        match shape {
            Shape::Path(p)
                if !p.closed && p.points.len() >= 3 && (p.stroke.width - 1.25).abs() < 0.01 =>
            {
                if let egui::epaint::ColorMode::Solid(c) = p.stroke.color {
                    out.push(c);
                }
            }
            Shape::Vec(list) => list.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut colors = Vec::new();
    shapes.iter().for_each(|cs| walk(&cs.shape, &mut colors));
    colors
}

fn find_span_center(shapes: &[ClippedShape], needle: &str) -> Option<Pos2> {
    fn walk(shape: &Shape, needle: &str) -> Option<Pos2> {
        match shape {
            Shape::Text(t) => {
                let text = t.galley.text();
                let start = text[..text.find(needle)?].chars().count();
                let (r0, r1) = (
                    t.galley.pos_from_cursor(CCursor::new(start)),
                    t.galley
                        .pos_from_cursor(CCursor::new(start + needle.chars().count())),
                );
                Some(t.pos + Vec2::new((r0.min.x + r1.min.x) * 0.5, r0.center().y))
            }
            Shape::Vec(list) => list.iter().find_map(|s| walk(s, needle)),
            _ => None,
        }
    }
    shapes.iter().find_map(|cs| walk(&cs.shape, needle))
}

#[test]
fn ca_is_01_editor_squiggles_are_virtualized_differentiated_and_show_hover_tooltip() {
    let fillers: String = (6..=129)
        .map(|l| format!("    int filler_{l:03} = {l};\n"))
        .collect();
    let src = format!(
        "package demo;\npublic class Main {{\n    int errorVar = \"bad\";\n    int warnVar = 1;\n    int infoVar = 2;\n{fillers}    int farOffscreenError = \"offscreen\";\n}}\n"
    );
    let spawner = Arc::new(ControllableLspSpawner::new(true));
    let (mut h, _dir, paths) =
        HudHarness::diag("diag-hud-ca01", &[("Main.java", &src)], spawner.clone());
    h.screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 420.0));
    h.wait_lsp(|s| matches!(s, Ls::Ready));
    assert!(h.app.open_path(paths[0].clone()));
    let doc_id = h.app.editor.active;
    let d = make_diag;
    let err = "Type mismatch: cannot convert from String to int";
    let warn = "Local variable warnVar is unused";
    let diags = [
        d([2, 8, 16], 1, err, "Java", "536871"),
        d([3, 8, 15], 2, warn, "Java", ""),
        d([4, 8, 15], 3, "Informational note on infoVar", "", ""),
        d([129, 8, 25], 1, "Offscreen error on line 130", "Java", ""),
    ];
    spawner.pub_diag(&paths[0], &diags);
    h.wait(|a| a.diagnostics.counts() == (2, 1, 1));

    let top = h.step();
    let colors = collect_squiggle_colors(&top);
    assert_eq!(colors.len(), 3);
    assert!(colors.contains(&ERROR) && colors.contains(&WARNING) && colors.contains(&ACCENT));
    assert_ne!(ERROR, WARNING);
    assert_ne!(WARNING, ACCENT);

    let span_pos = find_span_center(&top, "errorVar").unwrap();
    let mv = |h: &mut HudHarness, p| {
        collect_all_texts(&h.frame(0.05, vec![Event::PointerMoved(p)]).shapes)
    };
    mv(&mut h, span_pos);
    let hovered = mv(&mut h, span_pos);
    assert!(hovered.iter().any(|t| t.contains(err)));
    assert!(hovered.iter().any(|t| t.contains("Java (536871)")));
    assert!(
        !mv(&mut h, Pos2::new(920.0, 340.0))
            .iter()
            .any(|t| t.contains(err))
    );

    h.app.editor.jump_to(doc_id, 130, 9);
    let mut bottom = Vec::new();
    for _ in 0..6 {
        bottom = h.frame(0.25, vec![]).shapes;
    }
    assert_eq!(collect_squiggle_colors(&bottom), vec![ERROR]);
    assert!(h.app.editor.metrics_cache.last_gutter_painted_rows() < 40);
    h.app.lsp.shutdown();
}

#[test]
fn ca_is_02_problems_tab_coexists_jdtls_and_javac_and_clicks_to_jump() {
    let main_src =
        "package demo;\npublic class Main {\n    int unusedField = 1;\n    int broken = 2\n}\n";
    let helper_src = "package demo;\npublic class Helper {\n    void a() {}\n    void b() {}\n    void c() {}\n    void d() {}\n    void e() {\n        UnknownType ref = null;\n    }\n}\n";
    let spawner = Arc::new(ControllableLspSpawner::new(true));
    let files = [("Main.java", main_src), ("Helper.java", helper_src)];
    let (mut h, _dir, paths) = HudHarness::diag("diag-hud-ca02", &files, spawner.clone());
    h.screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 1080.0));
    h.wait_lsp(|s| matches!(s, Ls::Ready));
    assert!(h.app.open_path(paths[0].clone()));
    let d = make_diag;
    let m1 = "UnknownType cannot be resolved to a type";
    let m2 = "The value of the field Main.unusedField is not used";
    spawner.pub_diag(&paths[1], &[d([7, 20, 23], 1, m1, "Java", "16777218")]);
    spawner.pub_diag(&paths[0], &[d([2, 8, 19], 2, m2, "Java", "")]);
    h.app.exec.diagnostics.push(CompileDiagnostic {
        file: Some(paths[0].clone()),
        line: Some(4),
        column: Some(19),
        message: "';' expected".to_owned(),
    });
    h.wait(|a| a.diagnostics.counts() == (1, 1, 0));

    (h.app.ui.console_open, h.app.ui.problems_open) = (true, true);
    h.app.editor.layout.ensure_console(true);
    h.step();
    let s = h.step();
    let helper_row = "[JDT LS] [ERRO]  Helper.java:8:21  —  UnknownType cannot be resolved to a type  [Java · 16777218]";
    for expected in [
        "Eclipse JDT LS — tempo real (2)",
        "Compilação F5 (javac) — último build (1)",
        "JDT LS: 1 erro(s), 1 aviso(s)  ·  javac: 1 erro(s)",
        helper_row,
        "[javac] [ERRO]  Main.java:4:19  —  ';' expected",
    ] {
        assert!(has_text(&s, expected), "missing `{expected}`");
    }

    h.click_step(&s, helper_row);
    assert_eq!(h.doc().name, "Helper.java");
    assert_eq!((h.app.editor.line, h.app.editor.column), (8, 21));
    h.app.lsp.shutdown();
}

#[test]
fn ca_is_03_hud_reflects_lsp_states_restart_and_stays_nonblocking() {
    let spawner = Arc::new(ControllableLspSpawner::new(false));
    spawner.hold_initialize.store(true, Ordering::SeqCst);
    let main =
        "package demo;\npublic class Main {\n    public static void main(String[] args) {}\n}\n";
    let (mut h, _dir, paths) =
        HudHarness::diag("diag-hud-ca03-lsp", &[("Main.java", main)], spawner.clone());
    assert!(h.app.open_path(paths[0].clone()));

    h.wait(|a| matches!(a.lsp.status(), Ls::Initializing) && spawner.spawns() == 1);
    h.step_assert("JDT LS: Inicializando");

    spawner.hold_initialize.store(false, Ordering::SeqCst);
    h.wait_lsp(|s| matches!(s, Ls::Indexing { .. }));
    let prog = |v| {
        spawner.send_json(
            &json!({"jsonrpc":"2.0","method":"$/progress","params":{"token":"idx","value":v}}),
        )
    };
    prog(json!({"kind": "begin", "title": "Indexando projeto", "percentage": 42}));
    h.wait_lsp(|s| {
        *s == Ls::Indexing {
            percentage: Some(42),
            message: None,
        } || matches!(
            s,
            Ls::Indexing {
                percentage: Some(42),
                ..
            }
        )
    });
    h.step_assert("JDT LS: Indexando (42%)");

    prog(json!({"kind": "end"}));
    spawner.send_json(&ControllableLspSpawner::ready_json());
    h.wait_lsp(|s| matches!(s, Ls::Ready));
    let ready = h.step_assert("JDT LS: Pronto");

    spawner.fail_next_spawn.store(true, Ordering::SeqCst);
    h.click_step(&ready, "Reiniciar");
    h.wait(|a| matches!(a.lsp.status(), Ls::Unavailable { .. }) && spawner.spawns() == 2);
    let unavail = h.step_assert("JDT LS: Indisponível");
    h.assert_unblocked(&unavail, "main(String[]", "// nonblocking");

    spawner.fail_next_spawn.store(false, Ordering::SeqCst);
    spawner.auto_ready.store(true, Ordering::SeqCst);
    let rec = h.step();
    h.click_step(&rec, "Reiniciar");
    h.wait(|a| matches!(a.lsp.status(), Ls::Ready) && spawner.spawns() == 3);
    h.app.lsp.shutdown();
}

#[test]
fn ca_is_03_tool_install_progress_cancel_retry_and_failure_keep_editor_and_f5_unblocked() {
    let payload = b"jdtls-archive-payload-for-hud-test";
    let sel = JdtlsJdkSelection::Selected {
        jdk: make_fake_jdk(&temp_project_dir("diag-hud-tool-jdk")),
        is_manual: false,
    };
    let main = "package demo;\npublic class Main {\n    void ok() {}\n}\n";
    let (mut h, _dir, paths, dl) =
        HudHarness::tool("diag-hud-ca03-tools", main, payload, 1600, sel);
    assert!(h.app.open_path(paths[0].clone()));
    h.wait(|a| matches!(a.lsp.tool_install_feedback(), Tif::InProgress { .. }));

    let prog = h.step();
    let msg = "Instalando dependências: Eclipse JDT LS";
    assert!(
        collect_all_texts(&prog).iter().any(|t| t.starts_with(msg)) && has_text(&prog, "Cancelar")
    );
    h.assert_unblocked(&prog, "void ok()", "// while-installing");

    let pre = h.step();
    let cancelled = h.click_step(&pre, "Cancelar");
    assert!(has_text(&cancelled, "Instalação JDT LS cancelada"));

    *dl.0.lock().unwrap() = Err("falha de rede simulada".to_owned());
    h.click_step(&cancelled, "Tentar novamente");
    h.wait(|a| matches!(a.lsp.tool_install_feedback(), Tif::Failed { .. }));
    let failed = h.step_assert("Falha ao instalar JDT LS");

    *dl.0.lock().unwrap() = Ok((payload.to_vec(), Duration::ZERO));
    h.click_step(&failed, "Tentar novamente");
    h.wait(|a| {
        matches!(
            (a.lsp.tool_install_feedback(), a.lsp.status()),
            (Tif::Installed, Ls::Ready)
        )
    });
    h.step_assert("JDT LS: Pronto");
    h.app.lsp.shutdown();
}

#[test]
fn ca_is_03_missing_jdk21_warns_in_hud_while_editor_templates_and_f5_stay_functional() {
    let sel = JdtlsJdkSelection::MissingJdk21 {
        detected_jdks: Vec::new(),
        reason: "Nenhum JDK 21+ encontrado.".into(),
    };
    let main = "package demo;\npublic class Main {\n    main\n}\n";
    let arc = b"jdtls-archive-for-missing-jdk21";
    let (mut h, dir, paths, _) = HudHarness::tool("diag-hud-ca03-nojdk21", main, arc, 0, sel);
    assert!(h.app.open_path(paths[0].clone()));
    h.wait(|a| {
        matches!(
            (a.lsp.tool_install_feedback(), a.lsp.status()),
            (Tif::Installed, Ls::Unavailable { .. })
        ) && a.lsp.missing_jdk21_message().is_some()
    });

    let s = h.step_assert("JDK 21+ ausente");
    assert!(has_text(&s, "JDT LS: Indisponível"));

    h.click_step(&s, "JDK 21+ ausente");
    assert!(h.app.ui.settings_open);
    h.app.close_settings();

    h.click_pos(find_span_center(&s, "main").unwrap());
    let key = EditorViewKey::new(h.app.editor.layout.focused_editor, h.app.editor.active);
    let doc = h.doc().clone();
    h.app.editor.code_editor.set_cursor(
        key,
        &doc,
        CursorSelection::collapsed(doc.text.find("main").unwrap() + 4),
    );
    h.frame(0.05, vec![key_press(Key::Tab)]);
    assert!(
        h.doc()
            .text
            .contains("public static void main(String[] args)")
    );

    h.assert_f5_ready();

    h.app
        .lsp
        .set_test_jdk_selection(JdtlsJdkSelection::Selected {
            jdk: make_fake_jdk(&dir),
            is_manual: false,
        });
    let s2 = h.step();
    h.click_step(&s2, "Reiniciar");
    h.wait(|a| a.lsp.missing_jdk21_message().is_none() && matches!(a.lsp.status(), Ls::Ready));
    h.app.lsp.shutdown();
}

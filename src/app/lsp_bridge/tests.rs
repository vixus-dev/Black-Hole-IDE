use super::*;
use crate::lsp::{
    Diagnostic, JdtlsLaunchSpec, LspPosition, LspProcessHandle, LspRange, SpawnedLspProcess,
    encode_lsp_frame, read_lsp_frame,
};
use crate::tools::{
    DownloadProgress, ExtractProgress, JDTLS_PINNED_VERSION, JdtlsInstallSource, ToolArchiveFormat,
    ToolCancelHandle, ToolDownloader, ToolError, ToolExtractor, ToolId, ToolProvider, ToolRegistry,
    ToolSpec, sha256_hex, validate_jdtls_home,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

struct ChanWriter(mpsc::Sender<Vec<u8>>);
impl Write for ChanWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0
            .send(data.to_vec())
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct ChanReader(mpsc::Receiver<Vec<u8>>, VecDeque<u8>);
impl Read for ChanReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.1.is_empty() {
            let Ok(chunk) = self.0.recv() else {
                return Ok(0);
            };
            self.1.extend(chunk);
        }
        let n = out.len().min(self.1.len());
        for slot in &mut out[..n] {
            *slot = self.1.pop_front().unwrap();
        }
        Ok(n)
    }
}

struct FakeHandle(Arc<AtomicBool>);
impl LspProcessHandle for FakeHandle {
    fn terminate(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct MockSpawner {
    spawns: Arc<AtomicU64>,
    diags: Option<(String, Vec<Diagnostic>)>,
}
impl LspSpawner for MockSpawner {
    fn spawn(&self, _: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
        self.spawns.fetch_add(1, Ordering::SeqCst);
        let ((in_w, in_r), (out_w, out_r)) = (mpsc::channel(), mpsc::channel());
        let alive = Arc::new(AtomicBool::new(true));
        let (alive_bg, diags) = (Arc::clone(&alive), self.diags.clone());
        thread::spawn(move || {
            let (mut r, mut w) = (
                BufReader::new(ChanReader(in_r, VecDeque::new())),
                ChanWriter(out_w),
            );
            while alive_bg.load(Ordering::SeqCst) {
                let Ok(Some(frame)) = read_lsp_frame(&mut r) else {
                    break;
                };
                let Ok(msg) = serde_json::from_slice::<Value>(&frame) else {
                    continue;
                };
                let id = msg.get("id").cloned();
                match msg.get("method").and_then(Value::as_str).unwrap_or("") {
                    "initialize" => {
                        let _ = w.write_all(&encode_lsp_frame(
                            json!({"jsonrpc":"2.0","id":id,"result":{"capabilities":{}}})
                                .to_string()
                                .as_bytes(),
                        ));
                        let _ = w.write_all(&encode_lsp_frame(
                            json!({"jsonrpc":"2.0","method":"language/status","params":{"type":"ServiceReady","message":"ServiceReady"}})
                                .to_string()
                                .as_bytes(),
                        ));
                        if let Some((u, d)) = &diags {
                            let _ = w.write_all(&encode_lsp_frame(
                                json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":u,"version":1,"diagnostics":d}})
                                    .to_string()
                                    .as_bytes(),
                            ));
                        }
                    }
                    "shutdown" => {
                        let _ = w.write_all(&encode_lsp_frame(
                            json!({"jsonrpc":"2.0","id":id,"result":null})
                                .to_string()
                                .as_bytes(),
                        ));
                    }
                    "exit" => break,
                    _ => {}
                }
            }
            alive_bg.store(false, Ordering::SeqCst);
        });
        Ok(SpawnedLspProcess {
            stdin: Box::new(ChanWriter(in_w)),
            stdout: Box::new(ChanReader(out_r, VecDeque::new())),
            stderr: None,
            handle: Box::new(FakeHandle(alive)),
        })
    }
}

struct TestDl(Mutex<Result<(Vec<u8>, Duration), String>>);
impl ToolDownloader for TestDl {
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
        for chunk in payload.chunks((payload.len() / 2).max(1)) {
            if cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            if cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dest)
                .and_then(|mut f| f.write_all(chunk))
                .map_err(|e| ToolError::Io(e.to_string()))?;
            on_prog(DownloadProgress {
                downloaded_bytes: payload.len() as u64,
                total_bytes: Some(payload.len() as u64),
            });
        }
        Ok(())
    }
}

struct TestExt;
impl ToolExtractor for TestExt {
    fn extract(
        &self,
        _: &Path,
        dest: &Path,
        _: &ToolCancelHandle,
        on_prog: &mut dyn FnMut(ExtractProgress),
    ) -> Result<(), ToolError> {
        create_valid_jdtls_tree(dest);
        on_prog(ExtractProgress {
            total_entries: Some(2),
        });
        Ok(())
    }
}

struct TestProv(ToolSpec);
impl ToolProvider for TestProv {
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

fn create_valid_jdtls_tree(dir: &Path) {
    let cfg = if cfg!(target_os = "windows") {
        "config_win"
    } else {
        "config_linux"
    };
    fs::create_dir_all(dir.join("plugins")).unwrap();
    fs::create_dir_all(dir.join(cfg)).unwrap();
    fs::write(
        dir.join("plugins/org.eclipse.equinox.launcher_1.0.0.jar"),
        b"jar",
    )
    .unwrap();
    fs::write(dir.join(cfg).join("config.ini"), b"ok=1\n").unwrap();
}

fn temp_dir(label: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let dir = std::env::current_dir()
        .unwrap()
        .join("target/app-tests/lsp-bridge")
        .join(format!(
            "{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_jdk(root: &Path) -> JdkInfo {
    let home = root.join("jdk21");
    fs::create_dir_all(home.join("bin")).unwrap();
    let (java, javac) = (home.join("bin/java.exe"), home.join("bin/javac.exe"));
    fs::write(&java, b"fake").unwrap();
    fs::write(&javac, b"fake").unwrap();
    JdkInfo {
        home,
        version: "21.0.2".into(),
        major_version: 21,
        vendor: None,
        java_bin: java,
        javac_bin: javac,
    }
}

fn setup_harness(
    label: &str,
    dl: Arc<TestDl>,
    sha: &str,
    jdk_sel: JdtlsJdkSelection,
    spawner: Option<Arc<dyn LspSpawner>>,
) -> (PathBuf, LspBridge, WorkspaceProjectRef) {
    let dir = temp_dir(label);
    let proj_dir = dir.join("demo-java");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    let proj = WorkspaceProjectRef {
        id: "demo".into(),
        path: proj_dir,
        label: Some("demo".into()),
        jdk_home: None,
    };
    let mut reg = ToolRegistry::new();
    reg.register(Arc::new(TestProv(ToolSpec {
        id: ToolId::JDTLS,
        display_name: "Eclipse JDT LS".into(),
        version: JDTLS_PINNED_VERSION.into(),
        download_url: "https://example.invalid/jdtls.tar.gz".into(),
        sha256: sha.into(),
        archive_format: ToolArchiveFormat::TarGz,
        relative_install_dir: "jdtls".into(),
    })));
    let mut bridge = LspBridge::new(Arc::new(|| {}), false);
    bridge.install_test_tool_harness(
        spawner,
        ToolManager::with_backends(dir.join("tools"), reg, dl, Arc::new(TestExt), None),
        JdtlsSearchConfig {
            manual_home: None,
            managed_tools_root: dir.join("tools"),
            portable_dir: None,
            jdtls_home_env: None,
            path_dirs: Vec::new(),
            standalone_dirs: Vec::new(),
        },
        jdk_sel,
        Some(dir.join("data")),
    );
    (dir, bridge, proj)
}

fn wait_until(
    b: &mut LspBridge,
    a: &mut CodeAssistState,
    d: &mut DiagnosticsStore,
    mut pred: impl FnMut(&LspBridge, &DiagnosticsStore) -> bool,
) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        b.poll(a, d);
        if pred(b, d) {
            return true;
        }
        thread::sleep(Duration::from_millis(15));
    }
    b.poll(a, d);
    pred(b, d)
}

#[test]
fn auto_install_on_missing_completes_and_starts_workspace() {
    let payload = b"jdtls-archive".to_vec();
    let dl = Arc::new(TestDl(Mutex::new(Ok((payload.clone(), Duration::ZERO)))));
    let spawns = Arc::new(AtomicU64::new(0));
    let spawner = Arc::new(MockSpawner {
        spawns: Arc::clone(&spawns),
        diags: None,
    });
    let jdk = make_jdk(&temp_dir("auto-jdk"));
    let (_r, mut b, proj) = setup_harness(
        "auto",
        dl,
        &sha256_hex(&payload),
        JdtlsJdkSelection::Selected {
            jdk,
            is_manual: false,
        },
        Some(spawner),
    );
    b.configure_workspace("ws-1".into(), &[proj], None, Vec::new());
    let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| {
        matches!(b.tool_install_feedback(), ToolInstallFeedback::Installed)
            && matches!(b.status(), LspServerStatus::Ready)
    }));
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
    b.shutdown();
}

#[test]
fn cancel_and_retry_tool_install_flow() {
    let payload = b"jdtls-slow-payload".to_vec();
    let dl = Arc::new(TestDl(Mutex::new(Ok((
        payload.clone(),
        Duration::from_millis(80),
    )))));
    let jdk = make_jdk(&temp_dir("cancel-jdk"));
    let spawner = Arc::new(MockSpawner {
        spawns: Arc::new(AtomicU64::new(0)),
        diags: None,
    });
    let (_r, mut b, proj) = setup_harness(
        "cancel",
        dl.clone(),
        &sha256_hex(&payload),
        JdtlsJdkSelection::Selected {
            jdk,
            is_manual: false,
        },
        Some(spawner),
    );
    b.configure_workspace("ws-c".into(), &[proj], None, Vec::new());
    let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(
        b.status(),
        LspServerStatus::Installing { .. }
    )));
    b.cancel_tool_install();
    assert!(matches!(
        b.tool_install_feedback(),
        ToolInstallFeedback::Cancelled
    ));
    assert!(matches!(b.status(), LspServerStatus::Unavailable { .. }));
    *dl.0.lock().unwrap() = Ok((payload, Duration::ZERO));
    b.retry_tool_install();
    assert!(matches!(
        b.tool_install_feedback(),
        ToolInstallFeedback::InProgress { .. }
    ));
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| {
        matches!(b.tool_install_feedback(), ToolInstallFeedback::Installed)
            && matches!(b.status(), LspServerStatus::Ready)
    }));
    b.shutdown();
}

#[test]
fn tool_install_failure_updates_feedback_without_blocking() {
    let dl = Arc::new(TestDl(Mutex::new(Err("rede indisponível".into()))));
    let jdk = make_jdk(&temp_dir("fail-jdk"));
    let (_r, mut b, proj) = setup_harness(
        "fail",
        dl,
        &sha256_hex(b"unused"),
        JdtlsJdkSelection::Selected {
            jdk,
            is_manual: false,
        },
        None,
    );
    b.configure_workspace("ws-f".into(), &[proj], None, Vec::new());
    let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(
        b.tool_install_feedback(),
        ToolInstallFeedback::Failed { .. }
    )));
    assert!(matches!(b.status(), LspServerStatus::Unavailable { .. }));
    b.shutdown();
}

#[test]
fn missing_jdk21_sets_hud_message_and_clears_when_jdk_selected() {
    let payload = b"jdtls-ok".to_vec();
    let dl = Arc::new(TestDl(Mutex::new(Ok((payload.clone(), Duration::ZERO)))));
    let spawner = Arc::new(MockSpawner {
        spawns: Arc::new(AtomicU64::new(0)),
        diags: None,
    });
    let (root, mut b, proj) = setup_harness(
        "no-jdk",
        dl,
        &sha256_hex(&payload),
        JdtlsJdkSelection::MissingJdk21 {
            detected_jdks: Vec::new(),
            reason: "JDK 21+ ausente.".into(),
        },
        Some(spawner),
    );
    b.configure_workspace("ws-j".into(), &[proj], None, Vec::new());
    let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| {
        matches!(b.tool_install_feedback(), ToolInstallFeedback::Installed)
            && matches!(b.status(), LspServerStatus::Unavailable { .. })
    }));
    assert_eq!(b.missing_jdk21_message(), Some("JDK 21+ ausente."));
    b.set_test_jdk_selection(JdtlsJdkSelection::Selected {
        jdk: make_jdk(&root),
        is_manual: false,
    });
    b.restart_server();
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(
        b.status(),
        LspServerStatus::Ready
    )));
    assert_eq!(b.missing_jdk21_message(), None);
    b.shutdown();
}

#[test]
fn diagnostics_forwarded_to_store_and_restart_server_clears_and_respawns() {
    let dir = temp_dir("diag-restart");
    let proj_dir = dir.join("demo-java");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    let java_file = proj_dir.join("src/Main.java");
    fs::write(&java_file, "class Main {}").unwrap();
    let proj = WorkspaceProjectRef {
        id: "demo".into(),
        path: proj_dir,
        label: Some("demo".into()),
        jdk_home: None,
    };
    let cfg_dir = if cfg!(target_os = "windows") {
        "config_win"
    } else {
        "config_linux"
    };
    let jdtls_dir = dir.join("jdtls");
    create_valid_jdtls_tree(&jdtls_dir);
    let (launcher, cfg_ini) = (
        jdtls_dir.join("plugins/org.eclipse.equinox.launcher_1.0.0.jar"),
        jdtls_dir.join(cfg_dir).join("config.ini"),
    );
    let jdtls = JdtlsInstallation {
        home: jdtls_dir.clone(),
        launcher_jar: launcher,
        config_dir: jdtls_dir.join(cfg_dir),
        config_ini: cfg_ini,
        source: JdtlsInstallSource::Managed,
        manifest: None,
        update_available: false,
    };
    let jdk = make_jdk(&dir);
    let spawns = Arc::new(AtomicU64::new(0));
    let diag = Diagnostic {
        range: LspRange {
            start: LspPosition {
                line: 0,
                character: 6,
            },
            end: LspPosition {
                line: 0,
                character: 10,
            },
        },
        severity: Some(1),
        code: None,
        code_description: None,
        source: Some("Java".into()),
        message: "erro de teste".into(),
        tags: None,
        related_information: None,
        data: None,
    };
    let spawner = Arc::new(MockSpawner {
        spawns: Arc::clone(&spawns),
        diags: Some((path_to_file_uri(&java_file).unwrap(), vec![diag])),
    });
    let mut b = LspBridge::new(Arc::new(|| {}), false);
    b.install_test_spawner(
        spawner,
        jdtls,
        jdk.clone(),
        vec![jdk],
        Some(dir.join("data")),
    );
    b.configure_workspace("ws-d".into(), &[proj], None, Vec::new());
    let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
    assert!(wait_until(&mut b, &mut a, &mut d, |b, d| {
        matches!(b.status(), LspServerStatus::Ready) && d.counts() == (1, 0, 0)
    }));
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
    b.restart_server();
    b.poll(&mut a, &mut d);
    assert!(d.is_empty());
    assert!(wait_until(&mut b, &mut a, &mut d, |b, d| {
        spawns.load(Ordering::SeqCst) == 2
            && matches!(b.status(), LspServerStatus::Ready)
            && d.counts() == (1, 0, 0)
    }));
    b.configure_workspace("ws-empty".into(), &[], None, Vec::new());
    b.poll(&mut a, &mut d);
    assert!(d.is_empty());
    b.shutdown();
}

#[test]
fn apply_tool_preferences_normalizes_invalidates_and_reprobes_on_change() {
    let payload = b"jdtls-prefs-payload".to_vec();
    let dl = Arc::new(TestDl(Mutex::new(Ok((payload.clone(), Duration::ZERO)))));
    let spawns = Arc::new(AtomicU64::new(0));
    let spawner = Arc::new(MockSpawner {
        spawns: Arc::clone(&spawns),
        diags: None,
    });
    let jdk1 = make_jdk(&temp_dir("prefs-jdk-1"));
    let (root, mut b, proj) = setup_harness(
        "prefs",
        dl,
        &sha256_hex(&payload),
        JdtlsJdkSelection::Selected {
            jdk: jdk1.clone(),
            is_manual: false,
        },
        Some(spawner),
    );
    let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());

    // Paths vazios ou apenas espaços normalizam para None.
    b.apply_tool_preferences(Some(PathBuf::from("   ")), Some(PathBuf::from("")));
    assert_eq!(b.manual_jdtls_path(), None);
    assert_eq!(b.manual_jdk_home(), None);

    b.configure_workspace("ws-prefs".into(), &[proj], None, Vec::new());
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(
        b.status(),
        LspServerStatus::Ready
    )));
    assert_eq!(spawns.load(Ordering::SeqCst), 1);

    // Chamar novamente com mesmos valores não invalida cache nem reinicia o servidor.
    b.apply_tool_preferences(None, None);
    assert!(b.jdtls_install().is_some());
    assert!(b.server_jdk().is_some());
    assert_eq!(spawns.load(Ordering::SeqCst), 1);

    // Caminho manual inválido do JDT LS invalida jdtls_install (mantém server_jdk) e reproba para Unavailable.
    let invalid_jdtls = root.join("missing-jdtls");
    b.apply_tool_preferences(Some(invalid_jdtls.clone()), None);
    assert_eq!(b.manual_jdtls_path(), Some(invalid_jdtls.as_path()));
    assert!(b.jdtls_install().is_none());
    assert_eq!(b.server_jdk(), Some(&jdk1));
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(
        b.status(),
        LspServerStatus::Unavailable { reason } if reason.contains("Caminho manual do JDT LS inválido")
    )));

    // Caminho manual válido do JDT LS encontra e reinicia o servidor.
    let manual_jdtls = root.join("manual-jdtls");
    create_valid_jdtls_tree(&manual_jdtls);
    b.apply_tool_preferences(Some(manual_jdtls.clone()), None);
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| {
        matches!(b.status(), LspServerStatus::Ready)
            && b.jdtls_install()
                .is_some_and(|i| i.source == JdtlsInstallSource::Manual)
    }));
    assert_eq!(spawns.load(Ordering::SeqCst), 2);

    // Alterar JDK manual limpa server_jdk (mantém jdtls_install) e reproba JDK.
    let jdk2_root = root.join("alt-jdk");
    let jdk2 = make_jdk(&jdk2_root);
    b.set_test_jdk_selection(JdtlsJdkSelection::Selected {
        jdk: jdk2.clone(),
        is_manual: true,
    });
    b.apply_tool_preferences(Some(manual_jdtls), Some(jdk2.home.clone()));
    assert_eq!(b.manual_jdk_home(), Some(jdk2.home.as_path()));
    assert!(b.jdtls_install().is_some());
    assert_eq!(b.server_jdk(), Some(&jdk2));
    assert!(wait_until(&mut b, &mut a, &mut d, |b, _| {
        matches!(b.status(), LspServerStatus::Ready) && spawns.load(Ordering::SeqCst) == 3
    }));

    b.shutdown();
}

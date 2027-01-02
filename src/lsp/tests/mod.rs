use super::*;
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, ProjectKind, ProjectMetadata,
    save_project_metadata,
};
use crate::runtime::{JdkInfo, WakeCallback};
use crate::tools::{JdtlsInstallSource, JdtlsInstallation};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod coordinator_lifecycle;
mod jdtls_config;
mod protocol_and_transport;
mod utf16_and_uri;

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) struct TempTestDir {
    pub(super) path: PathBuf,
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(super) fn test_root(label: &str) -> TempTestDir {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::current_dir()
        .unwrap()
        .join("target")
        .join("lsp-tests")
        .join(format!("{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    let canonical = fs::canonicalize(&path).unwrap_or(path);
    TempTestDir {
        path: crate::runtime::jvm_safe_path(&canonical),
    }
}

pub(super) fn make_wake_flag() -> (Arc<AtomicBool>, WakeCallback) {
    let flag = Arc::new(AtomicBool::new(false));
    let flag_clone = Arc::clone(&flag);
    let cb: WakeCallback = Arc::new(move || {
        flag_clone.store(true, Ordering::SeqCst);
    });
    (flag, cb)
}

pub(super) fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    pred()
}

struct PipeBuffer {
    bytes: VecDeque<u8>,
    writer_closed: bool,
    reader_closed: bool,
}

struct PipeState {
    buf: Mutex<PipeBuffer>,
    cv: Condvar,
}

pub(super) struct MemoryPipeReader {
    state: Arc<PipeState>,
}

pub(super) struct MemoryPipeWriter {
    state: Arc<PipeState>,
}

pub(super) fn memory_pipe() -> (MemoryPipeWriter, MemoryPipeReader) {
    let state = Arc::new(PipeState {
        buf: Mutex::new(PipeBuffer {
            bytes: VecDeque::new(),
            writer_closed: false,
            reader_closed: false,
        }),
        cv: Condvar::new(),
    });
    (
        MemoryPipeWriter {
            state: Arc::clone(&state),
        },
        MemoryPipeReader { state },
    )
}

impl Read for MemoryPipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let mut guard = self
            .state
            .buf
            .lock()
            .map_err(|_| io::Error::other("pipe lock"))?;
        while guard.bytes.is_empty() && !guard.writer_closed {
            guard = self
                .state
                .cv
                .wait(guard)
                .map_err(|_| io::Error::other("pipe condvar"))?;
        }
        let mut count = 0usize;
        while count < out.len()
            && let Some(b) = guard.bytes.pop_front()
        {
            out[count] = b;
            count += 1;
        }
        Ok(count)
    }
}

impl Drop for MemoryPipeReader {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.buf.lock() {
            guard.reader_closed = true;
            self.state.cv.notify_all();
        }
    }
}

impl Write for MemoryPipeWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut guard = self
            .state
            .buf
            .lock()
            .map_err(|_| io::Error::other("pipe lock"))?;
        if guard.reader_closed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "leitor do pipe foi fechado",
            ));
        }
        guard.bytes.extend(data);
        self.state.cv.notify_all();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for MemoryPipeWriter {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.buf.lock() {
            guard.writer_closed = true;
            self.state.cv.notify_all();
        }
    }
}

pub(super) fn fake_jdk(root: &Path, name: &str, major: u16) -> JdkInfo {
    let home = root.join(name);
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let java_bin = bin.join(if cfg!(windows) { "java.exe" } else { "java" });
    let javac_bin = bin.join(if cfg!(windows) { "javac.exe" } else { "javac" });
    fs::write(&java_bin, b"fake").unwrap();
    fs::write(&javac_bin, b"fake").unwrap();
    let version = if major == 8 {
        "1.8.0_412".to_owned()
    } else {
        format!("{major}.0.1")
    };
    let release = format!("JAVA_VERSION=\"{version}\"\nIMPLEMENTOR=\"Eclipse Adoptium\"\n");
    fs::write(home.join("release"), release).unwrap();
    JdkInfo {
        home,
        version,
        major_version: major,
        vendor: Some("Temurin".to_owned()),
        java_bin,
        javac_bin,
    }
}

pub(super) fn fake_jdtls(root: &Path) -> JdtlsInstallation {
    let home = root.join("jdtls");
    let plugins = home.join("plugins");
    let cfg_name = if cfg!(target_os = "windows") {
        "config_win"
    } else if cfg!(target_os = "macos") {
        "config_mac"
    } else {
        "config_linux"
    };
    let config_dir = home.join(cfg_name);
    fs::create_dir_all(&plugins).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    let launcher_jar = plugins.join("org.eclipse.equinox.launcher_1.6.900.jar");
    let config_ini = config_dir.join("config.ini");
    fs::write(&launcher_jar, b"fake-jar").unwrap();
    fs::write(&config_ini, b"osgi.bundles=fake\n").unwrap();
    JdtlsInstallation {
        home,
        launcher_jar,
        config_dir,
        config_ini,
        source: JdtlsInstallSource::Managed,
        manifest: None,
        update_available: false,
    }
}

pub(super) fn write_simple_project_metadata(
    project_root: &Path,
    java_version: JavaVersionSpec,
    classpath: Vec<ClasspathEntry>,
) {
    let mut meta = ProjectMetadata::new(ProjectKind::Java, java_version);
    meta.classpath = classpath;
    save_project_metadata(project_root, &meta).unwrap();
}

pub(super) fn make_workspace_config(
    root: &Path,
    workspace_id: &str,
    projects: Vec<ProjectLspInput>,
) -> LspWorkspaceConfig {
    let jdk21 = fake_jdk(root, "jdk-21", 21);
    let jdk8 = fake_jdk(root, "jdk-8", 8);
    let jdtls = fake_jdtls(root);
    LspWorkspaceConfig {
        workspace_id: workspace_id.to_owned(),
        jdtls,
        server_jdk: jdk21.clone(),
        available_jdks: vec![jdk8, jdk21],
        workspace_jdk_home: None,
        workspace_libs: Vec::new(),
        include_workspace_libs_fallback: false,
        projects,
        data_root: Some(root.join("jdtls-data")),
        max_heap_mb: 1024,
    }
}

pub(super) fn jar_entry(kind: ClasspathEntryKind, path: PathBuf) -> ClasspathEntry {
    ClasspathEntry::new(kind, path)
}

#[derive(Clone)]
pub(super) struct MockServerOptions {
    pub(super) auto_ready_on_initialized: bool,
    pub(super) crash_on_completion: bool,
    pub(super) hold_completion: bool,
    pub(super) hold_initialize: Option<Arc<(Mutex<bool>, Condvar)>>,
    pub(super) with_stderr: bool,
}

impl Default for MockServerOptions {
    fn default() -> Self {
        Self {
            auto_ready_on_initialized: true,
            crash_on_completion: false,
            hold_completion: false,
            hold_initialize: None,
            with_stderr: false,
        }
    }
}

pub(super) struct MockInstanceHandle {
    pub(super) stdout_tx: Arc<Mutex<Option<MemoryPipeWriter>>>,
    pub(super) stderr_tx: Option<Arc<Mutex<Option<MemoryPipeWriter>>>>,
}

impl MockInstanceHandle {
    pub(super) fn send_json(&self, value: &Value) {
        let payload = serde_json::to_vec(value).unwrap();
        let frame = encode_lsp_frame(&payload);
        if let Ok(mut guard) = self.stdout_tx.lock()
            && let Some(writer) = guard.as_mut()
        {
            let _ = writer.write_all(&frame);
            let _ = writer.flush();
        }
    }

    pub(super) fn write_stderr_bytes(&self, data: &[u8]) {
        if let Some(stderr_tx) = &self.stderr_tx
            && let Ok(mut guard) = stderr_tx.lock()
            && let Some(writer) = guard.as_mut()
        {
            let _ = writer.write_all(data);
            let _ = writer.flush();
        }
    }

    pub(super) fn close_stdout(&self) {
        if let Ok(mut guard) = self.stdout_tx.lock() {
            *guard = None;
        }
    }

    pub(super) fn close_stderr(&self) {
        if let Some(stderr_tx) = &self.stderr_tx
            && let Ok(mut guard) = stderr_tx.lock()
        {
            *guard = None;
        }
    }
}

struct MockProcessHandle {
    terminated: Arc<AtomicBool>,
    stdout_tx: Arc<Mutex<Option<MemoryPipeWriter>>>,
}

impl LspProcessHandle for MockProcessHandle {
    fn terminate(&self) {
        self.terminated.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.stdout_tx.lock() {
            *guard = None;
        }
    }
}

pub(super) type RecordedNotification = (usize, String, Option<Value>);
pub(super) type RecordedResponse = (JsonRpcId, Option<Value>, Option<JsonRpcError>);

pub(super) struct MockJdtlsSpawner {
    options: Arc<Mutex<MockServerOptions>>,
    pub(super) spawn_count: Arc<AtomicUsize>,
    pub(super) recorded_by_instance: Arc<Mutex<Vec<Vec<String>>>>,
    pub(super) recorded_notifications: Arc<Mutex<Vec<RecordedNotification>>>,
    pub(super) recorded_responses: Arc<Mutex<Vec<RecordedResponse>>>,
    pub(super) instances: Arc<Mutex<Vec<Arc<MockInstanceHandle>>>>,
}

impl MockJdtlsSpawner {
    pub(super) fn new(options: MockServerOptions) -> Self {
        Self {
            options: Arc::new(Mutex::new(options)),
            spawn_count: Arc::new(AtomicUsize::new(0)),
            recorded_by_instance: Arc::new(Mutex::new(Vec::new())),
            recorded_notifications: Arc::new(Mutex::new(Vec::new())),
            recorded_responses: Arc::new(Mutex::new(Vec::new())),
            instances: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub(super) fn update_options(&self, f: impl FnOnce(&mut MockServerOptions)) {
        if let Ok(mut guard) = self.options.lock() {
            f(&mut guard);
        }
    }

    pub(super) fn methods_for(&self, instance_idx: usize) -> Vec<String> {
        self.recorded_by_instance
            .lock()
            .unwrap()
            .get(instance_idx)
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn instance(&self, idx: usize) -> Option<Arc<MockInstanceHandle>> {
        self.instances.lock().unwrap().get(idx).cloned()
    }
}

impl LspSpawner for MockJdtlsSpawner {
    fn spawn(&self, _spec: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
        let spawn_idx = self.spawn_count.fetch_add(1, Ordering::SeqCst);
        let opts = self.options.lock().unwrap().clone();
        let (stdin_writer, mut server_reader) = memory_pipe();
        let (server_writer, stdout_reader) = memory_pipe();
        let stdout_tx = Arc::new(Mutex::new(Some(server_writer)));

        let (stderr_opt, stderr_tx_opt) = if opts.with_stderr {
            let (err_w, err_r) = memory_pipe();
            (
                Some(Box::new(err_r) as Box<dyn Read + Send>),
                Some(Arc::new(Mutex::new(Some(err_w)))),
            )
        } else {
            (None, None)
        };

        let terminated = Arc::new(AtomicBool::new(false));
        let inst_handle = Arc::new(MockInstanceHandle {
            stdout_tx: Arc::clone(&stdout_tx),
            stderr_tx: stderr_tx_opt,
        });
        {
            let mut rec = self.recorded_by_instance.lock().unwrap();
            while rec.len() <= spawn_idx {
                rec.push(Vec::new());
            }
        }
        self.instances
            .lock()
            .unwrap()
            .push(Arc::clone(&inst_handle));

        let terminated_flag = Arc::clone(&terminated);
        let recorded = Arc::clone(&self.recorded_by_instance);
        let recorded_notifs = Arc::clone(&self.recorded_notifications);
        let recorded_resps = Arc::clone(&self.recorded_responses);
        let write_out = Arc::clone(&stdout_tx);

        let send_frame = move |val: &Value| -> bool {
            let frame = encode_lsp_frame(&serde_json::to_vec(val).unwrap());
            write_out
                .lock()
                .ok()
                .and_then(|mut g| {
                    g.as_mut()
                        .map(|w| w.write_all(&frame).is_ok() && w.flush().is_ok())
                })
                .unwrap_or(false)
        };

        let stdout_drop = Arc::clone(&stdout_tx);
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
                            recorded.lock().unwrap()[spawn_idx].push(method.clone());
                            match method.as_str() {
                                "initialize" => {
                                    if let Some(gate) = &opts.hold_initialize {
                                        let (lock, cv) = &**gate;
                                        let mut released = lock.lock().unwrap();
                                        while !*released && !terminated_flag.load(Ordering::SeqCst)
                                        {
                                            released = cv.wait(released).unwrap();
                                        }
                                        if terminated_flag.load(Ordering::SeqCst) {
                                            break;
                                        }
                                    }
                                    let resp = json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": { "capabilities": { "completionProvider": { "resolveProvider": true } } }
                                    });
                                    if !send_frame(&resp) {
                                        break;
                                    }
                                }
                                "shutdown" => {
                                    let resp = json!({ "jsonrpc": "2.0", "id": id, "result": null });
                                    let _ = send_frame(&resp);
                                }
                                "textDocument/completion" => {
                                    if opts.crash_on_completion {
                                        break;
                                    }
                                    if opts.hold_completion {
                                        continue;
                                    }
                                    let resp = json!({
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
                                    });
                                    let _ = send_frame(&resp);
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
                                    let resp = json!({ "jsonrpc": "2.0", "id": id, "result": item });
                                    let _ = send_frame(&resp);
                                }
                                _ => {}
                            }
                        }
                        IncomingJsonRpc::Notification { method, params } => {
                            recorded.lock().unwrap()[spawn_idx].push(method.clone());
                            recorded_notifs
                                .lock()
                                .unwrap()
                                .push((spawn_idx, method.clone(), params.clone()));
                            if method == "initialized" {
                                let cfg_req = json!({
                                    "jsonrpc": "2.0",
                                    "id": 500,
                                    "method": "workspace/configuration",
                                    "params": {
                                        "items": [{ "section": "java.import.generatesMetadataFilesAtProjectRoot" }]
                                    }
                                });
                                let _ = send_frame(&cfg_req);
                                if opts.auto_ready_on_initialized {
                                    let _ = send_frame(&json!({
                                        "jsonrpc": "2.0",
                                        "method": "language/status",
                                        "params": { "type": "Starting", "message": "Importando projetos" }
                                    }));
                                    let _ = send_frame(&json!({
                                        "jsonrpc": "2.0",
                                        "method": "language/status",
                                        "params": { "type": "Started", "message": "Ready" }
                                    }));
                                }
                            } else if method == "textDocument/didOpen" {
                                if let Some(uri) = params
                                    .as_ref()
                                    .and_then(|p| p.get("textDocument"))
                                    .and_then(|d| d.get("uri"))
                                    .and_then(|u| u.as_str())
                                {
                                    let _ = send_frame(&json!({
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
                                    }));
                                }
                            } else if method == "exit" {
                                break;
                            }
                        }
                        IncomingJsonRpc::Response { id, result, error } => {
                            if id == JsonRpcId::Int(500) {
                                assert_eq!(result, Some(json!([false])));
                            }
                            recorded_resps.lock().unwrap().push((id, result, error));
                        }
                        IncomingJsonRpc::ProtocolError { .. } => {}
                    }
                }
                if let Ok(mut guard) = stdout_drop.lock() {
                    *guard = None;
                }
            });

        Ok(SpawnedLspProcess {
            stdout: Box::new(stdout_reader),
            stdin: Box::new(stdin_writer),
            stderr: stderr_opt,
            handle: Box::new(MockProcessHandle {
                terminated,
                stdout_tx,
            }),
        })
    }
}

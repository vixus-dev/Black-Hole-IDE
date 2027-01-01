use super::*;
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, ProjectKind, ProjectMetadata,
    save_project_metadata,
};
use crate::runtime::{JdkInfo, WakeCallback};
use crate::tools::{JdtlsInstallSource, JdtlsInstallation};
use std::collections::VecDeque;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
        if guard.bytes.is_empty() {
            return Ok(0);
        }
        let mut count = 0usize;
        while count < out.len() {
            let Some(b) = guard.bytes.pop_front() else {
                break;
            };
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

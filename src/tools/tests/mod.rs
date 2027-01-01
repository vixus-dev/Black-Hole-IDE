use super::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod jdtls_detection;
mod manager_pipeline;
mod sha256_and_tar;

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
        .join("tools-tests")
        .join(format!("{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    let clean = types::canonical_clean_path(&path).unwrap_or(path);
    TempTestDir { path: clean }
}

pub(super) fn platform_config_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "config_win"
    } else if cfg!(target_os = "macos") {
        "config_mac"
    } else {
        "config_linux"
    }
}

pub(super) fn create_fake_jdtls_dir(
    dir: &Path,
    launcher_names: &[&str],
    include_config_ini: bool,
) -> PathBuf {
    let plugins = dir.join("plugins");
    let config = dir.join(platform_config_name());
    fs::create_dir_all(&plugins).unwrap();
    fs::create_dir_all(&config).unwrap();

    for launcher in launcher_names {
        fs::write(plugins.join(launcher), b"fake-launcher-jar").unwrap();
    }
    if include_config_ini {
        fs::write(config.join("config.ini"), b"osgi.bundles=fake\n").unwrap();
    }
    dir.to_path_buf()
}

pub(super) fn create_fake_jdk(
    root: &Path,
    name: &str,
    java_version: &str,
    include_java: bool,
    include_javac: bool,
) -> PathBuf {
    let home = root.join(name);
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    if include_java {
        let exe = if cfg!(windows) { "java.exe" } else { "java" };
        fs::write(bin.join(exe), b"fake-java").unwrap();
    }
    if include_javac {
        let exe = if cfg!(windows) { "javac.exe" } else { "javac" };
        fs::write(bin.join(exe), b"fake-javac").unwrap();
    }
    fs::write(
        home.join("release"),
        format!("IMPLEMENTOR=\"Test\"\nJAVA_VERSION=\"{java_version}\"\n"),
    )
    .unwrap();
    home
}

pub(super) fn create_junction_or_symlink(link: &Path, target: &Path) -> bool {
    if let Some(parent) = link.parent() {
        let _ = fs::create_dir_all(parent);
    }
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        status.is_ok_and(|s| s.success())
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

pub(super) fn wait_until<F>(timeout: Duration, mut cond: F) -> bool
where
    F: FnMut() -> bool,
{
    let start = Instant::now();
    while start.elapsed() < timeout {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(15));
    }
    cond()
}

pub(super) enum MockDownloadBehavior {
    WriteBytesInChunks {
        payload: Vec<u8>,
        chunk_size: usize,
        delay_per_chunk: Duration,
    },
    Fail(ToolError),
}

pub(super) struct MockDownloader {
    pub(super) behavior: Mutex<MockDownloadBehavior>,
    pub(super) calls: AtomicU64,
}

impl MockDownloader {
    pub(super) fn from_bytes(payload: Vec<u8>) -> Self {
        Self {
            behavior: Mutex::new(MockDownloadBehavior::WriteBytesInChunks {
                payload,
                chunk_size: 1024,
                delay_per_chunk: Duration::ZERO,
            }),
            calls: AtomicU64::new(0),
        }
    }

    pub(super) fn slow_chunks(
        payload: Vec<u8>,
        chunk_size: usize,
        delay_per_chunk: Duration,
    ) -> Self {
        Self {
            behavior: Mutex::new(MockDownloadBehavior::WriteBytesInChunks {
                payload,
                chunk_size,
                delay_per_chunk,
            }),
            calls: AtomicU64::new(0),
        }
    }

    pub(super) fn failing(err: ToolError) -> Self {
        Self {
            behavior: Mutex::new(MockDownloadBehavior::Fail(err)),
            calls: AtomicU64::new(0),
        }
    }

    pub(super) fn set_payload(&self, payload: Vec<u8>) {
        *self.behavior.lock().unwrap() = MockDownloadBehavior::WriteBytesInChunks {
            payload,
            chunk_size: 1024,
            delay_per_chunk: Duration::ZERO,
        };
    }
}

impl ToolDownloader for MockDownloader {
    fn download(
        &self,
        _url: &str,
        dest_part_file: &Path,
        cancel: &ToolCancelHandle,
        on_progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<(), ToolError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let (payload, chunk_size, delay) = match &*self.behavior.lock().unwrap() {
            MockDownloadBehavior::Fail(err) => return Err(err.clone()),
            MockDownloadBehavior::WriteBytesInChunks {
                payload,
                chunk_size,
                delay_per_chunk,
            } => (payload.clone(), (*chunk_size).max(1), *delay_per_chunk),
        };

        let total = payload.len() as u64;
        let mut written = 0usize;
        let mut accumulated = Vec::new();
        while written < payload.len() {
            if cancel.is_cancelled() {
                let _ = fs::remove_file(dest_part_file);
                return Err(ToolError::Cancelled);
            }
            let end = (written + chunk_size).min(payload.len());
            accumulated.extend_from_slice(&payload[written..end]);
            fs::write(dest_part_file, &accumulated).map_err(|e| ToolError::Io(e.to_string()))?;
            written = end;
            on_progress(DownloadProgress {
                downloaded_bytes: written as u64,
                total_bytes: Some(total),
            });
            if !delay.is_zero() {
                thread::sleep(delay);
            }
        }
        if payload.is_empty() {
            fs::write(dest_part_file, b"").map_err(|e| ToolError::Io(e.to_string()))?;
            on_progress(DownloadProgress {
                downloaded_bytes: 0,
                total_bytes: Some(0),
            });
        }
        Ok(())
    }
}

type ExtractHook = Box<dyn Fn(&Path, &ToolCancelHandle) -> Result<(), ToolError> + Send + Sync>;

pub(super) struct MockExtractor {
    pub(super) hook: ExtractHook,
    pub(super) calls: AtomicU64,
}

impl MockExtractor {
    pub(super) fn jdtls_fixture(version_marker: &'static str) -> Self {
        Self {
            hook: Box::new(move |dest_dir, _cancel| {
                create_fake_jdtls_dir(
                    dest_dir,
                    &["org.eclipse.equinox.launcher_1.7.0.v20250501.jar"],
                    true,
                );
                fs::write(dest_dir.join("version-marker.txt"), version_marker)
                    .map_err(|e| ToolError::Io(e.to_string()))?;
                Ok(())
            }),
            calls: AtomicU64::new(0),
        }
    }

    pub(super) fn custom<F>(f: F) -> Self
    where
        F: Fn(&Path, &ToolCancelHandle) -> Result<(), ToolError> + Send + Sync + 'static,
    {
        Self {
            hook: Box::new(f),
            calls: AtomicU64::new(0),
        }
    }
}

impl ToolExtractor for MockExtractor {
    fn extract(
        &self,
        _archive_path: &Path,
        dest_dir: &Path,
        cancel: &ToolCancelHandle,
        on_progress: &mut dyn FnMut(ExtractProgress),
    ) -> Result<(), ToolError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        on_progress(ExtractProgress {
            total_entries: Some(3),
        });
        (self.hook)(dest_dir, cancel)
    }
}

pub(super) fn make_wake_flag() -> (Arc<AtomicBool>, crate::runtime::WakeCallback) {
    let flag = Arc::new(AtomicBool::new(false));
    let flag_clone = Arc::clone(&flag);
    let wake: crate::runtime::WakeCallback = Arc::new(move || {
        flag_clone.store(true, Ordering::SeqCst);
    });
    (flag, wake)
}

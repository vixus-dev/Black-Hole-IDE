//! Java 21 compilation, snapshot isolation, and multi-instance process runtime.

use crate::documents::{
    Document, FileNode, MAX_FILE_BYTES, MAX_TREE_DEPTH, MAX_TREE_NODES, same_file_path,
};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_WINDOWS_JDK_HOME: &str = r"C:\Program Files\Java\jdk-21.0.10";
pub const MAX_OUTPUT_LINES: usize = 5_000;
pub const MAX_OUTPUT_BYTES: usize = 512 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_BUILD_NUMBER: AtomicU64 = AtomicU64::new(1);

pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;
pub type SnapshotId = u64;
pub type RunInstanceId = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JdkInfo {
    pub home: PathBuf,
    pub version: String,
    pub java_bin: PathBuf,
    pub javac_bin: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ProjectKey {
    InMemorySample,
    Directory(PathBuf),
}

impl ProjectKey {
    pub fn display_name(&self) -> String {
        match self {
            Self::InMemorySample => "orbit-demo".to_owned(),
            Self::Directory(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceInput {
    pub path: Option<PathBuf>,
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildMode {
    /// Motor base: compila a Source Root detectada (com fallback focado via -sourcepath).
    BaseJavac {
        source_roots: Vec<PathBuf>,
        target_source: Option<PathBuf>,
    },
    /// Build oficial via Maven quando um pom.xml é detectado.
    Maven {
        workspace_root: PathBuf,
        module_dir: PathBuf,
        source_roots: Vec<PathBuf>,
        target_source: Option<PathBuf>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotSummary {
    pub id: SnapshotId,
    pub build_number: u64,
    pub project_key: ProjectKey,
    pub project_name: String,
    pub main_class: String,
    pub classes_dir: PathBuf,
    pub extra_classpath: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct RunTargetPlan {
    pub project_key: ProjectKey,
    pub display_name: String,
    pub dirty_doc_ids: Vec<u64>,
    pub dirty_doc_names: Vec<String>,
    pub last_valid_snapshot: Option<SnapshotSummary>,
    pub main_source_hint: Option<String>,
    pub sources: Vec<SourceInput>,
    pub build_mode: BuildMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamKind {
    Stdout,
    Stderr,
    StdinEcho,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalEntry {
    pub stream: StreamKind,
    pub text: String,
    pub complete_line: bool,
}

#[derive(Clone, Debug, Default)]
pub struct InstanceOutputBuffer {
    completed: VecDeque<TerminalEntry>,
    partial_stdout: String,
    partial_stderr: String,
    total_bytes: usize,
    truncated: bool,
}

impl InstanceOutputBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.completed.clear();
        self.partial_stdout.clear();
        self.partial_stderr.clear();
        self.total_bytes = 0;
        self.truncated = false;
    }

    pub fn push_line(&mut self, stream: StreamKind, line: impl Into<String>) {
        let text = line.into().trim_end_matches(['\r', '\n']).to_owned();
        self.push_completed_entry(TerminalEntry {
            stream,
            text,
            complete_line: true,
        });
    }

    pub fn push_chunk(&mut self, stream: StreamKind, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        match stream {
            StreamKind::Stdout | StreamKind::Stderr => {
                let mut remaining = chunk;
                while let Some(newline_pos) = remaining.find('\n') {
                    let segment = &remaining[..newline_pos];
                    let completed_line = {
                        let partial = self.partial_mut(stream);
                        partial.push_str(segment);
                        if partial.ends_with('\r') {
                            partial.pop();
                        }
                        std::mem::take(partial)
                    };
                    self.push_completed_entry(TerminalEntry {
                        stream,
                        text: completed_line,
                        complete_line: true,
                    });
                    remaining = &remaining[newline_pos + 1..];
                }
                if !remaining.is_empty() {
                    let partial = self.partial_mut(stream);
                    partial.push_str(remaining);
                    if partial.len() > MAX_OUTPUT_BYTES / 4 {
                        let text = std::mem::take(partial);
                        self.push_completed_entry(TerminalEntry {
                            stream,
                            text,
                            complete_line: false,
                        });
                    }
                }
            }
            StreamKind::StdinEcho | StreamKind::System => {
                if !self.partial_stdout.is_empty() {
                    let text = std::mem::take(&mut self.partial_stdout);
                    self.push_completed_entry(TerminalEntry {
                        stream,
                        text,
                        complete_line: false,
                    });
                }
                self.push_line(stream, chunk);
            }
        }
    }

    pub fn entries(&self) -> Vec<TerminalEntry> {
        let mut out: Vec<TerminalEntry> = self.completed.iter().cloned().collect();
        if !self.partial_stdout.is_empty() {
            out.push(TerminalEntry {
                stream: StreamKind::Stdout,
                text: self.partial_stdout.clone(),
                complete_line: false,
            });
        }
        if !self.partial_stderr.is_empty() {
            out.push(TerminalEntry {
                stream: StreamKind::Stderr,
                text: self.partial_stderr.clone(),
                complete_line: false,
            });
        }
        out
    }

    pub fn combined_text(&self) -> String {
        let mut out = String::new();
        for entry in &self.completed {
            out.push_str(&entry.text);
            if entry.complete_line {
                out.push('\n');
            }
        }
        if !self.partial_stdout.is_empty() {
            out.push_str(&self.partial_stdout);
        }
        if !self.partial_stderr.is_empty() {
            out.push_str(&self.partial_stderr);
        }
        out
    }

    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    pub fn is_empty(&self) -> bool {
        self.completed.is_empty()
            && self.partial_stdout.is_empty()
            && self.partial_stderr.is_empty()
    }

    fn partial_mut(&mut self, stream: StreamKind) -> &mut String {
        match stream {
            StreamKind::Stderr => &mut self.partial_stderr,
            _ => &mut self.partial_stdout,
        }
    }

    fn push_completed_entry(&mut self, entry: TerminalEntry) {
        self.total_bytes += entry.text.len();
        self.completed.push_back(entry);
        while self.completed.len() > MAX_OUTPUT_LINES || self.total_bytes > MAX_OUTPUT_BYTES {
            if let Some(removed) = self.completed.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(removed.text.len());
                self.truncated = true;
            } else {
                break;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstanceTimingSnapshot {
    pub program_elapsed: Duration,
    pub real_elapsed: Duration,
    pub waiting_for_input: bool,
    pub started: bool,
    pub finished: bool,
}

#[derive(Default)]
struct InstanceTiming {
    started_at: Option<Instant>,
    finished_at: Option<Instant>,
    waiting_for_input: bool,
    input_wait_started_at: Option<Instant>,
    accumulated_input_wait: Duration,
}

impl InstanceTiming {
    fn mark_started(&mut self) {
        if self.started_at.is_none() {
            self.started_at = Some(Instant::now());
        }
    }

    fn set_waiting_for_input(&mut self, waiting: bool) -> bool {
        if self.finished_at.is_some() {
            let changed = self.waiting_for_input;
            self.waiting_for_input = false;
            self.input_wait_started_at = None;
            return changed;
        }
        if self.waiting_for_input == waiting {
            return false;
        }
        let now = Instant::now();
        if waiting {
            self.waiting_for_input = true;
            self.input_wait_started_at = Some(now);
        } else {
            if let Some(ws) = self.input_wait_started_at.take() {
                self.accumulated_input_wait += now.saturating_duration_since(ws);
            }
            self.waiting_for_input = false;
        }
        true
    }

    fn mark_finished(&mut self) {
        let now = Instant::now();
        if self.waiting_for_input {
            if let Some(ws) = self.input_wait_started_at.take() {
                self.accumulated_input_wait += now.saturating_duration_since(ws);
            }
            self.waiting_for_input = false;
        }
        if self.finished_at.is_none() {
            self.finished_at = Some(now);
        }
    }

    fn snapshot(&self) -> InstanceTimingSnapshot {
        let Some(start) = self.started_at else {
            return InstanceTimingSnapshot::default();
        };
        let ref_now = self.finished_at.unwrap_or_else(Instant::now);
        let real_elapsed = ref_now.saturating_duration_since(start);
        let active_wait = if self.waiting_for_input {
            self.input_wait_started_at
                .map(|ws| ref_now.saturating_duration_since(ws))
                .unwrap_or(Duration::ZERO)
        } else {
            Duration::ZERO
        };
        let total_wait = self.accumulated_input_wait + active_wait;
        let program_elapsed = real_elapsed.saturating_sub(total_wait);
        InstanceTimingSnapshot {
            program_elapsed,
            real_elapsed,
            waiting_for_input: self.waiting_for_input && self.finished_at.is_none(),
            started: true,
            finished: self.finished_at.is_some(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunState {
    Preparing,
    Running { pid: u32 },
    Exited { code: i32 },
    StoppedByUser,
    Failed { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileDiagnostic {
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}

#[derive(Clone, Debug)]
pub enum RuntimeEvent {
    PreparationStarted {
        instance_id: RunInstanceId,
        project_key: ProjectKey,
        display_name: String,
    },
    BuildSucceeded {
        instance_id: RunInstanceId,
        snapshot: SnapshotSummary,
    },
    BuildFailed {
        instance_id: RunInstanceId,
        project_key: ProjectKey,
        diagnostics: Vec<CompileDiagnostic>,
        raw_stderr: String,
        preserved_snapshot: Option<SnapshotSummary>,
    },
    InstanceStarted {
        instance_id: RunInstanceId,
        snapshot: SnapshotSummary,
        pid: u32,
    },
    OutputUpdated {
        instance_id: RunInstanceId,
    },
    InputWaitChanged {
        instance_id: RunInstanceId,
        waiting: bool,
    },
    StateChanged {
        instance_id: RunInstanceId,
        state: RunState,
    },
}

/// Converts Windows verbatim paths (`\\?\C:\...` or `\\?\UNC\...`) produced by
/// `fs::canonicalize` into standard paths accepted by `javac.exe` and `java.exe`.
pub fn jvm_safe_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

pub fn probe_jdk(custom_home: Option<&Path>) -> Result<JdkInfo, String> {
    if let Some(custom) = custom_home {
        return validate_jdk_home(custom);
    }
    let default_path = PathBuf::from(DEFAULT_WINDOWS_JDK_HOME);
    if default_path.is_dir()
        && let Ok(info) = validate_jdk_home(&default_path)
    {
        return Ok(info);
    }
    if let Ok(env_home) = std::env::var("JAVA_HOME") {
        let env_path = PathBuf::from(env_home.trim());
        if !env_home.trim().is_empty()
            && env_path.join("bin").join(exe_name("javac")).is_file()
            && env_path.join("bin").join(exe_name("java")).is_file()
            && let Ok(info) = validate_jdk_home(&env_path)
        {
            return Ok(info);
        }
    }
    for vendor_dir in [
        r"C:\Program Files\Java",
        r"C:\Program Files\Eclipse Adoptium",
    ] {
        if let Ok(entries) = fs::read_dir(vendor_dir) {
            let mut candidates: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.to_ascii_lowercase().starts_with("jdk-21"))
                })
                .collect();
            candidates.sort();
            candidates.reverse();
            for candidate in candidates {
                if let Ok(info) = validate_jdk_home(&candidate) {
                    return Ok(info);
                }
            }
        }
    }
    validate_jdk_home(&default_path)
}

pub fn validate_jdk_home(home: &Path) -> Result<JdkInfo, String> {
    let raw_str = home.to_string_lossy();
    if raw_str.contains('\0') || raw_str.contains('\r') || raw_str.contains('\n') {
        return Err("O caminho do JDK contém caracteres de controle inválidos.".to_owned());
    }
    let metadata = fs::metadata(home).map_err(|error| {
        format!(
            "JDK 21 não encontrado em {}: {error}. Configure uma pasta válida de JDK 21.",
            home.display()
        )
    })?;
    if !metadata.is_dir() {
        return Err(format!(
            "O caminho do JDK não é uma pasta: {}.",
            home.display()
        ));
    }
    let canonical = fs::canonicalize(home).map_err(|error| {
        format!(
            "Não foi possível resolver o caminho absoluto do JDK {}: {error}.",
            home.display()
        )
    })?;
    let safe_home = jvm_safe_path(&canonical);
    let bin_dir = safe_home.join("bin");
    let java_bin = bin_dir.join(exe_name("java"));
    let javac_bin = bin_dir.join(exe_name("javac"));

    if !java_bin.is_file() {
        return Err(format!(
            "Executável java não encontrado em {}. Selecione a pasta raiz de um JDK 21 completo.",
            java_bin.display()
        ));
    }
    if !javac_bin.is_file() {
        return Err(format!(
            "Compilador javac não encontrado em {}. Um JRE sem javac não permite compilar projetos.",
            javac_bin.display()
        ));
    }

    let version = read_jdk_version(&safe_home, &javac_bin)?;
    Ok(JdkInfo {
        home: safe_home,
        version,
        java_bin,
        javac_bin,
    })
}

fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_owned()
    }
}

fn read_jdk_version(home: &Path, javac_bin: &Path) -> Result<String, String> {
    let release_file = home.join("release");
    if let Ok(content) = fs::read_to_string(&release_file) {
        for line in content.lines() {
            if let Some(value) = line.strip_prefix("JAVA_VERSION=") {
                let trimmed = value.trim().trim_matches('"');
                if !trimmed.is_empty() {
                    return Ok(trimmed.to_owned());
                }
            }
        }
    }
    let mut cmd = Command::new(javac_bin);
    configure_child_command(&mut cmd);
    cmd.arg("-version");
    let output = cmd.output().map_err(|error| {
        format!(
            "Não foi possível executar {} para verificar a versão do JDK: {error}.",
            javac_bin.display()
        )
    })?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let version = combined.lines().next().unwrap_or("JDK").trim().to_owned();
    if !output.status.success() {
        return Err(format!(
            "Falha ao verificar a versão do compilador em {}: {}.",
            javac_bin.display(),
            version
        ));
    }
    Ok(version)
}

fn configure_child_command(cmd: &mut Command) {
    for var in [
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTC",
        "CARGO_HOME",
        "CARGO_TARGET_DIR",
    ] {
        cmd.env_remove(var);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

#[cfg(windows)]
pub fn mark_directory_hidden(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0002;
    const FILE_ATTRIBUTE_NOT_CONTENT_INDEXED: u32 = 0x2000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileAttributesW(lpFileName: *const u16) -> u32;
        fn SetFileAttributesW(lpFileName: *const u16, dwFileAttributes: u32) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if wide[..wide.len() - 1].contains(&0) {
        return;
    }
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 buffer that outlives both Win32 calls.
    unsafe {
        let current = GetFileAttributesW(wide.as_ptr());
        let base = if current == u32::MAX { 0 } else { current };
        let _ = SetFileAttributesW(
            wide.as_ptr(),
            base | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
        );
    }
}

#[cfg(not(windows))]
pub fn mark_directory_hidden(_path: &Path) {}

fn ensure_hidden_workspace_dir(base_root: &Path) -> Result<PathBuf, String> {
    let black_hole_dir = base_root.join(".black-hole");
    fs::create_dir_all(&black_hole_dir).map_err(|error| {
        format!(
            "Não foi possível preparar pasta oculta {}: {error}.",
            black_hole_dir.display()
        )
    })?;
    mark_directory_hidden(&black_hole_dir);
    let gitignore = black_hole_dir.join(".gitignore");
    if !gitignore.exists() {
        let _ = fs::write(&gitignore, "*\n");
    }
    Ok(black_hole_dir)
}

pub fn session_hidden_root() -> Result<PathBuf, String> {
    let root = std::env::temp_dir().join(format!("black-hole-ide-session-{}", std::process::id()));
    fs::create_dir_all(&root).map_err(|error| {
        format!(
            "Não foi possível criar diretório temporário da sessão {}: {error}.",
            root.display()
        )
    })?;
    mark_directory_hidden(&root);
    Ok(jvm_safe_path(&root))
}

fn prepare_build_root(project_key: &ProjectKey) -> Result<PathBuf, String> {
    match project_key {
        ProjectKey::Directory(project_root) => {
            if let Ok(hidden) = ensure_hidden_workspace_dir(project_root) {
                let probe = hidden.join(".write-probe");
                if OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&probe)
                    .is_ok()
                {
                    let _ = fs::remove_file(&probe);
                    return Ok(jvm_safe_path(&hidden.join("build")));
                }
            }
            let fallback = session_hidden_root()?
                .join("fallback-projects")
                .join(project_key.display_name());
            let hidden = ensure_hidden_workspace_dir(&fallback)?;
            Ok(jvm_safe_path(&hidden.join("build")))
        }
        ProjectKey::InMemorySample => {
            let sample_root = session_hidden_root()?.join("orbit-demo");
            let hidden = ensure_hidden_workspace_dir(&sample_root)?;
            Ok(jvm_safe_path(&hidden.join("build")))
        }
    }
}

#[cfg(windows)]
mod win_job {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    type Handle = *mut c_void;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(lpJobAttributes: *const c_void, lpName: *const u16) -> Handle;
        fn SetInformationJobObject(
            hJob: Handle,
            JobObjectInformationClass: i32,
            lpJobObjectInformation: *const c_void,
            cbJobObjectInformationLength: u32,
        ) -> i32;
        fn AssignProcessToJobObject(hJob: Handle, hProcess: Handle) -> i32;
        fn TerminateJobObject(hJob: Handle, uExitCode: u32) -> i32;
        fn CloseHandle(hObject: Handle) -> i32;
    }

    pub struct ProcessJob {
        handle: Handle,
    }

    // SAFETY: Win32 Job Object handles are kernel handles safe to transfer across threads.
    unsafe impl Send for ProcessJob {}
    // SAFETY: Access to `ProcessJob` is synchronized or read-only on kernel handle.
    unsafe impl Sync for ProcessJob {}

    impl ProcessJob {
        pub fn attach(child: &Child) -> Option<Self> {
            // SAFETY: Creates an anonymous Win32 Job Object with default security attributes.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return None;
            }
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `info` has the exact layout expected for class 9 (`JobObjectExtendedLimitInformation`).
            let configured = unsafe {
                SetInformationJobObject(
                    handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&raw const info).cast::<c_void>(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                )
            };
            if configured == 0 {
                // SAFETY: `handle` is valid and owned here.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return None;
            }
            let process_handle = child.as_raw_handle() as Handle;
            // SAFETY: Both `handle` and `process_handle` are valid Win32 handles.
            let assigned = unsafe { AssignProcessToJobObject(handle, process_handle) };
            if assigned == 0 {
                // SAFETY: `handle` is valid and owned here.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return None;
            }
            Some(Self { handle })
        }

        pub fn terminate(&self) -> bool {
            if self.handle.is_null() {
                return false;
            }
            // SAFETY: `self.handle` is a valid Job Object handle.
            unsafe { TerminateJobObject(self.handle, 1) != 0 }
        }
    }

    impl Drop for ProcessJob {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: `self.handle` is closed exactly once on drop.
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

fn kill_process_tree_fallback(pid: u32) {
    #[cfg(windows)]
    {
        let sysroot_taskkill = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .map(|root| root.join(r"System32\taskkill.exe"))
            .filter(|p| p.is_file());
        let fallback_taskkill = PathBuf::from(r"C:\Windows\System32\taskkill.exe");
        let Some(program) = sysroot_taskkill.or_else(|| {
            if fallback_taskkill.is_file() {
                Some(fallback_taskkill)
            } else {
                None
            }
        }) else {
            return;
        };
        let mut cmd = Command::new(program);
        configure_child_command(&mut cmd);
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = cmd.status();
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

struct RunningInstanceHandle {
    pid: AtomicU32,
    stdin: Mutex<Option<ChildStdin>>,
    stopped_by_user: Arc<AtomicBool>,
    output: Arc<Mutex<InstanceOutputBuffer>>,
    state: Arc<Mutex<RunState>>,
    timing: Arc<Mutex<InstanceTiming>>,
    #[cfg(windows)]
    job: Mutex<Option<win_job::ProcessJob>>,
}

impl RunningInstanceHandle {
    fn stop(&self) {
        self.stopped_by_user.store(true, Ordering::SeqCst);
        if let Ok(mut timing) = self.timing.lock() {
            timing.mark_finished();
        }
        if let Ok(mut guard) = self.stdin.lock() {
            *guard = None;
        }
        let pid = self.pid.load(Ordering::SeqCst);
        #[cfg(windows)]
        let mut terminated = false;
        #[cfg(windows)]
        if let Ok(guard) = self.job.lock()
            && let Some(job) = guard.as_ref()
        {
            terminated = job.terminate();
        }
        #[cfg(windows)]
        if !terminated && pid != 0 {
            kill_process_tree_fallback(pid);
        }
        #[cfg(not(windows))]
        if pid != 0 {
            kill_process_tree_fallback(pid);
        }
    }
}

enum WorkerCommand {
    BuildAndRun {
        instance_id: RunInstanceId,
        plan: RunTargetPlan,
        custom_jdk: Option<PathBuf>,
    },
    RunSnapshot {
        instance_id: RunInstanceId,
        snapshot: SnapshotSummary,
        custom_jdk: Option<PathBuf>,
    },
    Shutdown,
}

#[derive(Clone, Debug)]
struct SnapshotCacheMeta {
    jdk_home: PathBuf,
    pom_hash: Option<u64>,
    file_hashes: HashMap<String, u64>,
}

struct SharedState {
    custom_jdk_home: Option<PathBuf>,
    last_valid_snapshots: HashMap<ProjectKey, SnapshotSummary>,
    snapshots_by_id: HashMap<SnapshotId, SnapshotSummary>,
    snapshot_meta: HashMap<SnapshotId, SnapshotCacheMeta>,
    maven_cp_cache: HashMap<(PathBuf, u64), Vec<PathBuf>>,
    instances: HashMap<RunInstanceId, Arc<RunningInstanceHandle>>,
    events: VecDeque<RuntimeEvent>,
}

pub struct ExecutionCoordinator {
    shared: Arc<Mutex<SharedState>>,
    worker_tx: Option<mpsc::Sender<WorkerCommand>>,
    worker_join: Option<thread::JoinHandle<()>>,
    waker: WakeCallback,
}

impl ExecutionCoordinator {
    pub fn new(waker: WakeCallback) -> Self {
        let shared = Arc::new(Mutex::new(SharedState {
            custom_jdk_home: None,
            last_valid_snapshots: HashMap::new(),
            snapshots_by_id: HashMap::new(),
            snapshot_meta: HashMap::new(),
            maven_cp_cache: HashMap::new(),
            instances: HashMap::new(),
            events: VecDeque::new(),
        }));
        let (tx, rx) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let worker_waker = Arc::clone(&waker);
        let handle = thread::Builder::new()
            .name("black-hole-launcher".to_owned())
            .spawn(move || launcher_worker_loop(rx, worker_shared, worker_waker))
            .expect("failed to spawn launcher worker thread");

        Self {
            shared,
            worker_tx: Some(tx),
            worker_join: Some(handle),
            waker,
        }
    }

    pub fn jdk_status(&self) -> Result<JdkInfo, String> {
        let custom = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.custom_jdk_home.clone());
        probe_jdk(custom.as_deref())
    }

    pub fn custom_jdk_home(&self) -> Option<PathBuf> {
        self.shared
            .lock()
            .ok()
            .and_then(|s| s.custom_jdk_home.clone())
    }

    pub fn set_custom_jdk_home(&self, path: Option<PathBuf>) -> Result<JdkInfo, String> {
        if let Ok(mut guard) = self.shared.lock() {
            guard.custom_jdk_home = path.clone();
        }
        probe_jdk(path.as_deref())
    }

    pub fn last_valid_snapshot(&self, project_key: &ProjectKey) -> Option<SnapshotSummary> {
        self.shared
            .lock()
            .ok()
            .and_then(|s| s.last_valid_snapshots.get(project_key).cloned())
    }

    pub fn plan_run(
        &self,
        active_doc: &Document,
        all_docs: &[Document],
        projects: &[FileNode],
    ) -> Result<RunTargetPlan, String> {
        let project_key = resolve_project_key(active_doc, projects);
        let display_name = project_key.display_name();
        let mut dirty_doc_ids = Vec::new();
        let mut dirty_doc_names = Vec::new();

        for doc in all_docs {
            if doc.is_dirty() && doc_belongs_to_project(doc, &project_key) {
                dirty_doc_ids.push(doc.id);
                dirty_doc_names.push(doc.name.clone());
            }
        }

        let target_source = if active_doc.language() == "java" {
            active_doc.path.as_deref().map(jvm_safe_path)
        } else {
            None
        };

        let build_mode = match &project_key {
            ProjectKey::InMemorySample => BuildMode::BaseJavac {
                source_roots: Vec::new(),
                target_source: None,
            },
            ProjectKey::Directory(root) => {
                if let Some((workspace_root, module_dir)) =
                    detect_maven_module(root, active_doc.path.as_deref())
                {
                    let source_roots = detect_source_roots(&module_dir, active_doc);
                    BuildMode::Maven {
                        workspace_root,
                        module_dir,
                        source_roots,
                        target_source,
                    }
                } else {
                    let source_roots = detect_source_roots(root, active_doc);
                    BuildMode::BaseJavac {
                        source_roots,
                        target_source,
                    }
                }
            }
        };

        let sources = collect_project_sources(&project_key, &build_mode, all_docs)?;
        if sources.is_empty() {
            return Err(format!(
                "Nenhum arquivo .java encontrado no projeto {}.",
                display_name
            ));
        }

        let main_source_hint = if active_doc.language() == "java" {
            Some(active_doc.name.clone())
        } else {
            None
        };

        let last_valid_snapshot = self.last_valid_snapshot(&project_key);

        Ok(RunTargetPlan {
            project_key,
            display_name,
            dirty_doc_ids,
            dirty_doc_names,
            last_valid_snapshot,
            main_source_hint,
            sources,
            build_mode,
        })
    }

    pub fn start_build_and_run(&self, plan: RunTargetPlan) -> RunInstanceId {
        let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let output = Arc::new(Mutex::new(InstanceOutputBuffer::new()));
        let state = Arc::new(Mutex::new(RunState::Preparing));
        let timing = Arc::new(Mutex::new(InstanceTiming::default()));
        let handle = Arc::new(RunningInstanceHandle {
            pid: AtomicU32::new(0),
            stdin: Mutex::new(None),
            stopped_by_user: Arc::new(AtomicBool::new(false)),
            output,
            state,
            timing,
            #[cfg(windows)]
            job: Mutex::new(None),
        });

        let custom_jdk = if let Ok(mut guard) = self.shared.lock() {
            guard.instances.insert(instance_id, handle);
            guard.custom_jdk_home.clone()
        } else {
            None
        };

        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::BuildAndRun {
                instance_id,
                plan,
                custom_jdk,
            });
        }
        instance_id
    }

    pub fn start_snapshot_run(&self, snapshot_id: SnapshotId) -> Result<RunInstanceId, String> {
        let (snapshot, custom_jdk) = {
            let guard = self
                .shared
                .lock()
                .map_err(|_| "Estado interno indisponível.".to_owned())?;
            let Some(snapshot) = guard.snapshots_by_id.get(&snapshot_id).cloned() else {
                return Err(
                    "Snapshot de compilação solicitado não está mais disponível.".to_owned(),
                );
            };
            (snapshot, guard.custom_jdk_home.clone())
        };

        let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let output = Arc::new(Mutex::new(InstanceOutputBuffer::new()));
        let state = Arc::new(Mutex::new(RunState::Preparing));
        let timing = Arc::new(Mutex::new(InstanceTiming::default()));
        let handle = Arc::new(RunningInstanceHandle {
            pid: AtomicU32::new(0),
            stdin: Mutex::new(None),
            stopped_by_user: Arc::new(AtomicBool::new(false)),
            output,
            state,
            timing,
            #[cfg(windows)]
            job: Mutex::new(None),
        });

        if let Ok(mut guard) = self.shared.lock() {
            guard.instances.insert(instance_id, handle);
        }

        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerCommand::RunSnapshot {
                instance_id,
                snapshot,
                custom_jdk,
            });
        }
        Ok(instance_id)
    }

    pub fn send_stdin_line(
        &self,
        instance_id: RunInstanceId,
        line: impl Into<String>,
    ) -> Result<(), String> {
        let line = line.into();
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())
            .ok_or_else(|| "Instância de execução não encontrada.".to_owned())?;

        let mut stdin_guard = handle
            .stdin
            .lock()
            .map_err(|_| "Canal de entrada padrão indisponível.".to_owned())?;
        let stdin = stdin_guard.as_mut().ok_or_else(|| {
            "O processo já encerrou ou não aceita mais entrada padrão.".to_owned()
        })?;

        let clean_line = line.trim_end_matches(['\r', '\n']);
        let payload = format!("{clean_line}\n");
        stdin
            .write_all(payload.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|error| {
                format!("Não foi possível enviar entrada ao processo Java: {error}.")
            })?;

        if let Ok(mut out) = handle.output.lock() {
            out.push_chunk(StreamKind::StdinEcho, clean_line);
        }
        push_event(
            &self.shared,
            &self.waker,
            RuntimeEvent::OutputUpdated { instance_id },
        );
        Ok(())
    }

    pub fn stop_instance(&self, instance_id: RunInstanceId) {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned());
        if let Some(handle) = handle {
            handle.stop();
            if let Ok(mut out) = handle.output.lock() {
                out.push_line(StreamKind::System, "Execução interrompida pelo usuário.");
            }
            if let Ok(mut state) = handle.state.lock() {
                *state = RunState::StoppedByUser;
            }
            push_event(
                &self.shared,
                &self.waker,
                RuntimeEvent::StateChanged {
                    instance_id,
                    state: RunState::StoppedByUser,
                },
            );
        }
    }

    pub fn instance_output(&self, instance_id: RunInstanceId) -> Option<InstanceOutputBuffer> {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())?;
        let guard = handle.output.lock().ok()?;
        Some(guard.clone())
    }

    pub fn clear_instance_output(&self, instance_id: RunInstanceId) {
        if let Some(handle) = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())
            && let Ok(mut out) = handle.output.lock()
        {
            out.clear();
        }
    }

    pub fn instance_state(&self, instance_id: RunInstanceId) -> Option<RunState> {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())?;
        let guard = handle.state.lock().ok()?;
        Some(guard.clone())
    }

    pub fn instance_timing(&self, instance_id: RunInstanceId) -> Option<InstanceTimingSnapshot> {
        let handle = self
            .shared
            .lock()
            .ok()
            .and_then(|s| s.instances.get(&instance_id).cloned())?;
        let guard = handle.timing.lock().ok()?;
        Some(guard.snapshot())
    }

    pub fn poll_events(&self) -> Vec<RuntimeEvent> {
        let Ok(mut guard) = self.shared.lock() else {
            return Vec::new();
        };
        guard.events.drain(..).collect()
    }

    pub fn shutdown_all(&mut self) {
        if let Some(tx) = self.worker_tx.take() {
            let _ = tx.send(WorkerCommand::Shutdown);
        }
        let initial_handles: Vec<Arc<RunningInstanceHandle>> = if let Ok(guard) = self.shared.lock()
        {
            guard.instances.values().cloned().collect()
        } else {
            Vec::new()
        };
        for handle in initial_handles {
            handle.stop();
        }
        if let Some(join) = self.worker_join.take() {
            let _ = join.join();
        }
        let final_handles: Vec<Arc<RunningInstanceHandle>> = if let Ok(guard) = self.shared.lock() {
            guard.instances.values().cloned().collect()
        } else {
            Vec::new()
        };
        for handle in final_handles {
            handle.stop();
        }
    }
}

impl Drop for ExecutionCoordinator {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}

fn push_event(shared: &Arc<Mutex<SharedState>>, waker: &WakeCallback, event: RuntimeEvent) {
    if let Ok(mut guard) = shared.lock() {
        if let RuntimeEvent::OutputUpdated { instance_id } = &event
            && guard.events.iter().any(
                |existing| matches!(existing, RuntimeEvent::OutputUpdated { instance_id: id } if id == instance_id),
            )
        {
            waker();
            return;
        }
        guard.events.push_back(event);
    }
    waker();
}

fn launcher_worker_loop(
    rx: mpsc::Receiver<WorkerCommand>,
    shared: Arc<Mutex<SharedState>>,
    waker: WakeCallback,
) {
    while let Ok(command) = rx.recv() {
        match command {
            WorkerCommand::BuildAndRun {
                instance_id,
                plan,
                custom_jdk,
            } => {
                handle_build_and_run(instance_id, plan, custom_jdk, &shared, &waker);
            }
            WorkerCommand::RunSnapshot {
                instance_id,
                snapshot,
                custom_jdk,
            } => {
                handle_run_snapshot(instance_id, snapshot, custom_jdk, &shared, &waker);
            }
            WorkerCommand::Shutdown => break,
        }
    }
}

fn push_system_line(
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
    instance_id: RunInstanceId,
    line: impl Into<String>,
) {
    if let Some(handle) = get_instance_handle(shared, instance_id)
        && let Ok(mut out) = handle.output.lock()
    {
        out.push_line(StreamKind::System, line);
    }
    push_event(shared, waker, RuntimeEvent::OutputUpdated { instance_id });
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn source_cache_key(src: &SourceInput) -> String {
    match &src.path {
        Some(p) => p.to_string_lossy().into_owned(),
        None => format!("mem://{}", src.name),
    }
}

fn compute_source_hashes(sources: &[SourceInput]) -> HashMap<String, u64> {
    let mut map = HashMap::with_capacity(sources.len());
    for src in sources {
        map.insert(source_cache_key(src), fnv1a_64(src.text.as_bytes()));
    }
    map
}

fn compute_pom_hash(build_mode: &BuildMode) -> Option<u64> {
    match build_mode {
        BuildMode::Maven { module_dir, .. } => {
            let bytes = fs::read(module_dir.join("pom.xml")).ok()?;
            Some(fnv1a_64(&bytes))
        }
        BuildMode::BaseJavac { .. } => None,
    }
}

fn handle_build_and_run(
    instance_id: RunInstanceId,
    plan: RunTargetPlan,
    custom_jdk: Option<PathBuf>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    push_event(
        shared,
        waker,
        RuntimeEvent::PreparationStarted {
            instance_id,
            project_key: plan.project_key.clone(),
            display_name: plan.display_name.clone(),
        },
    );

    let jdk = match probe_jdk(custom_jdk.as_deref()) {
        Ok(jdk) => jdk,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };

    let current_hashes = compute_source_hashes(&plan.sources);
    let current_pom_hash = compute_pom_hash(&plan.build_mode);

    let (preserved_snapshot, preserved_meta, cached_maven_cp) = if let Ok(guard) = shared.lock() {
        let snap = guard.last_valid_snapshots.get(&plan.project_key).cloned();
        let meta = snap
            .as_ref()
            .and_then(|s| guard.snapshot_meta.get(&s.id).cloned());
        let maven_cp = match (&plan.build_mode, current_pom_hash) {
            (BuildMode::Maven { module_dir, .. }, Some(pom_h)) => guard
                .maven_cp_cache
                .get(&(module_dir.clone(), pom_h))
                .cloned(),
            _ => None,
        };
        (snap, meta, maven_cp)
    } else {
        (None, None, None)
    };

    // Caminho instantâneo (0 ms): nenhuma alteração desde o último build válido.
    if let (Some(prev_snap), Some(prev_meta)) = (&preserved_snapshot, &preserved_meta)
        && prev_snap.classes_dir.is_dir()
        && prev_meta.jdk_home == jdk.home
        && prev_meta.pom_hash == current_pom_hash
        && prev_meta.file_hashes == current_hashes
    {
        let staged_for_main: Vec<StagedSource> = plan
            .sources
            .iter()
            .map(|s| StagedSource {
                file_path: s.path.clone().unwrap_or_default(),
                name: s.name.clone(),
                text: s.text.clone(),
            })
            .collect();
        if let Ok(resolved_main) =
            resolve_main_class(&staged_for_main, plan.main_source_hint.as_deref())
        {
            let reused = if resolved_main == prev_snap.main_class {
                prev_snap.clone()
            } else {
                let mut updated = prev_snap.clone();
                updated.id = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
                updated.main_class = resolved_main;
                if let Ok(mut guard) = shared.lock() {
                    guard.snapshots_by_id.insert(updated.id, updated.clone());
                    guard.snapshot_meta.insert(updated.id, prev_meta.clone());
                }
                updated
            };
            push_system_line(
                shared,
                waker,
                instance_id,
                format!(
                    "Cache válido (Build #{}): nenhuma alteração detectada — iniciando instantaneamente.",
                    reused.build_number
                ),
            );
            push_event(
                shared,
                waker,
                RuntimeEvent::BuildSucceeded {
                    instance_id,
                    snapshot: reused.clone(),
                },
            );
            spawn_java_instance(instance_id, &jdk, reused, shared, waker);
            return;
        }
    }

    let start_msg = match &plan.build_mode {
        BuildMode::Maven { module_dir, .. } => format!(
            "Projeto Maven detectado (pom.xml em {}). Executando build oficial…",
            module_dir
                .file_name()
                .unwrap_or(module_dir.as_os_str())
                .to_string_lossy()
        ),
        BuildMode::BaseJavac { .. } => format!(
            "Compilando {} arquivo(s) Java em {} (motor base)…",
            plan.sources.len(),
            plan.display_name
        ),
    };
    push_system_line(shared, waker, instance_id, start_msg);

    let prev_for_incremental = match (&preserved_snapshot, &preserved_meta) {
        (Some(snap), Some(meta))
            if snap.classes_dir.is_dir() && meta.jdk_home == jdk.home =>
        {
            Some((snap, meta))
        }
        _ => None,
    };

    let log_line = |msg: String| {
        push_system_line(shared, waker, instance_id, msg);
    };
    match compile_project_snapshot(
        &jdk,
        &plan,
        &current_hashes,
        prev_for_incremental,
        cached_maven_cp,
        &log_line,
    ) {
        Ok(snapshot) => {
            if let Ok(mut guard) = shared.lock() {
                guard
                    .last_valid_snapshots
                    .insert(plan.project_key.clone(), snapshot.clone());
                guard.snapshots_by_id.insert(snapshot.id, snapshot.clone());
                guard.snapshot_meta.insert(
                    snapshot.id,
                    SnapshotCacheMeta {
                        jdk_home: jdk.home.clone(),
                        pom_hash: current_pom_hash,
                        file_hashes: current_hashes,
                    },
                );
                if let (BuildMode::Maven { module_dir, .. }, Some(pom_h)) =
                    (&plan.build_mode, current_pom_hash)
                {
                    guard
                        .maven_cp_cache
                        .insert((module_dir.clone(), pom_h), snapshot.extra_classpath.clone());
                }
            }
            push_event(
                shared,
                waker,
                RuntimeEvent::BuildSucceeded {
                    instance_id,
                    snapshot: snapshot.clone(),
                },
            );
            spawn_java_instance(instance_id, &jdk, snapshot, shared, waker);
        }
        Err(BuildError::CompileFailed {
            diagnostics,
            raw_stderr,
        }) => {
            if let Some(handle) = get_instance_handle(shared, instance_id) {
                if let Ok(mut out) = handle.output.lock() {
                    out.push_line(
                        StreamKind::System,
                        "Compilação falhou. Nenhum bytecode antigo foi iniciado.",
                    );
                    out.push_chunk(StreamKind::Stderr, &raw_stderr);
                }
                if let Ok(mut st) = handle.state.lock() {
                    *st = RunState::Failed {
                        reason: "Falha de compilação Java.".to_owned(),
                    };
                }
            }
            push_event(
                shared,
                waker,
                RuntimeEvent::BuildFailed {
                    instance_id,
                    project_key: plan.project_key,
                    diagnostics,
                    raw_stderr,
                    preserved_snapshot,
                },
            );
            push_event(
                shared,
                waker,
                RuntimeEvent::StateChanged {
                    instance_id,
                    state: RunState::Failed {
                        reason: "Falha de compilação Java.".to_owned(),
                    },
                },
            );
        }
        Err(BuildError::Infrastructure(reason)) => {
            fail_instance(instance_id, reason, shared, waker);
        }
    }
}

fn handle_run_snapshot(
    instance_id: RunInstanceId,
    snapshot: SnapshotSummary,
    custom_jdk: Option<PathBuf>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    if let Some(handle) = get_instance_handle(shared, instance_id)
        && let Ok(mut out) = handle.output.lock()
    {
        out.push_line(
            StreamKind::System,
            format!(
                "Executando compilação válida preservada (Build #{}) de {}…",
                snapshot.build_number, snapshot.project_name
            ),
        );
    }
    push_event(
        shared,
        waker,
        RuntimeEvent::PreparationStarted {
            instance_id,
            project_key: snapshot.project_key.clone(),
            display_name: snapshot.project_name.clone(),
        },
    );
    let jdk = match probe_jdk(custom_jdk.as_deref()) {
        Ok(jdk) => jdk,
        Err(reason) => {
            fail_instance(instance_id, reason, shared, waker);
            return;
        }
    };
    if !snapshot.classes_dir.is_dir() {
        fail_instance(
            instance_id,
            format!(
                "O diretório do snapshot #{} não existe mais em {}.",
                snapshot.build_number,
                snapshot.classes_dir.display()
            ),
            shared,
            waker,
        );
        return;
    }
    spawn_java_instance(instance_id, &jdk, snapshot, shared, waker);
}

fn fail_instance(
    instance_id: RunInstanceId,
    reason: String,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    if let Some(handle) = get_instance_handle(shared, instance_id) {
        if let Ok(mut out) = handle.output.lock() {
            out.push_line(StreamKind::System, &reason);
        }
        if let Ok(mut st) = handle.state.lock() {
            *st = RunState::Failed {
                reason: reason.clone(),
            };
        }
    }
    push_event(
        shared,
        waker,
        RuntimeEvent::StateChanged {
            instance_id,
            state: RunState::Failed { reason },
        },
    );
}

fn get_instance_handle(
    shared: &Arc<Mutex<SharedState>>,
    instance_id: RunInstanceId,
) -> Option<Arc<RunningInstanceHandle>> {
    shared
        .lock()
        .ok()
        .and_then(|s| s.instances.get(&instance_id).cloned())
}

enum BuildError {
    CompileFailed {
        diagnostics: Vec<CompileDiagnostic>,
        raw_stderr: String,
    },
    Infrastructure(String),
}

fn compile_project_snapshot(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    current_hashes: &HashMap<String, u64>,
    prev_snapshot: Option<(&SnapshotSummary, &SnapshotCacheMeta)>,
    cached_maven_cp: Option<Vec<PathBuf>>,
    log: &dyn Fn(String),
) -> Result<SnapshotSummary, BuildError> {
    match &plan.build_mode {
        BuildMode::Maven {
            workspace_root,
            module_dir,
            source_roots,
            target_source,
        } => match probe_maven(workspace_root, module_dir) {
            Some(mvn_bin) => compile_maven_snapshot(
                jdk,
                plan,
                &mvn_bin,
                workspace_root,
                module_dir,
                cached_maven_cp,
                log,
            ),
            None => {
                if pom_declares_external_dependencies(&module_dir.join("pom.xml")) {
                    Err(BuildError::Infrastructure(
                        "Projeto Maven detectado (pom.xml com dependências), mas o executável Maven (mvn/mvnw) não foi encontrado no PATH ou MAVEN_HOME.".to_owned(),
                    ))
                } else {
                    log(
                        "Maven (mvn) não encontrado no sistema; usando motor base (javac) como fallback…"
                            .to_owned(),
                    );
                    compile_base_javac_snapshot(
                        jdk,
                        plan,
                        source_roots,
                        target_source.as_deref(),
                        current_hashes,
                        prev_snapshot,
                        log,
                    )
                }
            }
        },
        BuildMode::BaseJavac {
            source_roots,
            target_source,
        } => compile_base_javac_snapshot(
            jdk,
            plan,
            source_roots,
            target_source.as_deref(),
            current_hashes,
            prev_snapshot,
            log,
        ),
    }
}

fn compile_base_javac_snapshot(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    source_roots: &[PathBuf],
    target_source: Option<&Path>,
    current_hashes: &HashMap<String, u64>,
    prev_snapshot: Option<(&SnapshotSummary, &SnapshotCacheMeta)>,
    log: &dyn Fn(String),
) -> Result<SnapshotSummary, BuildError> {
    let build_root = prepare_build_root(&plan.project_key).map_err(BuildError::Infrastructure)?;
    let seq = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let staging_dir = build_root.join(format!("staging-{seq}"));
    let staging_classes = staging_dir.join("classes");
    fs::create_dir_all(&staging_classes).map_err(|error| {
        BuildError::Infrastructure(format!(
            "Não foi possível criar diretório de staging {}: {error}.",
            staging_classes.display()
        ))
    })?;

    let staged_sources = materialize_sources(&plan.project_key, &staging_dir, &plan.sources)
        .map_err(BuildError::Infrastructure)?;

    let mut effective_sourcepath: Vec<PathBuf> = Vec::new();
    let materialized_src = staging_dir.join("src");
    if materialized_src.is_dir() {
        effective_sourcepath.push(jvm_safe_path(&materialized_src));
    }
    for root in source_roots {
        if root.is_dir() {
            let safe = jvm_safe_path(root);
            if !effective_sourcepath
                .iter()
                .any(|existing| same_file_path(existing, &safe))
            {
                effective_sourcepath.push(safe);
            }
        }
    }

    // Compilação incremental no motor base: se nenhum arquivo foi removido e apenas parte
    // dos fontes mudou, reaproveita os .class do último snapshot válido e recompila só os alterados.
    let mut compiled_incrementally = false;
    if let Some((prev_snap, prev_meta)) = prev_snapshot
        && prev_meta
            .file_hashes
            .keys()
            .all(|k| current_hashes.contains_key(k))
    {
        let changed_sources: Vec<StagedSource> = plan
            .sources
            .iter()
            .zip(staged_sources.iter())
            .filter(|(src_input, _)| {
                let key = source_cache_key(src_input);
                match (prev_meta.file_hashes.get(&key), current_hashes.get(&key)) {
                    (Some(old_h), Some(new_h)) => old_h != new_h,
                    _ => true,
                }
            })
            .map(|(_, staged)| staged.clone())
            .collect();

        if !changed_sources.is_empty()
            && changed_sources.len() < staged_sources.len()
            && copy_dir_contents(&prev_snap.classes_dir, &staging_classes).is_ok()
        {
            if run_javac_compile(
                jdk,
                &staging_dir,
                &staging_classes,
                Some(&staging_classes),
                &effective_sourcepath,
                &changed_sources,
            )
            .is_ok()
            {
                compiled_incrementally = true;
                log(format!(
                    "Compilação incremental: {} de {} arquivo(s) recompilado(s) (reaproveitando .class).",
                    changed_sources.len(),
                    staged_sources.len()
                ));
            } else {
                // Limpa staging_classes para tentar compilação limpa completa.
                let _ = fs::remove_dir_all(&staging_classes);
                let _ = fs::create_dir_all(&staging_classes);
            }
        }
    }

    if !compiled_incrementally {
        let first_attempt = run_javac_compile(
            jdk,
            &staging_dir,
            &staging_classes,
            None,
            &effective_sourcepath,
            &staged_sources,
        );

        if let Err(first_err) = first_attempt {
            // Fallback focado: se o projeto tem múltiplos arquivos e algum arquivo não referenciado
            // quebrou a compilação, tenta compilar apenas a classe alvo com -sourcepath.
            let target_staged = find_target_staged_source(
                &staged_sources,
                target_source,
                plan.main_source_hint.as_deref(),
            );
            if staged_sources.len() > 1
                && let Some(target_src) = target_staged
                && !effective_sourcepath.is_empty()
            {
                let _ = fs::remove_dir_all(&staging_classes);
                let _ = fs::create_dir_all(&staging_classes);
                let focused_sources = vec![target_src.clone()];
                if run_javac_compile(
                    jdk,
                    &staging_dir,
                    &staging_classes,
                    None,
                    &effective_sourcepath,
                    &focused_sources,
                )
                .is_ok()
                {
                    log(format!(
                        "Compilação focada em '{}' concluída via -sourcepath (outros arquivos não referenciados foram ignorados).",
                        target_src.name
                    ));
                } else {
                    let _ = fs::remove_dir_all(&staging_dir);
                    return Err(first_err);
                }
            } else {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(first_err);
            }
        }
    }

    let main_class = match resolve_main_class(&staged_sources, plan.main_source_hint.as_deref()) {
        Ok(main_class) => main_class,
        Err(reason) => {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(BuildError::Infrastructure(reason));
        }
    };

    promote_staging_snapshot(
        &build_root,
        &staging_dir,
        &plan.project_key,
        &plan.display_name,
        main_class,
        Vec::new(),
    )
}

fn find_target_staged_source<'a>(
    staged_sources: &'a [StagedSource],
    target_source: Option<&Path>,
    main_source_hint: Option<&str>,
) -> Option<&'a StagedSource> {
    if let Some(target_path) = target_source
        && let Some(found) = staged_sources
            .iter()
            .find(|s| same_file_path(&s.file_path, target_path))
    {
        return Some(found);
    }
    if let Some(hint) = main_source_hint
        && let Some(found) = staged_sources
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(hint))
    {
        return Some(found);
    }
    None
}

fn run_javac_compile(
    jdk: &JdkInfo,
    staging_dir: &Path,
    staging_classes: &Path,
    extra_cp: Option<&Path>,
    sourcepath: &[PathBuf],
    sources: &[StagedSource],
) -> Result<(), BuildError> {
    let argfile_path = staging_dir.join("javac.args");
    write_javac_argfile(&argfile_path, staging_classes, extra_cp, sourcepath, sources)
        .map_err(BuildError::Infrastructure)?;

    let mut cmd = Command::new(&jdk.javac_bin);
    configure_child_command(&mut cmd);
    let argfile_arg = format!("@{}", jvm_safe_path(&argfile_path).display());
    cmd.args([
        "-J-Dfile.encoding=UTF-8",
        "-J-Dstdout.encoding=UTF-8",
        "-J-Dstderr.encoding=UTF-8",
        "-encoding",
        "UTF-8",
        "-Xlint:none",
        &argfile_arg,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let output = cmd.output().map_err(|error| {
        BuildError::Infrastructure(format!(
            "Falha ao iniciar javac em {}: {error}.",
            jdk.javac_bin.display()
        ))
    })?;

    if !output.status.success() {
        let raw_stderr = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let diagnostics = parse_javac_diagnostics(&raw_stderr);
        return Err(BuildError::CompileFailed {
            diagnostics,
            raw_stderr,
        });
    }
    Ok(())
}

fn compile_maven_snapshot(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    mvn_bin: &Path,
    workspace_root: &Path,
    module_dir: &Path,
    cached_maven_cp: Option<Vec<PathBuf>>,
    log: &dyn Fn(String),
) -> Result<SnapshotSummary, BuildError> {
    let build_root = prepare_build_root(&plan.project_key).map_err(BuildError::Infrastructure)?;
    let seq = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let staging_dir = build_root.join(format!("staging-{seq}"));
    let staging_classes = staging_dir.join("classes");
    fs::create_dir_all(&staging_classes).map_err(|error| {
        BuildError::Infrastructure(format!(
            "Não foi possível criar diretório de staging {}: {error}.",
            staging_classes.display()
        ))
    })?;

    let is_submodule = !same_file_path(workspace_root, module_dir);
    let module_rel = if is_submodule {
        module_dir
            .strip_prefix(workspace_root)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
    } else {
        None
    };

    let run_dir = if module_rel.is_some() {
        workspace_root
    } else {
        module_dir
    };

    let mut compile_cmd = Command::new(mvn_bin);
    configure_child_command(&mut compile_cmd);
    compile_cmd
        .current_dir(jvm_safe_path(run_dir))
        .env("JAVA_HOME", jvm_safe_path(&jdk.home))
        .arg("-B");
    if let Some(rel) = &module_rel {
        compile_cmd.args(["-pl", rel, "-am"]);
    }
    compile_cmd
        .arg("compile")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = compile_cmd.output().map_err(|error| {
        let _ = fs::remove_dir_all(&staging_dir);
        BuildError::Infrastructure(format!(
            "Falha ao executar Maven em {}: {error}.",
            mvn_bin.display()
        ))
    })?;

    if !output.status.success() {
        let raw_stderr = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let diagnostics = parse_javac_diagnostics(&raw_stderr);
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(BuildError::CompileFailed {
            diagnostics,
            raw_stderr,
        });
    }

    let target_classes = module_dir.join("target").join("classes");
    if !target_classes.is_dir() {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(BuildError::Infrastructure(format!(
            "O build Maven terminou sem gerar {}. Verifique se o pom.xml possui fontes Java.",
            target_classes.display()
        )));
    }
    copy_dir_contents(&target_classes, &staging_classes).map_err(|error| {
        let _ = fs::remove_dir_all(&staging_dir);
        BuildError::Infrastructure(error)
    })?;

    // Resolve o classpath das dependências do pom.xml (reaproveita cache se pom.xml não mudou)
    let mut extra_classpath = Vec::new();
    if let Some(cached) = cached_maven_cp {
        extra_classpath = cached;
    } else if pom_declares_external_dependencies(&module_dir.join("pom.xml")) {
        log("Resolvendo classpath das dependências Maven…".to_owned());
        let cp_file = staging_dir.join("maven-runtime.cp");
        if let Some(deps) = resolve_maven_runtime_classpath(
            mvn_bin,
            jdk,
            run_dir,
            module_rel.as_deref(),
            &cp_file,
        ) {
            extra_classpath = deps;
        }
    }

    let staged_for_main: Vec<StagedSource> = plan
        .sources
        .iter()
        .map(|s| StagedSource {
            file_path: s.path.clone().unwrap_or_default(),
            name: s.name.clone(),
            text: s.text.clone(),
        })
        .collect();
    let main_class = match resolve_main_class(&staged_for_main, plan.main_source_hint.as_deref()) {
        Ok(main_class) => main_class,
        Err(reason) => {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(BuildError::Infrastructure(reason));
        }
    };

    log(format!(
        "Build Maven concluído com sucesso (classe principal: {main_class})."
    ));

    promote_staging_snapshot(
        &build_root,
        &staging_dir,
        &plan.project_key,
        &plan.display_name,
        main_class,
        extra_classpath,
    )
}

fn resolve_maven_runtime_classpath(
    mvn_bin: &Path,
    jdk: &JdkInfo,
    run_dir: &Path,
    module_rel: Option<&str>,
    cp_file: &Path,
) -> Option<Vec<PathBuf>> {
    let safe_cp_file = jvm_safe_path(cp_file);
    let out_arg = format!("-Dmdep.outputFile={}", safe_cp_file.display());
    for offline in [true, false] {
        let mut cmd = Command::new(mvn_bin);
        configure_child_command(&mut cmd);
        cmd.current_dir(jvm_safe_path(run_dir))
            .env("JAVA_HOME", jvm_safe_path(&jdk.home))
            .arg("-B");
        if offline {
            cmd.arg("-o");
        }
        if let Some(rel) = module_rel {
            cmd.args(["-pl", rel]);
        }
        cmd.args(["dependency:build-classpath", "-DincludeScope=runtime", &out_arg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Ok(status) = cmd.status()
            && status.success()
            && safe_cp_file.is_file()
        {
            if let Ok(raw) = fs::read_to_string(&safe_cp_file) {
                let sep = if cfg!(windows) { ';' } else { ':' };
                let entries: Vec<PathBuf> = raw
                    .trim()
                    .split(sep)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .filter(|p| p.exists())
                    .map(|p| jvm_safe_path(&p))
                    .collect();
                let _ = fs::remove_file(&safe_cp_file);
                return Some(entries);
            }
        }
    }
    None
}

fn copy_dir_contents(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|error| {
        format!(
            "Não foi possível criar diretório {}: {error}.",
            dst.display()
        )
    })?;
    let entries = fs::read_dir(src).map_err(|error| {
        format!(
            "Não foi possível listar diretório {}: {error}.",
            src.display()
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            format!(
                "Erro ao ler entrada em {}: {error}.",
                src.display()
            )
        })?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|error| {
            format!("Não foi possível consultar {}: {error}.", path.display())
        })?;
        if is_symlink_or_reparse(&meta) {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_contents(&path, &target)?;
        } else if meta.is_file() {
            fs::copy(&path, &target).map_err(|error| {
                format!(
                    "Não foi possível copiar {} para {}: {error}.",
                    path.display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
}

fn promote_staging_snapshot(
    build_root: &Path,
    staging_dir: &Path,
    project_key: &ProjectKey,
    display_name: &str,
    main_class: String,
    extra_classpath: Vec<PathBuf>,
) -> Result<SnapshotSummary, BuildError> {
    let snapshots_dir = build_root.join("snapshots");
    fs::create_dir_all(&snapshots_dir).map_err(|error| {
        let _ = fs::remove_dir_all(staging_dir);
        BuildError::Infrastructure(format!(
            "Não foi possível preparar pasta de snapshots {}: {error}.",
            snapshots_dir.display()
        ))
    })?;

    let snapshot_id = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let build_number = NEXT_BUILD_NUMBER.fetch_add(1, Ordering::Relaxed);
    let final_snapshot_dir = snapshots_dir.join(format!("snap-{snapshot_id}"));
    fs::rename(staging_dir, &final_snapshot_dir).map_err(|error| {
        let _ = fs::remove_dir_all(staging_dir);
        BuildError::Infrastructure(format!(
            "Não foi possível promover snapshot de compilação {}: {error}.",
            final_snapshot_dir.display()
        ))
    })?;

    let classes_dir = jvm_safe_path(&final_snapshot_dir.join("classes"));
    Ok(SnapshotSummary {
        id: snapshot_id,
        build_number,
        project_key: project_key.clone(),
        project_name: display_name.to_owned(),
        main_class,
        classes_dir,
        extra_classpath,
    })
}

fn pom_declares_external_dependencies(pom_path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(pom_path) else {
        return false;
    };
    text.contains("<dependency>") || text.contains("<parent>")
}

fn probe_maven(workspace_root: &Path, module_dir: &Path) -> Option<PathBuf> {
    let wrapper_name = if cfg!(windows) { "mvnw.cmd" } else { "mvnw" };
    for dir in [module_dir, workspace_root] {
        let wrapper = dir.join(wrapper_name);
        if wrapper.is_file() {
            return Some(jvm_safe_path(&wrapper));
        }
    }

    let mvn_names: &[&str] = if cfg!(windows) {
        &["mvn.cmd", "mvn.bat", "mvn"]
    } else {
        &["mvn"]
    };

    for env_var in ["MAVEN_HOME", "M2_HOME"] {
        if let Some(home) = std::env::var_os(env_var) {
            let bin = PathBuf::from(home).join("bin");
            for name in mvn_names {
                let cand = bin.join(name);
                if cand.is_file() {
                    return Some(jvm_safe_path(&cand));
                }
            }
        }
    }

    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for name in mvn_names {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(jvm_safe_path(&cand));
                }
            }
        }
    }

    #[cfg(windows)]
    {
        for base in [
            Path::new(r"C:\Program Files"),
            Path::new(r"C:\Program Files (x86)"),
            Path::new(r"C:\ProgramData\chocolatey\lib\maven"),
        ] {
            if let Ok(entries) = fs::read_dir(base) {
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if fname.contains("maven") {
                        let cand = entry.path().join("bin").join("mvn.cmd");
                        if cand.is_file() {
                            return Some(jvm_safe_path(&cand));
                        }
                    }
                }
            }
        }
    }

    None
}

#[derive(Clone)]
struct StagedSource {
    file_path: PathBuf,
    name: String,
    text: String,
}

fn materialize_sources(
    project_key: &ProjectKey,
    staging_dir: &Path,
    sources: &[SourceInput],
) -> Result<Vec<StagedSource>, String> {
    let mut out = Vec::with_capacity(sources.len());
    let materialized_root = staging_dir.join("src");

    for src in sources {
        if !src.name.to_ascii_lowercase().ends_with(".java") {
            continue;
        }
        let file_path = match (&src.path, project_key) {
            (Some(disk_path), ProjectKey::Directory(_)) if disk_path.is_file() => {
                let disk_text = fs::read_to_string(disk_path).ok();
                if disk_text.as_deref() == Some(src.text.as_str()) {
                    jvm_safe_path(disk_path)
                } else {
                    write_staged_source(&materialized_root, &src.name, &src.text)?
                }
            }
            _ => write_staged_source(&materialized_root, &src.name, &src.text)?,
        };
        out.push(StagedSource {
            file_path,
            name: src.name.clone(),
            text: src.text.clone(),
        });
    }
    if out.is_empty() {
        return Err("Nenhum código-fonte .java disponível para compilação.".to_owned());
    }
    Ok(out)
}

fn write_staged_source(root: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let safe_name = Path::new(name)
        .file_name()
        .ok_or_else(|| format!("Nome de arquivo Java inválido: {name}."))?;
    let mut target_dir = root.to_path_buf();
    if let Some(pkg) = parse_package_name(text) {
        for segment in pkg.split('.') {
            if is_valid_java_identifier(segment) {
                target_dir.push(segment);
            }
        }
    }
    fs::create_dir_all(&target_dir).map_err(|error| {
        format!(
            "Não foi possível criar pasta de fontes em {}: {error}.",
            target_dir.display()
        )
    })?;
    let destination = target_dir.join(safe_name);
    fs::write(&destination, text.as_bytes()).map_err(|error| {
        format!(
            "Não foi possível materializar o arquivo {}: {error}.",
            destination.display()
        )
    })?;
    Ok(jvm_safe_path(&destination))
}

fn write_javac_argfile(
    argfile_path: &Path,
    classes_dir: &Path,
    extra_cp: Option<&Path>,
    sourcepath: &[PathBuf],
    sources: &[StagedSource],
) -> Result<(), String> {
    let mut content = String::new();
    content.push_str("-d ");
    content.push_str(&quote_argfile_path(&jvm_safe_path(classes_dir))?);
    content.push('\n');
    if let Some(cp_dir) = extra_cp {
        content.push_str("-cp ");
        content.push_str(&quote_argfile_path(&jvm_safe_path(cp_dir))?);
        content.push('\n');
    }
    if !sourcepath.is_empty() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let joined: String = sourcepath
            .iter()
            .map(|p| jvm_safe_path(p).to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(sep);
        content.push_str("-sourcepath ");
        content.push_str(&quote_argfile_path(Path::new(&joined))?);
        content.push('\n');
    }
    for src in sources {
        content.push_str(&quote_argfile_path(&src.file_path)?);
        content.push('\n');
    }
    let mut file = File::create(argfile_path).map_err(|error| {
        format!(
            "Não foi possível criar argfile {}: {error}.",
            argfile_path.display()
        )
    })?;
    file.write_all(content.as_bytes()).map_err(|error| {
        format!(
            "Não foi possível gravar argfile {}: {error}.",
            argfile_path.display()
        )
    })
}

fn quote_argfile_path(path: &Path) -> Result<String, String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(format!(
            "O caminho contém caracteres de controle inválidos para o compilador: {}.",
            path.display()
        ));
    }
    let mut escaped = String::with_capacity(raw.len() + 8);
    escaped.push('"');
    for ch in raw.chars() {
        if ch == '\\' || ch == '"' {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('"');
    Ok(escaped)
}

const BLACK_HOLE_LAUNCHER_SOURCE: &str = r#"import java.io.FilterInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.net.InetAddress;
import java.net.Socket;

public final class __BlackHoleLauncher {
    private static volatile OutputStream signalOut;

    private static void sendSignal(int b) {
        OutputStream out = signalOut;
        if (out != null) {
            try {
                out.write(b);
                out.flush();
            } catch (IOException ignored) {
            }
        }
    }

    private static final class TrackedInputStream extends FilterInputStream {
        TrackedInputStream(InputStream in) {
            super(in);
        }

        @Override
        public int read() throws IOException {
            boolean waiting = false;
            try {
                if (in.available() == 0) {
                    System.out.flush();
                    System.err.flush();
                    waiting = true;
                    sendSignal('W');
                }
                return super.read();
            } finally {
                if (waiting) {
                    sendSignal('R');
                }
            }
        }

        @Override
        public int read(byte[] b, int off, int len) throws IOException {
            if (len == 0) {
                return 0;
            }
            boolean waiting = false;
            try {
                if (in.available() == 0) {
                    System.out.flush();
                    System.err.flush();
                    waiting = true;
                    sendSignal('W');
                }
                return super.read(b, off, len);
            } finally {
                if (waiting) {
                    sendSignal('R');
                }
            }
        }
    }

    public static void main(String[] args) throws Throwable {
        if (args.length == 0) {
            return;
        }
        String targetClass = args[0];
        String[] targetArgs = new String[args.length - 1];
        System.arraycopy(args, 1, targetArgs, 0, targetArgs.length);

        Socket socket = null;
        String portProp = System.getProperty("blackhole.stdin.port");
        if (portProp != null && !portProp.isEmpty()) {
            try {
                int port = Integer.parseInt(portProp);
                socket = new Socket(InetAddress.getLoopbackAddress(), port);
                socket.setTcpNoDelay(true);
                signalOut = socket.getOutputStream();
                System.setIn(new TrackedInputStream(System.in));
            } catch (Throwable ignored) {
            }
        }

        try {
            Class<?> cls = Class.forName(targetClass);
            Method mainMethod;
            try {
                mainMethod = cls.getDeclaredMethod("main", String[].class);
                mainMethod.setAccessible(true);
                Object receiver = Modifier.isStatic(mainMethod.getModifiers())
                    ? null
                    : cls.getDeclaredConstructor().newInstance();
                mainMethod.invoke(receiver, (Object) targetArgs);
            } catch (NoSuchMethodException e) {
                mainMethod = cls.getDeclaredMethod("main");
                mainMethod.setAccessible(true);
                Object receiver = Modifier.isStatic(mainMethod.getModifiers())
                    ? null
                    : cls.getDeclaredConstructor().newInstance();
                mainMethod.invoke(receiver);
            }
        } catch (InvocationTargetException e) {
            throw e.getCause() != null ? e.getCause() : e;
        } finally {
            if (socket != null) {
                try {
                    socket.close();
                } catch (IOException ignored) {
                }
            }
        }
    }
}
"#;

static LAUNCHER_COMPILE_LOCK: Mutex<()> = Mutex::new(());

fn ensure_stdin_tracker_launcher(jdk: &JdkInfo) -> Option<PathBuf> {
    let _guard = LAUNCHER_COMPILE_LOCK.lock().ok()?;
    let root = session_hidden_root().ok()?.join("launcher");
    let classes_dir = root.join("classes");
    let class_file = classes_dir.join("__BlackHoleLauncher.class");
    if class_file.is_file() {
        return Some(jvm_safe_path(&classes_dir));
    }
    fs::create_dir_all(&classes_dir).ok()?;
    let src_file = root.join("__BlackHoleLauncher.java");
    fs::write(&src_file, BLACK_HOLE_LAUNCHER_SOURCE.as_bytes()).ok()?;

    let mut cmd = Command::new(&jdk.javac_bin);
    configure_child_command(&mut cmd);
    cmd.args(["-encoding", "UTF-8", "-d"])
        .arg(jvm_safe_path(&classes_dir))
        .arg(jvm_safe_path(&src_file))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = cmd.status().ok()?;
    if status.success() && class_file.is_file() {
        Some(jvm_safe_path(&classes_dir))
    } else {
        None
    }
}

fn spawn_stdin_signal_listener(
    listener: TcpListener,
    instance_id: RunInstanceId,
    handle: Arc<RunningInstanceHandle>,
    shared: Arc<Mutex<SharedState>>,
    waker: WakeCallback,
) {
    thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        let deadline = Instant::now() + Duration::from_secs(10);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break Some(stream),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    let done = handle.stopped_by_user.load(Ordering::SeqCst)
                        || handle
                            .timing
                            .lock()
                            .ok()
                            .is_some_and(|t| t.finished_at.is_some())
                        || Instant::now() >= deadline;
                    if done {
                        break None;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break None,
            }
        };
        let Some(mut stream) = stream else {
            return;
        };
        let _ = stream.set_nonblocking(false);
        let mut buf = [0u8; 64];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    for &byte in &buf[..n] {
                        let waiting = match byte {
                            b'W' => Some(true),
                            b'R' => Some(false),
                            _ => None,
                        };
                        if let Some(waiting) = waiting {
                            let changed = handle
                                .timing
                                .lock()
                                .ok()
                                .is_some_and(|mut t| t.set_waiting_for_input(waiting));
                            if changed {
                                push_event(
                                    &shared,
                                    &waker,
                                    RuntimeEvent::InputWaitChanged {
                                        instance_id,
                                        waiting,
                                    },
                                );
                            }
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let changed = handle
            .timing
            .lock()
            .ok()
            .is_some_and(|mut t| t.set_waiting_for_input(false));
        if changed {
            push_event(
                &shared,
                &waker,
                RuntimeEvent::InputWaitChanged {
                    instance_id,
                    waiting: false,
                },
            );
        }
    });
}

fn spawn_java_instance(
    instance_id: RunInstanceId,
    jdk: &JdkInfo,
    snapshot: SnapshotSummary,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    let Some(handle) = get_instance_handle(shared, instance_id) else {
        return;
    };
    if handle.stopped_by_user.load(Ordering::SeqCst) {
        return;
    }

    let mut cmd = Command::new(&jdk.java_bin);
    configure_child_command(&mut cmd);
    let working_dir = match &snapshot.project_key {
        ProjectKey::Directory(dir) if dir.is_dir() => jvm_safe_path(dir),
        _ => snapshot
            .classes_dir
            .parent()
            .map(jvm_safe_path)
            .unwrap_or_else(|| snapshot.classes_dir.clone()),
    };

    let launcher_dir = ensure_stdin_tracker_launcher(jdk);
    let signal_listener = if launcher_dir.is_some() {
        TcpListener::bind("127.0.0.1:0").ok()
    } else {
        None
    };

    cmd.current_dir(&working_dir).args([
        "-Dfile.encoding=UTF-8",
        "-Dstdout.encoding=UTF-8",
        "-Dstderr.encoding=UTF-8",
        "-Dstdin.encoding=UTF-8",
        "-Dsun.stdout.encoding=UTF-8",
        "-Dsun.stderr.encoding=UTF-8",
    ]);

    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut cp_parts = Vec::with_capacity(2 + snapshot.extra_classpath.len());
    cp_parts.push(jvm_safe_path(&snapshot.classes_dir).display().to_string());
    for entry in &snapshot.extra_classpath {
        cp_parts.push(jvm_safe_path(entry).display().to_string());
    }

    let use_launcher = if let (Some(launcher_classes), Some(listener)) =
        (&launcher_dir, &signal_listener)
        && let Ok(addr) = listener.local_addr()
    {
        cp_parts.push(launcher_classes.display().to_string());
        Some(addr.port())
    } else {
        None
    };

    let full_classpath = cp_parts.join(sep);

    // Usa @argfile quando o classpath é extenso (ex.: projetos Maven com muitos JARs),
    // evitando o limite de comprimento de linha de comando do Windows.
    let cp_argfile = if full_classpath.len() > 2048 || !snapshot.extra_classpath.is_empty() {
        snapshot.classes_dir.parent().and_then(|snap_dir| {
            let argfile = snap_dir.join(format!("java-cp-{instance_id}.args"));
            let quoted = quote_argfile_path(Path::new(&full_classpath)).ok()?;
            let content = format!("-cp {quoted}\n");
            fs::write(&argfile, content.as_bytes()).ok()?;
            Some(jvm_safe_path(&argfile))
        })
    } else {
        None
    };

    if let Some(port) = use_launcher {
        cmd.arg(format!("-Dblackhole.stdin.port={port}"));
        if let Some(argfile) = &cp_argfile {
            cmd.arg(format!("@{}", argfile.display()));
        } else {
            cmd.arg("-cp").arg(&full_classpath);
        }
        cmd.arg("__BlackHoleLauncher").arg(&snapshot.main_class);
    } else {
        if let Some(argfile) = &cp_argfile {
            cmd.arg(format!("@{}", argfile.display()));
        } else {
            cmd.arg("-cp").arg(&full_classpath);
        }
        cmd.arg(&snapshot.main_class);
    }

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            fail_instance(
                instance_id,
                format!("Não foi possível iniciar a JVM: {error}."),
                shared,
                waker,
            );
            return;
        }
    };

    let pid = child.id();
    handle.pid.store(pid, Ordering::SeqCst);
    if let Ok(mut timing) = handle.timing.lock() {
        timing.mark_started();
    }

    if let Some(listener) = signal_listener {
        spawn_stdin_signal_listener(
            listener,
            instance_id,
            Arc::clone(&handle),
            Arc::clone(shared),
            Arc::clone(waker),
        );
    }

    #[cfg(windows)]
    {
        let attached_job = win_job::ProcessJob::attach(&child);
        if let Ok(mut job_guard) = handle.job.lock() {
            *job_guard = attached_job;
        }
    }

    if let Ok(mut out) = handle.output.lock() {
        out.push_line(
            StreamKind::System,
            format!(
                "Processo Java iniciado: {} (Build #{}, PID {pid})",
                snapshot.main_class, snapshot.build_number
            ),
        );
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdin = child.stdin.take();

    if let Ok(mut stdin_guard) = handle.stdin.lock() {
        *stdin_guard = stdin;
    }
    if let Ok(mut state_guard) = handle.state.lock() {
        *state_guard = RunState::Running { pid };
    }

    if handle.stopped_by_user.load(Ordering::SeqCst) {
        handle.stop();
        let _ = child.kill();
        let _ = child.wait();
        return;
    }

    push_event(
        shared,
        waker,
        RuntimeEvent::InstanceStarted {
            instance_id,
            snapshot,
            pid,
        },
    );
    push_event(
        shared,
        waker,
        RuntimeEvent::StateChanged {
            instance_id,
            state: RunState::Running { pid },
        },
    );

    let out_reader = stdout.map(|stream| {
        let handle_clone = Arc::clone(&handle);
        let shared_clone = Arc::clone(shared);
        let waker_clone = Arc::clone(waker);
        thread::spawn(move || {
            read_stream_chunks(
                stream,
                StreamKind::Stdout,
                instance_id,
                &handle_clone,
                &shared_clone,
                &waker_clone,
            );
        })
    });

    let err_reader = stderr.map(|stream| {
        let handle_clone = Arc::clone(&handle);
        let shared_clone = Arc::clone(shared);
        let waker_clone = Arc::clone(waker);
        thread::spawn(move || {
            read_stream_chunks(
                stream,
                StreamKind::Stderr,
                instance_id,
                &handle_clone,
                &shared_clone,
                &waker_clone,
            );
        })
    });

    let handle_wait = Arc::clone(&handle);
    let shared_wait = Arc::clone(shared);
    let waker_wait = Arc::clone(waker);
    thread::spawn(move || {
        let wait_result = child.wait();
        if let Ok(mut timing) = handle_wait.timing.lock() {
            timing.mark_finished();
        }
        if let Some(join) = out_reader {
            let _ = join.join();
        }
        if let Some(join) = err_reader {
            let _ = join.join();
        }
        if let Ok(mut stdin_guard) = handle_wait.stdin.lock() {
            *stdin_guard = None;
        }
        if handle_wait.stopped_by_user.load(Ordering::SeqCst) {
            if let Ok(mut st) = handle_wait.state.lock() {
                *st = RunState::StoppedByUser;
            }
            push_event(
                &shared_wait,
                &waker_wait,
                RuntimeEvent::StateChanged {
                    instance_id,
                    state: RunState::StoppedByUser,
                },
            );
            return;
        }
        let final_state = match wait_result {
            Ok(status) => {
                let code = status.code().unwrap_or(-1);
                if let Ok(mut out) = handle_wait.output.lock() {
                    out.push_line(
                        StreamKind::System,
                        format!("Processo finalizado com código {code}."),
                    );
                }
                RunState::Exited { code }
            }
            Err(error) => RunState::Failed {
                reason: format!("Erro ao aguardar término do processo Java: {error}."),
            },
        };
        if let Ok(mut st) = handle_wait.state.lock() {
            *st = final_state.clone();
        }
        push_event(
            &shared_wait,
            &waker_wait,
            RuntimeEvent::StateChanged {
                instance_id,
                state: final_state,
            },
        );
    });
}

fn read_stream_chunks<R: Read>(
    mut reader: R,
    stream: StreamKind,
    instance_id: RunInstanceId,
    handle: &Arc<RunningInstanceHandle>,
    shared: &Arc<Mutex<SharedState>>,
    waker: &WakeCallback,
) {
    let mut buf = [0u8; 4096];
    let mut pending: Vec<u8> = Vec::with_capacity(4096);

    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                if !pending.is_empty() {
                    let flushed = String::from_utf8_lossy(&pending);
                    if let Ok(mut out) = handle.output.lock() {
                        out.push_chunk(stream, &flushed);
                    }
                    push_event(shared, waker, RuntimeEvent::OutputUpdated { instance_id });
                }
                break;
            }
            Ok(n) => {
                pending.extend_from_slice(&buf[..n]);
                let decoded = decode_utf8_prefix(&mut pending);
                if !decoded.is_empty() {
                    if let Ok(mut out) = handle.output.lock() {
                        out.push_chunk(stream, &decoded);
                    }
                    push_event(shared, waker, RuntimeEvent::OutputUpdated { instance_id });
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn decode_utf8_prefix(pending: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(valid) => {
                out.push_str(valid);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid_len = error.valid_up_to();
                if valid_len > 0 {
                    if let Ok(valid_prefix) = std::str::from_utf8(&pending[..valid_len]) {
                        out.push_str(valid_prefix);
                    }
                    pending.drain(..valid_len);
                }
                if let Some(invalid_len) = error.error_len() {
                    out.push('\u{FFFD}');
                    pending.drain(..invalid_len);
                } else {
                    // Incomplete multi-byte UTF-8 sequence at the end of the chunk (1..=3 bytes).
                    break;
                }
            }
        }
    }
    out
}

fn resolve_project_key(active_doc: &Document, projects: &[FileNode]) -> ProjectKey {
    if let Some(doc_path) = &active_doc.path {
        let safe_doc = jvm_safe_path(doc_path);
        for project in projects {
            let safe_root = jvm_safe_path(&project.path);
            if safe_doc.starts_with(&safe_root) {
                return ProjectKey::Directory(safe_root);
            }
        }
        if let Some(parent) = safe_doc.parent() {
            return ProjectKey::Directory(parent.to_path_buf());
        }
    }
    if active_doc.path.is_none() {
        return ProjectKey::InMemorySample;
    }
    if let Some(first_project) = projects.first() {
        return ProjectKey::Directory(jvm_safe_path(&first_project.path));
    }
    ProjectKey::InMemorySample
}

fn doc_belongs_to_project(doc: &Document, project_key: &ProjectKey) -> bool {
    match (project_key, &doc.path) {
        (ProjectKey::InMemorySample, None) => true,
        (ProjectKey::Directory(root), Some(path)) => {
            jvm_safe_path(path).starts_with(jvm_safe_path(root))
        }
        _ => false,
    }
}

fn detect_maven_module(root: &Path, active_doc_path: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let safe_root = jvm_safe_path(root);
    if let Some(doc_path) = active_doc_path {
        let safe_doc = jvm_safe_path(doc_path);
        let mut cursor = safe_doc.parent();
        while let Some(dir) = cursor {
            if !dir.starts_with(&safe_root) && !same_file_path(dir, &safe_root) {
                break;
            }
            if dir.join("pom.xml").is_file() {
                let workspace_root = if safe_root.join("pom.xml").is_file() {
                    safe_root
                } else {
                    dir.to_path_buf()
                };
                return Some((workspace_root, dir.to_path_buf()));
            }
            if same_file_path(dir, &safe_root) {
                break;
            }
            cursor = dir.parent();
        }
    }
    if safe_root.join("pom.xml").is_file() {
        return Some((safe_root.clone(), safe_root));
    }
    None
}

fn infer_source_root_from_package(file_path: &Path, source_text: &str) -> Option<PathBuf> {
    let mut dir = file_path.parent()?.to_path_buf();
    if let Some(pkg) = parse_package_name(source_text) {
        let segments: Vec<&str> = pkg.split('.').collect();
        for seg in segments.iter().rev() {
            let folder_name = dir.file_name()?.to_string_lossy();
            if !folder_name.eq_ignore_ascii_case(seg) {
                return None;
            }
            dir = dir.parent()?.to_path_buf();
        }
        return Some(jvm_safe_path(&dir));
    }
    None
}

fn find_standard_java_root_ancestor(root: &Path, file_path: &Path) -> Option<PathBuf> {
    let safe_root = jvm_safe_path(root);
    let safe_file = jvm_safe_path(file_path);
    let mut cursor = safe_file.parent();
    while let Some(dir) = cursor {
        if !dir.starts_with(&safe_root) && !same_file_path(dir, &safe_root) {
            break;
        }
        let parts: Vec<String> = dir
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
                _ => None,
            })
            .collect();
        let len = parts.len();
        if len >= 3
            && parts[len - 3] == "src"
            && matches!(parts[len - 2].as_str(), "main" | "test")
            && parts[len - 1] == "java"
        {
            return Some(jvm_safe_path(dir));
        }
        if same_file_path(dir, &safe_root) {
            break;
        }
        cursor = dir.parent();
    }
    None
}

fn detect_source_roots(root: &Path, active_doc: &Document) -> Vec<PathBuf> {
    fn push_unique(roots: &mut Vec<PathBuf>, cand: PathBuf) {
        if cand.is_dir() && !roots.iter().any(|r| same_file_path(r, &cand)) {
            roots.push(cand);
        }
    }

    let safe_root = jvm_safe_path(root);
    let mut roots: Vec<PathBuf> = Vec::new();

    if let Some(doc_path) = &active_doc.path
        && active_doc.language() == "java"
    {
        if let Some(std_root) = find_standard_java_root_ancestor(&safe_root, doc_path) {
            push_unique(&mut roots, std_root);
        } else if let Some(pkg_root) = infer_source_root_from_package(doc_path, &active_doc.text)
            && (pkg_root.starts_with(&safe_root) || same_file_path(&pkg_root, &safe_root))
        {
            push_unique(&mut roots, pkg_root);
        }
    }

    let std_main = safe_root.join("src").join("main").join("java");
    if std_main.is_dir() {
        push_unique(&mut roots, std_main);
    } else if roots.is_empty() {
        let std_src = safe_root.join("src");
        if std_src.is_dir() {
            push_unique(&mut roots, std_src);
        }
    }

    if roots.is_empty() {
        push_unique(&mut roots, safe_root);
    }
    roots
}

fn collect_project_sources(
    project_key: &ProjectKey,
    build_mode: &BuildMode,
    all_docs: &[Document],
) -> Result<Vec<SourceInput>, String> {
    match project_key {
        ProjectKey::InMemorySample => {
            let mut out = Vec::new();
            for doc in all_docs {
                if doc.path.is_none() && doc.language() == "java" {
                    out.push(SourceInput {
                        path: None,
                        name: doc.name.clone(),
                        text: doc.text.clone(),
                    });
                }
            }
            Ok(out)
        }
        ProjectKey::Directory(root) => {
            let scan_roots: Vec<PathBuf> = match build_mode {
                BuildMode::BaseJavac { source_roots, .. }
                | BuildMode::Maven { source_roots, .. }
                    if !source_roots.is_empty() =>
                {
                    source_roots.clone()
                }
                _ => vec![root.clone()],
            };

            let mut disk_java_files = Vec::new();
            for scan_root in &scan_roots {
                let is_project_root = same_file_path(scan_root, root);
                collect_java_files_recursive_scoped(
                    scan_root,
                    0,
                    is_project_root,
                    &mut disk_java_files,
                )?;
            }

            let mut out = Vec::new();
            for path in disk_java_files {
                if out
                    .iter()
                    .any(|s: &SourceInput| s.path.as_ref().is_some_and(|p| same_file_path(p, &path)))
                {
                    continue;
                }
                if let Some(open_doc) = all_docs
                    .iter()
                    .find(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, &path)))
                {
                    out.push(SourceInput {
                        path: Some(jvm_safe_path(&path)),
                        name: open_doc.name.clone(),
                        text: open_doc.text.clone(),
                    });
                    continue;
                }
                let metadata = fs::metadata(&path).map_err(|error| {
                    format!(
                        "Não foi possível consultar o código-fonte {}: {error}.",
                        path.display()
                    )
                })?;
                if metadata.len() > MAX_FILE_BYTES {
                    return Err(format!(
                        "O arquivo {} excede o limite de 2 MiB permitido para compilação.",
                        path.display()
                    ));
                }
                let text = fs::read_to_string(&path).map_err(|error| {
                    format!(
                        "Não foi possível ler o código-fonte {}: {error}.",
                        path.display()
                    )
                })?;
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                out.push(SourceInput {
                    path: Some(jvm_safe_path(&path)),
                    name,
                    text,
                });
            }
            for doc in all_docs {
                if let Some(doc_path) = &doc.path
                    && doc.language() == "java"
                    && scan_roots
                        .iter()
                        .any(|sr| jvm_safe_path(doc_path).starts_with(jvm_safe_path(sr)))
                    && !out
                        .iter()
                        .any(|s| s.path.as_ref().is_some_and(|p| same_file_path(p, doc_path)))
                {
                    out.push(SourceInput {
                        path: Some(jvm_safe_path(doc_path)),
                        name: doc.name.clone(),
                        text: doc.text.clone(),
                    });
                }
            }
            Ok(out)
        }
    }
}

fn is_symlink_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn collect_java_files_recursive(
    dir: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    collect_java_files_recursive_scoped(dir, depth, true, out)
}

fn collect_java_files_recursive_scoped(
    dir: &Path,
    depth: usize,
    skip_non_source_top_dirs: bool,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth > MAX_TREE_DEPTH || out.len() >= MAX_TREE_NODES {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|error| {
        format!(
            "Não foi possível listar o diretório do projeto {}: {error}.",
            dir.display()
        )
    })?;
    for entry in entries.flatten() {
        if out.len() >= MAX_TREE_NODES {
            break;
        }
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        let lower = name_str.to_ascii_lowercase();
        if name_str.starts_with('.') || matches!(lower.as_str(), "target" | "node_modules") {
            continue;
        }
        if skip_non_source_top_dirs
            && depth == 0
            && matches!(
                lower.as_str(),
                "build"
                    | "out"
                    | "dist"
                    | "docs"
                    | "doc"
                    | "examples"
                    | "example"
                    | "fixtures"
                    | "fixture"
                    | "scripts"
                    | "script"
                    | "vendor"
                    | "venv"
                    | "bin"
                    | "obj"
            )
        {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_symlink_or_reparse(&metadata) {
            continue;
        }
        if metadata.is_dir() {
            collect_java_files_recursive_scoped(&path, depth + 1, false, out)?;
        } else if metadata.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("java"))
        {
            out.push(jvm_safe_path(&path));
        }
    }
    Ok(())
}

fn resolve_main_class(
    sources: &[StagedSource],
    main_source_hint: Option<&str>,
) -> Result<String, String> {
    if let Some(hint) = main_source_hint
        && let Some(src) = sources.iter().find(|s| s.name.eq_ignore_ascii_case(hint))
        && has_main_method(&src.text)
    {
        return Ok(qualified_class_name(&src.name, &src.text));
    }
    for src in sources {
        if has_main_method(&src.text) {
            return Ok(qualified_class_name(&src.name, &src.text));
        }
    }
    Err("Nenhum método 'public static void main(String[] args)' foi encontrado nos arquivos Java do projeto.".to_owned())
}

fn qualified_class_name(file_name: &str, text: &str) -> String {
    let simple = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Main");
    if let Some(pkg) = parse_package_name(text) {
        format!("{pkg}.{simple}")
    } else {
        simple.to_owned()
    }
}

fn strip_comments_and_strings(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '/' {
            if let Some(&'/') = chars.peek() {
                chars.next();
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            } else if let Some(&'*') = chars.peek() {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\n' {
                        out.push('\n');
                    } else if c == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
        } else if ch == '"' || ch == '\'' {
            let quote = ch;
            out.push(' ');
            while let Some(c) = chars.next() {
                if c == '\\' {
                    chars.next();
                } else if c == quote {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn is_valid_java_identifier(segment: &str) -> bool {
    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn parse_package_name(source: &str) -> Option<String> {
    let stripped = strip_comments_and_strings(source);
    for line in stripped.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("package ")
            && let Some(semi) = rest.find(';')
        {
            let pkg: String = rest[..semi]
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if !pkg.is_empty() && pkg.split('.').all(is_valid_java_identifier) {
                return Some(pkg);
            }
        }
    }
    None
}

fn has_main_method(source: &str) -> bool {
    let stripped = strip_comments_and_strings(source);
    let normalized = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    normalized.contains("static void main(String[]")
        || normalized.contains("static void main(String...")
        || normalized.contains("static void main(String []")
        || normalized.contains("void main()")
}

pub fn parse_javac_diagnostics(stderr: &str) -> Vec<CompileDiagnostic> {
    let mut diagnostics = Vec::new();
    for line in stderr.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(diag) = try_parse_javac_line(trimmed) {
            diagnostics.push(diag);
        }
    }
    if diagnostics.is_empty() && !stderr.trim().is_empty() {
        diagnostics.push(CompileDiagnostic {
            file: None,
            line: None,
            column: None,
            message: stderr
                .lines()
                .next()
                .unwrap_or("Erro de compilação")
                .trim()
                .to_owned(),
        });
    }
    diagnostics
}

fn try_parse_javac_line(line: &str) -> Option<CompileDiagnostic> {
    let cleaned = line
        .trim()
        .strip_prefix("[ERROR]")
        .or_else(|| line.trim().strip_prefix("[WARNING]"))
        .unwrap_or(line.trim())
        .trim();
    let java_idx = cleaned.to_ascii_lowercase().find(".java:")?;
    let mut file_part = &cleaned[..java_idx + 5];
    // Maven no Windows costuma prefixar o caminho absoluto com '/' (ex.: /C:/proj/Main.java)
    if file_part.starts_with('/') && file_part.as_bytes().get(2) == Some(&b':') {
        file_part = &file_part[1..];
    }
    let after_file = &cleaned[java_idx + 6..];

    // Formato Maven: /C:/.../Main.java:[12,24] mensagem
    if let Some(bracket_rest) = after_file.strip_prefix('[')
        && let Some((coords, msg_part)) = bracket_rest.split_once(']')
    {
        let (line_num, col_num) = if let Some((l, c)) = coords.split_once(',') {
            (l.trim().parse::<usize>().ok()?, c.trim().parse::<usize>().ok())
        } else {
            (coords.trim().parse::<usize>().ok()?, None)
        };
        let message = msg_part
            .trim()
            .strip_prefix("error:")
            .or_else(|| msg_part.trim().strip_prefix("erro:"))
            .unwrap_or(msg_part.trim())
            .trim()
            .to_owned();
        return Some(CompileDiagnostic {
            file: Some(jvm_safe_path(Path::new(file_part))),
            line: Some(line_num),
            column: col_num,
            message,
        });
    }

    // Formato javac padrão: C:\...\Main.java:12: error: mensagem
    let (line_str, rest) = after_file.split_once(':')?;
    let line_num = line_str.trim().parse::<usize>().ok()?;
    let message = rest
        .trim()
        .strip_prefix("error:")
        .or_else(|| rest.trim().strip_prefix("erro:"))
        .unwrap_or(rest)
        .trim()
        .to_owned();
    Some(CompileDiagnostic {
        file: Some(jvm_safe_path(Path::new(file_part))),
        line: Some(line_num),
        column: None,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::read_project_tree;
    use std::time::{Duration, Instant};

    fn test_root(label: &str) -> PathBuf {
        let seq = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::current_dir()
            .unwrap()
            .join("target/runtime-tests")
            .join(format!("{label}-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        jvm_safe_path(&dir)
    }

    fn wait_until<F>(timeout: Duration, mut condition: F) -> bool
    where
        F: FnMut() -> bool,
    {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(25));
        }
        condition()
    }

    #[test]
    fn jvm_safe_path_strips_windows_verbatim_prefix() {
        let verbatim = Path::new(r"\\?\C:\Users\vixus\Desktop\Main.java");
        assert_eq!(
            jvm_safe_path(verbatim),
            PathBuf::from(r"C:\Users\vixus\Desktop\Main.java")
        );
        let unc = Path::new(r"\\?\UNC\server\share\Main.java");
        assert_eq!(
            jvm_safe_path(unc),
            PathBuf::from(r"\\server\share\Main.java")
        );
    }

    #[test]
    fn invalid_jdk_home_returns_clear_actionable_error() {
        let missing = test_root("invalid-jdk").join("absent-jdk");
        let err = validate_jdk_home(&missing).unwrap_err();
        assert!(err.contains("JDK 21"));
    }

    #[test]
    fn parse_package_name_rejects_path_traversal_and_invalid_segments() {
        assert_eq!(
            parse_package_name("package dev.blackhole.orbit;\npublic class Main {}"),
            Some("dev.blackhole.orbit".to_owned())
        );
        assert_eq!(parse_package_name("package .evil;\nclass Main {}"), None);
        assert_eq!(parse_package_name("package ..evil;\nclass Main {}"), None);
        assert_eq!(
            parse_package_name(r"package C:\evil.dir;\nclass Main {}"),
            None
        );
        assert_eq!(parse_package_name("package dev/evil;\nclass Main {}"), None);
    }

    #[test]
    fn ca_core_04_and_07_in_memory_orbit_demo_utf8_prompt_without_newline_and_stdin() {
        let coord = ExecutionCoordinator::new(Arc::new(|| {}));
        assert!(coord.jdk_status().is_ok());

        let docs = vec![
            Document::sample(
                1,
                "Main.java",
                r#"package dev.blackhole.orbit;
import java.util.Scanner;
public class Main {
    public static void main(String[] args) {
        var scanner = new Scanner(System.in);
        var greeter = new Greeter("Black Hole");
        System.out.println(greeter.welcome());
        System.out.print("Como você se chama? ");
        String name = scanner.nextLine();
        System.out.printf("Bem-vindo à sua órbita, %s!%n", name);
        System.err.println("Diagnóstico UTF-8: ação concluída");
    }
}"#,
            ),
            Document::sample(
                2,
                "Greeter.java",
                r#"package dev.blackhole.orbit;
public record Greeter(String workspace) {
    public String welcome() {
        return "Sua próxima ideia começa em " + workspace + ".";
    }
}"#,
            ),
        ];

        let plan = coord.plan_run(&docs[0], &docs, &[]).unwrap();
        let instance_id = coord.start_build_and_run(plan);

        // Prompt without '\n' must appear before sending stdin!
        let saw_prompt = wait_until(Duration::from_secs(15), || {
            coord
                .instance_output(instance_id)
                .is_some_and(|out| out.combined_text().contains("Como você se chama? "))
        });
        assert!(
            saw_prompt,
            "Output so far: {:?}",
            coord
                .instance_output(instance_id)
                .map(|o| o.combined_text())
        );

        coord
            .send_stdin_line(instance_id, "João Conceição")
            .unwrap();

        let finished = wait_until(Duration::from_secs(10), || {
            matches!(
                coord.instance_state(instance_id),
                Some(RunState::Exited { code: 0 })
            )
        });
        assert!(finished, "State: {:?}", coord.instance_state(instance_id));

        let text = coord.instance_output(instance_id).unwrap().combined_text();
        assert!(text.contains("Sua próxima ideia começa em Black Hole."));
        assert!(text.contains("Bem-vindo à sua órbita, João Conceição!"));
        assert!(text.contains("Diagnóstico UTF-8: ação concluída"));
    }

    #[test]
    fn ca_core_05_and_06_compile_error_preserves_previous_snapshot_and_hides_class_files() {
        let root = test_root("proj-v1-v2");
        let main_path = root.join("Main.java");
        fs::write(
            &main_path,
            r#"public class Main {
    public static void main(String[] args) {
        System.out.println("SNAPSHOT_V1_OK");
    }
}"#,
        )
        .unwrap();

        let tree = read_project_tree(&root).unwrap();
        let doc_v1 = Document::open(1, &main_path).unwrap();
        let coord = ExecutionCoordinator::new(Arc::new(|| {}));

        let plan_v1 = coord
            .plan_run(
                &doc_v1,
                std::slice::from_ref(&doc_v1),
                std::slice::from_ref(&tree),
            )
            .unwrap();
        let inst_v1 = coord.start_build_and_run(plan_v1);
        assert!(wait_until(Duration::from_secs(15), || {
            matches!(
                coord.instance_state(inst_v1),
                Some(RunState::Exited { code: 0 })
            )
        }));
        assert!(
            coord
                .instance_output(inst_v1)
                .unwrap()
                .combined_text()
                .contains("SNAPSHOT_V1_OK")
        );

        // Verify no .class or .black-hole appears in explorer tree
        let refreshed_tree = read_project_tree(&root).unwrap();
        assert_eq!(refreshed_tree.children.len(), 1);
        assert_eq!(refreshed_tree.children[0].name, "Main.java");

        let snap_v1 = coord
            .last_valid_snapshot(&ProjectKey::Directory(jvm_safe_path(&root)))
            .expect("snapshot V1 should be recorded");

        // Now break compilation in V2 on disk
        fs::write(&main_path, "public class Main { ERRO_DE_SINTAXE }").unwrap();
        let doc_v2 = Document::open(1, &main_path).unwrap();
        let plan_v2 = coord
            .plan_run(
                &doc_v2,
                std::slice::from_ref(&doc_v2),
                std::slice::from_ref(&tree),
            )
            .unwrap();
        let inst_v2 = coord.start_build_and_run(plan_v2);
        assert!(wait_until(Duration::from_secs(15), || {
            matches!(coord.instance_state(inst_v2), Some(RunState::Failed { .. }))
        }));

        let events = coord.poll_events();
        assert!(events.iter().any(|ev| matches!(
            ev,
            RuntimeEvent::BuildFailed {
                diagnostics,
                preserved_snapshot: Some(s),
                ..
            } if !diagnostics.is_empty() && s.id == snap_v1.id
        )));

        // Explicitly run preserved V1 snapshot (INV-04 option "Última compilação válida")
        let inst_fallback = coord.start_snapshot_run(snap_v1.id).unwrap();
        assert!(wait_until(Duration::from_secs(10), || {
            matches!(
                coord.instance_state(inst_fallback),
                Some(RunState::Exited { code: 0 })
            )
        }));
        assert!(
            coord
                .instance_output(inst_fallback)
                .unwrap()
                .combined_text()
                .contains("SNAPSHOT_V1_OK")
        );
    }

    #[test]
    fn ca_core_08_concurrent_instances_lazy_classloading_and_isolated_stop() {
        let root = test_root("coexistence");
        let main_path = root.join("Main.java");
        let helper_path = root.join("LazyHelper.java");

        fs::write(
            &main_path,
            r#"import java.util.Scanner;
public class Main {
    public static void main(String[] args) throws Exception {
        System.out.print("READY_WAIT ");
        Scanner sc = new Scanner(System.in);
        String cmd = sc.nextLine();
        Class<?> c = Class.forName("LazyHelper");
        System.out.println("LOADED=" + c.getMethod("tag").invoke(null) + ":" + cmd);
    }
}"#,
        )
        .unwrap();
        fs::write(
            &helper_path,
            r#"public class LazyHelper {
    public static String tag() { return "VERSION_A"; }
}"#,
        )
        .unwrap();

        let tree = read_project_tree(&root).unwrap();
        let doc_main = Document::open(1, &main_path).unwrap();
        let coord = ExecutionCoordinator::new(Arc::new(|| {}));

        // Start Instance A (VERSION_A)
        let plan_a = coord
            .plan_run(
                &doc_main,
                std::slice::from_ref(&doc_main),
                std::slice::from_ref(&tree),
            )
            .unwrap();
        let inst_a = coord.start_build_and_run(plan_a);
        assert!(wait_until(Duration::from_secs(15), || {
            coord
                .instance_output(inst_a)
                .is_some_and(|o| o.combined_text().contains("READY_WAIT "))
        }));

        // Modify LazyHelper on disk to VERSION_B and start Instance B while A is still waiting on stdin!
        fs::write(
            &helper_path,
            r#"public class LazyHelper {
    public static String tag() { return "VERSION_B"; }
}"#,
        )
        .unwrap();
        let plan_b = coord
            .plan_run(
                &doc_main,
                std::slice::from_ref(&doc_main),
                std::slice::from_ref(&tree),
            )
            .unwrap();
        let inst_b = coord.start_build_and_run(plan_b);
        assert!(wait_until(Duration::from_secs(15), || {
            coord
                .instance_output(inst_b)
                .is_some_and(|o| o.combined_text().contains("READY_WAIT "))
        }));

        // Stop Instance B explicitly; Instance A must remain alive and load VERSION_A via Class.forName!
        coord.stop_instance(inst_b);
        assert!(wait_until(Duration::from_secs(5), || {
            matches!(coord.instance_state(inst_b), Some(RunState::StoppedByUser))
        }));

        coord.send_stdin_line(inst_a, "GO_A").unwrap();
        assert!(wait_until(Duration::from_secs(10), || {
            matches!(
                coord.instance_state(inst_a),
                Some(RunState::Exited { code: 0 })
            )
        }));
        let out_a = coord.instance_output(inst_a).unwrap().combined_text();
        assert!(out_a.contains("LOADED=VERSION_A:GO_A"), "Output A: {out_a}");
    }

    #[test]
    fn stdin_wait_pauses_program_timer_and_retracts_on_finish() {
        let coord = ExecutionCoordinator::new(Arc::new(|| {}));
        let docs = vec![Document::sample(
            1,
            "Main.java",
            r#"import java.util.Scanner;
public class Main {
    public static void main(String[] args) {
        Scanner sc = new Scanner(System.in);
        System.out.print("INPUT_PROMPT ");
        String v = sc.nextLine();
        System.out.println("GOT=" + v);
    }
}"#,
        )];

        let plan = coord.plan_run(&docs[0], &docs, &[]).unwrap();
        let inst_id = coord.start_build_and_run(plan);

        let waiting = wait_until(Duration::from_secs(15), || {
            coord
                .instance_timing(inst_id)
                .is_some_and(|t| t.waiting_for_input)
        });
        assert!(waiting, "instance should report waiting_for_input while blocked on Scanner.nextLine()");

        let t_before = coord.instance_timing(inst_id).unwrap();
        thread::sleep(Duration::from_millis(350));
        let t_during = coord.instance_timing(inst_id).unwrap();

        assert!(t_during.waiting_for_input);
        assert!(
            t_during.real_elapsed >= t_before.real_elapsed + Duration::from_millis(250),
            "real_elapsed should advance while waiting for input: before={:?}, during={:?}",
            t_before.real_elapsed,
            t_during.real_elapsed
        );
        assert!(
            t_during.program_elapsed <= t_before.program_elapsed + Duration::from_millis(40),
            "program_elapsed should pause while waiting for input: before={:?}, during={:?}",
            t_before.program_elapsed,
            t_during.program_elapsed
        );

        coord.send_stdin_line(inst_id, "ok").unwrap();
        let finished = wait_until(Duration::from_secs(10), || {
            matches!(
                coord.instance_state(inst_id),
                Some(RunState::Exited { code: 0 })
            )
        });
        assert!(finished);

        let t_final = coord.instance_timing(inst_id).unwrap();
        assert!(t_final.finished);
        assert!(!t_final.waiting_for_input, "waiting_for_input must be false after exit");
        assert!(
            t_final.real_elapsed > t_final.program_elapsed + Duration::from_millis(200),
            "final real_elapsed should exceed program_elapsed by at least the input wait duration: {:?}",
            t_final
        );
    }

    #[test]
    fn collect_java_files_ignores_dot_folders_like_github() {
        let root = std::env::current_dir()
            .unwrap()
            .join("target/runtime-dot-tests")
            .join(format!("{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        fs::create_dir_all(root.join(".github/skills/java-example")).unwrap();
        fs::create_dir_all(root.join(".vscode")).unwrap();
        fs::write(
            root.join("src/main/java/demo/App.java"),
            "package demo; public class App {}",
        )
        .unwrap();
        fs::write(
            root.join(".github/skills/java-example/BrokenSkill.java"),
            "invalid java syntax {{{",
        )
        .unwrap();
        fs::write(root.join(".vscode/Temp.java"), "class Temp {}").unwrap();

        let mut out = Vec::new();
        collect_java_files_recursive(&root, 0, &mut out).unwrap();
        assert_eq!(out.len(), 1);
        assert!(out[0].ends_with("App.java"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn base_engine_ignores_other_folders_and_unrelated_broken_java_via_sourcepath() {
        let root = test_root("base-engine-focused");
        fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        fs::create_dir_all(root.join("docs/samples")).unwrap();
        fs::create_dir_all(root.join("examples")).unwrap();
        fs::create_dir_all(root.join(".github/skills")).unwrap();

        let app_path = root.join("src/main/java/demo/App.java");
        fs::write(
            &app_path,
            r#"package demo;
public class App {
    public static void main(String[] args) {
        System.out.println("BASE_ENGINE_OK:" + Helper.msg());
    }
}"#,
        )
        .unwrap();
        fs::write(
            root.join("src/main/java/demo/Helper.java"),
            r#"package demo;
public class Helper {
    public static String msg() { return "FOCUSED"; }
}"#,
        )
        .unwrap();
        // Arquivo quebrado na mesma source root mas NÃO referenciado por App.java
        fs::write(
            root.join("src/main/java/demo/BrokenUnrelated.java"),
            "package demo; public class BrokenUnrelated { SINTAXE_INVALIDA !!! }",
        )
        .unwrap();
        // Arquivos quebrados em pastas externas
        fs::write(root.join("docs/samples/Bad.java"), "INVALID {{{").unwrap();
        fs::write(root.join("examples/BadExample.java"), "INVALID {{{").unwrap();
        fs::write(root.join(".github/skills/Skill.java"), "INVALID {{{").unwrap();

        let tree = read_project_tree(&root).unwrap();
        let doc = Document::open(1, &app_path).unwrap();
        let coord = ExecutionCoordinator::new(Arc::new(|| {}));
        let plan = coord
            .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
            .unwrap();
        assert!(matches!(plan.build_mode, BuildMode::BaseJavac { .. }));

        let inst = coord.start_build_and_run(plan);
        assert!(wait_until(Duration::from_secs(15), || {
            matches!(coord.instance_state(inst), Some(RunState::Exited { code: 0 }))
        }));
        let out = coord.instance_output(inst).unwrap().combined_text();
        assert!(out.contains("BASE_ENGINE_OK:FOCUSED"), "Output: {out}");
    }

    #[test]
    fn maven_pom_triggers_official_maven_build_and_runs_class() {
        let root = test_root("maven-official");
        fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(
            root.join("pom.xml"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
    <modelVersion>4.0.0</modelVersion>
    <groupId>local.test</groupId>
    <artifactId>maven-official-test</artifactId>
    <version>1.0.0</version>
    <properties>
        <maven.compiler.release>21</maven.compiler.release>
        <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
    </properties>
</project>"#,
        )
        .unwrap();
        let app_path = root.join("src/main/java/demo/MavenApp.java");
        fs::write(
            &app_path,
            r#"package demo;
public class MavenApp {
    public static void main(String[] args) {
        System.out.println("MAVEN_OFFICIAL_OK");
    }
}"#,
        )
        .unwrap();
        // Arquivo quebrado fora do escopo Maven
        fs::write(root.join("docs/Broken.java"), "INVALID {{{").unwrap();

        let tree = read_project_tree(&root).unwrap();
        let doc = Document::open(1, &app_path).unwrap();
        let coord = ExecutionCoordinator::new(Arc::new(|| {}));
        let plan = coord
            .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
            .unwrap();
        assert!(matches!(plan.build_mode, BuildMode::Maven { .. }));

        let inst = coord.start_build_and_run(plan);
        assert!(wait_until(Duration::from_secs(30), || {
            matches!(
                coord.instance_state(inst),
                Some(RunState::Exited { code: 0 })
            )
        }));
        let out = coord.instance_output(inst).unwrap().combined_text();
        assert!(out.contains("MAVEN_OFFICIAL_OK"), "Output: {out}");
    }

    #[test]
    fn parse_maven_compiler_error_format() {
        let stderr = "[ERROR] /C:/proj/src/main/java/Main.java:[12,24] ';' expected\n";
        let diags = parse_javac_diagnostics(stderr);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].line, Some(12));
        assert_eq!(diags[0].column, Some(24));
        assert_eq!(diags[0].message, "';' expected");
        assert!(
            diags[0]
                .file
                .as_ref()
                .unwrap()
                .to_string_lossy()
                .ends_with("Main.java")
        );
    }

    #[test]
    fn base_engine_reuses_snapshot_instantly_and_compiles_incrementally_on_single_edit() {
        let root = test_root("incremental-cache");
        fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        let main_path = root.join("src/main/java/demo/Main.java");
        let helper_path = root.join("src/main/java/demo/Helper.java");
        fs::write(
            &main_path,
            r#"package demo;
public class Main {
    public static void main(String[] args) {
        System.out.println("VAL=" + Helper.value());
    }
}"#,
        )
        .unwrap();
        fs::write(
            &helper_path,
            r#"package demo;
public class Helper {
    public static String value() { return "V1"; }
}"#,
        )
        .unwrap();

        let tree = read_project_tree(&root).unwrap();
        let doc = Document::open(1, &main_path).unwrap();
        let coord = ExecutionCoordinator::new(Arc::new(|| {}));

        // 1ª execução: build completo
        let plan1 = coord
            .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
            .unwrap();
        let inst1 = coord.start_build_and_run(plan1);
        assert!(wait_until(Duration::from_secs(15), || {
            matches!(coord.instance_state(inst1), Some(RunState::Exited { code: 0 }))
        }));
        let out1 = coord.instance_output(inst1).unwrap().combined_text();
        assert!(out1.contains("VAL=V1"), "Out1: {out1}");

        // 2ª execução sem alterações: cache instantâneo (0ms de javac)
        let plan2 = coord
            .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
            .unwrap();
        let inst2 = coord.start_build_and_run(plan2);
        assert!(wait_until(Duration::from_secs(10), || {
            matches!(coord.instance_state(inst2), Some(RunState::Exited { code: 0 }))
        }));
        let out2 = coord.instance_output(inst2).unwrap().combined_text();
        assert!(out2.contains("Cache válido"), "Out2: {out2}");
        assert!(out2.contains("VAL=V1"), "Out2: {out2}");

        // 3ª execução alterando apenas Helper.java: compilação incremental (1 de 2)
        fs::write(
            &helper_path,
            r#"package demo;
public class Helper {
    public static String value() { return "V2"; }
}"#,
        )
        .unwrap();
        let plan3 = coord
            .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
            .unwrap();
        let inst3 = coord.start_build_and_run(plan3);
        assert!(wait_until(Duration::from_secs(15), || {
            matches!(coord.instance_state(inst3), Some(RunState::Exited { code: 0 }))
        }));
        let out3 = coord.instance_output(inst3).unwrap().combined_text();
        assert!(out3.contains("Compilação incremental: 1 de 2"), "Out3: {out3}");
        assert!(out3.contains("VAL=V2"), "Out3: {out3}");
    }
}

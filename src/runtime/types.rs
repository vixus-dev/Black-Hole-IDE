use std::path::PathBuf;
use std::sync::Arc;

pub const DEFAULT_WINDOWS_JDK_HOME: &str = r"C:\Program Files\Java\jdk-21.0.10";
pub const MAX_OUTPUT_LINES: usize = 5_000;
pub const MAX_OUTPUT_BYTES: usize = 512 * 1024;

pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;
pub type SnapshotId = u64;
pub type RunInstanceId = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JdkInfo {
    pub home: PathBuf,
    pub version: String,
    pub major_version: u16,
    pub vendor: Option<String>,
    pub java_bin: PathBuf,
    pub javac_bin: PathBuf,
}

impl JdkInfo {
    #[allow(dead_code)]
    pub fn version_spec(&self) -> Option<crate::projects::JavaVersionSpec> {
        crate::projects::JavaVersionSpec::from_major(self.major_version)
    }

    pub fn vendor_label(&self) -> &str {
        self.vendor
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("OpenJDK")
    }

    pub fn display_major_code(&self) -> String {
        self.version_spec()
            .map(|spec| spec.display_code().to_owned())
            .unwrap_or_else(|| self.major_version.to_string())
    }

    pub fn combo_label(&self) -> String {
        format!(
            "{} · Java {}",
            self.vendor_label(),
            self.display_major_code()
        )
    }

    pub fn runtime_short_label(&self) -> String {
        format!("{} {}", self.vendor_label(), self.display_major_code())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct JdkDiscoveryResult {
    pub jdks: Vec<JdkInfo>,
    pub preferred_index: Option<usize>,
}

impl JdkDiscoveryResult {
    #[allow(dead_code)]
    pub fn preferred(&self) -> Option<&JdkInfo> {
        self.preferred_index.and_then(|idx| self.jdks.get(idx))
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified_secs: u64,
    pub modified_nanos: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceInput {
    pub path: Option<PathBuf>,
    pub name: String,
    pub text: String,
    pub from_disk: bool,
    pub disk_stamp: Option<FileStamp>,
    pub content_hash: Option<u64>,
    pub package_name: Option<String>,
    pub has_main: Option<bool>,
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
pub struct RunPreflight {
    pub project_key: ProjectKey,
    pub display_name: String,
    pub dirty_doc_ids: Vec<u64>,
    pub dirty_doc_names: Vec<String>,
    pub last_valid_snapshot: Option<SnapshotSummary>,
    pub main_source_hint: Option<String>,
    pub active_doc_path: Option<PathBuf>,
    pub open_java_docs: Vec<SourceInput>,
}

#[derive(Clone, Debug)]
pub struct RunTargetPlan {
    pub project_key: ProjectKey,
    pub display_name: String,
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
    JdkStatusUpdated {
        status: Result<JdkInfo, String>,
        is_custom: bool,
    },
    SnapshotDiscovered {
        project_key: ProjectKey,
        snapshot: SnapshotSummary,
    },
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

use super::SCHEMA_VERSION;
use super::fs_utils::{default_workspace_root, same_clean_path, validate_workspace_id};
use super::projects::normalize_project_ref_path;
use crate::documents::FileNode;
use std::path::{Path, PathBuf};

const DEFAULT_FONT_SIZE: f32 = 15.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceGlobalState {
    pub schema_version: u32,
    pub last_workspace_id: Option<String>,
    pub recent_workspace_ids: Vec<String>,
}

impl Default for WorkspaceGlobalState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            last_workspace_id: None,
            recent_workspace_ids: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClusterColorPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub bg_color: [u8; 4],
    pub accent_color: [u8; 4],
}

pub const CLUSTER_COLOR_PRESETS: &[ClusterColorPreset] = &[
    ClusterColorPreset {
        id: "nebula-cyan",
        name: "Ciano",
        bg_color: [20, 46, 58, 220],
        accent_color: [79, 209, 232, 255],
    },
    ClusterColorPreset {
        id: "cosmic-violet",
        name: "Violeta",
        bg_color: [38, 28, 64, 220],
        accent_color: [167, 139, 250, 255],
    },
    ClusterColorPreset {
        id: "solar-amber",
        name: "Âmbar",
        bg_color: [56, 42, 22, 220],
        accent_color: [245, 178, 72, 255],
    },
    ClusterColorPreset {
        id: "emerald-pulse",
        name: "Verde",
        bg_color: [20, 50, 42, 220],
        accent_color: [74, 222, 168, 255],
    },
    ClusterColorPreset {
        id: "crimson-nova",
        name: "Carmim",
        bg_color: [58, 26, 36, 220],
        accent_color: [248, 113, 133, 255],
    },
    ClusterColorPreset {
        id: "rose-quartz",
        name: "Rosa",
        bg_color: [54, 28, 52, 220],
        accent_color: [240, 132, 208, 255],
    },
    ClusterColorPreset {
        id: "white",
        name: "Branco",
        bg_color: [56, 62, 72, 220],
        accent_color: [248, 250, 252, 255],
    },
    ClusterColorPreset {
        id: "light-gray",
        name: "Cinza Claro",
        bg_color: [42, 48, 56, 220],
        accent_color: [203, 213, 225, 255],
    },
];

pub fn find_cluster_preset(id: &str) -> Option<&'static ClusterColorPreset> {
    CLUSTER_COLOR_PRESETS.iter().find(|preset| preset.id == id)
}

pub fn default_cluster_colors() -> ([u8; 4], [u8; 4]) {
    let first = &CLUSTER_COLOR_PRESETS[0];
    (first.bg_color, first.accent_color)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cluster {
    pub id: String,
    pub name: String,
    pub project_paths: Vec<PathBuf>,
    pub bg_color: [u8; 4],
    pub accent_color: [u8; 4],
    pub preset_id: Option<String>,
    /// `None` = cluster Global (importável e exportável); `Some(ws_id)` = cluster Local do workspace.
    pub local_workspace_id: Option<String>,
}

impl Cluster {
    pub fn is_local(&self) -> bool {
        self.local_workspace_id.is_some()
    }

    pub fn is_global(&self) -> bool {
        self.local_workspace_id.is_none()
    }

    pub fn can_export(&self) -> bool {
        self.is_global()
    }

    pub fn is_visible_in_workspace(&self, workspace_id: &str) -> bool {
        self.is_global() || self.local_workspace_id.as_deref() == Some(workspace_id)
    }

    pub fn is_importable_into_workspace(&self, _workspace_id: &str) -> bool {
        self.is_global()
    }

    pub fn contains_project(&self, path: &Path) -> bool {
        self.project_paths
            .iter()
            .any(|existing| same_clean_path(existing, path))
    }

    pub fn add_project_path(&mut self, path: &Path) -> bool {
        let clean = normalize_project_ref_path(path);
        if self.contains_project(&clean) {
            return false;
        }
        self.project_paths.push(clean);
        true
    }

    pub fn remove_project_path(&mut self, path: &Path) -> bool {
        let before = self.project_paths.len();
        self.project_paths
            .retain(|existing| !same_clean_path(existing, path));
        self.project_paths.len() != before
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredProject {
    pub path: PathBuf,
    pub name: String,
    pub kind_label: Option<String>,
    pub source_folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceProjectRef {
    pub id: String,
    pub path: PathBuf,
    pub label: Option<String>,
    pub jdk_home: Option<PathBuf>,
}

impl WorkspaceProjectRef {
    pub fn display_name(&self) -> String {
        if let Some(label) = self.label.as_deref().map(str::trim)
            && !label.is_empty()
        {
            return label.to_owned();
        }
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSettings {
    pub auto_save_run: bool,
    pub jdk_home: Option<PathBuf>,
    pub font_size: f32,
    pub explorer_open: bool,
    pub console_open: bool,
    pub show_sample_demo: bool,
    pub open_files: Vec<PathBuf>,
    pub active_file: Option<PathBuf>,
    pub split_layout: Option<String>,
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            auto_save_run: false,
            jdk_home: None,
            font_size: DEFAULT_FONT_SIZE,
            explorer_open: true,
            console_open: true,
            show_sample_demo: false,
            open_files: Vec::new(),
            active_file: None,
            split_layout: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub created_at_epoch_secs: u64,
    pub updated_at_epoch_secs: u64,
    pub projects: Vec<WorkspaceProjectRef>,
    pub cluster_ids: Vec<String>,
    pub settings: WorkspaceSettings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSummary {
    pub id: String,
    pub name: String,
    pub project_count: usize,
    pub cluster_count: usize,
    pub created_at_epoch_secs: u64,
    pub updated_at_epoch_secs: u64,
}

#[derive(Clone, Debug)]
pub enum MountedProject {
    Loaded {
        reference: WorkspaceProjectRef,
        root: FileNode,
    },
    Missing {
        reference: WorkspaceProjectRef,
        reason: String,
    },
}

impl MountedProject {
    pub fn reference(&self) -> &WorkspaceProjectRef {
        match self {
            Self::Loaded { reference, .. } | Self::Missing { reference, .. } => reference,
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { .. })
    }
}

#[derive(Clone, Debug)]
pub struct MountedWorkspace {
    pub workspace_id: String,
    pub workspace_name: String,
    pub projects: Vec<MountedProject>,
}

impl MountedWorkspace {
    pub fn loaded_projects(&self) -> impl Iterator<Item = (&WorkspaceProjectRef, &FileNode)> {
        self.projects.iter().filter_map(|project| match project {
            MountedProject::Loaded { reference, root } => Some((reference, root)),
            MountedProject::Missing { .. } => None,
        })
    }

    pub fn missing_projects(&self) -> impl Iterator<Item = (&WorkspaceProjectRef, &str)> {
        self.projects.iter().filter_map(|project| match project {
            MountedProject::Missing { reference, reason } => Some((reference, reason.as_str())),
            MountedProject::Loaded { .. } => None,
        })
    }

    pub fn loaded_count(&self) -> usize {
        self.projects
            .iter()
            .filter(|project| !project.is_missing())
            .count()
    }

    pub fn missing_count(&self) -> usize {
        self.projects
            .iter()
            .filter(|project| project.is_missing())
            .count()
    }
}

#[derive(Clone, Debug)]
pub struct WorkspaceStore {
    pub(super) root: PathBuf,
}

impl WorkspaceStore {
    /// Cria um armazenamento apontando para um diretório raiz explícito.
    /// Em testes, sempre use um diretório temporário isolado.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Cria o armazenamento no diretório padrão do usuário:
    /// `%LOCALAPPDATA%\.blackhole` no Windows (com fallback para `$HOME/.blackhole` ou temp dir).
    pub fn default_local() -> Self {
        Self::new(default_workspace_root())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn state_file_path(&self) -> PathBuf {
        self.root.join("state.dat")
    }

    pub fn clusters_file_path(&self) -> PathBuf {
        self.root.join("clusters.dat")
    }

    pub fn preferences_file_path(&self) -> PathBuf {
        self.root.join("preferences.dat")
    }

    pub fn workspaces_dir(&self) -> PathBuf {
        self.root.join("workspaces")
    }

    pub fn workspace_dir(&self, id: &str) -> Result<PathBuf, String> {
        validate_workspace_id(id)?;
        Ok(self.workspaces_dir().join(id))
    }

    pub fn workspace_manifest_path(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("workspace.dat"))
    }

    pub fn workspace_exports_dir(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("exports"))
    }

    pub fn workspace_libs_dir(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("libs"))
    }

    pub fn workspace_artifact_zip_path(
        &self,
        manifest: &WorkspaceManifest,
    ) -> Result<PathBuf, String> {
        let exports_dir = self.workspace_exports_dir(&manifest.id)?;
        Ok(exports_dir.join(format!("{}.zip", manifest.id)))
    }
}

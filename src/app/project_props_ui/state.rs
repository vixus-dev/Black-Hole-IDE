use crate::app::java_project_widgets::{
    ClasspathItem, detected_jdk_for_version, find_selected_detected_jdk,
};
use crate::projects::{ClasspathEntryKind, JavaVersionSpec, LoadedProjectProperties, ProjectKind};
use crate::runtime::{
    JdkDiscoveryHandle, JdkDiscoveryResult, JdkInfo, WakeCallback, discover_installed_jdks_async,
    validate_jdk_home,
};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum ProjectJdkSelectionMode {
    #[default]
    WorkspaceDefault,
    DetectedForVersion,
    Manual,
}

#[derive(Default)]
pub(in crate::app) struct ProjectPropsState {
    pub(in crate::app) open: bool,
    pub(in crate::app) project_root: PathBuf,
    pub(in crate::app) project_name: String,
    pub(in crate::app) kind: ProjectKind,
    pub(in crate::app) has_pom_xml: bool,
    pub(in crate::app) metadata_existed: bool,
    pub(in crate::app) description: String,
    pub(in crate::app) java_version: JavaVersionSpec,
    pub(in crate::app) selected_detected_jdk_home: Option<PathBuf>,
    pub(in crate::app) jdk_mode: ProjectJdkSelectionMode,
    pub(in crate::app) manual_jdk_input: String,
    manual_jdk_validated_input: String,
    pub(in crate::app) manual_jdk_status: Option<Result<JdkInfo, String>>,
    pub(in crate::app) classpath: Vec<ClasspathItem>,
    pub(in crate::app) error: Option<String>,
    jdk_discovery_handle: Option<JdkDiscoveryHandle>,
    pub(in crate::app) jdk_discovery_in_progress: bool,
    pub(in crate::app) detected_jdks: Vec<JdkInfo>,
}

impl ProjectPropsState {
    pub(in crate::app) fn open_loaded(
        &mut self,
        project_root: PathBuf,
        loaded: LoadedProjectProperties,
        workspace_project_jdk: Option<PathBuf>,
        notify: WakeCallback,
    ) {
        self.open = true;
        self.project_name = project_root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("projeto")
            .to_owned();
        self.project_root = project_root;
        self.kind = loaded.kind;
        self.has_pom_xml = loaded.has_pom_xml;
        self.metadata_existed = loaded.metadata_existed;
        self.description = loaded.metadata.description.unwrap_or_default();
        self.java_version = loaded.metadata.java_version;
        self.selected_detected_jdk_home = None;

        let effective_jdk = workspace_project_jdk.or(loaded.metadata.jdk_home);
        if let Some(jdk_path) = effective_jdk {
            self.jdk_mode = ProjectJdkSelectionMode::Manual;
            self.manual_jdk_input = jdk_path.display().to_string();
        } else {
            self.jdk_mode = ProjectJdkSelectionMode::WorkspaceDefault;
            self.manual_jdk_input.clear();
        }
        self.manual_jdk_validated_input.clear();
        self.manual_jdk_status = None;
        self.sync_manual_jdk_validation();

        self.classpath = loaded
            .metadata
            .classpath
            .into_iter()
            .map(|entry| {
                let is_dir = entry.kind == ClasspathEntryKind::Reference
                    && entry
                        .path
                        .extension()
                        .is_none_or(|ext| !ext.eq_ignore_ascii_case("jar"));
                ClasspathItem {
                    already_in_lib: entry.kind == ClasspathEntryKind::CopyToLib,
                    kind: entry.kind,
                    path: entry.path,
                    is_dir,
                }
            })
            .collect();

        self.error = None;
        self.jdk_discovery_handle = Some(discover_installed_jdks_async(Some(notify)));
        self.jdk_discovery_in_progress = true;
    }

    pub(in crate::app) fn close(&mut self) {
        self.open = false;
        self.error = None;
    }

    pub(in crate::app) fn poll_background(&mut self) {
        if let Some(handle) = self.jdk_discovery_handle.as_mut()
            && let Some(result) = handle.try_take()
        {
            self.jdk_discovery_handle = None;
            self.jdk_discovery_in_progress = false;
            self.apply_jdk_discovery(result);
        }
    }

    pub(in crate::app) fn apply_jdk_discovery(&mut self, result: JdkDiscoveryResult) {
        self.detected_jdks = result.jdks;
        if self.selected_detected_jdk_home.is_none()
            && let Some(jdk) = detected_jdk_for_version(&self.detected_jdks, self.java_version)
        {
            self.selected_detected_jdk_home = Some(jdk.home.clone());
        }
    }

    pub(in crate::app) fn selected_detected_jdk(&self) -> Option<&JdkInfo> {
        find_selected_detected_jdk(
            &self.detected_jdks,
            self.java_version,
            self.selected_detected_jdk_home.as_deref(),
        )
    }

    #[cfg(test)]
    pub(in crate::app) fn set_detected_jdks_for_test(&mut self, result: JdkDiscoveryResult) {
        self.jdk_discovery_handle = None;
        self.jdk_discovery_in_progress = false;
        self.apply_jdk_discovery(result);
    }

    pub(in crate::app) fn sync_manual_jdk_validation(&mut self) {
        let trimmed = self.manual_jdk_input.trim();
        if trimmed == self.manual_jdk_validated_input {
            return;
        }
        self.manual_jdk_validated_input = trimmed.to_owned();
        if trimmed.is_empty() {
            self.manual_jdk_status = None;
        } else {
            self.manual_jdk_status = Some(validate_jdk_home(Path::new(trimmed)));
        }
    }

    pub(in crate::app) fn manual_jdk_warning(&self) -> Option<String> {
        if self.jdk_mode != ProjectJdkSelectionMode::Manual {
            return None;
        }
        let trimmed = self.manual_jdk_input.trim();
        if trimmed.is_empty() {
            return Some("Informe uma pasta raiz de JDK ou selecione outra opção.".to_owned());
        }
        if let Some(Err(err)) = &self.manual_jdk_status {
            return Some(err.clone());
        }
        if let Some(Ok(info)) = &self.manual_jdk_status
            && info.major_version < self.java_version.major
        {
            return Some(format!(
                "O JDK manual selecionado ({}) é anterior à versão alvo {}.",
                info.version,
                self.java_version.display_label()
            ));
        }
        None
    }

    pub(in crate::app) fn resolve_jdk_home_for_save(&mut self) -> Result<Option<PathBuf>, String> {
        self.sync_manual_jdk_validation();
        match self.jdk_mode {
            ProjectJdkSelectionMode::WorkspaceDefault => Ok(None),
            ProjectJdkSelectionMode::DetectedForVersion => {
                let Some(jdk) = self.selected_detected_jdk() else {
                    return Err(format!(
                        "Nenhum JDK {} foi detectado automaticamente. Escolha 'Pasta JDK manual' ou 'Usar padrão do Workspace'.",
                        self.java_version.display_code()
                    ));
                };
                Ok(Some(jdk.home.clone()))
            }
            ProjectJdkSelectionMode::Manual => {
                if let Some(warning) = self.manual_jdk_warning() {
                    return Err(warning);
                }
                match self.manual_jdk_status.as_ref() {
                    Some(Ok(info)) => Ok(Some(info.home.clone())),
                    _ => Err("Informe uma pasta JDK válida.".to_owned()),
                }
            }
        }
    }
}

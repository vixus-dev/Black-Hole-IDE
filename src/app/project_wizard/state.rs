use crate::app::java_project_widgets::{
    ClasspathItem, detected_jdk_for_version as find_detected_jdk_for_version,
    find_selected_detected_jdk,
};
use crate::projects::{
    CreationToolsAvailability, DEFAULT_MAVEN_VERSION, JavaVersionSpec, MavenCoordinate, MavenScope,
    PlannedFile, PostCreateEvent, PostCreateJobId, PostCreateRequest, PostCreateWorker,
    ProjectCreationMode, ProjectKind, ProjectPreset, ToolProbeHandle, default_projects_base_dir,
    probe_creation_tools_async, resolve_project_root, slugify_maven_artifact_id,
};
use crate::runtime::{
    JdkDiscoveryHandle, JdkDiscoveryResult, JdkInfo, WakeCallback, discover_installed_jdks_async,
    validate_jdk_home,
};
use eframe::egui::Pos2;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(in crate::app) enum WizardStep {
    #[default]
    Start,
    Organization,
    Modules,
}

impl WizardStep {
    pub(in crate::app) const ALL: [Self; 3] = [Self::Start, Self::Organization, Self::Modules];

    pub(in crate::app) const fn number(self) -> u8 {
        match self {
            Self::Start => 1,
            Self::Organization => 2,
            Self::Modules => 3,
        }
    }

    pub(in crate::app) const fn label(self, kind: ProjectKind) -> &'static str {
        match self {
            Self::Start => "Início",
            Self::Organization => "Organização",
            Self::Modules => match kind {
                ProjectKind::Maven => "Módulos",
                ProjectKind::Java => "Bibliotecas",
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum WizardPreviewTab {
    #[default]
    Tree,
    PomXml,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum PresetEditorMode {
    #[default]
    None,
    SaveNew,
    EditSelected,
}

pub(in crate::app) type WizardClasspathEntry = ClasspathItem;

pub(in crate::app) struct ProjectWizardState {
    pub(in crate::app) open: bool,
    pub(in crate::app) kind: ProjectKind,
    pub(in crate::app) mode: ProjectCreationMode,
    pub(in crate::app) step: WizardStep,
    pub(in crate::app) extras_expanded: bool,
    pub(in crate::app) active_workspace_id: Option<String>,
    pub(in crate::app) active_workspace_name: Option<String>,
    pub(in crate::app) create_in_workspace_dir: bool,
    pub(in crate::app) previous_base_dir_before_workspace: Option<String>,
    pub(in crate::app) maximized: bool,
    pub(in crate::app) snap_top_preview: bool,
    pub(in crate::app) pending_pos: Option<Pos2>,
    pub(in crate::app) presets_popover_open: bool,
    pub(in crate::app) presets_popover_just_opened: bool,
    pub(in crate::app) project_name: String,
    pub(in crate::app) base_dir_input: String,
    pub(in crate::app) save_as_default_projects_dir: bool,
    pub(in crate::app) selected_cluster_id: Option<String>,
    pub(in crate::app) java_version: JavaVersionSpec,
    pub(in crate::app) selected_detected_jdk_home: Option<PathBuf>,
    pub(in crate::app) java_version_user_selected: bool,
    pub(in crate::app) manual_jdk_input: String,
    manual_jdk_validated_input: String,
    pub(in crate::app) manual_jdk_status: Option<Result<JdkInfo, String>>,
    pub(in crate::app) create_main_class: bool,
    pub(in crate::app) description: String,
    pub(in crate::app) base_package: String,
    pub(in crate::app) use_group: bool,
    pub(in crate::app) group_id_input: String,
    pub(in crate::app) artifact_id_input: String,
    pub(in crate::app) artifact_id_user_edited: bool,
    pub(in crate::app) maven_version_input: String,
    pub(in crate::app) selected_modules: Vec<String>,
    pub(in crate::app) expanded_modules: HashSet<String>,
    pub(in crate::app) manual_dep_expanded: bool,
    pub(in crate::app) manual_dependencies: Vec<MavenCoordinate>,
    pub(in crate::app) module_search_query: String,
    pub(in crate::app) manual_dep_input: String,
    pub(in crate::app) manual_dep_scope: MavenScope,
    pub(in crate::app) manual_dep_description: String,
    pub(in crate::app) manual_dep_error: Option<String>,
    pub(in crate::app) classpath: Vec<WizardClasspathEntry>,
    pub(in crate::app) create_gitignore: bool,
    pub(in crate::app) create_readme: bool,
    pub(in crate::app) run_git_init: bool,
    pub(in crate::app) generate_maven_wrapper: bool,
    pub(in crate::app) error: Option<String>,
    jdk_discovery_handle: Option<JdkDiscoveryHandle>,
    pub(in crate::app) jdk_discovery_in_progress: bool,
    pub(in crate::app) detected_jdks: Vec<JdkInfo>,
    pub(in crate::app) preferred_jdk_index: Option<usize>,
    tool_probe_handle: Option<ToolProbeHandle>,
    pub(in crate::app) tool_probe_in_progress: bool,
    pub(in crate::app) tools_availability: CreationToolsAvailability,
    post_create_worker: Option<PostCreateWorker>,
    pub(in crate::app) active_post_create_jobs: HashMap<PostCreateJobId, String>,
    pub(in crate::app) preview_tab: WizardPreviewTab,
    pub(in crate::app) preview_selected_path: Option<String>,
    preview_fingerprint: Option<u64>,
    pub(in crate::app) cached_plan: Result<Vec<PlannedFile>, String>,
    pub(in crate::app) cached_pom_xml: Result<String, String>,
    pub(in crate::app) presets: Vec<ProjectPreset>,
    pub(in crate::app) selected_preset_id: Option<String>,
    pub(in crate::app) preset_editor_mode: PresetEditorMode,
    pub(in crate::app) preset_name_input: String,
    pub(in crate::app) preset_status: Option<(String, bool)>,
}

impl Default for ProjectWizardState {
    fn default() -> Self {
        Self {
            open: false,
            kind: ProjectKind::Java,
            mode: ProjectCreationMode::Simple,
            step: WizardStep::Start,
            extras_expanded: false,
            active_workspace_id: None,
            active_workspace_name: None,
            create_in_workspace_dir: false,
            previous_base_dir_before_workspace: None,
            maximized: false,
            snap_top_preview: false,
            pending_pos: None,
            presets_popover_open: false,
            presets_popover_just_opened: false,
            project_name: String::new(),
            base_dir_input: default_projects_base_dir().display().to_string(),
            save_as_default_projects_dir: false,
            selected_cluster_id: None,
            java_version: JavaVersionSpec::JAVA_21,
            selected_detected_jdk_home: None,
            java_version_user_selected: false,
            manual_jdk_input: String::new(),
            manual_jdk_validated_input: String::new(),
            manual_jdk_status: None,
            create_main_class: true,
            description: String::new(),
            base_package: String::new(),
            use_group: false,
            group_id_input: String::new(),
            artifact_id_input: String::new(),
            artifact_id_user_edited: false,
            maven_version_input: DEFAULT_MAVEN_VERSION.to_owned(),
            selected_modules: Vec::new(),
            expanded_modules: HashSet::new(),
            manual_dep_expanded: false,
            manual_dependencies: Vec::new(),
            module_search_query: String::new(),
            manual_dep_input: String::new(),
            manual_dep_scope: MavenScope::Compile,
            manual_dep_description: String::new(),
            manual_dep_error: None,
            classpath: Vec::new(),
            create_gitignore: true,
            create_readme: true,
            run_git_init: false,
            generate_maven_wrapper: false,
            error: None,
            jdk_discovery_handle: None,
            jdk_discovery_in_progress: false,
            detected_jdks: Vec::new(),
            preferred_jdk_index: None,
            tool_probe_handle: None,
            tool_probe_in_progress: false,
            tools_availability: CreationToolsAvailability::default(),
            post_create_worker: None,
            active_post_create_jobs: HashMap::new(),
            preview_tab: WizardPreviewTab::Tree,
            preview_selected_path: None,
            preview_fingerprint: None,
            cached_plan: Err("O nome do projeto não pode estar vazio.".to_owned()),
            cached_pom_xml: Err("O nome do projeto não pode estar vazio.".to_owned()),
            presets: Vec::new(),
            selected_preset_id: None,
            preset_editor_mode: PresetEditorMode::None,
            preset_name_input: String::new(),
            preset_status: None,
        }
    }
}

impl ProjectWizardState {
    pub(in crate::app) fn open_for_kind(
        &mut self,
        kind: ProjectKind,
        default_base_dir: PathBuf,
        preselected_cluster_id: Option<String>,
        presets: Vec<ProjectPreset>,
        notify: WakeCallback,
    ) {
        self.open = true;
        self.kind = kind;
        self.mode = ProjectCreationMode::Simple;
        self.step = WizardStep::Start;
        self.extras_expanded = false;
        self.create_in_workspace_dir = false;
        self.previous_base_dir_before_workspace = None;
        self.maximized = false;
        self.snap_top_preview = false;
        self.pending_pos = None;
        self.presets_popover_open = false;
        self.presets_popover_just_opened = false;
        self.project_name.clear();
        self.base_dir_input = default_base_dir.display().to_string();
        self.save_as_default_projects_dir = false;
        self.selected_cluster_id = preselected_cluster_id;
        self.java_version = JavaVersionSpec::JAVA_21;
        self.selected_detected_jdk_home = None;
        self.java_version_user_selected = false;
        self.manual_jdk_input.clear();
        self.manual_jdk_validated_input.clear();
        self.manual_jdk_status = None;
        self.create_main_class = true;
        self.description.clear();
        self.base_package.clear();
        self.use_group = false;
        self.group_id_input.clear();
        self.artifact_id_input.clear();
        self.artifact_id_user_edited = false;
        self.maven_version_input = DEFAULT_MAVEN_VERSION.to_owned();
        self.selected_modules.clear();
        self.expanded_modules.clear();
        self.manual_dep_expanded = false;
        self.manual_dependencies.clear();
        self.module_search_query.clear();
        self.manual_dep_input.clear();
        self.manual_dep_scope = MavenScope::Compile;
        self.manual_dep_description.clear();
        self.manual_dep_error = None;
        self.classpath.clear();
        self.create_gitignore = true;
        self.create_readme = true;
        self.run_git_init = false;
        self.generate_maven_wrapper = false;
        self.error = None;
        self.preview_tab = WizardPreviewTab::Tree;
        self.preview_selected_path = None;
        self.preview_fingerprint = None;
        self.presets = presets;
        self.selected_preset_id = None;
        self.preset_editor_mode = PresetEditorMode::None;
        self.preset_name_input.clear();
        self.preset_status = None;

        self.jdk_discovery_handle = Some(discover_installed_jdks_async(Some(Arc::clone(&notify))));
        self.jdk_discovery_in_progress = true;
        self.tool_probe_handle = Some(probe_creation_tools_async(None, Some(notify)));
        self.tool_probe_in_progress = true;
        self.refresh_preview_if_needed();
    }

    pub(in crate::app) fn set_kind(&mut self, kind: ProjectKind) {
        if self.kind == kind {
            return;
        }
        self.kind = kind;
        if kind == ProjectKind::Java {
            self.preview_tab = WizardPreviewTab::Tree;
        }
        self.error = None;
        self.preview_fingerprint = None;
        self.refresh_preview_if_needed();
    }

    pub(in crate::app) fn set_mode(&mut self, mode: ProjectCreationMode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        if mode == ProjectCreationMode::Simple {
            self.step = WizardStep::Start;
        }
        self.preview_fingerprint = None;
        self.refresh_preview_if_needed();
    }

    pub(in crate::app) fn set_workspace_context(&mut self, workspace: Option<(String, String)>) {
        match workspace {
            Some((id, name)) => {
                self.active_workspace_id = Some(id);
                self.active_workspace_name = Some(name);
            }
            None => {
                self.active_workspace_id = None;
                self.active_workspace_name = None;
            }
        }
        self.create_in_workspace_dir = false;
        self.previous_base_dir_before_workspace = None;
    }

    pub(in crate::app) fn set_create_in_workspace_dir(&mut self, enabled: bool) {
        if self.create_in_workspace_dir == enabled {
            return;
        }
        let Some(ws_id) = self.active_workspace_id.as_deref() else {
            self.create_in_workspace_dir = false;
            return;
        };
        if enabled {
            let cur = self.base_dir_input.trim().to_owned();
            if self.previous_base_dir_before_workspace.is_none() {
                self.previous_base_dir_before_workspace = Some(cur.clone());
            }
            let base_path = if cur.is_empty() {
                default_projects_base_dir()
            } else {
                PathBuf::from(&cur)
            };
            let already_under_ws = base_path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(ws_id));
            let target = if already_under_ws {
                base_path
            } else {
                base_path.join(ws_id)
            };
            self.base_dir_input = target.display().to_string();
            self.create_in_workspace_dir = true;
        } else {
            if let Some(prev) = self.previous_base_dir_before_workspace.take() {
                self.base_dir_input = prev;
            } else {
                self.base_dir_input = default_projects_base_dir().display().to_string();
            }
            self.create_in_workspace_dir = false;
        }
    }

    pub(in crate::app) fn close(&mut self) {
        self.open = false;
        self.error = None;
        self.preset_editor_mode = PresetEditorMode::None;
        self.presets_popover_open = false;
        self.presets_popover_just_opened = false;
        self.snap_top_preview = false;
    }

    pub(in crate::app) fn poll_background(&mut self) -> Vec<PostCreateEvent> {
        if let Some(handle) = self.jdk_discovery_handle.as_mut()
            && let Some(result) = handle.try_take()
        {
            self.jdk_discovery_handle = None;
            self.jdk_discovery_in_progress = false;
            self.apply_jdk_discovery(result);
        }

        if let Some(handle) = self.tool_probe_handle.as_mut()
            && let Some(availability) = handle.try_take()
        {
            self.tool_probe_handle = None;
            self.tool_probe_in_progress = false;
            self.apply_tools_availability(availability);
        }

        let mut events = Vec::new();
        if let Some(worker) = self.post_create_worker.as_ref() {
            events = worker.poll_events();
            for event in &events {
                if let PostCreateEvent::Completed(summary) = event {
                    self.active_post_create_jobs.remove(&summary.job_id);
                }
            }
        }
        events
    }

    pub(in crate::app) fn apply_jdk_discovery(&mut self, result: JdkDiscoveryResult) {
        self.detected_jdks = result.jdks;
        self.preferred_jdk_index = result.preferred_index;
        if !self.java_version_user_selected
            && self.manual_jdk_input.trim().is_empty()
            && let Some(preferred) = self
                .preferred_jdk_index
                .and_then(|idx| self.detected_jdks.get(idx))
            && let Some(spec) = preferred.version_spec()
        {
            self.java_version = spec;
            self.selected_detected_jdk_home = Some(preferred.home.clone());
            self.refresh_preview_if_needed();
        } else if self.selected_detected_jdk_home.is_none()
            && let Some(matched) = self.detected_jdk_for_version(self.java_version)
        {
            self.selected_detected_jdk_home = Some(matched.home.clone());
        }
    }

    pub(in crate::app) fn apply_tools_availability(&mut self, avail: CreationToolsAvailability) {
        self.tools_availability = avail;
        if !self.tools_availability.git.available {
            self.run_git_init = false;
        }
        if !self.tools_availability.maven.available {
            self.generate_maven_wrapper = false;
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn set_detected_jdks_for_test(&mut self, result: JdkDiscoveryResult) {
        self.jdk_discovery_handle = None;
        self.jdk_discovery_in_progress = false;
        self.apply_jdk_discovery(result);
    }

    #[cfg(test)]
    pub(in crate::app) fn set_tools_availability_for_test(
        &mut self,
        avail: CreationToolsAvailability,
    ) {
        self.tool_probe_handle = None;
        self.tool_probe_in_progress = false;
        self.apply_tools_availability(avail);
    }

    pub(in crate::app) fn submit_post_create(
        &mut self,
        request: PostCreateRequest,
        notify: WakeCallback,
    ) -> PostCreateJobId {
        let project_name = request.project_name.clone();
        let worker = self
            .post_create_worker
            .get_or_insert_with(|| PostCreateWorker::new(Some(notify)));
        let job_id = worker.submit(request);
        self.active_post_create_jobs.insert(job_id, project_name);
        job_id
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
        self.preview_fingerprint = None;
    }

    pub(in crate::app) fn sync_artifact_id_from_name(&mut self) {
        if self.artifact_id_user_edited {
            return;
        }
        let trimmed = self.project_name.trim();
        self.artifact_id_input = if trimmed.is_empty() {
            String::new()
        } else {
            slugify_maven_artifact_id(trimmed)
        };
    }

    pub(in crate::app) fn detected_jdk_for_version(
        &self,
        version: JavaVersionSpec,
    ) -> Option<&JdkInfo> {
        find_detected_jdk_for_version(&self.detected_jdks, version)
    }

    pub(in crate::app) fn selected_detected_jdk(&self) -> Option<&JdkInfo> {
        find_selected_detected_jdk(
            &self.detected_jdks,
            self.java_version,
            self.selected_detected_jdk_home.as_deref(),
        )
    }

    pub(in crate::app) fn effective_jdk_home(&self) -> Option<PathBuf> {
        let manual_trimmed = self.manual_jdk_input.trim();
        if !manual_trimmed.is_empty() {
            return match self.manual_jdk_status.as_ref() {
                Some(Ok(info)) => Some(info.home.clone()),
                _ => Some(PathBuf::from(manual_trimmed)),
            };
        }
        self.selected_detected_jdk().map(|jdk| jdk.home.clone())
    }

    pub(in crate::app) fn jdk_compatibility_warning(&self) -> Option<String> {
        if !self.manual_jdk_input.trim().is_empty() {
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
        }
        None
    }

    pub(in crate::app) fn display_target_path(&self) -> String {
        let base = self.base_dir_input.trim();
        let name = self.project_name.trim();
        let name_part = if name.is_empty() { "<projeto>" } else { name };
        if base.is_empty() {
            name_part.to_owned()
        } else {
            Path::new(base).join(name_part).display().to_string()
        }
    }

    pub(in crate::app) fn resolved_project_root(&self) -> Result<PathBuf, String> {
        let base = self.base_dir_input.trim();
        if base.is_empty() {
            return Err("Escolha uma pasta de destino para o projeto.".to_owned());
        }
        resolve_project_root(Path::new(base), self.project_name.trim())
    }

    pub(in crate::app) fn invalidate_preview(&mut self) {
        self.preview_fingerprint = None;
    }

    pub(super) fn has_preview_fingerprint(&self, fingerprint: u64) -> bool {
        self.preview_fingerprint == Some(fingerprint)
    }

    pub(super) fn set_preview_fingerprint(&mut self, fingerprint: u64) {
        self.preview_fingerprint = Some(fingerprint);
    }
}

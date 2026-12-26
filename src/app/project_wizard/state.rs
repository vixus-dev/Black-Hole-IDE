use crate::documents::same_file_path;
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, CreationToolsAvailability, JavaProjectConfig,
    JavaVersionSpec, PlannedFile, PostCreateEvent, PostCreateJobId, PostCreateRequest,
    PostCreateWorker, ProjectCreationMode, ToolProbeHandle, default_projects_base_dir,
    plan_project_files, probe_creation_tools_async, resolve_project_root,
};
use crate::runtime::{
    JdkDiscoveryHandle, JdkDiscoveryResult, JdkInfo, WakeCallback, discover_installed_jdks_async,
    validate_jdk_home,
};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::app) struct WizardClasspathEntry {
    pub(in crate::app) kind: ClasspathEntryKind,
    pub(in crate::app) path: PathBuf,
    pub(in crate::app) is_dir: bool,
}

impl WizardClasspathEntry {
    pub(in crate::app) fn file_label(&self) -> String {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

pub(in crate::app) struct ProjectWizardState {
    pub(in crate::app) open: bool,
    pub(in crate::app) mode: ProjectCreationMode,
    pub(in crate::app) project_name: String,
    pub(in crate::app) base_dir_input: String,
    pub(in crate::app) save_as_default_projects_dir: bool,
    pub(in crate::app) selected_cluster_id: Option<String>,
    pub(in crate::app) java_version: JavaVersionSpec,
    pub(in crate::app) java_version_user_selected: bool,
    pub(in crate::app) manual_jdk_input: String,
    manual_jdk_validated_input: String,
    pub(in crate::app) manual_jdk_status: Option<Result<JdkInfo, String>>,
    pub(in crate::app) create_main_class: bool,
    pub(in crate::app) description: String,
    pub(in crate::app) base_package: String,
    pub(in crate::app) classpath: Vec<WizardClasspathEntry>,
    pub(in crate::app) create_gitignore: bool,
    pub(in crate::app) create_readme: bool,
    pub(in crate::app) run_git_init: bool,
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
    pub(in crate::app) preview_selected_path: Option<String>,
    preview_fingerprint: Option<u64>,
    pub(in crate::app) cached_plan: Result<Vec<PlannedFile>, String>,
}

impl Default for ProjectWizardState {
    fn default() -> Self {
        Self {
            open: false,
            mode: ProjectCreationMode::Simple,
            project_name: String::new(),
            base_dir_input: default_projects_base_dir().display().to_string(),
            save_as_default_projects_dir: false,
            selected_cluster_id: None,
            java_version: JavaVersionSpec::JAVA_21,
            java_version_user_selected: false,
            manual_jdk_input: String::new(),
            manual_jdk_validated_input: String::new(),
            manual_jdk_status: None,
            create_main_class: true,
            description: String::new(),
            base_package: String::new(),
            classpath: Vec::new(),
            create_gitignore: true,
            create_readme: true,
            run_git_init: false,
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
            preview_selected_path: None,
            preview_fingerprint: None,
            cached_plan: Err("O nome do projeto não pode estar vazio.".to_owned()),
        }
    }
}

impl ProjectWizardState {
    pub(in crate::app) fn open_for_java(
        &mut self,
        default_base_dir: PathBuf,
        preselected_cluster_id: Option<String>,
        notify: WakeCallback,
    ) {
        self.open = true;
        self.mode = ProjectCreationMode::Simple;
        self.project_name.clear();
        self.base_dir_input = default_base_dir.display().to_string();
        self.save_as_default_projects_dir = false;
        self.selected_cluster_id = preselected_cluster_id;
        self.java_version = JavaVersionSpec::JAVA_21;
        self.java_version_user_selected = false;
        self.manual_jdk_input.clear();
        self.manual_jdk_validated_input.clear();
        self.manual_jdk_status = None;
        self.create_main_class = true;
        self.description.clear();
        self.base_package.clear();
        self.classpath.clear();
        self.create_gitignore = true;
        self.create_readme = true;
        self.run_git_init = false;
        self.error = None;
        self.preview_selected_path = None;
        self.preview_fingerprint = None;

        self.jdk_discovery_handle = Some(discover_installed_jdks_async(Some(Arc::clone(&notify))));
        self.jdk_discovery_in_progress = true;
        self.tool_probe_handle = Some(probe_creation_tools_async(None, Some(notify)));
        self.tool_probe_in_progress = true;
        self.refresh_preview_if_needed();
    }

    pub(in crate::app) fn close(&mut self) {
        self.open = false;
        self.error = None;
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
            self.refresh_preview_if_needed();
        }
    }

    pub(in crate::app) fn apply_tools_availability(&mut self, avail: CreationToolsAvailability) {
        self.tools_availability = avail;
        if !self.tools_availability.git.available {
            self.run_git_init = false;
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

    pub(in crate::app) fn detected_jdk_for_version(
        &self,
        version: JavaVersionSpec,
    ) -> Option<&JdkInfo> {
        self.detected_jdks
            .iter()
            .find(|jdk| jdk.major_version == version.major)
    }

    pub(in crate::app) fn effective_jdk_home(&self) -> Option<PathBuf> {
        let manual_trimmed = self.manual_jdk_input.trim();
        if !manual_trimmed.is_empty() {
            return match self.manual_jdk_status.as_ref() {
                Some(Ok(info)) => Some(info.home.clone()),
                _ => Some(PathBuf::from(manual_trimmed)),
            };
        }
        self.detected_jdk_for_version(self.java_version)
            .map(|jdk| jdk.home.clone())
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

    pub(in crate::app) fn add_classpath_jar(&mut self, path: PathBuf) {
        if self
            .classpath
            .iter()
            .any(|e| !e.is_dir && same_file_path(&e.path, &path))
        {
            return;
        }
        self.classpath.push(WizardClasspathEntry {
            kind: ClasspathEntryKind::CopyToLib,
            path,
            is_dir: false,
        });
        self.preview_fingerprint = None;
    }

    pub(in crate::app) fn add_classpath_dir(&mut self, path: PathBuf) {
        if self
            .classpath
            .iter()
            .any(|e| e.is_dir && same_file_path(&e.path, &path))
        {
            return;
        }
        self.classpath.push(WizardClasspathEntry {
            kind: ClasspathEntryKind::Reference,
            path,
            is_dir: true,
        });
        self.preview_fingerprint = None;
    }

    pub(in crate::app) fn has_workspace_lib(&self, path: &Path) -> bool {
        self.classpath
            .iter()
            .any(|e| e.kind == ClasspathEntryKind::WorkspaceLib && same_file_path(&e.path, path))
    }

    pub(in crate::app) fn toggle_workspace_lib(&mut self, path: PathBuf) {
        if let Some(pos) = self.classpath.iter().position(|e| {
            e.kind == ClasspathEntryKind::WorkspaceLib && same_file_path(&e.path, &path)
        }) {
            self.classpath.remove(pos);
        } else {
            self.classpath.push(WizardClasspathEntry {
                kind: ClasspathEntryKind::WorkspaceLib,
                path,
                is_dir: false,
            });
        }
        self.preview_fingerprint = None;
    }

    pub(in crate::app) fn remove_classpath_index(&mut self, index: usize) {
        if index < self.classpath.len() {
            self.classpath.remove(index);
            self.preview_fingerprint = None;
        }
    }

    pub(in crate::app) fn set_classpath_kind(&mut self, index: usize, kind: ClasspathEntryKind) {
        if let Some(entry) = self.classpath.get_mut(index) {
            if entry.is_dir && kind == ClasspathEntryKind::CopyToLib {
                return;
            }
            entry.kind = kind;
            self.preview_fingerprint = None;
        }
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

    pub(in crate::app) fn to_java_project_config(&self) -> JavaProjectConfig {
        let name = self.project_name.trim();
        let jdk_home = self.effective_jdk_home();
        if self.mode == ProjectCreationMode::Simple {
            let mut config = JavaProjectConfig::simple(name, self.java_version);
            config.jdk_home = jdk_home;
            config.create_main_class = self.create_main_class;
            return config;
        }

        let mut config = JavaProjectConfig::advanced(name, self.java_version);
        config.jdk_home = jdk_home;
        config.create_main_class = self.create_main_class;
        let desc = self.description.trim();
        config.description = (!desc.is_empty()).then(|| desc.to_owned());
        let pkg = self.base_package.trim();
        config.base_package = (!pkg.is_empty()).then(|| pkg.to_owned());
        config.classpath = self
            .classpath
            .iter()
            .map(|entry| ClasspathEntry::new(entry.kind, entry.path.clone()))
            .collect();
        config.create_gitignore = self.create_gitignore;
        config.create_readme = self.create_readme;
        config
    }

    pub(in crate::app) fn refresh_preview_if_needed(&mut self) {
        self.sync_manual_jdk_validation();
        let fingerprint = self.compute_preview_fingerprint();
        if self.preview_fingerprint == Some(fingerprint) {
            return;
        }
        self.preview_fingerprint = Some(fingerprint);
        let config = self.to_java_project_config();
        self.cached_plan = plan_project_files(&config);
        if let Ok(plan) = &self.cached_plan {
            if let Some(selected) = &self.preview_selected_path
                && !plan.iter().any(|f| f.relative_display_path() == *selected)
            {
                self.preview_selected_path = None;
            }
        } else {
            self.preview_selected_path = None;
        }
    }

    fn compute_preview_fingerprint(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.mode.as_str().hash(&mut hasher);
        self.project_name.trim().hash(&mut hasher);
        self.java_version.major.hash(&mut hasher);
        self.effective_jdk_home().hash(&mut hasher);
        self.create_main_class.hash(&mut hasher);
        if self.mode == ProjectCreationMode::Advanced {
            self.description.trim().hash(&mut hasher);
            self.base_package.trim().hash(&mut hasher);
            self.classpath.hash(&mut hasher);
            self.create_gitignore.hash(&mut hasher);
            self.create_readme.hash(&mut hasher);
        }
        hasher.finish()
    }
}

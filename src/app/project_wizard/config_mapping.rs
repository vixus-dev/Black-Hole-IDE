use super::state::{ProjectWizardState, WizardClasspathEntry, WizardPreviewTab, WizardStep};
use crate::app::java_project_widgets::{
    add_classpath_dir_item, add_classpath_jar_item, set_classpath_item_kind,
    toggle_workspace_lib_item,
};
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, DEFAULT_MAVEN_VERSION, JavaProjectConfig, JavaVersionSpec,
    MavenCompatibilityIssue, MavenCoordinate, MavenProjectConfig, ProjectCreationMode, ProjectKind,
    ProjectPreset, plan_project_files, recommended_java_for_modules,
    validate_maven_module_compatibility,
};
use crate::workspace::Cluster;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

impl ProjectWizardState {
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

    pub(in crate::app) fn to_maven_project_config(&self) -> MavenProjectConfig {
        let name = self.project_name.trim();
        let jdk_home = self.effective_jdk_home();
        if self.mode == ProjectCreationMode::Simple {
            let mut config = MavenProjectConfig::simple(name, self.java_version);
            config.jdk_home = jdk_home;
            config.create_main_class = self.create_main_class;
            return config;
        }

        let mut config = MavenProjectConfig::advanced(name, self.java_version);
        config.jdk_home = jdk_home;
        config.create_main_class = self.create_main_class;
        config.group_id = if self.use_group {
            Some(self.group_id_input.trim().to_owned())
        } else {
            None
        };
        let artifact = self.artifact_id_input.trim();
        config.artifact_id = (!artifact.is_empty()).then(|| artifact.to_owned());
        let ver = self.maven_version_input.trim();
        config.version = Some(if ver.is_empty() {
            DEFAULT_MAVEN_VERSION.to_owned()
        } else {
            ver.to_owned()
        });
        let desc = self.description.trim();
        config.description = (!desc.is_empty()).then(|| desc.to_owned());
        config.selected_modules = self.selected_modules.clone();
        config.manual_dependencies = self.manual_dependencies.clone();
        config.create_gitignore = self.create_gitignore;
        config.create_readme = self.create_readme;
        config
    }

    pub(in crate::app) fn selected_preset(&self) -> Option<&ProjectPreset> {
        let id = self.selected_preset_id.as_deref()?;
        self.presets
            .iter()
            .find(|preset| preset.id.eq_ignore_ascii_case(id))
    }

    pub(in crate::app) fn apply_preset(&mut self, preset: &ProjectPreset, clusters: &[Cluster]) {
        self.selected_preset_id = Some(preset.id.clone());
        self.kind = preset.kind;
        self.mode = preset.mode;
        if self.mode == ProjectCreationMode::Simple {
            self.step = WizardStep::Start;
        }
        self.java_version = preset.java_version;
        self.selected_detected_jdk_home = self
            .detected_jdk_for_version(preset.java_version)
            .map(|jdk| jdk.home.clone());
        self.java_version_user_selected = true;
        self.manual_jdk_input = preset
            .jdk_home
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.sync_manual_jdk_validation();
        self.create_main_class = preset.create_main;
        self.description = preset.description.clone().unwrap_or_default();
        self.use_group = preset.use_group;
        if preset.kind == ProjectKind::Maven {
            self.group_id_input = preset.group_id.clone().unwrap_or_default();
            self.base_package.clear();
        } else {
            self.base_package = preset.group_id.clone().unwrap_or_default();
            self.group_id_input.clear();
            self.preview_tab = WizardPreviewTab::Tree;
        }
        self.artifact_id_user_edited = false;
        self.sync_artifact_id_from_name();
        self.maven_version_input = preset
            .artifact_version
            .clone()
            .unwrap_or_else(|| DEFAULT_MAVEN_VERSION.to_owned());
        self.selected_modules = preset.selected_modules.clone();
        self.manual_dependencies = preset.manual_dependencies.clone();
        self.manual_dep_error = None;
        self.classpath = preset
            .classpath
            .iter()
            .map(|entry| WizardClasspathEntry {
                kind: entry.kind,
                is_dir: entry.kind == ClasspathEntryKind::Reference
                    && entry
                        .path
                        .extension()
                        .is_none_or(|ext| !ext.eq_ignore_ascii_case("jar")),
                path: entry.path.clone(),
                already_in_lib: false,
            })
            .collect();
        self.create_gitignore = preset.create_gitignore;
        self.create_readme = preset.create_readme;
        self.run_git_init = preset.run_git_init
            && (self.tool_probe_in_progress || self.tools_availability.git.available);
        self.generate_maven_wrapper = preset.generate_maven_wrapper
            && (self.tool_probe_in_progress || self.tools_availability.maven.available);

        if let Some(dir) = preset.default_base_dir.as_ref() {
            self.base_dir_input = dir.display().to_string();
            self.create_in_workspace_dir = false;
            self.previous_base_dir_before_workspace = None;
        }
        if let Some(cluster_id) = preset.default_cluster_id.as_deref()
            && clusters.iter().any(|c| c.id == cluster_id)
        {
            self.selected_cluster_id = Some(cluster_id.to_owned());
        } else if let Some(cluster_name) = preset.default_cluster_name.as_deref()
            && let Some(found) = clusters
                .iter()
                .find(|c| c.name.trim().eq_ignore_ascii_case(cluster_name.trim()))
        {
            self.selected_cluster_id = Some(found.id.clone());
        }

        self.error = None;
        self.invalidate_preview();
        self.refresh_preview_if_needed();
    }

    pub(in crate::app) fn build_preset_draft(
        &self,
        id: String,
        name: String,
        clusters: &[Cluster],
    ) -> ProjectPreset {
        let mut preset = ProjectPreset::new(id, name, self.kind, self.mode, self.java_version);
        preset.jdk_home = self.effective_jdk_home();
        preset.create_main = self.create_main_class;
        let desc = self.description.trim();
        preset.description = (!desc.is_empty()).then(|| desc.to_owned());
        preset.use_group = self.use_group;
        let raw_group = if self.kind == ProjectKind::Maven {
            self.group_id_input.trim()
        } else {
            self.base_package.trim()
        };
        preset.group_id = (!raw_group.is_empty()).then(|| raw_group.to_owned());
        let raw_ver = self.maven_version_input.trim();
        preset.artifact_version = if self.kind == ProjectKind::Maven && !raw_ver.is_empty() {
            Some(raw_ver.to_owned())
        } else {
            None
        };
        preset.selected_modules = self.selected_modules.clone();
        preset.manual_dependencies = self.manual_dependencies.clone();
        preset.classpath = self
            .classpath
            .iter()
            .map(|entry| ClasspathEntry::new(entry.kind, entry.path.clone()))
            .collect();
        preset.create_gitignore = self.create_gitignore;
        preset.create_readme = self.create_readme;
        preset.run_git_init = self.run_git_init;
        preset.generate_maven_wrapper = self.generate_maven_wrapper;
        let base_dir = self.base_dir_input.trim();
        preset.default_base_dir = (!base_dir.is_empty()).then(|| PathBuf::from(base_dir));
        preset.default_cluster_id = self.selected_cluster_id.clone();
        preset.default_cluster_name = self
            .selected_cluster_id
            .as_deref()
            .and_then(|cid| clusters.iter().find(|c| c.id == cid))
            .map(|c| c.name.clone());
        preset
    }

    pub(in crate::app) fn refresh_preview_if_needed(&mut self) {
        self.sync_manual_jdk_validation();
        self.sync_artifact_id_from_name();
        let fingerprint = self.compute_preview_fingerprint();
        if self.has_preview_fingerprint(fingerprint) {
            return;
        }
        self.set_preview_fingerprint(fingerprint);
        match self.kind {
            ProjectKind::Java => {
                let config = self.to_java_project_config();
                self.cached_plan = plan_project_files(&config);
                self.cached_pom_xml =
                    Err("Preview de pom.xml disponível apenas para Maven.".into());
            }
            ProjectKind::Maven => {
                let config = self.to_maven_project_config();
                self.cached_plan = plan_project_files(&config);
                self.cached_pom_xml = config.preview_pom_xml();
            }
        }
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
        self.kind.as_str().hash(&mut hasher);
        self.mode.as_str().hash(&mut hasher);
        self.project_name.trim().hash(&mut hasher);
        self.java_version.major.hash(&mut hasher);
        self.effective_jdk_home().hash(&mut hasher);
        self.create_main_class.hash(&mut hasher);
        if self.mode == ProjectCreationMode::Advanced {
            self.description.trim().hash(&mut hasher);
            match self.kind {
                ProjectKind::Java => {
                    self.base_package.trim().hash(&mut hasher);
                    self.classpath.hash(&mut hasher);
                }
                ProjectKind::Maven => {
                    self.use_group.hash(&mut hasher);
                    self.group_id_input.trim().hash(&mut hasher);
                    self.artifact_id_input.trim().hash(&mut hasher);
                    self.maven_version_input.trim().hash(&mut hasher);
                    self.selected_modules.hash(&mut hasher);
                    self.manual_dependencies.hash(&mut hasher);
                }
            }
            self.create_gitignore.hash(&mut hasher);
            self.create_readme.hash(&mut hasher);
        }
        hasher.finish()
    }

    pub(in crate::app) fn has_maven_module(&self, id: &str) -> bool {
        self.selected_modules
            .iter()
            .any(|m| m.eq_ignore_ascii_case(id))
    }

    pub(in crate::app) fn toggle_maven_module(&mut self, id: &str) {
        if let Some(pos) = self
            .selected_modules
            .iter()
            .position(|m| m.eq_ignore_ascii_case(id))
        {
            self.selected_modules.remove(pos);
        } else {
            self.selected_modules.push(id.to_owned());
        }
        self.invalidate_preview();
    }

    pub(in crate::app) fn maven_compatibility_issues(&self) -> Vec<MavenCompatibilityIssue> {
        if self.kind != ProjectKind::Maven || self.mode == ProjectCreationMode::Simple {
            return Vec::new();
        }
        validate_maven_module_compatibility(&self.selected_modules, self.java_version)
    }

    pub(in crate::app) fn recommended_java_for_selected_modules(&self) -> Option<JavaVersionSpec> {
        if self.kind != ProjectKind::Maven || self.mode == ProjectCreationMode::Simple {
            return None;
        }
        recommended_java_for_modules(&self.selected_modules, self.java_version)
    }

    pub(in crate::app) fn apply_recommended_java_for_modules(&mut self) {
        if let Some(recommended) = self.recommended_java_for_selected_modules() {
            self.java_version = recommended;
            self.selected_detected_jdk_home = self
                .detected_jdk_for_version(recommended)
                .map(|jdk| jdk.home.clone());
            self.java_version_user_selected = true;
            self.invalidate_preview();
        }
    }

    pub(in crate::app) fn add_manual_dependency_from_input(&mut self) -> Result<(), String> {
        let desc = self.manual_dep_description.trim();
        let desc_opt = (!desc.is_empty()).then(|| desc.to_owned());
        let coord = MavenCoordinate::parse_manual(
            self.manual_dep_input.trim(),
            Some(self.manual_dep_scope),
        )?
        .with_description(desc_opt);
        let duplicate = self.manual_dependencies.iter().any(|existing| {
            existing.group_id.eq_ignore_ascii_case(&coord.group_id)
                && existing
                    .artifact_id
                    .eq_ignore_ascii_case(&coord.artifact_id)
        });
        if duplicate {
            let err = format!(
                "A dependência '{}:{}' já foi adicionada manualmente.",
                coord.group_id, coord.artifact_id
            );
            self.manual_dep_error = Some(err.clone());
            return Err(err);
        }
        self.manual_dependencies.push(coord);
        self.manual_dep_input.clear();
        self.manual_dep_description.clear();
        self.manual_dep_error = None;
        self.invalidate_preview();
        Ok(())
    }

    pub(in crate::app) fn remove_manual_dependency(&mut self, index: usize) {
        if index < self.manual_dependencies.len() {
            self.manual_dependencies.remove(index);
            self.invalidate_preview();
        }
    }

    pub(in crate::app) fn add_classpath_jar(&mut self, path: PathBuf) {
        if add_classpath_jar_item(&mut self.classpath, path) {
            self.invalidate_preview();
        }
    }

    pub(in crate::app) fn add_classpath_dir(&mut self, path: PathBuf) {
        if add_classpath_dir_item(&mut self.classpath, path) {
            self.invalidate_preview();
        }
    }

    pub(in crate::app) fn toggle_workspace_lib(&mut self, path: PathBuf) {
        toggle_workspace_lib_item(&mut self.classpath, path);
        self.invalidate_preview();
    }

    pub(in crate::app) fn remove_classpath_index(&mut self, index: usize) {
        if index < self.classpath.len() {
            self.classpath.remove(index);
            self.invalidate_preview();
        }
    }

    pub(in crate::app) fn set_classpath_kind(&mut self, index: usize, kind: ClasspathEntryKind) {
        if set_classpath_item_kind(&mut self.classpath, index, kind) {
            self.invalidate_preview();
        }
    }
}

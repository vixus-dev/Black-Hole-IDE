use super::common_step::CommonStepAction;
use super::java_step::JavaStepAction;
use super::presets_bar::PresetsBarAction;
use super::state::PresetEditorMode;
use crate::app::BlackHoleApp;
use crate::projects::{
    PostCreateEvent, PostCreateRequest, PostCreateStepOutcome, ProjectCreationMode, ProjectKind,
    ProjectPreset, ProjectPresetStore, canonicalize_project_root, default_projects_base_dir,
    scaffold_project, slugify_preset_id,
};
use crate::workspace::{self, Cluster};
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl BlackHoleApp {
    #[cfg(test)]
    pub(in crate::app) fn open_java_project_wizard(
        &mut self,
        preselected_cluster_id: Option<String>,
    ) {
        self.open_project_wizard_for_kind(ProjectKind::Java, preselected_cluster_id);
    }

    #[cfg(test)]
    pub(in crate::app) fn open_maven_project_wizard(
        &mut self,
        preselected_cluster_id: Option<String>,
    ) {
        self.open_project_wizard_for_kind(ProjectKind::Maven, preselected_cluster_id);
    }

    pub(in crate::app) fn open_project_wizard_for_kind(
        &mut self,
        kind: ProjectKind,
        preselected_cluster_id: Option<String>,
    ) {
        let base_dir = self
            .ui
            .preferences
            .default_projects_dir
            .clone()
            .unwrap_or_else(default_projects_base_dir);
        let presets = self.load_wizard_presets_from_store();
        let notify = Arc::clone(&self.notify);
        let active_ws = self
            .workspace
            .active
            .as_ref()
            .map(|m| (m.id.clone(), m.name.clone()));
        self.ui.project_wizard.open_for_kind(
            kind,
            base_dir,
            preselected_cluster_id,
            presets,
            notify,
        );
        self.ui.project_wizard.set_workspace_context(active_ws);
    }

    pub(in crate::app) fn close_project_wizard(&mut self) {
        self.ui.project_wizard.close();
    }

    pub(in crate::app) fn preset_store(&self) -> ProjectPresetStore {
        ProjectPresetStore::new(self.workspace.store.root())
    }

    fn load_wizard_presets_from_store(&self) -> Vec<ProjectPreset> {
        self.preset_store()
            .list_presets()
            .unwrap_or_else(|_| crate::projects::builtin_presets())
    }

    pub(in crate::app) fn refresh_wizard_presets(&mut self) {
        self.ui.project_wizard.presets = self.load_wizard_presets_from_store();
    }

    fn active_clusters_cloned(&self) -> Vec<Cluster> {
        self.workspace
            .active_clusters()
            .into_iter()
            .cloned()
            .collect()
    }

    pub(in crate::app) fn select_wizard_preset(&mut self, id: Option<&str>) -> Result<(), String> {
        let Some(preset_id) = id else {
            self.ui.project_wizard.selected_preset_id = None;
            self.ui.project_wizard.preset_editor_mode = PresetEditorMode::None;
            self.ui.project_wizard.preset_status = None;
            return Ok(());
        };
        let preset = self.preset_store().load_preset(preset_id)?;
        let clusters = self.active_clusters_cloned();
        self.ui.project_wizard.apply_preset(&preset, &clusters);
        self.ui.project_wizard.preset_editor_mode = PresetEditorMode::None;
        self.ui.project_wizard.preset_status =
            Some((format!("Preset '{}' aplicado", preset.name), false));
        Ok(())
    }

    pub(in crate::app) fn save_wizard_as_new_preset(
        &mut self,
        name: &str,
    ) -> Result<ProjectPreset, String> {
        let clusters = self.active_clusters_cloned();
        let draft = self.ui.project_wizard.build_preset_draft(
            String::new(),
            name.trim().to_owned(),
            &clusters,
        );
        let created = self.preset_store().create_preset(draft)?;
        self.refresh_wizard_presets();
        self.ui.project_wizard.selected_preset_id = Some(created.id.clone());
        self.ui.project_wizard.preset_editor_mode = PresetEditorMode::None;
        self.ui.project_wizard.preset_name_input.clear();
        self.ui.project_wizard.preset_status =
            Some((format!("Preset '{}' salvo", created.name), false));
        Ok(created)
    }

    pub(in crate::app) fn update_selected_wizard_preset(
        &mut self,
        name: &str,
    ) -> Result<ProjectPreset, String> {
        let selected_id = self
            .ui
            .project_wizard
            .selected_preset_id
            .clone()
            .ok_or_else(|| "Nenhum preset selecionado para editar.".to_owned())?;
        let clusters = self.active_clusters_cloned();
        let draft = self.ui.project_wizard.build_preset_draft(
            selected_id,
            name.trim().to_owned(),
            &clusters,
        );
        let updated = self.preset_store().update_preset(draft)?;
        self.refresh_wizard_presets();
        self.ui.project_wizard.selected_preset_id = Some(updated.id.clone());
        self.ui.project_wizard.preset_editor_mode = PresetEditorMode::None;
        self.ui.project_wizard.preset_name_input.clear();
        self.ui.project_wizard.preset_status =
            Some((format!("Preset '{}' atualizado", updated.name), false));
        Ok(updated)
    }

    pub(in crate::app) fn duplicate_selected_wizard_preset(
        &mut self,
    ) -> Result<ProjectPreset, String> {
        let selected_id = self
            .ui
            .project_wizard
            .selected_preset_id
            .clone()
            .ok_or_else(|| "Nenhum preset selecionado para duplicar.".to_owned())?;
        let duplicated = self.preset_store().duplicate_preset(&selected_id, None)?;
        self.refresh_wizard_presets();
        let clusters = self.active_clusters_cloned();
        self.ui.project_wizard.apply_preset(&duplicated, &clusters);
        self.ui.project_wizard.preset_editor_mode = PresetEditorMode::None;
        self.ui.project_wizard.preset_status =
            Some((format!("Duplicado como '{}'", duplicated.name), false));
        Ok(duplicated)
    }

    pub(in crate::app) fn delete_selected_wizard_preset(&mut self) -> Result<bool, String> {
        let selected_id = self
            .ui
            .project_wizard
            .selected_preset_id
            .clone()
            .ok_or_else(|| "Nenhum preset selecionado para excluir.".to_owned())?;
        let deleted = self.preset_store().delete_preset(&selected_id)?;
        self.refresh_wizard_presets();
        if deleted {
            self.ui.project_wizard.selected_preset_id = None;
            self.ui.project_wizard.preset_editor_mode = PresetEditorMode::None;
            self.ui.project_wizard.preset_status = Some(("Preset excluído".to_owned(), false));
        }
        Ok(deleted)
    }

    pub(in crate::app) fn export_selected_wizard_preset_to(
        &mut self,
        dest_path: &Path,
    ) -> Result<(), String> {
        let selected_id = self
            .ui
            .project_wizard
            .selected_preset_id
            .clone()
            .ok_or_else(|| "Nenhum preset selecionado para exportar.".to_owned())?;
        self.preset_store().export_preset(&selected_id, dest_path)?;
        self.ui.project_wizard.preset_status = Some((
            format!(
                "Exportado para {}",
                dest_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(".bhpreset")
            ),
            false,
        ));
        Ok(())
    }

    pub(in crate::app) fn import_wizard_preset_from(
        &mut self,
        src_path: &Path,
    ) -> Result<ProjectPreset, String> {
        let imported = self.preset_store().import_preset_from_file(src_path)?;
        self.refresh_wizard_presets();
        let clusters = self.active_clusters_cloned();
        self.ui.project_wizard.apply_preset(&imported, &clusters);
        self.ui.project_wizard.preset_editor_mode = PresetEditorMode::None;
        self.ui.project_wizard.preset_status =
            Some((format!("Preset '{}' importado", imported.name), false));
        Ok(imported)
    }

    pub(in crate::app) fn poll_project_wizard_tasks(&mut self) {
        let events = self.ui.project_wizard.poll_background();
        let mut should_refresh = false;
        let mut notification: Option<(String, bool)> = None;

        for event in events {
            match event {
                PostCreateEvent::StepFinished {
                    step,
                    outcome,
                    refresh_explorer,
                    ..
                } => {
                    if refresh_explorer {
                        should_refresh = true;
                    }
                    if let PostCreateStepOutcome::Warning { message, .. } = outcome {
                        notification =
                            Some((format!("Aviso em {}: {message}", step.label()), true));
                    }
                }
                PostCreateEvent::Completed(summary) => {
                    if summary.refresh_explorer {
                        should_refresh = true;
                    }
                    if let Some(PostCreateStepOutcome::Warning { message, .. }) =
                        summary.maven_wrapper_result
                    {
                        notification = Some((
                            format!(
                                "Projeto '{}' criado, mas mvnw falhou: {message}",
                                summary.project_name
                            ),
                            true,
                        ));
                    } else if let Some(PostCreateStepOutcome::Warning { message, .. }) =
                        summary.git_result
                    {
                        notification = Some((
                            format!(
                                "Projeto '{}' criado, mas git init falhou: {message}",
                                summary.project_name
                            ),
                            true,
                        ));
                    } else if let Some(PostCreateStepOutcome::Succeeded { .. }) =
                        summary.maven_wrapper_result
                    {
                        notification = Some((
                            format!("Maven Wrapper (mvnw) gerado em '{}'", summary.project_name),
                            false,
                        ));
                    } else if let Some(PostCreateStepOutcome::Succeeded { .. }) = summary.git_result
                    {
                        notification = Some((
                            format!("Repositório Git inicializado em '{}'", summary.project_name),
                            false,
                        ));
                    }
                }
                PostCreateEvent::Started { .. } | PostCreateEvent::StepStarted { .. } => {}
            }
        }

        if should_refresh {
            self.refresh_projects();
        }
        if let Some(note) = notification {
            self.ui.notification = Some(note);
        }
    }

    pub(in crate::app) fn create_project_from_wizard(&mut self) -> Result<PathBuf, String> {
        self.ui.project_wizard.sync_manual_jdk_validation();
        let project_root = match self.ui.project_wizard.resolved_project_root() {
            Ok(root) => root,
            Err(err) => {
                self.ui.project_wizard.error = Some(err.clone());
                return Err(err);
            }
        };

        if let Some(warning) = self.ui.project_wizard.jdk_compatibility_warning() {
            self.ui.project_wizard.error = Some(warning.clone());
            return Err(warning);
        }

        let kind = self.ui.project_wizard.kind;
        let (plan, effective_jdk_home, project_name) = match kind {
            ProjectKind::Java => {
                let config = self.ui.project_wizard.to_java_project_config();
                let plan = scaffold_project(&project_root, &config).inspect_err(|err| {
                    self.ui.project_wizard.error = Some(err.clone());
                })?;
                (plan, config.jdk_home, config.project_name)
            }
            ProjectKind::Maven => {
                let config = self.ui.project_wizard.to_maven_project_config();
                let plan = scaffold_project(&project_root, &config).inspect_err(|err| {
                    self.ui.project_wizard.error = Some(err.clone());
                })?;
                (plan, config.jdk_home, config.project_name)
            }
        };

        if self.ui.project_wizard.save_as_default_projects_dir {
            let trimmed_base = self.ui.project_wizard.base_dir_input.trim();
            if !trimmed_base.is_empty() {
                self.ui.preferences.default_projects_dir = Some(PathBuf::from(trimmed_base));
                self.persist_preferences();
            }
        }

        let selected_cluster_id = self.ui.project_wizard.selected_cluster_id.clone();
        let is_advanced = self.ui.project_wizard.mode == ProjectCreationMode::Advanced;
        let should_run_git_init = is_advanced
            && self.ui.project_wizard.run_git_init
            && self.ui.project_wizard.tools_availability.git.available;
        let should_run_mvnw = kind == ProjectKind::Maven
            && is_advanced
            && self.ui.project_wizard.generate_maven_wrapper
            && self.ui.project_wizard.tools_availability.maven.available;

        self.ensure_active_workspace_for_persistence();
        let canonical_root = canonicalize_project_root(&project_root);

        if let Some(manifest) = self.workspace.active.as_mut() {
            let _ = workspace::add_project(manifest, &canonical_root);
            if effective_jdk_home.is_some() {
                let _ = workspace::set_project_jdk_home(
                    manifest,
                    &canonical_root,
                    effective_jdk_home.clone(),
                );
            }
        }

        if let Some(cluster_id) = selected_cluster_id.as_deref() {
            let scope_ids = self
                .workspace
                .active
                .as_ref()
                .map(|m| m.cluster_ids.clone())
                .unwrap_or_default();
            if self
                .workspace
                .store
                .move_project_to_cluster(&canonical_root, Some(cluster_id), &scope_ids)
                .is_ok()
            {
                self.workspace.refresh_clusters();
                self.explorer
                    .expanded_clusters
                    .insert(cluster_id.to_owned());
            }
        }

        let initial_file_path = plan
            .iter()
            .find(|entry| {
                !entry.is_dir() && entry.relative_path.file_name() == Some("Main.java".as_ref())
            })
            .or_else(|| {
                plan.iter().find(|entry| {
                    !entry.is_dir() && entry.relative_path.file_name() == Some("pom.xml".as_ref())
                })
            })
            .map(|entry| canonical_root.join(&entry.relative_path));
        let expand_target = initial_file_path
            .clone()
            .unwrap_or_else(|| canonical_root.clone());

        self.ui.explorer_open = true;
        self.persist_active_workspace_and_flush();
        self.sync_active_workspace_projects_and_expand(Some(expand_target));
        self.sync_project_jdk_homes();

        if let Some(disk_path) = initial_file_path {
            let _ = self.open_path(disk_path);
        }

        if should_run_git_init || should_run_mvnw {
            let mut request = PostCreateRequest::new(canonical_root.clone(), &project_name);
            request.run_git_init = should_run_git_init;
            request.generate_maven_wrapper = should_run_mvnw;
            request.jdk_home = effective_jdk_home;
            let notify = Arc::clone(&self.notify);
            self.ui.project_wizard.submit_post_create(request, notify);
        }

        self.ui.project_wizard.close();
        let kind_label = match kind {
            ProjectKind::Java => "Java",
            ProjectKind::Maven => "Maven",
        };
        self.ui.notification = Some((
            format!("Projeto {kind_label} '{project_name}' criado e montado no workspace"),
            false,
        ));
        Ok(canonical_root)
    }

    pub(super) fn handle_common_step_action(&mut self, action: CommonStepAction) {
        match action {
            CommonStepAction::BrowseBaseDir => {
                let mut dialog =
                    rfd::FileDialog::new().set_title("Selecionar pasta-base do projeto");
                let cur = self.ui.project_wizard.base_dir_input.trim();
                if !cur.is_empty() {
                    let cur_path = PathBuf::from(cur);
                    if cur_path.is_dir() {
                        dialog = dialog.set_directory(&cur_path);
                    }
                }
                if let Some(folder) = dialog.pick_folder() {
                    self.ui.project_wizard.base_dir_input = folder.display().to_string();
                    self.ui.project_wizard.error = None;
                }
            }
            CommonStepAction::BrowseManualJdk => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Selecionar pasta raiz do JDK (contendo bin/javac)")
                    .pick_folder()
                {
                    self.ui.project_wizard.manual_jdk_input = folder.display().to_string();
                    self.ui.project_wizard.sync_manual_jdk_validation();
                    self.ui.project_wizard.error = None;
                }
            }
            CommonStepAction::ResetManualJdk => {
                self.ui.project_wizard.manual_jdk_input.clear();
                self.ui.project_wizard.sync_manual_jdk_validation();
                self.ui.project_wizard.error = None;
            }
        }
    }

    pub(super) fn handle_java_step_action(&mut self, action: JavaStepAction) {
        match action {
            JavaStepAction::AddClasspathJars => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Selecionar bibliotecas .jar")
                    .add_filter("Bibliotecas Java (JAR)", &["jar"])
                    .pick_files()
                {
                    for file in files {
                        self.ui.project_wizard.add_classpath_jar(file);
                    }
                }
            }
            JavaStepAction::AddClasspathDir => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Selecionar pasta de classes ou JARs")
                    .pick_folder()
                {
                    self.ui.project_wizard.add_classpath_dir(folder);
                }
            }
            JavaStepAction::ToggleWorkspaceLib(path) => {
                self.ui.project_wizard.toggle_workspace_lib(path);
            }
            JavaStepAction::RemoveClasspath(idx) => {
                self.ui.project_wizard.remove_classpath_index(idx);
            }
            JavaStepAction::SetClasspathKind(idx, kind) => {
                self.ui.project_wizard.set_classpath_kind(idx, kind);
            }
        }
    }

    pub(super) fn handle_preset_action(&mut self, action: PresetsBarAction) {
        let result: Result<(), String> = match action {
            PresetsBarAction::Select(id) => {
                let res = self.select_wizard_preset(id.as_deref());
                if res.is_ok() {
                    self.ui.project_wizard.presets_popover_open = false;
                }
                res
            }
            PresetsBarAction::ConfirmSaveNew => {
                let name = self.ui.project_wizard.preset_name_input.clone();
                self.save_wizard_as_new_preset(&name).map(|_| ())
            }
            PresetsBarAction::ConfirmEditSelected => {
                let name = self.ui.project_wizard.preset_name_input.clone();
                self.update_selected_wizard_preset(&name).map(|_| ())
            }
            PresetsBarAction::DuplicateSelected => {
                self.duplicate_selected_wizard_preset().map(|_| ())
            }
            PresetsBarAction::DeleteSelected => self.delete_selected_wizard_preset().map(|_| ()),
            PresetsBarAction::ExportSelected => {
                let default_name = self
                    .ui
                    .project_wizard
                    .selected_preset()
                    .map(|p| format!("{}.bhpreset", slugify_preset_id(&p.name)))
                    .unwrap_or_else(|| "preset.bhpreset".to_owned());
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Exportar preset (.bhpreset)")
                    .set_file_name(&default_name)
                    .add_filter("Preset Black Hole IDE", &["bhpreset"])
                    .save_file()
                {
                    self.export_selected_wizard_preset_to(&path)
                } else {
                    Ok(())
                }
            }
            PresetsBarAction::ImportFile => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Importar preset (.bhpreset)")
                    .add_filter("Preset Black Hole IDE", &["bhpreset"])
                    .pick_file()
                {
                    self.import_wizard_preset_from(&path).map(|_| ())
                } else {
                    Ok(())
                }
            }
        };

        if let Err(err) = result {
            self.ui.project_wizard.preset_status = Some((err, true));
        }
    }
}

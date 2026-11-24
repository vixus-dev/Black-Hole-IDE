use super::BlackHoleApp;
use super::explorer::tree::{
    default_expanded_nodes, expand_ancestors_for_file, expand_project_defaults,
};
use super::state::{EditorState, ExportToast, MissingProjectEntry, PendingWorkspaceSwitch};
use crate::{
    documents::{Document, same_file_path},
    icons::{self, Icon},
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT,
        WARNING, label,
    },
    workspace::{self, MountedProject, WorkspaceManifest},
};
use eframe::egui::{self, Align, Color32, Layout, RichText, Stroke, TextEdit, Vec2};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

impl BlackHoleApp {
    pub(super) fn restore_last_workspace_on_startup(&mut self) {
        self.refresh_workspace_summaries();
        match self.workspace.store.load_last_workspace() {
            Ok(Some(manifest)) => {
                self.activate_workspace_manifest(manifest, false);
            }
            Ok(None) => {
                if let Some(first_id) = self.workspace.summaries.first().map(|s| s.id.clone())
                    && let Ok(manifest) = self.workspace.store.load_workspace(&first_id)
                {
                    self.activate_workspace_manifest(manifest, true);
                    return;
                }
                match self.workspace.store.create_workspace("Workspace Principal") {
                    Ok(mut manifest) => {
                        manifest.settings.show_sample_demo = true;
                        let _ = self.workspace.store.save_workspace(&manifest);
                        self.activate_workspace_manifest(manifest, true);
                    }
                    Err(error) => {
                        self.sync_workspace_libs();
                        self.ui.notification = Some((
                            format!("Não foi possível inicializar o workspace padrão: {error}"),
                            true,
                        ));
                    }
                }
            }
            Err(error) => {
                self.sync_workspace_libs();
                self.ui.notification = Some((
                    format!("Não foi possível restaurar o último workspace: {error}"),
                    true,
                ));
            }
        }
    }

    pub(super) fn ensure_active_workspace_for_persistence(&mut self) {
        if self.workspace.active.is_some() {
            return;
        }
        let show_demo = self.workspace.show_sample_demo;
        let existing_paths: Vec<PathBuf> = self
            .explorer
            .projects
            .iter()
            .map(|p| p.path.clone())
            .collect();
        match self.workspace.store.create_workspace("Workspace Principal") {
            Ok(mut manifest) => {
                manifest.settings.show_sample_demo = show_demo;
                for path in &existing_paths {
                    let _ = workspace::add_project(&mut manifest, path);
                }
                if let Err(error) = self.workspace.store.save_workspace(&manifest) {
                    self.ui.notification = Some((
                        format!("Não foi possível salvar o workspace padrão: {error}"),
                        true,
                    ));
                    return;
                }
                let ws_id = manifest.id.clone();
                let _ = self.workspace.store.set_last_workspace(&ws_id);
                self.workspace.active = Some(manifest);
                self.persist_active_workspace();
                self.sync_workspace_libs();
                self.refresh_workspace_summaries();
            }
            Err(error) => {
                self.ui.notification = Some((
                    format!("Não foi possível criar o workspace padrão: {error}"),
                    true,
                ));
            }
        }
    }

    pub(super) fn remove_sample_demo_from_workspace(&mut self) {
        self.ensure_active_workspace_for_persistence();
        self.workspace.show_sample_demo = false;
        if let Some(manifest) = self.workspace.active.as_mut() {
            manifest.settings.show_sample_demo = false;
        }

        let sample_doc_ids: Vec<u64> = self
            .editor
            .documents
            .iter()
            .filter(|d| d.path.is_none())
            .map(|d| d.id)
            .collect();
        for id in sample_doc_ids {
            self.editor.close_tab(id);
        }

        self.explorer
            .expanded_nodes
            .retain(|key| !key.starts_with("sample://orbit-demo"));
        if self
            .explorer
            .selected
            .as_ref()
            .is_some_and(|s| s.key.starts_with("sample://orbit-demo"))
        {
            self.explorer.selected = None;
        }
        self.ui.palette.invalidate();
        self.persist_active_workspace();
        self.ui.notification = Some(("Exemplo 'orbit-demo' removido do workspace".into(), false));
    }

    pub(super) fn refresh_workspace_summaries(&mut self) {
        self.workspace.summaries = self.workspace.store.list_workspaces();
    }

    pub(super) fn sync_workspace_libs(&mut self) {
        let libs = self
            .workspace
            .active
            .as_ref()
            .map(|manifest| self.workspace.store.list_workspace_lib_jars(&manifest.id))
            .unwrap_or_default();
        self.workspace.libs = libs.clone();
        self.exec.runtime.set_workspace_libs(libs);
    }

    pub(super) fn persist_active_workspace(&mut self) {
        let Some(manifest) = self.workspace.active.as_mut() else {
            return;
        };
        let mut open_files = Vec::new();
        for &tab_id in &self.editor.tabs {
            if let Some(path) = self
                .editor
                .documents
                .iter()
                .find(|d| d.id == tab_id)
                .and_then(|d| d.path.as_ref())
                && !open_files.iter().any(|p: &PathBuf| same_file_path(p, path))
            {
                open_files.push(path.clone());
            }
        }
        let active_file = self
            .editor
            .active_index()
            .and_then(|idx| self.editor.documents[idx].path.clone());

        manifest.settings.font_size = self.ui.font_size.clamp(12.0, 22.0);
        manifest.settings.explorer_open = self.ui.explorer_open;
        manifest.settings.console_open = self.ui.console_open;
        manifest.settings.auto_save_run = self.ui.auto_save_run;
        manifest.settings.show_sample_demo = self.workspace.show_sample_demo;
        manifest.settings.jdk_home = self.exec.runtime.custom_jdk_home();
        manifest.settings.open_files = open_files;
        manifest.settings.active_file = active_file;

        if let Err(error) = self.workspace.store.save_workspace(manifest) {
            self.ui.notification = Some((
                format!("Não foi possível salvar o workspace: {error}"),
                true,
            ));
        } else {
            self.refresh_workspace_summaries();
        }
    }

    pub(super) fn remount_active_workspace(&mut self) {
        let Some(manifest) = self.workspace.active.clone() else {
            return;
        };
        let prev_loaded: Vec<PathBuf> = self
            .explorer
            .projects
            .iter()
            .map(|p| p.path.clone())
            .collect();
        let mounted = workspace::mount_workspace(&manifest);
        let mut loaded = Vec::new();
        let mut missing = Vec::new();
        for project in mounted.projects {
            match project {
                MountedProject::Loaded { root, .. } => {
                    let is_new = !prev_loaded.iter().any(|p| same_file_path(p, &root.path));
                    if is_new {
                        expand_project_defaults(&root, &mut self.explorer.expanded_nodes);
                    }
                    loaded.push(root);
                }
                MountedProject::Missing { reference, reason } => {
                    missing.push(MissingProjectEntry { reference, reason });
                }
            }
        }
        self.explorer.projects = loaded;
        self.workspace.missing_projects = missing;
        self.ui.palette.invalidate();
        self.refresh_workspace_summaries();
    }

    pub(super) fn activate_workspace_manifest(
        &mut self,
        manifest: WorkspaceManifest,
        update_last_state: bool,
    ) {
        let mounted = workspace::mount_workspace(&manifest);
        let mut loaded = Vec::new();
        let mut missing = Vec::new();
        let show_sample_demo = manifest.settings.show_sample_demo;
        self.workspace.show_sample_demo = show_sample_demo;
        self.explorer.expanded_nodes.clear();
        if show_sample_demo {
            self.explorer
                .expanded_nodes
                .extend(default_expanded_nodes());
        }
        for project in mounted.projects {
            match project {
                MountedProject::Loaded { root, .. } => {
                    expand_project_defaults(&root, &mut self.explorer.expanded_nodes);
                    loaded.push(root);
                }
                MountedProject::Missing { reference, reason } => {
                    missing.push(MissingProjectEntry { reference, reason });
                }
            }
        }

        self.explorer.projects = loaded;
        self.workspace.missing_projects = missing;
        self.explorer.selected = None;
        self.explorer.context_menu = None;
        self.explorer.pending_delete = None;

        // Restaura preferências do workspace (CA-EP-09: nunca restaura JVMs ativas)
        self.ui.font_size = manifest.settings.font_size.clamp(12.0, 22.0);
        self.ui.explorer_open = manifest.settings.explorer_open;
        self.ui.console_open = manifest.settings.console_open;
        self.ui.auto_save_run = manifest.settings.auto_save_run;
        match manifest.settings.jdk_home.clone() {
            Some(jdk_home) => {
                self.exec.jdk_path_input = jdk_home.display().to_string();
                if let Err(error) = self.exec.runtime.set_custom_jdk_home(Some(jdk_home)) {
                    self.ui.notification = Some((
                        format!("JDK configurado no workspace indisponível: {error}"),
                        true,
                    ));
                }
            }
            None => {
                self.exec.jdk_path_input.clear();
                let _ = self.exec.runtime.set_custom_jdk_home(None);
            }
        }

        // Reabre abas existentes no disco sem falhar caso algum arquivo tenha sido movido
        self.editor.documents.clear();
        self.editor.tabs.clear();
        self.editor.active = 0;
        self.editor.line = 1;
        self.editor.column = 1;
        self.editor.pending_jump = None;

        for file_path in &manifest.settings.open_files {
            if !file_path.is_file() {
                continue;
            }
            if self.editor.documents.iter().any(|d| {
                d.path
                    .as_ref()
                    .is_some_and(|p| same_file_path(p, file_path))
            }) {
                continue;
            }
            if let Ok(document) = Document::open(self.editor.next_id, file_path) {
                let id = document.id;
                let opened_path = document.path.clone();
                self.editor.next_id += 1;
                self.editor.documents.push(document);
                self.editor.tabs.push(id);
                if let Some(opened_path) = opened_path {
                    expand_ancestors_for_file(
                        &self.explorer.projects,
                        &opened_path,
                        &mut self.explorer.expanded_nodes,
                    );
                }
            }
        }

        if let Some(active_path) = manifest.settings.active_file.as_ref()
            && let Some(id) = self
                .editor
                .documents
                .iter()
                .find(|d| {
                    d.path
                        .as_ref()
                        .is_some_and(|p| same_file_path(p, active_path))
                })
                .map(|d| d.id)
        {
            self.editor.activate(id);
        } else if let Some(&first_tab) = self.editor.tabs.first() {
            self.editor.activate(first_tab);
        } else if show_sample_demo {
            self.editor = EditorState::new_with_samples();
        }

        self.exec.diagnostics.clear();
        self.exec.pre_run_modal = None;
        self.ui.palette.invalidate();

        let workspace_id = manifest.id.clone();
        let workspace_name = manifest.name.clone();
        let missing_count = self.workspace.missing_projects.len();
        self.workspace.active = Some(manifest);

        if update_last_state
            && let Err(error) = self.workspace.store.set_last_workspace(&workspace_id)
        {
            self.ui.notification = Some((
                format!("Workspace aberto, mas falha ao gravar último ativo: {error}"),
                true,
            ));
        }

        self.sync_workspace_libs();
        self.refresh_workspace_summaries();

        if missing_count > 0 {
            self.ui.notification = Some((
                format!(
                    "Workspace '{workspace_name}' carregado ({missing_count} pasta(s) ausente(s) no explorador)"
                ),
                true,
            ));
        }
    }

    pub(super) fn enter_temporary_session(&mut self) {
        self.workspace.active = None;
        self.workspace.show_sample_demo = true;
        self.workspace.missing_projects.clear();
        self.explorer.projects.clear();
        self.explorer.expanded_nodes = default_expanded_nodes();
        self.explorer.selected = None;
        self.explorer.context_menu = None;
        self.explorer.pending_delete = None;
        self.editor = EditorState::new_with_samples();
        self.exec.diagnostics.clear();
        self.exec.pre_run_modal = None;
        self.ui.palette.invalidate();
        self.sync_workspace_libs();
        self.refresh_workspace_summaries();
    }

    pub(super) fn create_and_activate_workspace(
        &mut self,
        name: &str,
        adopt_current_projects: bool,
    ) -> Result<WorkspaceManifest, String> {
        self.persist_active_workspace();

        let existing_project_paths: Vec<PathBuf> = if adopt_current_projects {
            self.explorer
                .projects
                .iter()
                .map(|p| p.path.clone())
                .collect()
        } else {
            Vec::new()
        };
        let mut existing_open_files = Vec::new();
        if adopt_current_projects {
            for &tab_id in &self.editor.tabs {
                if let Some(path) = self
                    .editor
                    .documents
                    .iter()
                    .find(|d| d.id == tab_id)
                    .and_then(|d| d.path.as_ref())
                    && !existing_open_files
                        .iter()
                        .any(|p: &PathBuf| same_file_path(p, path))
                {
                    existing_open_files.push(path.clone());
                }
            }
        }
        let existing_active_file = if adopt_current_projects {
            self.editor
                .active_index()
                .and_then(|idx| self.editor.documents[idx].path.clone())
        } else {
            None
        };

        let mut manifest = self.workspace.store.create_workspace(name)?;
        manifest.settings.font_size = self.ui.font_size.clamp(12.0, 22.0);
        manifest.settings.explorer_open = self.ui.explorer_open;
        manifest.settings.console_open = self.ui.console_open;
        manifest.settings.auto_save_run = self.ui.auto_save_run;
        manifest.settings.show_sample_demo = false;
        manifest.settings.jdk_home = self.exec.runtime.custom_jdk_home();
        manifest.settings.open_files = existing_open_files;
        manifest.settings.active_file = existing_active_file;

        for project_path in &existing_project_paths {
            let _ = workspace::add_project(&mut manifest, project_path);
        }
        self.workspace.store.save_workspace(&manifest)?;
        self.activate_workspace_manifest(manifest.clone(), true);
        self.ui.notification = Some((format!("Workspace '{}' criado", manifest.name), false));
        Ok(manifest)
    }

    pub(super) fn switch_workspace(&mut self, id: &str) -> Result<(), String> {
        if self.workspace.active.as_ref().is_some_and(|m| m.id == id) {
            return Ok(());
        }
        self.persist_active_workspace();
        let manifest = self.workspace.store.load_workspace(id)?;
        let name = manifest.name.clone();
        self.activate_workspace_manifest(manifest, true);
        if self.workspace.missing_projects.is_empty() {
            self.ui.notification = Some((format!("Workspace '{}' aberto", name), false));
        }
        Ok(())
    }

    pub(super) fn request_switch_workspace(&mut self, id: &str, name: String) {
        if self.workspace.active.as_ref().is_some_and(|m| m.id == id) {
            return;
        }
        if self.editor.documents.iter().any(|d| d.is_dirty()) {
            self.workspace.pending_switch = Some(PendingWorkspaceSwitch {
                target_id: id.to_owned(),
                target_name: name,
            });
            return;
        }
        if let Err(error) = self.switch_workspace(id) {
            self.failure(error);
        }
    }

    pub(super) fn rename_workspace_by_id(
        &mut self,
        id: &str,
        new_name: &str,
    ) -> Result<WorkspaceManifest, String> {
        let updated = self.workspace.store.rename_workspace(id, new_name)?;
        if let Some(active) = self.workspace.active.as_mut()
            && active.id == id
        {
            active.name = updated.name.clone();
            active.updated_at_epoch_secs = updated.updated_at_epoch_secs;
        }
        self.refresh_workspace_summaries();
        self.ui.notification = Some((
            format!("Workspace renomeado para '{}'", updated.name),
            false,
        ));
        Ok(updated)
    }

    pub(super) fn delete_workspace_by_id(&mut self, id: &str) -> Result<(), String> {
        let was_active = self.workspace.active.as_ref().is_some_and(|m| m.id == id);
        self.workspace.store.delete_workspace(id)?;
        if self.workspace.confirm_delete_id.as_deref() == Some(id) {
            self.workspace.confirm_delete_id = None;
        }
        if self.workspace.rename_target_id.as_deref() == Some(id) {
            self.workspace.rename_target_id = None;
            self.workspace.rename_input.clear();
        }
        if was_active {
            match self.workspace.store.load_last_workspace() {
                Ok(Some(next_manifest)) => {
                    self.activate_workspace_manifest(next_manifest, false);
                }
                _ => {
                    self.enter_temporary_session();
                }
            }
        } else {
            self.refresh_workspace_summaries();
        }
        self.ui.notification = Some((
            "Workspace excluído (pastas de projetos em disco foram preservadas)".into(),
            false,
        ));
        Ok(())
    }

    pub(super) fn relocate_missing_project(
        &mut self,
        old_path: &Path,
        new_path: &Path,
    ) -> Result<(), String> {
        let Some(manifest) = self.workspace.active.as_mut() else {
            return Err("Nenhum workspace ativo para realocar o projeto.".to_owned());
        };
        workspace::relocate_project(manifest, old_path, new_path)?;
        self.persist_active_workspace();
        self.remount_active_workspace();
        if self
            .explorer
            .selected
            .as_ref()
            .and_then(|s| s.disk_path.as_ref())
            .is_some_and(|p| same_file_path(p, old_path))
        {
            self.explorer.selected = None;
        }
        self.ui.notification = Some(("Projeto realocado com sucesso no workspace".into(), false));
        Ok(())
    }

    pub(super) fn relocate_missing_project_dialog(&mut self, old_path: PathBuf) {
        if let Some(new_folder) = rfd::FileDialog::new()
            .set_title("Selecionar nova pasta do projeto")
            .pick_folder()
            && let Err(error) = self.relocate_missing_project(&old_path, &new_folder)
        {
            self.failure(error);
        }
    }

    pub(super) fn import_workspace_lib_jar(&mut self, src_jar: &Path) -> Result<PathBuf, String> {
        let Some(ws_id) = self.workspace.active.as_ref().map(|m| m.id.clone()) else {
            return Err(
                "Crie ou abra um workspace antes de adicionar bibliotecas .jar.".to_owned(),
            );
        };
        let imported = self.workspace.store.import_lib_jar(&ws_id, src_jar)?;
        self.sync_workspace_libs();
        let jar_name = imported
            .file_name()
            .unwrap_or(imported.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.ui.notification = Some((
            format!("Biblioteca '{jar_name}' adicionada ao workspace"),
            false,
        ));
        Ok(imported)
    }

    pub(super) fn remove_workspace_lib_jar(&mut self, jar_name: &str) -> Result<(), String> {
        let Some(ws_id) = self.workspace.active.as_ref().map(|m| m.id.clone()) else {
            return Err("Nenhum workspace ativo para remover a biblioteca.".to_owned());
        };
        self.workspace.store.remove_lib_jar(&ws_id, jar_name)?;
        self.sync_workspace_libs();
        self.ui.notification = Some((
            format!("Biblioteca '{jar_name}' removida do workspace"),
            false,
        ));
        Ok(())
    }

    pub(super) fn export_active_workspace_jar(&mut self) -> Result<PathBuf, String> {
        let Some(manifest) = self.workspace.active.clone() else {
            return Err(
                "Crie ou abra um workspace antes de exportar o JAR do workspace.".to_owned(),
            );
        };
        let mounted = workspace::mount_workspace(&manifest);
        let jar_path = self
            .workspace
            .store
            .export_workspace_jar(&manifest, &mounted)?;
        let display_path = jar_path.display().to_string();
        self.explorer.export_toast = Some(ExportToast {
            title: "JAR do workspace exportado".to_owned(),
            detail: display_path.clone(),
            expires_at: Instant::now() + Duration::from_secs(6),
        });
        self.ui.notification = Some((format!("JAR exportado em {display_path}"), false));
        Ok(jar_path)
    }

    pub(super) fn open_workspace_manager(&mut self) {
        self.refresh_workspace_summaries();
        self.sync_workspace_libs();
        self.workspace.create_adopt_current =
            self.workspace.active.is_none() && !self.explorer.projects.is_empty();
        self.workspace.rename_target_id = None;
        self.workspace.rename_input.clear();
        self.workspace.confirm_delete_id = None;
        self.workspace.pending_switch = None;
        self.workspace.manager_open = true;
    }

    pub(super) fn close_workspace_manager(&mut self) {
        self.workspace.manager_open = false;
        self.workspace.rename_target_id = None;
        self.workspace.rename_input.clear();
        self.workspace.confirm_delete_id = None;
        self.workspace.pending_switch = None;
    }

    pub(super) fn workspace_manager_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.manager_open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let modal_w = (viewport.width() - 64.).clamp(560., 760.);
        let modal_h = (viewport.height() - 88.).clamp(430., 560.);

        enum ManagerAction {
            Switch { id: String, name: String },
            SaveAndSwitch(String),
            DiscardAndSwitch(String),
            CancelSwitch,
            Create { name: String, adopt: bool },
            StartRename { id: String, current_name: String },
            CommitRename { id: String, new_name: String },
            CancelRename,
            AskDelete(String),
            ConfirmDelete(String),
            CancelDelete,
            ExportWorkspaceJar,
            ImportFolder,
            AddLibJar,
            RemoveLibJar(String),
        }

        let mut actions: Vec<ManagerAction> = Vec::new();
        let mut open = self.workspace.manager_open;
        let summaries = self.workspace.summaries.clone();
        let active_manifest = self.workspace.active.clone();
        let loaded_count = self.explorer.projects.len();
        let missing_count = self.workspace.missing_projects.len();
        let libs = self.workspace.libs.clone();
        let pending_switch = self.workspace.pending_switch.clone();
        let rename_target_id = self.workspace.rename_target_id.clone();
        let confirm_delete_id = self.workspace.confirm_delete_id.clone();

        egui::Window::new("Gerenciar Workspaces")
            .id(egui::Id::unique("workspace-manager-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(modal_w, modal_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                // Banner de confirmação caso existam arquivos com alterações não salvas ao trocar workspace
                if let Some(pending) = &pending_switch {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(42, 37, 29))
                        .stroke(Stroke::new(1., WARNING.gamma_multiply(0.75)))
                        .corner_radius(7)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                icons::draw_inline(ui, Icon::StatusError, 15., WARNING);
                                ui.label(
                                    RichText::new(format!(
                                        "Existem alterações não salvas antes de abrir '{}'.",
                                        pending.target_name
                                    ))
                                    .size(12.5)
                                    .color(TEXT),
                                );
                            });
                            ui.add_space(6.);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Salvar e trocar").strong().color(CANVAS),
                                        )
                                        .fill(ACCENT),
                                    )
                                    .clicked()
                                {
                                    actions.push(ManagerAction::SaveAndSwitch(
                                        pending.target_id.clone(),
                                    ));
                                }
                                if ui.button("Descartar e trocar").clicked() {
                                    actions.push(ManagerAction::DiscardAndSwitch(
                                        pending.target_id.clone(),
                                    ));
                                }
                                if ui.button("Cancelar").clicked() {
                                    actions.push(ManagerAction::CancelSwitch);
                                }
                            });
                        });
                    ui.add_space(8.);
                }

                let total_w = ui.available_width();
                let left_w = (total_w * 0.47).clamp(250., 345.);
                let right_w = (total_w - left_w - 12.).max(250.);
                let body_h = (ui.available_height() - 4.).max(260.);

                ui.horizontal_top(|ui| {
                    // Coluna Esquerda: lista de workspaces + criação de novo workspace
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.horizontal(|ui| {
                                label(ui, "WORKSPACES SALVOS", MUTED, 11.);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    label(ui, format!("{}", summaries.len()), SECONDARY, 11.);
                                });
                            });
                            ui.add_space(6.);

                            let create_box_h = if loaded_count > 0 { 116. } else { 90. };
                            let list_h = (body_h - create_box_h - 32.).max(110.);

                            egui::Frame::new()
                                .fill(EDITOR)
                                .stroke(Stroke::new(1., BORDER))
                                .corner_radius(7)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt("workspace-list-scroll")
                                        .max_height(list_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if summaries.is_empty() {
                                                ui.add_space(10.);
                                                ui.label(
                                                    RichText::new(
                                                        "Nenhum workspace salvo ainda.\nCrie um abaixo para persistir projetos, preferências e bibliotecas.",
                                                    )
                                                    .size(12.)
                                                    .color(MUTED),
                                                );
                                                return;
                                            }
                                            for summary in &summaries {
                                                let is_active = active_manifest
                                                    .as_ref()
                                                    .is_some_and(|m| m.id == summary.id);
                                                let card_fill = if is_active {
                                                    Color32::from_rgb(28, 52, 65)
                                                } else {
                                                    SURFACE
                                                };
                                                let card_stroke = if is_active {
                                                    Stroke::new(1., ACCENT.gamma_multiply(0.75))
                                                } else {
                                                    Stroke::new(1., BORDER)
                                                };
                                                egui::Frame::new()
                                                    .fill(card_fill)
                                                    .stroke(card_stroke)
                                                    .corner_radius(6)
                                                    .inner_margin(egui::Margin::symmetric(9, 7))
                                                    .show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        let is_renaming =
                                                            rename_target_id.as_deref()
                                                                == Some(summary.id.as_str());
                                                        let is_confirming_delete =
                                                            confirm_delete_id.as_deref()
                                                                == Some(summary.id.as_str());

                                                        if is_renaming {
                                                            ui.add(
                                                                TextEdit::singleline(
                                                                    &mut self
                                                                        .workspace
                                                                        .rename_input,
                                                                )
                                                                .hint_text("Novo nome…")
                                                                .desired_width(f32::INFINITY),
                                                            );
                                                            ui.add_space(4.);
                                                            ui.horizontal(|ui| {
                                                                let can_save = !self
                                                                    .workspace
                                                                    .rename_input
                                                                    .trim()
                                                                    .is_empty();
                                                                if ui
                                                                    .add_enabled(
                                                                        can_save,
                                                                        egui::Button::new(
                                                                            RichText::new("Salvar")
                                                                                .size(11.5)
                                                                                .color(CANVAS),
                                                                        )
                                                                        .fill(ACCENT),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    actions.push(
                                                                        ManagerAction::CommitRename {
                                                                            id: summary.id.clone(),
                                                                            new_name: self
                                                                                .workspace
                                                                                .rename_input
                                                                                .clone(),
                                                                        },
                                                                    );
                                                                }
                                                                if ui
                                                                    .button(
                                                                        RichText::new("Cancelar")
                                                                            .size(11.5),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    actions.push(
                                                                        ManagerAction::CancelRename,
                                                                    );
                                                                }
                                                            });
                                                        } else {
                                                            ui.horizontal(|ui| {
                                                                icons::draw_inline(
                                                                    ui,
                                                                    Icon::Project,
                                                                    14.,
                                                                    if is_active {
                                                                        ACCENT
                                                                    } else {
                                                                        SECONDARY
                                                                    },
                                                                );
                                                                ui.label(
                                                                    RichText::new(&summary.name)
                                                                        .size(13.)
                                                                        .strong()
                                                                        .color(TEXT),
                                                                );
                                                                if is_active {
                                                                    ui.with_layout(
                                                                        Layout::right_to_left(
                                                                            Align::Center,
                                                                        ),
                                                                        |ui| {
                                                                            label(
                                                                                ui, "ATIVO", ACCENT,
                                                                                10.5,
                                                                            );
                                                                        },
                                                                    );
                                                                }
                                                            });
                                                            let proj_word =
                                                                if summary.project_count == 1 {
                                                                    "projeto"
                                                                } else {
                                                                    "projetos"
                                                                };
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{} {proj_word} · {}",
                                                                    summary.project_count,
                                                                    summary.id
                                                                ))
                                                                .size(11.)
                                                                .color(MUTED),
                                                            );
                                                            ui.add_space(4.);

                                                            if is_confirming_delete {
                                                                ui.label(
                                                                    RichText::new(
                                                                        "Remove apenas metadados. Pastas de projetos em disco NÃO serão apagadas.",
                                                                    )
                                                                    .size(11.)
                                                                    .color(WARNING),
                                                                );
                                                                ui.add_space(4.);
                                                                ui.horizontal(|ui| {
                                                                    if ui
                                                                        .add(
                                                                            egui::Button::new(
                                                                                RichText::new(
                                                                                    "Confirmar",
                                                                                )
                                                                                .size(11.5)
                                                                                .color(TEXT),
                                                                            )
                                                                            .fill(
                                                                                Color32::from_rgb(
                                                                                    138, 42, 54,
                                                                                ),
                                                                            )
                                                                            .stroke(Stroke::new(
                                                                                1., ERROR,
                                                                            )),
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        actions.push(
                                                                            ManagerAction::ConfirmDelete(
                                                                                summary.id.clone(),
                                                                            ),
                                                                        );
                                                                    }
                                                                    if ui
                                                                        .button(
                                                                            RichText::new(
                                                                                "Cancelar",
                                                                            )
                                                                            .size(11.5),
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        actions.push(
                                                                            ManagerAction::CancelDelete,
                                                                        );
                                                                    }
                                                                });
                                                            } else {
                                                                ui.horizontal(|ui| {
                                                                    if !is_active
                                                                        && ui
                                                                            .add(
                                                                                egui::Button::new(
                                                                                    RichText::new(
                                                                                        "Abrir",
                                                                                    )
                                                                                    .size(11.5)
                                                                                    .color(CANVAS),
                                                                                )
                                                                                .fill(ACCENT),
                                                                            )
                                                                            .clicked()
                                                                    {
                                                                        actions.push(
                                                                            ManagerAction::Switch {
                                                                                id: summary
                                                                                    .id
                                                                                    .clone(),
                                                                                name: summary
                                                                                    .name
                                                                                    .clone(),
                                                                            },
                                                                        );
                                                                    }
                                                                    if ui
                                                                        .button(
                                                                            RichText::new(
                                                                                "Renomear",
                                                                            )
                                                                            .size(11.5),
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        actions.push(
                                                                            ManagerAction::StartRename {
                                                                                id: summary
                                                                                    .id
                                                                                    .clone(),
                                                                                current_name:
                                                                                    summary
                                                                                        .name
                                                                                        .clone(),
                                                                            },
                                                                        );
                                                                    }
                                                                    if ui
                                                                        .button(
                                                                            RichText::new("Excluir")
                                                                                .size(11.5)
                                                                                .color(ERROR),
                                                                        )
                                                                        .on_hover_text(
                                                                            "Remove o workspace sem apagar pastas de projetos no disco",
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        actions.push(
                                                                            ManagerAction::AskDelete(
                                                                                summary.id.clone(),
                                                                            ),
                                                                        );
                                                                    }
                                                                });
                                                            }
                                                        }
                                                    });
                                                ui.add_space(6.);
                                            }
                                        });
                                });

                            ui.add_space(8.);
                            egui::Frame::new()
                                .fill(RAISED.gamma_multiply(0.75))
                                .stroke(Stroke::new(1., BORDER))
                                .corner_radius(7)
                                .inner_margin(egui::Margin::same(9))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    label(ui, "NOVO WORKSPACE", MUTED, 10.5);
                                    ui.add_space(4.);
                                    let name_resp = ui.add(
                                        TextEdit::singleline(&mut self.workspace.create_name)
                                            .hint_text("Ex.: Backend Java 21…")
                                            .desired_width(f32::INFINITY),
                                    );
                                    if loaded_count > 0 {
                                        ui.add_space(2.);
                                        ui.checkbox(
                                            &mut self.workspace.create_adopt_current,
                                            format!(
                                                "Incluir {} pasta(s) aberta(s) atualmente",
                                                loaded_count
                                            ),
                                        );
                                    }
                                    ui.add_space(4.);
                                    let can_create = !self.workspace.create_name.trim().is_empty();
                                    let submit_enter = can_create
                                        && name_resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    let create_btn = ui.add_enabled(
                                        can_create,
                                        egui::Button::new(
                                            RichText::new("Criar workspace")
                                                .size(12.)
                                                .strong()
                                                .color(if can_create { CANVAS } else { SECONDARY }),
                                        )
                                        .fill(if can_create { ACCENT } else { RAISED }),
                                    );
                                    if create_btn.clicked() || submit_enter {
                                        actions.push(ManagerAction::Create {
                                            name: self.workspace.create_name.clone(),
                                            adopt: loaded_count > 0
                                                && self.workspace.create_adopt_current,
                                        });
                                    }
                                });
                        },
                    );

                    ui.add_space(10.);

                    // Coluna Direita: detalhes do workspace ativo, exportar JAR e libs/*.jar
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            if let Some(manifest) = &active_manifest {
                                label(ui, "WORKSPACE ATIVO", MUTED, 11.);
                                ui.add_space(6.);

                                egui::Frame::new()
                                    .fill(EDITOR)
                                    .stroke(Stroke::new(1., BORDER))
                                    .corner_radius(7)
                                    .inner_margin(egui::Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            icons::draw_inline(ui, Icon::Project, 16., ACCENT);
                                            ui.label(
                                                RichText::new(&manifest.name)
                                                    .size(15.)
                                                    .strong()
                                                    .color(TEXT),
                                            );
                                        });
                                        ui.add_space(2.);
                                        let status_line = if missing_count > 0 {
                                            format!(
                                                "{loaded_count} projeto(s) carregado(s) · {missing_count} ausente(s)"
                                            )
                                        } else {
                                            format!("{loaded_count} projeto(s) carregado(s)")
                                        };
                                        ui.label(
                                            RichText::new(status_line).size(12.).color(
                                                if missing_count > 0 {
                                                    WARNING
                                                } else {
                                                    SUCCESS
                                                },
                                            ),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "Artefato JAR: workspaces/{}/jars/{}.jar",
                                                manifest.id, manifest.id
                                            ))
                                            .monospace()
                                            .size(10.5)
                                            .color(MUTED),
                                        );
                                        ui.add_space(8.);
                                        ui.horizontal_wrapped(|ui| {
                                            let can_export_jar = loaded_count > 0;
                                            let export_resp = ui
                                                .add_enabled(
                                                    can_export_jar,
                                                    egui::Button::new(
                                                        RichText::new("Exportar JAR do workspace")
                                                            .size(12.)
                                                            .strong()
                                                            .color(if can_export_jar {
                                                                CANVAS
                                                            } else {
                                                                SECONDARY
                                                            }),
                                                    )
                                                    .fill(if can_export_jar {
                                                        WARNING
                                                    } else {
                                                        RAISED
                                                    }),
                                                )
                                                .on_disabled_hover_text(
                                                    "Adicione ao menos um projeto carregado para exportar o JAR do workspace.",
                                                );
                                            if export_resp.clicked() {
                                                actions.push(ManagerAction::ExportWorkspaceJar);
                                            }
                                            if ui
                                                .button(RichText::new("Importar pasta…").size(12.))
                                                .clicked()
                                            {
                                                actions.push(ManagerAction::ImportFolder);
                                            }
                                        });
                                    });

                                ui.add_space(10.);
                                ui.horizontal(|ui| {
                                    label(ui, "BIBLIOTECAS DO WORKSPACE (libs/*.jar)", MUTED, 11.);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Adicionar .jar…")
                                                        .size(11.5)
                                                        .color(CANVAS),
                                                )
                                                .fill(ACCENT),
                                            )
                                            .clicked()
                                        {
                                            actions.push(ManagerAction::AddLibJar);
                                        }
                                    });
                                });
                                ui.add_space(3.);
                                ui.label(
                                    RichText::new(
                                        "JARs importados aqui entram automaticamente no classpath de compilação e execução deste workspace.",
                                    )
                                    .size(11.5)
                                    .color(SECONDARY),
                                );
                                ui.add_space(6.);

                                let libs_h = (ui.available_height() - 4.).max(100.);
                                egui::Frame::new()
                                    .fill(EDITOR)
                                    .stroke(Stroke::new(1., BORDER))
                                    .corner_radius(7)
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt("workspace-libs-scroll")
                                            .max_height(libs_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                if libs.is_empty() {
                                                    ui.add_space(8.);
                                                    ui.label(
                                                        RichText::new(
                                                            "Nenhuma biblioteca .jar configurada em libs/.",
                                                        )
                                                        .size(12.)
                                                        .color(MUTED),
                                                    );
                                                    return;
                                                }
                                                for jar_path in &libs {
                                                    let jar_name = jar_path
                                                        .file_name()
                                                        .unwrap_or(jar_path.as_os_str())
                                                        .to_string_lossy()
                                                        .into_owned();
                                                    egui::Frame::new()
                                                        .fill(SURFACE)
                                                        .stroke(Stroke::new(1., BORDER))
                                                        .corner_radius(5)
                                                        .inner_margin(egui::Margin::symmetric(8, 5))
                                                        .show(ui, |ui| {
                                                            ui.horizontal(|ui| {
                                                                icons::draw_inline(
                                                                    ui,
                                                                    Icon::Archive,
                                                                    14.,
                                                                    WARNING,
                                                                );
                                                                ui.label(
                                                                    RichText::new(&jar_name)
                                                                        .size(12.5)
                                                                        .color(TEXT),
                                                                )
                                                                .on_hover_text(
                                                                    jar_path.display().to_string(),
                                                                );
                                                                ui.with_layout(
                                                                    Layout::right_to_left(
                                                                        Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        if icons::small_button(
                                                                            ui,
                                                                            Icon::Trash,
                                                                            "Remover biblioteca do workspace",
                                                                            22.,
                                                                            ERROR,
                                                                        )
                                                                        .clicked()
                                                                        {
                                                                            actions.push(
                                                                                ManagerAction::RemoveLibJar(
                                                                                    jar_name.clone(),
                                                                                ),
                                                                            );
                                                                        }
                                                                    },
                                                                );
                                                            });
                                                        });
                                                    ui.add_space(4.);
                                                }
                                            });
                                    });
                            } else {
                                label(ui, "SESSÃO TEMPORÁRIA", MUTED, 11.);
                                ui.add_space(6.);
                                egui::Frame::new()
                                    .fill(EDITOR)
                                    .stroke(Stroke::new(1., BORDER))
                                    .corner_radius(7)
                                    .inner_margin(egui::Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new("Sem workspace persistente ativo")
                                                .size(14.)
                                                .strong()
                                                .color(TEXT),
                                        );
                                        ui.add_space(6.);
                                        ui.label(
                                            RichText::new(
                                                "Você está na sessão temporária (com o exemplo orbit-demo). Crie um workspace ao lado ou abra um existente para salvar múltiplos projetos, preferências, bibliotecas libs/*.jar e exportar JARs do workspace.",
                                            )
                                            .size(12.5)
                                            .color(SECONDARY),
                                        );
                                        if loaded_count > 0 {
                                            ui.add_space(8.);
                                            ui.label(
                                                RichText::new(format!(
                                                    "● {loaded_count} pasta(s) aberta(s) nesta sessão podem ser incorporadas ao criar um novo workspace."
                                                ))
                                                .size(12.)
                                                .color(ACCENT),
                                            );
                                        }
                                    });
                            }
                        },
                    );
                });
            });

        if !open {
            self.close_workspace_manager();
        }

        for action in actions {
            match action {
                ManagerAction::Switch { id, name } => {
                    self.request_switch_workspace(&id, name);
                }
                ManagerAction::SaveAndSwitch(target_id) => {
                    let dirty_ids: Vec<u64> = self
                        .editor
                        .documents
                        .iter()
                        .filter(|d| d.is_dirty())
                        .map(|d| d.id)
                        .collect();
                    let mut all_saved = true;
                    for doc_id in dirty_ids {
                        if !self.save_document(doc_id, false) {
                            all_saved = false;
                            break;
                        }
                    }
                    if all_saved {
                        self.workspace.pending_switch = None;
                        if let Err(error) = self.switch_workspace(&target_id) {
                            self.failure(error);
                        }
                    }
                }
                ManagerAction::DiscardAndSwitch(target_id) => {
                    self.workspace.pending_switch = None;
                    if let Err(error) = self.switch_workspace(&target_id) {
                        self.failure(error);
                    }
                }
                ManagerAction::CancelSwitch => {
                    self.workspace.pending_switch = None;
                }
                ManagerAction::Create { name, adopt } => {
                    match self.create_and_activate_workspace(&name, adopt) {
                        Ok(_) => {
                            self.workspace.create_name.clear();
                            self.workspace.create_adopt_current = false;
                        }
                        Err(error) => self.failure(error),
                    }
                }
                ManagerAction::StartRename { id, current_name } => {
                    self.workspace.confirm_delete_id = None;
                    self.workspace.rename_target_id = Some(id);
                    self.workspace.rename_input = current_name;
                }
                ManagerAction::CommitRename { id, new_name } => {
                    match self.rename_workspace_by_id(&id, &new_name) {
                        Ok(_) => {
                            self.workspace.rename_target_id = None;
                            self.workspace.rename_input.clear();
                        }
                        Err(error) => self.failure(error),
                    }
                }
                ManagerAction::CancelRename => {
                    self.workspace.rename_target_id = None;
                    self.workspace.rename_input.clear();
                }
                ManagerAction::AskDelete(id) => {
                    self.workspace.rename_target_id = None;
                    self.workspace.confirm_delete_id = Some(id);
                }
                ManagerAction::ConfirmDelete(id) => {
                    if let Err(error) = self.delete_workspace_by_id(&id) {
                        self.failure(error);
                    }
                }
                ManagerAction::CancelDelete => {
                    self.workspace.confirm_delete_id = None;
                }
                ManagerAction::ExportWorkspaceJar => {
                    if let Err(error) = self.export_active_workspace_jar() {
                        self.failure(error);
                    }
                }
                ManagerAction::ImportFolder => {
                    self.folder_dialog();
                }
                ManagerAction::AddLibJar => {
                    if let Some(jar_path) = rfd::FileDialog::new()
                        .set_title("Adicionar biblioteca .jar ao workspace")
                        .add_filter("Java Archive", &["jar"])
                        .pick_file()
                        && let Err(error) = self.import_workspace_lib_jar(&jar_path)
                    {
                        self.failure(error);
                    }
                }
                ManagerAction::RemoveLibJar(jar_name) => {
                    if let Err(error) = self.remove_workspace_lib_jar(&jar_name) {
                        self.failure(error);
                    }
                }
            }
        }
    }
}

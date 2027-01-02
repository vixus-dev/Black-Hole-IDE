use super::super::BlackHoleApp;
use super::super::explorer::tree::default_expanded_nodes;
use super::super::split::SplitLayout;
use super::super::state::{EditorState, ExportToast, PendingWorkspaceSwitch};
use crate::documents::{Document, normalized_path_key, same_file_path};
use crate::workspace::{self, TreeScanJobKind, WorkspaceManifest};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

impl BlackHoleApp {
    /// Sincroniza os projetos do workspace ativo reaproveitando árvores já carregadas em memória
    /// e agendando em background a leitura apenas de projetos novos ou ainda não carregados.
    pub(in crate::app) fn sync_active_workspace_projects(&mut self) {
        self.sync_active_workspace_projects_and_expand(None);
    }

    pub(in crate::app) fn sync_active_workspace_projects_and_expand(
        &mut self,
        expand_after_scan: Option<PathBuf>,
    ) {
        let Some(manifest) = self.workspace.active.clone() else {
            return;
        };
        let mut existing_by_key: std::collections::HashMap<String, crate::documents::FileNode> =
            std::mem::take(&mut self.explorer.projects)
                .into_iter()
                .map(|root| (normalized_path_key(&root.path), root))
                .collect();

        let mut loaded = Vec::with_capacity(manifest.projects.len());
        let mut projects_to_scan = Vec::new();
        for reference in &manifest.projects {
            let key = normalized_path_key(&reference.path);
            if let Some(mut root) = existing_by_key.remove(&key) {
                root.name = reference.display_name();
                loaded.push(root);
            } else {
                projects_to_scan.push(reference.clone());
            }
        }
        let active_keys: HashSet<String> = manifest
            .projects
            .iter()
            .map(|r| normalized_path_key(&r.path))
            .collect();
        self.workspace
            .missing_projects
            .retain(|entry| active_keys.contains(&normalized_path_key(&entry.reference.path)));
        self.explorer.projects = loaded;
        self.explorer.invalidate_tree_cache();
        self.ui.palette.invalidate();
        self.sync_lsp_workspace();

        if projects_to_scan.is_empty() {
            self.cancel_pending_tree_scan();
            if let Some(path) = expand_after_scan {
                self.reveal_path_in_explorer(&path);
            }
        } else {
            self.schedule_tree_scan(
                TreeScanJobKind::SyncNewProjects {
                    workspace_id: manifest.id,
                    projects_to_scan,
                },
                expand_after_scan,
            );
        }
    }

    pub(in crate::app) fn remount_active_workspace(&mut self) {
        self.remount_active_workspace_and_expand(None);
    }

    pub(in crate::app) fn remount_active_workspace_and_expand(
        &mut self,
        expand_after_scan: Option<PathBuf>,
    ) {
        let Some(manifest) = self.workspace.active.clone() else {
            return;
        };
        if manifest.projects.is_empty() {
            self.cancel_pending_tree_scan();
            self.explorer.projects.clear();
            self.workspace.missing_projects.clear();
            self.explorer.invalidate_tree_cache();
            self.ui.palette.invalidate();
            self.refresh_workspace_summaries();
            return;
        }
        self.schedule_tree_scan(
            TreeScanJobKind::MountWorkspace {
                workspace_id: manifest.id,
                workspace_name: manifest.name,
                projects: manifest.projects,
                prune_missing: false,
                show_refresh_notification: false,
                show_missing_notification: false,
            },
            expand_after_scan,
        );
    }

    pub(in crate::app) fn activate_workspace_manifest(
        &mut self,
        manifest: WorkspaceManifest,
        update_last_state: bool,
    ) {
        self.workspace.refresh_clusters();
        let show_sample_demo = manifest.settings.show_sample_demo;
        self.workspace.show_sample_demo = show_sample_demo;
        self.explorer.expanded_nodes.clear();
        if show_sample_demo {
            self.explorer
                .expanded_nodes
                .extend(default_expanded_nodes());
        }

        self.explorer.projects.clear();
        self.workspace.missing_projects.clear();
        self.explorer.invalidate_tree_cache();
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
                self.exec.runtime.set_custom_jdk_home_async(Some(jdk_home));
            }
            None => {
                self.exec.jdk_path_input.clear();
                self.exec.runtime.set_custom_jdk_home_async(None);
            }
        }

        // Reabre abas existentes no disco sem falhar caso algum arquivo tenha sido movido
        self.editor.documents.clear();
        self.editor.markdown_modes.clear();
        self.editor.markdown_cache.clear();
        self.editor.metrics_cache.clear();
        self.editor.code_editor.clear();
        self.editor.highlight_cache.clear();
        self.code_assist.clear();
        self.editor.media.clear_panes();
        self.editor.tabs.clear();
        self.editor.active = 0;
        self.editor.line = 1;
        self.editor.column = 1;
        self.editor.pending_jump = None;
        self.editor.pending_jump_pane = None;

        let mut file_idx_to_doc = Vec::with_capacity(manifest.settings.open_files.len());
        for file_path in &manifest.settings.open_files {
            if !file_path.is_file() {
                file_idx_to_doc.push(0);
                continue;
            }
            if let Some(existing_id) = self
                .editor
                .documents
                .iter()
                .find(|d| {
                    d.path
                        .as_ref()
                        .is_some_and(|p| same_file_path(p, file_path))
                })
                .map(|d| d.id)
            {
                file_idx_to_doc.push(existing_id);
                continue;
            }
            if let Ok(document) = Document::open(self.editor.next_id, file_path) {
                let id = document.id;
                self.editor.next_id += 1;
                self.editor.documents.push(document);
                self.editor.tabs.push(id);
                file_idx_to_doc.push(id);
            } else {
                file_idx_to_doc.push(0);
            }
        }

        let restored_split = manifest.settings.split_layout.as_deref().and_then(|spec| {
            SplitLayout::from_spec(spec, &file_idx_to_doc, self.ui.console_open).ok()
        });

        if let Some(layout) = restored_split {
            if self.editor.documents.is_empty()
                && show_sample_demo
                && manifest.settings.open_files.is_empty()
            {
                self.reset_editor_with_samples();
                self.code_assist.clear();
                self.editor.layout.ensure_console(self.ui.console_open);
            } else {
                self.editor.layout = layout;
                self.editor.sync_from_layout();
            }
        } else {
            let tabs = self.editor.tabs.clone();
            let active_id = manifest
                .settings
                .active_file
                .as_ref()
                .and_then(|active_path| {
                    self.editor
                        .documents
                        .iter()
                        .find(|d| {
                            d.path
                                .as_ref()
                                .is_some_and(|p| same_file_path(p, active_path))
                        })
                        .map(|d| d.id)
                })
                .or_else(|| tabs.first().copied())
                .unwrap_or(0);
            if tabs.is_empty() && show_sample_demo {
                self.reset_editor_with_samples();
                self.code_assist.clear();
                self.editor.layout.ensure_console(self.ui.console_open);
            } else {
                self.editor
                    .reset_layout_single(tabs, active_id, self.ui.console_open);
            }
        }

        self.exec.diagnostics.clear();
        self.exec.pre_run_modal = None;
        self.ui.palette.invalidate();

        let workspace_id = manifest.id.clone();
        let workspace_name = manifest.name.clone();
        let projects_to_mount = manifest.projects.clone();
        self.workspace.active = Some(manifest);
        self.workspace.selected_workspace_id = Some(workspace_id.clone());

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
        self.prewarm_active_project_snapshot();

        if projects_to_mount.is_empty() {
            self.cancel_pending_tree_scan();
        } else {
            let expand_after_scan = self
                .editor
                .active_index()
                .and_then(|idx| self.editor.documents[idx].path.clone());
            self.schedule_tree_scan(
                TreeScanJobKind::MountWorkspace {
                    workspace_id,
                    workspace_name,
                    projects: projects_to_mount,
                    prune_missing: false,
                    show_refresh_notification: false,
                    show_missing_notification: true,
                },
                expand_after_scan,
            );
        }
    }

    pub(in crate::app) fn enter_temporary_session(&mut self) {
        self.cancel_pending_tree_scan();
        self.workspace.active = None;
        self.workspace.show_sample_demo = true;
        self.workspace.missing_projects.clear();
        self.explorer.projects.clear();
        self.explorer.expanded_nodes = default_expanded_nodes();
        self.explorer.invalidate_tree_cache();
        self.explorer.selected = None;
        self.explorer.context_menu = None;
        self.explorer.pending_delete = None;
        self.reset_editor_with_samples();
        self.code_assist.clear();
        self.exec.diagnostics.clear();
        self.exec.pre_run_modal = None;
        self.ui.palette.invalidate();
        self.sync_workspace_libs();
        self.refresh_workspace_summaries();
        self.prewarm_active_project_snapshot();
    }

    fn reset_editor_with_samples(&mut self) {
        let catalog = self.editor.code_editor.template_catalog().clone();
        self.editor = EditorState::new_with_samples(Arc::clone(&self.notify));
        self.editor.code_editor.set_template_catalog(catalog);
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::app) fn create_and_activate_workspace(
        &mut self,
        name: &str,
        adopt_current_projects: bool,
    ) -> Result<WorkspaceManifest, String> {
        self.persist_active_workspace_and_flush();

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

    pub(in crate::app) fn switch_workspace(&mut self, id: &str) -> Result<(), String> {
        if self.workspace.active.as_ref().is_some_and(|m| m.id == id) {
            return Ok(());
        }
        self.persist_active_workspace_and_flush();
        let manifest = self.workspace.store.load_workspace(id)?;
        let name = manifest.name.clone();
        self.activate_workspace_manifest(manifest, true);
        if self.workspace.missing_projects.is_empty() {
            self.ui.notification = Some((format!("Workspace '{}' aberto", name), false));
        }
        Ok(())
    }

    pub(in crate::app) fn request_switch_workspace(&mut self, id: &str, name: String) {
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

    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::app) fn rename_workspace_by_id(
        &mut self,
        id: &str,
        new_name: &str,
    ) -> Result<WorkspaceManifest, String> {
        self.flush_workspace_persistence();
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

    pub(in crate::app) fn delete_workspace_by_id(&mut self, id: &str) -> Result<(), String> {
        let was_active = self.workspace.active.as_ref().is_some_and(|m| m.id == id);
        self.workspace.persister.cancel_pending(id);
        self.flush_workspace_persistence();
        self.workspace.store.delete_workspace(id)?;
        if self.workspace.confirm_delete_id.as_deref() == Some(id) {
            self.workspace.confirm_delete_id = None;
        }
        if self.workspace.rename_target_id.as_deref() == Some(id) {
            self.workspace.rename_target_id = None;
            self.workspace.rename_input.clear();
        }
        if self.workspace.edit_modal.open && self.workspace.edit_modal.original_id == id {
            self.workspace.edit_modal.reset();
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
        if self.workspace.selected_workspace_id.as_deref() == Some(id) {
            self.workspace.selected_workspace_id = self
                .workspace
                .active
                .as_ref()
                .map(|m| m.id.clone())
                .or_else(|| self.workspace.summaries.first().map(|s| s.id.clone()));
        }
        self.ui.notification = Some((
            "Workspace excluído (pastas de projetos em disco foram preservadas)".into(),
            false,
        ));
        Ok(())
    }

    pub(in crate::app) fn relocate_missing_project(
        &mut self,
        old_path: &Path,
        new_path: &Path,
    ) -> Result<(), String> {
        let Some(manifest) = self.workspace.active.as_mut() else {
            return Err("Nenhum workspace ativo para realocar o projeto.".to_owned());
        };
        workspace::relocate_project(manifest, old_path, new_path)?;
        self.persist_active_workspace_and_flush();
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

    pub(in crate::app) fn relocate_missing_project_dialog(&mut self, old_path: PathBuf) {
        if let Some(new_folder) = rfd::FileDialog::new()
            .set_title("Selecionar nova pasta do projeto")
            .pick_folder()
            && let Err(error) = self.relocate_missing_project(&old_path, &new_folder)
        {
            self.failure(error);
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::app) fn import_workspace_lib_jar(
        &mut self,
        src_jar: &Path,
    ) -> Result<PathBuf, String> {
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

    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::app) fn remove_workspace_lib_jar(
        &mut self,
        jar_name: &str,
    ) -> Result<(), String> {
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

    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::app) fn export_active_workspace_zip(&mut self) -> Result<PathBuf, String> {
        let Some(manifest) = self.workspace.active.clone() else {
            return Err(
                "Crie ou abra um workspace antes de exportar o ZIP do workspace.".to_owned(),
            );
        };
        let mounted = workspace::mount_workspace(&manifest);
        let zip_path = self
            .workspace
            .store
            .export_workspace_zip(&manifest, &mounted)?;
        let display_path = zip_path.display().to_string();
        self.explorer.export_toast = Some(ExportToast {
            title: "ZIP do workspace exportado".to_owned(),
            detail: display_path.clone(),
            expires_at: Instant::now() + Duration::from_secs(6),
        });
        self.ui.notification = Some((format!("ZIP exportado em {display_path}"), false));
        Ok(zip_path)
    }
}

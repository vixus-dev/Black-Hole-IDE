use super::super::BlackHoleApp;
use super::super::state::ClusterDraftState;
use crate::documents::same_file_path;
use crate::workspace::{self, Cluster, WorkspaceManifest};
use std::collections::HashSet;
use std::path::PathBuf;

impl BlackHoleApp {
    pub(in crate::app) fn open_new_workspace_wizard(&mut self) {
        self.workspace.refresh_clusters();
        self.workspace.wizard.reset();
        self.workspace.wizard.open = true;
    }

    pub(in crate::app) fn close_new_workspace_wizard(&mut self) {
        self.workspace.wizard.open = false;
        self.workspace.wizard.error = None;
    }

    pub(in crate::app) fn create_workspace_from_wizard(
        &mut self,
        empty: bool,
    ) -> Result<WorkspaceManifest, String> {
        let name = self.workspace.wizard.name.trim().to_owned();
        if name.is_empty() {
            let err = "Informe um nome para o novo workspace.".to_owned();
            self.workspace.wizard.error = Some(err.clone());
            return Err(err);
        }

        let selected_paths = if empty {
            Vec::new()
        } else {
            self.workspace.wizard.selected_project_paths.clone()
        };
        let selected_clusters = if empty {
            Vec::new()
        } else {
            self.workspace.wizard.selected_cluster_ids.clone()
        };

        self.persist_active_workspace_and_flush();

        let mut manifest = match self.workspace.store.create_workspace(&name) {
            Ok(m) => m,
            Err(error) => {
                self.workspace.wizard.error = Some(error.clone());
                return Err(error);
            }
        };

        manifest.settings.font_size = self.ui.font_size.clamp(12.0, 22.0);
        manifest.settings.explorer_open = self.ui.explorer_open;
        manifest.settings.console_open = self.ui.console_open;
        manifest.settings.auto_save_run = self.ui.auto_save_run;
        manifest.settings.show_sample_demo = false;
        manifest.settings.jdk_home = self.exec.runtime.custom_jdk_home();

        for path in &selected_paths {
            let _ = workspace::add_project(&mut manifest, path);
        }

        self.workspace.refresh_clusters();
        let all_clusters = self.workspace.clusters.clone();
        for cluster_id in &selected_clusters {
            if let Some(cluster) = all_clusters
                .iter()
                .find(|c| &c.id == cluster_id && c.is_global())
            {
                let _ = workspace::import_cluster_into_workspace(&mut manifest, cluster);
            }
        }

        if let Err(error) = self.workspace.store.save_workspace(&manifest) {
            self.workspace.wizard.error = Some(error.clone());
            return Err(error);
        }

        self.activate_workspace_manifest(manifest.clone(), true);
        self.workspace.selected_workspace_id = Some(manifest.id.clone());
        self.workspace.wizard.reset();
        self.workspace.wizard.open = false;

        let msg = if manifest.projects.is_empty() && manifest.cluster_ids.is_empty() {
            format!("Workspace vazio '{}' criado", manifest.name)
        } else {
            format!(
                "Workspace '{}' criado ({} projeto(s), {} cluster(s))",
                manifest.name,
                manifest.projects.len(),
                manifest.cluster_ids.len()
            )
        };
        self.ui.notification = Some((msg, false));
        Ok(manifest)
    }

    pub(in crate::app) fn open_edit_workspace(&mut self, id: &str) -> Result<(), String> {
        self.workspace.refresh_clusters();
        let manifest = if self
            .workspace
            .active
            .as_ref()
            .is_some_and(|active| active.id == id)
        {
            self.persist_active_workspace_and_flush();
            self.workspace.active.clone().unwrap()
        } else {
            self.flush_workspace_persistence();
            self.workspace.store.load_workspace(id)?
        };
        self.workspace.edit_modal.open_from_manifest(&manifest);
        Ok(())
    }

    pub(in crate::app) fn close_edit_workspace(&mut self) {
        self.workspace.edit_modal.reset();
    }

    pub(in crate::app) fn save_edit_workspace_cluster_draft(&mut self) -> Result<Cluster, String> {
        let draft = self.workspace.edit_modal.cluster_draft.clone();
        let trimmed_name = draft.name_input.trim();
        if let Err(err) = workspace::validate_cluster_name(trimmed_name) {
            self.workspace.edit_modal.cluster_draft.error = Some(err.clone());
            return Err(err);
        }

        let workspace_id = self.workspace.edit_modal.original_id.clone();
        let local_workspace_id = if draft.is_local {
            Some(workspace_id.clone())
        } else {
            None
        };
        let scope_cluster_ids = self.workspace.edit_modal.attached_cluster_ids.clone();

        let saved = if let Some(editing_id) = draft.editing_cluster_id.as_deref() {
            self.flush_workspace_persistence();
            let updated = Cluster {
                id: editing_id.to_owned(),
                name: trimmed_name.to_owned(),
                project_paths: draft.selected_project_paths.clone(),
                bg_color: draft.bg_color,
                accent_color: draft.accent_color,
                preset_id: draft.preset_id.clone(),
                local_workspace_id,
            };
            self.workspace.store.save_cluster_for_workspace(
                &updated,
                &workspace_id,
                &scope_cluster_ids,
            )
        } else {
            self.workspace.store.create_cluster_with_scope(
                trimmed_name,
                draft.bg_color,
                draft.accent_color,
                draft.preset_id.clone(),
                draft.selected_project_paths.clone(),
                local_workspace_id,
                &scope_cluster_ids,
            )
        };

        match saved {
            Ok(cluster) => {
                if !self.workspace.edit_modal.is_cluster_attached(&cluster.id) {
                    self.workspace
                        .edit_modal
                        .attached_cluster_ids
                        .push(cluster.id.clone());
                }
                self.workspace.refresh_clusters();
                self.refresh_workspace_summaries();
                self.workspace.edit_modal.cluster_draft_open = false;
                self.workspace.edit_modal.cluster_draft = ClusterDraftState::default();
                Ok(cluster)
            }
            Err(err) => {
                self.workspace.edit_modal.cluster_draft.error = Some(err.clone());
                Err(err)
            }
        }
    }

    pub(in crate::app) fn commit_edit_workspace(&mut self) -> Result<WorkspaceManifest, String> {
        let original_id = self.workspace.edit_modal.original_id.clone();
        let new_id = self.workspace.edit_modal.id_input.trim().to_owned();
        let new_name = self.workspace.edit_modal.name_input.trim().to_owned();

        if new_name.is_empty() {
            let err = "O nome do workspace não pode estar vazio.".to_owned();
            self.workspace.edit_modal.error = Some(err.clone());
            return Err(err);
        }
        if let Err(err) = workspace::validate_workspace_id(&new_id) {
            self.workspace.edit_modal.error = Some(err.clone());
            return Err(err);
        }

        // Valida IDs dos projetos mantidos antes de gravar qualquer alteração em disco
        let mut seen_project_ids: HashSet<String> = HashSet::new();
        for entry in &self.workspace.edit_modal.projects {
            if entry.removed {
                continue;
            }
            let pid = entry.id_input.trim();
            if let Err(err) = workspace::validate_project_id(pid) {
                self.workspace.edit_modal.error = Some(err.clone());
                return Err(err);
            }
            if !seen_project_ids.insert(pid.to_owned()) {
                let err = format!("Identificador de projeto duplicado neste workspace: '{pid}'.");
                self.workspace.edit_modal.error = Some(err.clone());
                return Err(err);
            }
        }

        let is_active = self
            .workspace
            .active
            .as_ref()
            .is_some_and(|m| m.id == original_id);
        if is_active {
            self.persist_active_workspace_and_flush();
        } else {
            self.flush_workspace_persistence();
        }

        let mut manifest =
            match self
                .workspace
                .store
                .update_workspace_identity(&original_id, &new_id, &new_name)
            {
                Ok(updated) => updated,
                Err(err) => {
                    self.workspace.edit_modal.error = Some(err.clone());
                    return Err(err);
                }
            };

        let entries = self.workspace.edit_modal.projects.clone();
        let selected_new_paths = self.workspace.edit_modal.selected_new_paths.clone();
        let attached_cluster_ids = self.workspace.edit_modal.attached_cluster_ids.clone();
        let prev_cluster_ids = manifest.cluster_ids.clone();

        // 1. Remove projetos marcados para remoção
        let mut removed_paths: Vec<PathBuf> = Vec::new();
        for entry in &entries {
            if entry.removed {
                workspace::remove_project(&mut manifest, &entry.path);
                removed_paths.push(entry.path.clone());
            }
        }

        // 2. Adiciona projetos recém-adicionados diretamente na lista editável
        for entry in &entries {
            if entry.removed {
                continue;
            }
            if !manifest
                .projects
                .iter()
                .any(|existing| same_file_path(&existing.path, &entry.path))
                && let Err(err) = workspace::add_project(&mut manifest, &entry.path)
            {
                self.workspace.edit_modal.error = Some(err.clone());
                return Err(err);
            }
        }

        // 3. Aplica renomeações e novos IDs em duas passagens seguras (suporta troca de IDs entre projetos)
        for entry in &entries {
            if entry.removed {
                continue;
            }
            let pid = entry.id_input.trim();
            let folder_name = entry
                .path
                .file_name()
                .unwrap_or(entry.path.as_os_str())
                .to_string_lossy();
            let trimmed_label = entry.name_input.trim();
            let label_opt = if trimmed_label.is_empty() || trimmed_label == folder_name.as_ref() {
                None
            } else {
                Some(trimmed_label.to_owned())
            };
            if let Some(proj) = manifest
                .projects
                .iter_mut()
                .find(|existing| same_file_path(&existing.path, &entry.path))
            {
                proj.id = pid.to_owned();
                proj.label = label_opt;
            }
        }

        // 4. Adiciona projetos marcados na descoberta por pasta (caso o usuário salve direto)
        for new_path in &selected_new_paths {
            let _ = workspace::add_project(&mut manifest, new_path);
        }

        // 5. Atualiza clusters vinculados ao workspace
        self.workspace.refresh_clusters();
        let all_clusters = self.workspace.clusters.clone();
        manifest.cluster_ids.clear();
        for cluster_id in &attached_cluster_ids {
            if let Some(cluster) = all_clusters
                .iter()
                .find(|c| &c.id == cluster_id && c.is_visible_in_workspace(&manifest.id))
            {
                let was_already_attached = prev_cluster_ids.iter().any(|id| id == cluster_id);
                if was_already_attached {
                    let _ = workspace::attach_cluster(&mut manifest, cluster_id);
                } else {
                    let _ = workspace::attach_cluster(&mut manifest, &cluster.id);
                    for path in &cluster.project_paths {
                        if !removed_paths.iter().any(|r| same_file_path(r, path)) {
                            let _ = workspace::add_project(&mut manifest, path);
                        }
                    }
                }
            }
        }

        if let Err(err) = self.workspace.store.save_workspace(&manifest) {
            self.workspace.edit_modal.error = Some(err.clone());
            return Err(err);
        }

        self.workspace.selected_workspace_id = Some(manifest.id.clone());
        if is_active {
            self.workspace.active = Some(manifest.clone());
            self.remount_active_workspace();
            self.sync_workspace_libs();
        } else {
            self.refresh_workspace_summaries();
        }

        self.workspace.edit_modal.reset();
        self.ui.notification = Some((format!("Workspace '{}' atualizado", manifest.name), false));
        Ok(manifest)
    }
}

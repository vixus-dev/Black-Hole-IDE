use super::super::BlackHoleApp;
use super::super::state::PendingClose;
use crate::documents::normalized_path_key;
use crate::workspace::{self, TreeScanJobKind};
use std::collections::HashSet;
use std::path::PathBuf;
#[cfg(test)]
use std::time::{Duration, Instant};

impl BlackHoleApp {
    pub(in crate::app) fn restore_last_workspace_on_startup(&mut self) {
        if let Ok(prefs) = self.workspace.store.load_preferences() {
            self.ui.preferences = prefs;
        }
        self.lsp.apply_tool_preferences(
            self.ui.preferences.jdtls_manual_path.clone(),
            self.ui.preferences.jdtls_server_jdk_home.clone(),
        );
        self.workspace.refresh_clusters();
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

    pub(in crate::app) fn ensure_active_workspace_for_persistence(&mut self) {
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

    pub(in crate::app) fn remove_sample_demo_from_workspace(&mut self) {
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
            if matches!(
                self.ui.pending_close,
                Some(PendingClose::Tab(pending_id)) if pending_id == id
            ) {
                self.ui.pending_close = None;
            }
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

    pub(in crate::app) fn refresh_workspace_summaries(&mut self) {
        self.workspace.summaries = self.workspace.store.list_workspaces();
    }

    pub(in crate::app) fn sync_workspace_libs(&mut self) {
        let libs = self
            .workspace
            .active
            .as_ref()
            .map(|manifest| self.workspace.store.list_workspace_lib_jars(&manifest.id))
            .unwrap_or_default();
        self.workspace.libs = libs.clone();
        self.exec.runtime.set_workspace_libs(libs);
        self.sync_project_jdk_homes();
    }

    pub(in crate::app) fn sync_project_jdk_homes(&mut self) {
        let entries = self
            .workspace
            .active
            .as_ref()
            .map(|manifest| {
                manifest
                    .projects
                    .iter()
                    .map(|p| (p.path.clone(), p.jdk_home.clone()))
                    .collect()
            })
            .unwrap_or_default();
        self.exec.runtime.set_project_jdk_homes(entries);
        self.sync_lsp_workspace();
    }

    pub(in crate::app) fn sync_lsp_workspace(&mut self) {
        if let Some(manifest) = self.workspace.active.as_ref() {
            self.lsp.configure_workspace(
                manifest.id.clone(),
                &manifest.projects,
                manifest.settings.jdk_home.clone(),
                self.workspace.libs.clone(),
            );
        } else {
            self.lsp
                .configure_workspace("temp".to_owned(), &[], None, Vec::new());
        }
    }

    pub(in crate::app) fn persist_preferences(&mut self) {
        if let Err(error) = self.workspace.store.save_preferences(&self.ui.preferences) {
            self.ui.notification = Some((
                format!("Não foi possível salvar preferências da IDE: {error}"),
                true,
            ));
        }
    }

    pub(in crate::app) fn persist_active_workspace(&mut self) {
        let Some(manifest) = self.workspace.active.as_mut() else {
            return;
        };
        let mut open_files = Vec::new();
        let mut seen_open_keys = HashSet::new();
        let mut doc_to_file_idx = std::collections::HashMap::new();
        for &tab_id in &self.editor.tabs {
            if let Some(path) = self
                .editor
                .documents
                .iter()
                .find(|d| d.id == tab_id)
                .and_then(|d| d.path.as_ref())
            {
                let key = normalized_path_key(path);
                if seen_open_keys.insert(key.clone()) {
                    let idx = open_files.len();
                    open_files.push(path.clone());
                    doc_to_file_idx.insert(tab_id, idx);
                } else if let Some(existing_idx) = open_files
                    .iter()
                    .position(|p| normalized_path_key(p) == key)
                {
                    doc_to_file_idx.insert(tab_id, existing_idx);
                }
            }
        }
        let active_file = self
            .editor
            .active_index()
            .and_then(|idx| self.editor.documents[idx].path.clone());
        let split_layout = self
            .editor
            .layout
            .serialize_spec(&|doc_id| doc_to_file_idx.get(&doc_id).copied());

        manifest.settings.font_size = self.ui.font_size.clamp(12.0, 22.0);
        manifest.settings.explorer_open = self.ui.explorer_open;
        manifest.settings.console_open = self.ui.console_open;
        manifest.settings.auto_save_run = self.ui.auto_save_run;
        manifest.settings.show_sample_demo = self.workspace.show_sample_demo;
        manifest.settings.jdk_home = self.exec.runtime.custom_jdk_home();
        manifest.settings.open_files = open_files;
        manifest.settings.active_file = active_file;
        manifest.settings.split_layout = split_layout;

        if let Err(error) = self.workspace.persister.schedule(manifest.clone()) {
            self.ui.notification = Some((
                format!("Não foi possível salvar o workspace: {error}"),
                true,
            ));
        } else if let Some(summary) = self
            .workspace
            .summaries
            .iter_mut()
            .find(|s| s.id == manifest.id)
        {
            summary.name = manifest.name.clone();
            summary.project_count = manifest.projects.len();
            summary.cluster_count = manifest.cluster_ids.len();
            summary.updated_at_epoch_secs = manifest.updated_at_epoch_secs;
        } else {
            self.refresh_workspace_summaries();
        }
    }

    pub(in crate::app) fn flush_workspace_persistence(&mut self) {
        if let Err(error) = self.workspace.persister.flush() {
            self.ui.notification = Some((
                format!("Não foi possível salvar o workspace: {error}"),
                true,
            ));
        }
    }

    pub(in crate::app) fn persist_active_workspace_and_flush(&mut self) {
        self.persist_active_workspace();
        self.flush_workspace_persistence();
    }

    pub(in crate::app) fn schedule_tree_scan(
        &mut self,
        kind: TreeScanJobKind,
        expand_after_scan: Option<PathBuf>,
    ) {
        let generation =
            self.explorer
                .tree_worker
                .submit(self.project_tree_filter(), kind, expand_after_scan);
        self.explorer.tree_scan_gen = generation;
        self.explorer.tree_scan_in_progress = true;
    }

    pub(in crate::app) fn cancel_pending_tree_scan(&mut self) {
        self.explorer.tree_scan_gen = self.explorer.tree_worker.cancel_current();
        self.explorer.tree_scan_in_progress = false;
    }

    pub(in crate::app) fn poll_background_workspace_tasks(&mut self) {
        let persist_errors = self.workspace.persister.take_async_errors();
        if let Some(last_err) = persist_errors.into_iter().last() {
            self.ui.notification = Some((
                format!("Não foi possível salvar o workspace: {last_err}"),
                true,
            ));
        }
        while let Some(response) = self.explorer.tree_worker.try_recv() {
            if response.generation != self.explorer.tree_scan_gen {
                continue;
            }
            self.apply_tree_scan_response(response);
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn wait_for_tree_scan(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.explorer.tree_scan_in_progress {
            self.poll_background_workspace_tasks();
            if !self.explorer.tree_scan_in_progress {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "tempo esgotado aguardando varredura assíncrona da árvore de projetos"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

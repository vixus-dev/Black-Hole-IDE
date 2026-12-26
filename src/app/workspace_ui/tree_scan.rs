use super::super::BlackHoleApp;
use super::super::explorer::tree::expand_ancestors_for_file;
use super::super::state::MissingProjectEntry;
use crate::documents::{normalized_path_key, same_file_path};
use crate::workspace::{self, MountedProject, TreeScanJobKind, TreeScanResponse};

impl BlackHoleApp {
    pub(super) fn apply_tree_scan_response(&mut self, response: TreeScanResponse) {
        self.explorer.tree_scan_in_progress = false;
        let expand_after_scan = response.expand_after_scan;

        match response.kind {
            TreeScanJobKind::MountWorkspace {
                workspace_id,
                workspace_name,
                prune_missing,
                show_refresh_notification,
                show_missing_notification,
                ..
            } => {
                if !self
                    .workspace
                    .active
                    .as_ref()
                    .is_some_and(|m| m.id == workspace_id)
                {
                    return;
                }
                let mut loaded = Vec::new();
                let mut missing = Vec::new();
                let mut removed_paths = Vec::new();
                for project in response.results {
                    match project {
                        MountedProject::Loaded {
                            reference,
                            mut root,
                        } => {
                            root.name = reference.display_name();
                            loaded.push(root);
                        }
                        MountedProject::Missing { reference, reason } => {
                            if prune_missing {
                                removed_paths.push(reference.path);
                            } else {
                                missing.push(MissingProjectEntry { reference, reason });
                            }
                        }
                    }
                }

                if prune_missing {
                    let mut removed_count = 0usize;
                    let mut kept_dirty_tabs = 0usize;
                    if !removed_paths.is_empty() {
                        if let Some(manifest) = self.workspace.active.as_mut() {
                            for path in &removed_paths {
                                if workspace::remove_project(manifest, path) {
                                    removed_count += 1;
                                }
                            }
                        }
                        for path in &removed_paths {
                            kept_dirty_tabs += self.prune_explorer_refs_under_path(path);
                        }
                        self.persist_active_workspace_and_flush();
                        self.sync_project_jdk_homes();
                    }
                    self.explorer.projects = loaded;
                    self.workspace.missing_projects.clear();
                    self.explorer.invalidate_tree_cache();
                    self.ui.palette.invalidate();
                    self.refresh_workspace_summaries();
                    if show_refresh_notification {
                        let message = if removed_count > 0 {
                            if kept_dirty_tabs > 0 {
                                format!(
                                    "Workspace atualizado ({removed_count} pasta(s) ausente(s) removida(s) · {kept_dirty_tabs} aba(s) não salva(s) mantida(s))"
                                )
                            } else {
                                format!(
                                    "Workspace atualizado ({removed_count} pasta(s) ausente(s) removida(s))"
                                )
                            }
                        } else {
                            "Workspace atualizado".to_owned()
                        };
                        self.ui.notification = Some((message, false));
                    }
                } else {
                    let missing_count = missing.len();
                    self.explorer.projects = loaded;
                    self.workspace.missing_projects = missing;
                    self.explorer.invalidate_tree_cache();
                    self.ui.palette.invalidate();
                    self.refresh_workspace_summaries();
                    if show_missing_notification && missing_count > 0 {
                        self.ui.notification = Some((
                            format!(
                                "Workspace '{workspace_name}' carregado ({missing_count} pasta(s) ausente(s) no explorador)"
                            ),
                            true,
                        ));
                    }
                }
            }
            TreeScanJobKind::SyncNewProjects { workspace_id, .. } => {
                let Some(manifest) = self.workspace.active.clone() else {
                    return;
                };
                if manifest.id != workspace_id {
                    return;
                }
                let mut loaded_by_key: std::collections::HashMap<
                    String,
                    crate::documents::FileNode,
                > = std::mem::take(&mut self.explorer.projects)
                    .into_iter()
                    .map(|root| (normalized_path_key(&root.path), root))
                    .collect();
                let mut missing_by_key: std::collections::HashMap<String, MissingProjectEntry> =
                    std::mem::take(&mut self.workspace.missing_projects)
                        .into_iter()
                        .map(|entry| (normalized_path_key(&entry.reference.path), entry))
                        .collect();

                for project in response.results {
                    match project {
                        MountedProject::Loaded {
                            reference,
                            mut root,
                        } => {
                            let key = normalized_path_key(&reference.path);
                            root.name = reference.display_name();
                            missing_by_key.remove(&key);
                            loaded_by_key.insert(key, root);
                        }
                        MountedProject::Missing { reference, reason } => {
                            let key = normalized_path_key(&reference.path);
                            loaded_by_key.remove(&key);
                            missing_by_key.insert(key, MissingProjectEntry { reference, reason });
                        }
                    }
                }

                let mut ordered_loaded = Vec::with_capacity(manifest.projects.len());
                let mut ordered_missing = Vec::new();
                for reference in &manifest.projects {
                    let key = normalized_path_key(&reference.path);
                    if let Some(mut root) = loaded_by_key.remove(&key) {
                        root.name = reference.display_name();
                        ordered_loaded.push(root);
                    } else if let Some(entry) = missing_by_key.remove(&key) {
                        ordered_missing.push(entry);
                    }
                }

                self.explorer.projects = ordered_loaded;
                self.workspace.missing_projects = ordered_missing;
                self.explorer.invalidate_tree_cache();
                self.ui.palette.invalidate();
                self.prewarm_active_project_snapshot();
            }
            TreeScanJobKind::RefreshStandalone {
                prune_missing,
                show_refresh_notification,
                ..
            } => {
                if self.workspace.active.is_some() {
                    return;
                }
                if prune_missing {
                    let mut kept = Vec::new();
                    let mut removed_paths = Vec::new();
                    for project in response.results {
                        match project {
                            MountedProject::Loaded { root, .. } => kept.push(root),
                            MountedProject::Missing { reference, .. } => {
                                removed_paths.push(reference.path);
                            }
                        }
                    }
                    let removed_count = removed_paths.len();
                    let mut kept_dirty_tabs = 0usize;
                    for path in &removed_paths {
                        kept_dirty_tabs += self.prune_explorer_refs_under_path(path);
                    }
                    self.explorer.projects = kept;
                    self.workspace.missing_projects.clear();
                    self.explorer.invalidate_tree_cache();
                    self.ui.palette.invalidate();
                    if show_refresh_notification {
                        let message = if removed_count > 0 {
                            if kept_dirty_tabs > 0 {
                                format!(
                                    "Explorador atualizado ({removed_count} pasta(s) ausente(s) removida(s) · {kept_dirty_tabs} aba(s) não salva(s) mantida(s))"
                                )
                            } else {
                                format!(
                                    "Explorador atualizado ({removed_count} pasta(s) ausente(s) removida(s))"
                                )
                            }
                        } else {
                            "Explorador atualizado".to_owned()
                        };
                        self.ui.notification = Some((message, false));
                    }
                } else {
                    let mut prior_by_key: std::collections::HashMap<
                        String,
                        crate::documents::FileNode,
                    > = std::mem::take(&mut self.explorer.projects)
                        .into_iter()
                        .map(|root| (normalized_path_key(&root.path), root))
                        .collect();
                    let mut updated = Vec::with_capacity(response.results.len());
                    for project in response.results {
                        match project {
                            MountedProject::Loaded { root, .. } => {
                                prior_by_key.remove(&normalized_path_key(&root.path));
                                updated.push(root);
                            }
                            MountedProject::Missing { reference, .. } => {
                                if let Some(old) =
                                    prior_by_key.remove(&normalized_path_key(&reference.path))
                                {
                                    updated.push(old);
                                }
                            }
                        }
                    }
                    self.explorer.projects = updated;
                    self.explorer.invalidate_tree_cache();
                    self.ui.palette.invalidate();
                }
            }
            TreeScanJobKind::AddStandaloneProject { .. } => {
                if self.workspace.active.is_some() {
                    return;
                }
                if let Some(project) = response.results.into_iter().next() {
                    match project {
                        MountedProject::Loaded { root, .. } => {
                            if !self
                                .explorer
                                .projects
                                .iter()
                                .any(|p| same_file_path(&p.path, &root.path))
                            {
                                let root_path = root.path.clone();
                                self.explorer.projects.push(root);
                                self.explorer.invalidate_tree_cache();
                                self.ui.palette.invalidate();
                                self.exec.runtime.prewarm_project_snapshot(
                                    root_path,
                                    None,
                                    None,
                                    Vec::new(),
                                );
                            }
                            self.ui.explorer_open = true;
                            self.ui.notification = Some((
                                "Projeto importado para o explorador desta sessão".into(),
                                false,
                            ));
                        }
                        MountedProject::Missing { reason, .. } => self.failure(reason),
                    }
                }
            }
        }

        if let Some(path) = expand_after_scan {
            expand_ancestors_for_file(
                &self.explorer.projects,
                &path,
                &mut self.explorer.expanded_nodes,
            );
        }
    }
}

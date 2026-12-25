use super::super::BlackHoleApp;
use super::super::state::{
    ExplorerClipboard, ExplorerSelection, ExportToast, NewItemMockKind, PendingClose, PendingDelete,
};
use super::tree::{ExplorerNodeKind, disk_node_key, expand_ancestors_for_file};
use crate::{
    documents::{read_project_tree_with_options, same_file_path},
    explorer_ops::{self, ExportFormat, ExportSource},
    workspace::{self, Cluster, MountedProject},
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

impl BlackHoleApp {
    pub(in crate::app) fn open_new_cluster_dialog(&mut self, initial_project: Option<PathBuf>) {
        self.ensure_active_workspace_for_persistence();
        self.workspace.refresh_clusters();
        let active_cluster_ids = self
            .workspace
            .active
            .as_ref()
            .map(|m| m.cluster_ids.as_slice())
            .unwrap_or(&[]);
        let initial: Vec<PathBuf> = initial_project
            .into_iter()
            .filter(|path| {
                !workspace::is_project_in_other_cluster(
                    &self.workspace.clusters,
                    active_cluster_ids,
                    None,
                    path,
                )
            })
            .collect();
        self.workspace.cluster_dialog.open_for_create(initial);
    }

    pub(in crate::app) fn open_edit_cluster_dialog(&mut self, cluster_id: &str) {
        self.workspace.refresh_clusters();
        if let Some(cluster) = self.workspace.find_cluster(cluster_id).cloned() {
            self.workspace.cluster_dialog.open_for_edit(&cluster);
        } else {
            self.ui.notification = Some(("Cluster não encontrado".into(), true));
        }
    }

    pub(in crate::app) fn save_cluster_dialog(&mut self) {
        let name = self.workspace.cluster_dialog.name_input.trim().to_owned();
        if let Err(error) = workspace::validate_cluster_name(&name) {
            self.workspace.cluster_dialog.error = Some(error);
            return;
        }
        self.ensure_active_workspace_for_persistence();
        let bg_color = self.workspace.cluster_dialog.bg_color;
        let accent_color = self.workspace.cluster_dialog.accent_color;
        let preset_id = self.workspace.cluster_dialog.preset_id.clone();
        let selected_paths = self.workspace.cluster_dialog.selected_project_paths.clone();
        let editing_id = self.workspace.cluster_dialog.editing_cluster_id.clone();
        let is_local = self.workspace.cluster_dialog.is_local;

        let active_ws_id = self.workspace.active.as_ref().map(|m| m.id.clone());
        let local_workspace_id = if is_local { active_ws_id.clone() } else { None };
        let mut scope_ids = self
            .workspace
            .active
            .as_ref()
            .map(|m| m.cluster_ids.clone())
            .unwrap_or_default();

        let saved_cluster = if let Some(id) = editing_id {
            if !scope_ids.iter().any(|existing| existing == &id) {
                scope_ids.push(id.clone());
            }
            let updated = Cluster {
                id,
                name: name.clone(),
                project_paths: selected_paths.clone(),
                bg_color,
                accent_color,
                preset_id,
                local_workspace_id,
            };
            let save_result = if let Some(ws_id) = active_ws_id.as_deref() {
                self.workspace
                    .store
                    .save_cluster_for_workspace(&updated, ws_id, &scope_ids)
            } else {
                self.workspace.store.save_cluster(&updated)
            };
            match save_result {
                Ok(cluster) => cluster,
                Err(error) => {
                    self.workspace.cluster_dialog.error = Some(error);
                    return;
                }
            }
        } else {
            match self.workspace.store.create_cluster_with_scope(
                &name,
                bg_color,
                accent_color,
                preset_id,
                selected_paths.clone(),
                local_workspace_id,
                &scope_ids,
            ) {
                Ok(cluster) => cluster,
                Err(error) => {
                    self.workspace.cluster_dialog.error = Some(error);
                    return;
                }
            }
        };

        let mut added_projects = false;
        if let Some(manifest) = self.workspace.active.as_mut() {
            let _ = workspace::attach_cluster(manifest, &saved_cluster.id);
            for path in &saved_cluster.project_paths {
                if let Ok(true) = workspace::add_project(manifest, path) {
                    added_projects = true;
                }
            }
        }
        self.persist_active_workspace();
        if added_projects {
            self.sync_active_workspace_projects();
        }
        self.workspace.refresh_clusters();
        self.explorer
            .expanded_clusters
            .insert(saved_cluster.id.clone());
        let was_editing = self.workspace.cluster_dialog.editing_cluster_id.is_some();
        self.workspace.cluster_dialog.open = false;
        self.workspace.cluster_dialog.error = None;
        self.ui.notification = Some((
            if was_editing {
                format!("Cluster '{}' atualizado", saved_cluster.name)
            } else {
                format!("Cluster '{}' criado", saved_cluster.name)
            },
            false,
        ));
    }

    pub(in crate::app) fn move_project_to_cluster(
        &mut self,
        project_path: PathBuf,
        target_cluster_id: Option<String>,
    ) {
        self.ensure_active_workspace_for_persistence();
        let scope_ids = self
            .workspace
            .active
            .as_ref()
            .map(|m| m.cluster_ids.clone())
            .unwrap_or_default();
        match self.workspace.store.move_project_to_cluster(
            &project_path,
            target_cluster_id.as_deref(),
            &scope_ids,
        ) {
            Ok(_) => {
                self.workspace.refresh_clusters();
                if let Some(target_id) = target_cluster_id {
                    self.explorer.expanded_clusters.insert(target_id.clone());
                    let cluster_name = self
                        .workspace
                        .find_cluster(&target_id)
                        .map(|c| c.name.clone())
                        .unwrap_or(target_id);
                    self.ui.notification = Some((
                        format!("Projeto movido para o cluster '{cluster_name}'"),
                        false,
                    ));
                } else {
                    self.ui.notification = Some(("Projeto removido do cluster".into(), false));
                }
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn import_global_cluster_into_active_workspace(&mut self, cluster_id: &str) {
        self.ensure_active_workspace_for_persistence();
        self.workspace.refresh_clusters();
        let Some(cluster) = self.workspace.find_cluster(cluster_id).cloned() else {
            self.ui.notification = Some(("Cluster global não encontrado".into(), true));
            return;
        };
        let import_result = if let Some(manifest) = self.workspace.active.as_mut() {
            workspace::import_cluster_into_workspace(manifest, &cluster)
        } else {
            Err("Nenhum workspace ativo para importar o cluster.".to_owned())
        };
        match import_result {
            Ok(added_projects) => {
                self.persist_active_workspace();
                self.sync_active_workspace_projects();
                self.workspace.refresh_clusters();
                self.explorer.expanded_clusters.insert(cluster.id.clone());
                self.ui.explorer_open = true;
                self.ui.notification = Some((
                    if added_projects > 0 {
                        format!(
                            "Cluster '{}' importado ({added_projects} projeto(s) adicionado(s))",
                            cluster.name
                        )
                    } else {
                        format!("Cluster '{}' importado ao workspace", cluster.name)
                    },
                    false,
                ));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn detach_cluster_from_active_workspace(&mut self, cluster_id: &str) {
        if self
            .workspace
            .find_cluster(cluster_id)
            .is_some_and(Cluster::is_local)
        {
            self.delete_global_cluster(cluster_id);
            return;
        }
        let cluster_name = self
            .workspace
            .find_cluster(cluster_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| cluster_id.to_owned());
        let detached = self
            .workspace
            .active
            .as_mut()
            .is_some_and(|manifest| workspace::detach_cluster(manifest, cluster_id));
        if detached {
            self.persist_active_workspace();
            if self
                .explorer
                .selected
                .as_ref()
                .and_then(ExplorerSelection::cluster_id)
                == Some(cluster_id)
            {
                self.explorer.selected = None;
            }
            self.ui.notification = Some((
                format!("Cluster '{cluster_name}' removido do workspace (preservado globalmente)"),
                false,
            ));
        }
    }

    pub(in crate::app) fn delete_global_cluster(&mut self, cluster_id: &str) {
        let is_local = self
            .workspace
            .find_cluster(cluster_id)
            .is_some_and(Cluster::is_local);
        let cluster_name = self
            .workspace
            .find_cluster(cluster_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| cluster_id.to_owned());
        match self.workspace.store.delete_cluster(cluster_id) {
            Ok(_) => {
                if let Some(manifest) = self.workspace.active.as_mut() {
                    workspace::detach_cluster(manifest, cluster_id);
                }
                self.persist_active_workspace();
                self.workspace.refresh_clusters();
                self.explorer.expanded_clusters.remove(cluster_id);
                if self
                    .explorer
                    .selected
                    .as_ref()
                    .and_then(ExplorerSelection::cluster_id)
                    == Some(cluster_id)
                {
                    self.explorer.selected = None;
                }
                self.ui.notification = Some((
                    if is_local {
                        format!("Cluster local '{cluster_name}' excluído")
                    } else {
                        format!("Cluster global '{cluster_name}' excluído")
                    },
                    false,
                ));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn run_explorer_java_target(&mut self, target: ExplorerSelection) {
        if let Some(path) = target.disk_path {
            if self.open_path(path) {
                self.trigger_run();
            }
        } else if let Some(sample_name) = target.sample_file {
            self.sample(sample_name);
            self.trigger_run();
        }
    }

    pub(in crate::app) fn add_project_path(&mut self, path: &Path) {
        self.ensure_active_workspace_for_persistence();
        if self.workspace.active.is_some() {
            let add_result = {
                let manifest = self.workspace.active.as_mut().unwrap();
                workspace::add_project(manifest, path)
            };
            match add_result {
                Ok(true) => {
                    self.ui.explorer_open = true;
                    self.persist_active_workspace();
                    self.sync_active_workspace_projects();
                    self.ui.notification = Some(("Projeto adicionado ao workspace".into(), false));
                }
                Ok(false) => {
                    self.ui.notification =
                        Some(("Este projeto já está no workspace".into(), false));
                }
                Err(error) => self.failure(error),
            }
            return;
        }
        if self
            .explorer
            .projects
            .iter()
            .any(|p| same_file_path(&p.path, path))
        {
            self.ui.notification = Some(("Este projeto já está no explorador".into(), false));
            return;
        }
        let filter = self.project_tree_filter();
        match read_project_tree_with_options(path, filter) {
            Ok(root) => {
                let root_path = root.path.clone();
                self.explorer.projects.push(root);
                self.explorer.invalidate_tree_cache();
                self.ui.explorer_open = true;
                self.exec
                    .runtime
                    .prewarm_project_snapshot(root_path, None, None, Vec::new());
                self.ui.notification = Some((
                    "Projeto importado para o explorador desta sessão".into(),
                    false,
                ));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn refresh_projects(&mut self) {
        if self.workspace.active.is_some() {
            self.remount_active_workspace();
            return;
        }
        let filter = self.project_tree_filter();
        for project in &mut self.explorer.projects {
            if let Ok(fresh) = read_project_tree_with_options(&project.path, filter) {
                *project = fresh;
            }
        }
        self.explorer.invalidate_tree_cache();
    }

    fn prune_explorer_refs_under_path(&mut self, root_path: &Path) -> usize {
        let (_, kept_dirty) = self.close_clean_tabs_under_path(root_path);
        if self
            .explorer
            .clipboard
            .as_ref()
            .is_some_and(|c| explorer_ops::is_same_or_descendant(root_path, &c.path))
        {
            self.explorer.clipboard = None;
        }
        if self
            .explorer
            .selected
            .as_ref()
            .and_then(|s| s.disk_path.as_ref())
            .is_some_and(|p| explorer_ops::is_same_or_descendant(root_path, p))
        {
            self.explorer.selected = None;
        }
        kept_dirty
    }

    pub(in crate::app) fn refresh_workspace_and_prune_missing(&mut self) {
        let (removed_count, kept_dirty_tabs, subject) = if self.workspace.active.is_some() {
            self.workspace.refresh_clusters();
            let Some(manifest_snapshot) = self.workspace.active.clone() else {
                return;
            };
            let mounted = workspace::mount_workspace_with_filter(
                &manifest_snapshot,
                self.project_tree_filter(),
            );
            let mut loaded = Vec::new();
            let mut removed_paths = Vec::new();
            for project in mounted.projects {
                match project {
                    MountedProject::Loaded {
                        reference,
                        mut root,
                    } => {
                        root.name = reference.display_name();
                        loaded.push(root);
                    }
                    MountedProject::Missing { reference, .. } => {
                        removed_paths.push(reference.path);
                    }
                }
            }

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
                self.persist_active_workspace();
            }

            self.explorer.projects = loaded;
            self.workspace.missing_projects.clear();
            self.explorer.invalidate_tree_cache();
            self.ui.palette.invalidate();
            self.refresh_workspace_summaries();
            (removed_count, kept_dirty_tabs, "Workspace")
        } else {
            let existing = std::mem::take(&mut self.explorer.projects);
            let mut kept = Vec::with_capacity(existing.len());
            let mut removed_paths = Vec::new();
            let filter = self.project_tree_filter();
            for project in existing {
                match read_project_tree_with_options(&project.path, filter) {
                    Ok(fresh) => kept.push(fresh),
                    Err(_) => removed_paths.push(project.path),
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
            (removed_count, kept_dirty_tabs, "Explorador")
        };

        let message = if removed_count > 0 {
            if kept_dirty_tabs > 0 {
                format!(
                    "{subject} atualizado ({removed_count} pasta(s) ausente(s) removida(s) · {kept_dirty_tabs} aba(s) não salva(s) mantida(s))"
                )
            } else {
                format!("{subject} atualizado ({removed_count} pasta(s) ausente(s) removida(s))")
            }
        } else {
            format!("{subject} atualizado")
        };
        self.ui.notification = Some((message, false));
    }

    pub(in crate::app) fn copy_explorer_target(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.explorer.selected.clone()) else {
            self.ui.notification = Some((
                "Selecione um arquivo, pasta ou projeto para copiar".into(),
                false,
            ));
            return;
        };
        if item.kind == ExplorerNodeKind::Cluster {
            self.ui.notification = Some((
                "Clusters são grupos visuais e não podem ser copiados como arquivos".into(),
                false,
            ));
            return;
        }
        if item.kind == ExplorerNodeKind::MissingProject {
            self.ui.notification = Some((
                "Projeto ausente não pode ser copiado; realoque a pasta ou remova do workspace"
                    .into(),
                false,
            ));
            return;
        }
        let Some(path) = item.disk_path else {
            self.ui.notification = Some((
                "Exemplo em memória: importe um projeto em disco para copiar e colar".into(),
                false,
            ));
            return;
        };
        let name = item.name.clone();
        self.explorer.clipboard = Some(ExplorerClipboard {
            name: item.name,
            kind: item.kind,
            path,
        });
        self.ui.notification = Some((format!("Copiado: {name} (Ctrl+V para colar)"), false));
    }

    fn resolve_paste_destination(
        &self,
        clip: &ExplorerClipboard,
        target: Option<&ExplorerSelection>,
    ) -> Result<(PathBuf, bool), String> {
        let effective = target.or(self.explorer.selected.as_ref());
        if effective.is_some_and(|sel| sel.kind == ExplorerNodeKind::Cluster) {
            return Err(
                "Não é possível colar diretamente em um cluster; selecione uma pasta ou projeto."
                    .to_owned(),
            );
        }
        match effective.and_then(|sel| sel.disk_path.as_ref().map(|p| (sel.kind, p))) {
            Some((ExplorerNodeKind::MissingProject, _)) => Err(
                "Não é possível colar em um projeto ausente; realoque a pasta primeiro.".to_owned(),
            ),
            Some((ExplorerNodeKind::Cluster, _)) => Err(
                "Não é possível colar diretamente em um cluster; selecione uma pasta ou projeto."
                    .to_owned(),
            ),
            Some((ExplorerNodeKind::File, file_path)) => {
                let parent = file_path.parent().ok_or_else(|| {
                    "Não foi possível localizar a pasta pai do arquivo selecionado.".to_owned()
                })?;
                Ok((parent.to_path_buf(), false))
            }
            Some((kind, dir_path)) => {
                if same_file_path(&clip.path, dir_path) {
                    let parent = dir_path.parent().ok_or_else(|| {
                        "Não foi possível localizar a pasta pai para duplicar este item.".to_owned()
                    })?;
                    let add_project =
                        clip.kind == ExplorerNodeKind::Project || kind == ExplorerNodeKind::Project;
                    Ok((parent.to_path_buf(), add_project))
                } else {
                    Ok((dir_path.clone(), false))
                }
            }
            None => {
                if clip.kind == ExplorerNodeKind::Project {
                    let parent = clip.path.parent().ok_or_else(|| {
                        "Não foi possível localizar a pasta pai para duplicar o projeto.".to_owned()
                    })?;
                    Ok((parent.to_path_buf(), true))
                } else if self.explorer.projects.len() == 1 {
                    Ok((self.explorer.projects[0].path.clone(), false))
                } else {
                    Err(
                        "Selecione uma pasta ou projeto em disco no explorador antes de colar."
                            .to_owned(),
                    )
                }
            }
        }
    }

    pub(in crate::app) fn paste_into_explorer_target(&mut self, target: Option<ExplorerSelection>) {
        let Some(clip) = self.explorer.clipboard.clone() else {
            self.ui.notification = Some(("Nada copiado no explorador para colar".into(), false));
            return;
        };
        let (dest_dir, add_as_project) =
            match self.resolve_paste_destination(&clip, target.as_ref()) {
                Ok(resolved) => resolved,
                Err(message) => {
                    self.ui.notification = Some((message, true));
                    return;
                }
            };
        match explorer_ops::copy_entry_to_dir(&clip.path, &dest_dir) {
            Ok(created) => {
                let created_canon = std::fs::canonicalize(&created).unwrap_or(created);
                let created_name = created_canon
                    .file_name()
                    .unwrap_or(created_canon.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                if add_as_project {
                    self.add_project_path(&created_canon);
                } else {
                    self.explorer
                        .expanded_nodes
                        .insert(disk_node_key(&dest_dir));
                    self.refresh_projects();
                    expand_ancestors_for_file(
                        &self.explorer.projects,
                        &created_canon,
                        &mut self.explorer.expanded_nodes,
                    );
                }
                let created_kind = if created_canon.is_dir() {
                    if add_as_project {
                        ExplorerNodeKind::Project
                    } else if clip.kind == ExplorerNodeKind::Package {
                        ExplorerNodeKind::Package
                    } else {
                        ExplorerNodeKind::Folder
                    }
                } else {
                    ExplorerNodeKind::File
                };
                self.explorer.selected = Some(ExplorerSelection {
                    key: disk_node_key(&created_canon),
                    name: created_name.clone(),
                    kind: created_kind,
                    disk_path: Some(created_canon),
                    sample_file: None,
                });
                self.ui.notification = Some((format!("Colado: {created_name}"), false));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn export_explorer_target(
        &mut self,
        target: Option<ExplorerSelection>,
        format: ExportFormat,
    ) {
        let Some(item) = target.or_else(|| self.explorer.selected.clone()) else {
            self.ui.notification = Some((
                "Selecione um arquivo, pasta ou projeto para exportar".into(),
                false,
            ));
            return;
        };
        if item.kind == ExplorerNodeKind::Cluster {
            let can_export = item
                .cluster_id()
                .and_then(|id| self.workspace.find_cluster(id))
                .is_some_and(Cluster::can_export);
            self.ui.notification = Some((
                if !can_export {
                    "Clusters locais não podem ser exportados".into()
                } else {
                    "Selecione um projeto específico dentro do cluster para exportar".into()
                },
                !can_export,
            ));
            return;
        }
        if item.kind == ExplorerNodeKind::MissingProject {
            self.ui.notification = Some((
                "Projeto ausente não pode ser exportado; realoque a pasta primeiro".into(),
                true,
            ));
            return;
        }
        let source = if let Some(path) = item.disk_path {
            ExportSource::Disk(path)
        } else if let Some(sample_name) = item.sample_file {
            let base = Path::new(sample_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(sample_name)
                .to_owned();
            ExportSource::InMemory {
                base_name: base,
                files: vec![(
                    sample_name.to_owned(),
                    self.editor.sample_document_bytes(sample_name),
                )],
            }
        } else {
            ExportSource::InMemory {
                base_name: "orbit-demo".to_owned(),
                files: vec![
                    (
                        "src/main/java/dev/blackhole/orbit/Main.java".to_owned(),
                        self.editor.sample_document_bytes("Main.java"),
                    ),
                    (
                        "src/main/java/dev/blackhole/orbit/Greeter.java".to_owned(),
                        self.editor.sample_document_bytes("Greeter.java"),
                    ),
                    (
                        "pom.xml".to_owned(),
                        self.editor.sample_document_bytes("pom.xml"),
                    ),
                ],
            }
        };

        let downloads = match explorer_ops::downloads_dir() {
            Ok(dir) => dir,
            Err(error) => {
                self.failure(error);
                return;
            }
        };
        match explorer_ops::export_to_archive(&source, format, &downloads) {
            Ok(archive_path) => {
                let archive_name = archive_path
                    .file_name()
                    .unwrap_or(archive_path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                self.explorer.export_toast = Some(ExportToast {
                    title: "Exportação concluída".to_owned(),
                    detail: format!("{archive_name} ({}) salvo em Downloads", format.label()),
                    expires_at: Instant::now() + Duration::from_secs(5),
                });
                self.ui.notification = Some((
                    format!("Exportação concluída: {archive_name} em Downloads"),
                    false,
                ));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn close_tabs_under_path(&mut self, root_path: &Path) -> usize {
        let to_close: Vec<u64> = self
            .editor
            .documents
            .iter()
            .filter(|d| {
                d.path
                    .as_ref()
                    .is_some_and(|p| explorer_ops::is_same_or_descendant(root_path, p))
            })
            .map(|d| d.id)
            .collect();
        let closed = to_close.len();
        for id in to_close {
            if matches!(self.ui.pending_close, Some(PendingClose::Tab(pending_id)) if pending_id == id)
            {
                self.ui.pending_close = None;
            }
            self.editor.close_tab(id);
        }
        closed
    }

    pub(in crate::app) fn close_clean_tabs_under_path(
        &mut self,
        root_path: &Path,
    ) -> (usize, usize) {
        let mut to_close = Vec::new();
        let mut kept_dirty = 0usize;
        for doc in &self.editor.documents {
            if doc
                .path
                .as_ref()
                .is_some_and(|p| explorer_ops::is_same_or_descendant(root_path, p))
            {
                if doc.is_dirty() {
                    kept_dirty += 1;
                } else {
                    to_close.push(doc.id);
                }
            }
        }
        let closed = to_close.len();
        for id in to_close {
            if matches!(self.ui.pending_close, Some(PendingClose::Tab(pending_id)) if pending_id == id)
            {
                self.ui.pending_close = None;
            }
            self.editor.close_tab(id);
        }
        (closed, kept_dirty)
    }

    pub(in crate::app) fn remove_from_workspace(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.explorer.selected.clone()) else {
            return;
        };
        if item.kind == ExplorerNodeKind::Cluster {
            if let Some(cluster_id) = item.cluster_id().map(str::to_owned) {
                self.detach_cluster_from_active_workspace(&cluster_id);
            }
            return;
        }
        if let Some(path) = &item.disk_path {
            if matches!(
                item.kind,
                ExplorerNodeKind::Project | ExplorerNodeKind::MissingProject
            ) {
                let removed = if let Some(manifest) = self.workspace.active.as_mut() {
                    workspace::remove_project(manifest, path)
                } else {
                    let before = self.explorer.projects.len();
                    self.explorer
                        .projects
                        .retain(|p| !same_file_path(&p.path, path));
                    self.explorer.projects.len() < before
                };
                if removed {
                    self.close_tabs_under_path(path);
                    if self.workspace.active.is_some() {
                        self.persist_active_workspace();
                        self.sync_active_workspace_projects();
                    } else {
                        self.explorer.invalidate_tree_cache();
                    }
                    if self
                        .explorer
                        .selected
                        .as_ref()
                        .and_then(|s| s.disk_path.as_ref())
                        .is_some_and(|p| explorer_ops::is_same_or_descendant(path, p))
                    {
                        self.explorer.selected = None;
                    }
                    self.ui.notification = Some((
                        format!(
                            "Projeto '{}' removido do workspace (arquivos mantidos no disco)",
                            item.name
                        ),
                        false,
                    ));
                }
                return;
            }
            if item.kind == ExplorerNodeKind::File {
                if let Some(doc_id) = self
                    .editor
                    .documents
                    .iter()
                    .find(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, path)))
                    .map(|d| d.id)
                {
                    self.request_tab_close(doc_id);
                    self.ui.notification = Some((
                        format!(
                            "'{}' removido das abas abertas (mantido no disco)",
                            item.name
                        ),
                        false,
                    ));
                } else {
                    self.ui.notification = Some((
                        "Este arquivo não está aberto em abas; use 'Apagar do disco' para removê-lo permanentemente".into(),
                        false,
                    ));
                }
                return;
            }
            self.ui.notification = Some((
                "Para remover do workspace sem apagar do disco, selecione o projeto raiz".into(),
                false,
            ));
        } else if item.kind == ExplorerNodeKind::Project || item.key == "sample://orbit-demo" {
            self.remove_sample_demo_from_workspace();
        } else if let Some(sample_name) = item.sample_file {
            if let Some(doc_id) = self
                .editor
                .documents
                .iter()
                .find(|d| d.path.is_none() && d.name == sample_name)
                .map(|d| d.id)
            {
                self.request_tab_close(doc_id);
            }
        } else {
            self.ui.notification = Some((
                "Para remover o exemplo 'orbit-demo', selecione o projeto raiz no explorador"
                    .into(),
                false,
            ));
        }
    }

    pub(in crate::app) fn request_delete_from_disk(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.explorer.selected.clone()) else {
            return;
        };
        if item.kind == ExplorerNodeKind::Cluster {
            if let Some(cluster_id) = item.cluster_id().map(str::to_owned) {
                self.detach_cluster_from_active_workspace(&cluster_id);
            }
            return;
        }
        if item.kind == ExplorerNodeKind::MissingProject {
            self.ui.notification = Some((
                "Projeto ausente não pode ser apagado do disco; use 'Remover projeto do workspace'"
                    .into(),
                false,
            ));
            return;
        }
        let Some(path) = item.disk_path else {
            if item.kind == ExplorerNodeKind::Project || item.key == "sample://orbit-demo" {
                self.remove_sample_demo_from_workspace();
            } else {
                self.ui.notification = Some((
                    "Exemplo em memória: não existe arquivo em disco para apagar".into(),
                    false,
                ));
            }
            return;
        };
        self.explorer.pending_delete = Some(PendingDelete {
            name: item.name,
            kind: item.kind,
            path,
        });
    }

    pub(in crate::app) fn confirm_delete_from_disk(&mut self) {
        let Some(pending) = self.explorer.pending_delete.take() else {
            return;
        };
        let canonical_target = std::fs::canonicalize(&pending.path).ok();
        match explorer_ops::delete_path_permanently(&pending.path) {
            Ok(()) => {
                // Fecha abas cujos arquivos estavam no caminho apagado
                self.close_tabs_under_path(&pending.path);
                if let Some(canon) = &canonical_target {
                    self.close_tabs_under_path(canon);
                }

                // Remove do workspace se era projeto raiz; senão recarrega árvores
                if let Some(manifest) = self.workspace.active.as_mut() {
                    let affected_paths: Vec<PathBuf> = manifest
                        .projects
                        .iter()
                        .filter(|p| explorer_ops::is_same_or_descendant(&pending.path, &p.path))
                        .map(|p| p.path.clone())
                        .collect();
                    for affected in affected_paths {
                        workspace::remove_project(manifest, &affected);
                    }
                    self.persist_active_workspace();
                    self.remount_active_workspace();
                } else {
                    let before = self.explorer.projects.len();
                    self.explorer
                        .projects
                        .retain(|p| !explorer_ops::is_same_or_descendant(&pending.path, &p.path));
                    if self.explorer.projects.len() == before {
                        self.refresh_projects();
                    }
                }

                // Limpa clipboard/seleção se apontavam para o caminho apagado
                if self
                    .explorer
                    .clipboard
                    .as_ref()
                    .is_some_and(|c| explorer_ops::is_same_or_descendant(&pending.path, &c.path))
                {
                    self.explorer.clipboard = None;
                }
                if self
                    .explorer
                    .selected
                    .as_ref()
                    .and_then(|s| s.disk_path.as_ref())
                    .is_some_and(|p| explorer_ops::is_same_or_descendant(&pending.path, p))
                {
                    self.explorer.selected = None;
                }

                self.ui.notification = Some((format!("Apagado do disco: {}", pending.name), false));
            }
            Err(error) => self.failure(error),
        }
    }

    pub(in crate::app) fn trigger_new_item_mock(
        &mut self,
        kind: NewItemMockKind,
        target: Option<ExplorerSelection>,
    ) {
        let base: String = match kind {
            NewItemMockKind::JavaProject => "Novo Projeto Java".to_owned(),
            NewItemMockKind::MavenProject => "Novo Projeto Maven".to_owned(),
            NewItemMockKind::Package => "Novo Pacote Java".to_owned(),
            NewItemMockKind::Class => "Nova Classe Java".to_owned(),
            NewItemMockKind::Interface => "Nova Interface Java".to_owned(),
            NewItemMockKind::Record => "Novo Record Java".to_owned(),
            NewItemMockKind::Enum => "Novo Enum Java".to_owned(),
            NewItemMockKind::FileWithExtension => "Novo Arquivo (solicitará extensão)".to_owned(),
            NewItemMockKind::Folder => "Nova Pasta".to_owned(),
            NewItemMockKind::FileOfType(label) => format!("Novo Arquivo {label}"),
        };
        let msg = match target {
            Some(sel) => format!(
                "[Mock] {base} em '{}' — em breve na criação de projetos",
                sel.name
            ),
            None => format!("[Mock] {base} — em breve na criação de projetos"),
        };
        self.ui.notification = Some((msg, false));
    }
}

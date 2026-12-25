use super::BlackHoleApp;
use super::explorer::tree::{default_expanded_nodes, expand_ancestors_for_file};
use super::split::SplitLayout;
use super::state::{
    ClusterDraftState, EditableProjectEntry, EditorState, ExportToast, MissingProjectEntry,
    PendingWorkspaceSwitch,
};
use crate::{
    documents::{Document, normalized_path_key, same_file_path},
    icons::{self, Icon},
    theme::{
        self, ACCENT, BORDER, CANVAS, EDITOR, ERROR, GLASS_POPUP_HIGHLIGHT, GLASS_POPUP_HOVER,
        GLASS_POPUP_SEPARATOR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING, label,
    },
    workspace::{
        self, CLUSTER_COLOR_PRESETS, Cluster, MountedProject, TreeScanJobKind, TreeScanResponse,
        WorkspaceManifest,
    },
};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, RichText, Sense, Stroke, TextEdit, Vec2,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn rgba_to_color32(rgba: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
}

fn color32_to_rgba(color: Color32) -> [u8; 4] {
    color.to_srgba_unmultiplied()
}

fn draw_cluster_swatch(ui: &mut egui::Ui, bg: [u8; 4], accent: [u8; 4], size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        rgba_to_color32(bg),
        Stroke::new(1.5, rgba_to_color32(accent)),
        egui::StrokeKind::Inside,
    );
}

fn draw_id_status_icon(ui: &mut egui::Ui, valid: bool, tooltip: &str) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    let color = if valid { SUCCESS } else { ERROR };
    let center = rect.center();
    let radius = 7.0;
    ui.painter()
        .circle_filled(center, radius, color.gamma_multiply(0.18));
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(1.25, color));
    let stroke = Stroke::new(1.4, color);
    if valid {
        ui.painter().add(egui::Shape::line(
            vec![
                egui::pos2(center.x - 3.2, center.y + 0.2),
                egui::pos2(center.x - 0.8, center.y + 2.6),
                egui::pos2(center.x + 3.5, center.y - 2.3),
            ],
            stroke,
        ));
    } else {
        ui.painter().line_segment(
            [
                egui::pos2(center.x, center.y - 3.4),
                egui::pos2(center.x, center.y + 0.8),
            ],
            stroke,
        );
        ui.painter()
            .circle_filled(egui::pos2(center.x, center.y + 3.0), 1.0, color);
    }
    response.on_hover_text(tooltip);
}

fn ide_secondary_button(ui: &mut egui::Ui, label_text: &str, min_size: Vec2) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label_text).size(12.0).color(TEXT))
            .fill(RAISED)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(6))
            .min_size(min_size),
    )
}

fn ide_primary_button(
    ui: &mut egui::Ui,
    label_text: &str,
    enabled: bool,
    min_size: Vec2,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(
            RichText::new(label_text)
                .size(12.0)
                .strong()
                .color(if enabled { CANVAS } else { SECONDARY }),
        )
        .fill(if enabled { ACCENT } else { RAISED })
        .stroke(Stroke::new(1.0, if enabled { ACCENT } else { BORDER }))
        .corner_radius(CornerRadius::same(6))
        .min_size(min_size),
    )
}

fn ide_danger_button(
    ui: &mut egui::Ui,
    label_text: &str,
    enabled: bool,
    min_size: Vec2,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label_text).size(12.0).color(if enabled {
            ERROR
        } else {
            MUTED
        }))
        .fill(if enabled {
            ERROR.gamma_multiply(0.16)
        } else {
            RAISED
        })
        .stroke(Stroke::new(
            1.0,
            if enabled {
                ERROR.gamma_multiply(0.55)
            } else {
                BORDER
            },
        ))
        .corner_radius(CornerRadius::same(6))
        .min_size(min_size),
    )
}

fn ide_restore_button(ui: &mut egui::Ui, label_text: &str, min_size: Vec2) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label_text).size(12.0).color(SUCCESS))
            .fill(SUCCESS.gamma_multiply(0.16))
            .stroke(Stroke::new(1.0, SUCCESS.gamma_multiply(0.55)))
            .corner_radius(CornerRadius::same(6))
            .min_size(min_size),
    )
}

impl BlackHoleApp {
    pub(super) fn restore_last_workspace_on_startup(&mut self) {
        if let Ok(prefs) = self.workspace.store.load_preferences() {
            self.ui.preferences = prefs;
        }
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
            if matches!(
                self.ui.pending_close,
                Some(super::state::PendingClose::Tab(pending_id)) if pending_id == id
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

    pub(super) fn persist_preferences(&mut self) {
        if let Err(error) = self.workspace.store.save_preferences(&self.ui.preferences) {
            self.ui.notification = Some((
                format!("Não foi possível salvar preferências da IDE: {error}"),
                true,
            ));
        }
    }

    pub(super) fn persist_active_workspace(&mut self) {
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

    pub(super) fn flush_workspace_persistence(&mut self) {
        if let Err(error) = self.workspace.persister.flush() {
            self.ui.notification = Some((
                format!("Não foi possível salvar o workspace: {error}"),
                true,
            ));
        }
    }

    pub(super) fn persist_active_workspace_and_flush(&mut self) {
        self.persist_active_workspace();
        self.flush_workspace_persistence();
    }

    pub(super) fn schedule_tree_scan(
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

    pub(super) fn cancel_pending_tree_scan(&mut self) {
        self.explorer.tree_scan_gen = self.explorer.tree_worker.cancel_current();
        self.explorer.tree_scan_in_progress = false;
    }

    pub(super) fn poll_background_workspace_tasks(&mut self) {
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
    pub(super) fn wait_for_tree_scan(&mut self) {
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

    fn apply_tree_scan_response(&mut self, response: TreeScanResponse) {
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

    /// Sincroniza os projetos do workspace ativo reaproveitando árvores já carregadas em memória
    /// e agendando em background a leitura apenas de projetos novos ou ainda não carregados.
    pub(super) fn sync_active_workspace_projects(&mut self) {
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

        if projects_to_scan.is_empty() {
            self.cancel_pending_tree_scan();
        } else {
            self.schedule_tree_scan(
                TreeScanJobKind::SyncNewProjects {
                    workspace_id: manifest.id,
                    projects_to_scan,
                },
                None,
            );
        }
    }

    pub(super) fn remount_active_workspace(&mut self) {
        self.remount_active_workspace_and_expand(None);
    }

    pub(super) fn remount_active_workspace_and_expand(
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

    pub(super) fn activate_workspace_manifest(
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
                self.editor = EditorState::new_with_samples();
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
                self.editor = EditorState::new_with_samples();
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
            self.schedule_tree_scan(
                TreeScanJobKind::MountWorkspace {
                    workspace_id,
                    workspace_name,
                    projects: projects_to_mount,
                    prune_missing: false,
                    show_refresh_notification: false,
                    show_missing_notification: true,
                },
                None,
            );
        }
    }

    pub(super) fn enter_temporary_session(&mut self) {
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
        self.editor = EditorState::new_with_samples();
        self.exec.diagnostics.clear();
        self.exec.pre_run_modal = None;
        self.ui.palette.invalidate();
        self.sync_workspace_libs();
        self.refresh_workspace_summaries();
        self.prewarm_active_project_snapshot();
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn create_and_activate_workspace(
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

    pub(super) fn switch_workspace(&mut self, id: &str) -> Result<(), String> {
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

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn rename_workspace_by_id(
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

    pub(super) fn delete_workspace_by_id(&mut self, id: &str) -> Result<(), String> {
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

    pub(super) fn relocate_missing_project(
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

    pub(super) fn relocate_missing_project_dialog(&mut self, old_path: PathBuf) {
        if let Some(new_folder) = rfd::FileDialog::new()
            .set_title("Selecionar nova pasta do projeto")
            .pick_folder()
            && let Err(error) = self.relocate_missing_project(&old_path, &new_folder)
        {
            self.failure(error);
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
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

    #[cfg_attr(not(test), allow(dead_code))]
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

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn export_active_workspace_zip(&mut self) -> Result<PathBuf, String> {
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

    pub(super) fn open_workspace_dropdown(&mut self, anchor: egui::Rect) {
        self.refresh_workspace_summaries();
        self.explorer.context_menu = None;
        self.workspace.dropdown_anchor = Some(anchor);
        self.workspace.dropdown_just_opened = true;
        self.workspace.dropdown_confirm_id = None;
        #[cfg(test)]
        {
            self.workspace.dropdown_confirm_rect = None;
        }
        self.workspace.dropdown_open = true;
    }

    pub(super) fn close_workspace_dropdown(&mut self) {
        self.workspace.dropdown_open = false;
        self.workspace.dropdown_just_opened = false;
        self.workspace.dropdown_confirm_id = None;
        #[cfg(test)]
        {
            self.workspace.dropdown_confirm_rect = None;
        }
    }

    pub(super) fn confirm_pending_workspace_switch(&mut self, target_id: &str, save_dirty: bool) {
        if save_dirty {
            let dirty_ids: Vec<u64> = self
                .editor
                .documents
                .iter()
                .filter(|d| d.is_dirty())
                .map(|d| d.id)
                .collect();
            for doc_id in dirty_ids {
                if !self.save_document(doc_id, false) {
                    return;
                }
            }
        }
        self.workspace.pending_switch = None;
        if let Err(error) = self.switch_workspace(target_id) {
            self.failure(error);
        }
    }

    pub(super) fn open_workspace_manager(&mut self) {
        self.close_workspace_dropdown();
        self.workspace.refresh_clusters();
        self.refresh_workspace_summaries();
        self.sync_workspace_libs();
        self.workspace.confirm_delete_id = None;
        self.workspace.pending_switch = None;

        let current_valid = self
            .workspace
            .selected_workspace_id
            .as_ref()
            .is_some_and(|sel| self.workspace.summaries.iter().any(|s| &s.id == sel));
        if !current_valid {
            self.workspace.selected_workspace_id = self
                .workspace
                .active
                .as_ref()
                .map(|m| m.id.clone())
                .filter(|id| self.workspace.summaries.iter().any(|s| &s.id == id))
                .or_else(|| self.workspace.summaries.first().map(|s| s.id.clone()));
        }
        self.workspace.manager_open = true;
    }

    pub(super) fn close_workspace_manager(&mut self) {
        self.workspace.manager_open = false;
        self.workspace.confirm_delete_id = None;
        self.workspace.pending_switch = None;
    }

    pub(super) fn open_new_workspace_wizard(&mut self) {
        self.workspace.refresh_clusters();
        self.workspace.wizard.reset();
        self.workspace.wizard.open = true;
    }

    pub(super) fn close_new_workspace_wizard(&mut self) {
        self.workspace.wizard.open = false;
        self.workspace.wizard.error = None;
    }

    pub(super) fn create_workspace_from_wizard(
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

    pub(super) fn open_edit_workspace(&mut self, id: &str) -> Result<(), String> {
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

    pub(super) fn close_edit_workspace(&mut self) {
        self.workspace.edit_modal.reset();
    }

    pub(super) fn save_edit_workspace_cluster_draft(&mut self) -> Result<Cluster, String> {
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

    pub(super) fn commit_edit_workspace(&mut self) -> Result<WorkspaceManifest, String> {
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

    pub(super) fn workspace_dropdown_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.dropdown_open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let dropdown_w = 248.0_f32.min((viewport.width() - 16.0).max(180.0));
        let anchor = self.workspace.dropdown_anchor.unwrap_or_else(|| {
            egui::Rect::from_min_size(egui::pos2(68.0, 17.0), Vec2::new(150.0, 30.0))
        });
        let max_list_h = (viewport.height() - anchor.bottom() - 88.0).clamp(110.0, 260.0);
        let pos_x = anchor.left().clamp(
            viewport.left() + 8.0,
            (viewport.right() - dropdown_w - 8.0).max(8.0),
        );
        let pos_y = (anchor.bottom() + 4.0)
            .clamp(viewport.top() + 8.0, (viewport.bottom() - 120.0).max(8.0));

        let summaries = self.workspace.summaries.clone();
        let active_id = self.workspace.active.as_ref().map(|m| m.id.clone());
        let pending_confirm_id = self.workspace.dropdown_confirm_id.clone();

        enum DropdownAction {
            SelectForConfirm(String),
            ConfirmSwitch { id: String, name: String },
            KeepActive,
            Manage,
        }
        let mut chosen: Option<DropdownAction> = None;
        #[cfg(test)]
        let mut recorded_confirm_rect: Option<egui::Rect> = None;

        let area = egui::Area::new(egui::Id::unique("workspace-dropdown"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(pos_x, pos_y))
            .interactable(true)
            .show(ctx, |ui| {
                theme::context_menu_frame().show(ui, |ui| {
                    ui.set_width(dropdown_w);
                    ui.spacing_mut().item_spacing.y = 2.0;

                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 18.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add_space(8.0);
                            label(ui, "Workspaces", MUTED, 12.0);
                        },
                    );
                    ui.add_space(2.0);

                    if summaries.is_empty() {
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Nenhum workspace salvo")
                                    .size(12.0)
                                    .color(MUTED),
                            );
                        });
                        ui.add_space(4.0);
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("workspace-dropdown-scroll")
                            .max_height(max_list_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for summary in &summaries {
                                    let is_active =
                                        active_id.as_deref() == Some(summary.id.as_str());
                                    let is_pending_confirm = !is_active
                                        && pending_confirm_id.as_deref()
                                            == Some(summary.id.as_str());
                                    let row_h = 30.0;
                                    let row_w = ui.available_width().max(120.0);
                                    let (row_rect, _) = ui.allocate_exact_size(
                                        Vec2::new(row_w, row_h),
                                        Sense::hover(),
                                    );

                                    let confirm_rect = egui::Rect::from_center_size(
                                        egui::pos2(row_rect.left() + 16.0, row_rect.center().y),
                                        Vec2::new(22.0, 22.0),
                                    );
                                    #[cfg(test)]
                                    if is_pending_confirm {
                                        recorded_confirm_rect = Some(confirm_rect);
                                    }
                                    let (confirm_resp, row_resp) = if is_pending_confirm {
                                        let confirm_resp = ui
                                            .interact(
                                                confirm_rect,
                                                ui.scope_id().with((
                                                    "ws-dropdown-confirm",
                                                    summary.id.as_str(),
                                                )),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(format!(
                                                "Confirmar troca para '{}'",
                                                summary.name
                                            ));
                                        let rest_rect = egui::Rect::from_min_max(
                                            egui::pos2(confirm_rect.right() + 2.0, row_rect.top()),
                                            row_rect.right_bottom(),
                                        );
                                        let rest_resp = ui
                                            .interact(
                                                rest_rect,
                                                ui.scope_id()
                                                    .with(("ws-dropdown-row", summary.id.as_str())),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        (Some(confirm_resp), rest_resp)
                                    } else {
                                        let full_resp = ui
                                            .interact(
                                                row_rect,
                                                ui.scope_id()
                                                    .with(("ws-dropdown-row", summary.id.as_str())),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        (None, full_resp)
                                    };
                                    let confirm_hovered =
                                        confirm_resp.as_ref().is_some_and(|r| r.hovered());

                                    if is_pending_confirm {
                                        ui.painter().rect_filled(
                                            row_rect,
                                            6.0,
                                            ACCENT.gamma_multiply(0.18),
                                        );
                                        ui.painter().rect_stroke(
                                            row_rect,
                                            6.0,
                                            Stroke::new(1.0, ACCENT.gamma_multiply(0.55)),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else if row_resp.hovered() {
                                        ui.painter().rect_filled(row_rect, 6.0, GLASS_POPUP_HOVER);
                                        ui.painter().rect_stroke(
                                            row_rect,
                                            6.0,
                                            Stroke::new(1.0, ACCENT.gamma_multiply(0.32)),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else if is_active {
                                        ui.painter().rect_filled(
                                            row_rect,
                                            6.0,
                                            ACCENT.gamma_multiply(0.14),
                                        );
                                    }

                                    if is_pending_confirm {
                                        ui.painter().rect(
                                            confirm_rect,
                                            5.0,
                                            if confirm_hovered {
                                                SUCCESS.gamma_multiply(0.28)
                                            } else {
                                                SUCCESS.gamma_multiply(0.16)
                                            },
                                            Stroke::new(
                                                1.0,
                                                if confirm_hovered {
                                                    SUCCESS
                                                } else {
                                                    SUCCESS.gamma_multiply(0.7)
                                                },
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                        icons::draw(
                                            ui.painter(),
                                            confirm_rect.shrink(4.0),
                                            Icon::Check,
                                            SUCCESS,
                                        );
                                    } else {
                                        let icon_rect = egui::Rect::from_center_size(
                                            egui::pos2(row_rect.left() + 16.0, row_rect.center().y),
                                            Vec2::splat(14.0),
                                        );
                                        icons::draw(
                                            ui.painter(),
                                            icon_rect,
                                            Icon::Workspace,
                                            if is_active { ACCENT } else { SECONDARY },
                                        );
                                    }

                                    let right_reserve = if is_active { 24.0 } else { 10.0 };
                                    let text_x = confirm_rect.right() + 7.0;
                                    let max_text_w =
                                        (row_rect.right() - text_x - right_reserve).max(40.0);
                                    let mut name_job = egui::text::LayoutJob::single_section(
                                        summary.name.clone(),
                                        egui::TextFormat {
                                            font_id: FontId::proportional(13.0),
                                            color: if is_active
                                                || is_pending_confirm
                                                || row_resp.hovered()
                                            {
                                                TEXT
                                            } else {
                                                SECONDARY
                                            },
                                            ..Default::default()
                                        },
                                    );
                                    name_job.wrap = egui::text::TextWrapping {
                                        max_width: max_text_w,
                                        max_rows: 1,
                                        break_anywhere: true,
                                        overflow_character: Some('…'),
                                    };
                                    let name_galley = ui.fonts_mut(|f| f.layout_job(name_job));
                                    ui.painter().galley(
                                        egui::pos2(
                                            text_x,
                                            row_rect.center().y - name_galley.size().y * 0.5,
                                        ),
                                        name_galley,
                                        TEXT,
                                    );

                                    if is_active {
                                        let check_rect = egui::Rect::from_center_size(
                                            egui::pos2(
                                                row_rect.right() - 13.0,
                                                row_rect.center().y,
                                            ),
                                            Vec2::splat(13.0),
                                        );
                                        icons::draw(ui.painter(), check_rect, Icon::Check, ACCENT);
                                    }

                                    if confirm_resp.is_some_and(|r| r.clicked()) {
                                        chosen = Some(DropdownAction::ConfirmSwitch {
                                            id: summary.id.clone(),
                                            name: summary.name.clone(),
                                        });
                                    } else if row_resp.clicked() {
                                        chosen = Some(if is_active {
                                            DropdownAction::KeepActive
                                        } else {
                                            DropdownAction::SelectForConfirm(summary.id.clone())
                                        });
                                    }
                                }
                            });
                    }

                    let sep_w = ui.available_width();
                    let (sep_rect, _) =
                        ui.allocate_exact_size(Vec2::new(sep_w, 7.0), Sense::hover());
                    ui.painter().hline(
                        (sep_rect.left() + 6.0)..=(sep_rect.right() - 6.0),
                        sep_rect.center().y,
                        Stroke::new(1.0, GLASS_POPUP_SEPARATOR),
                    );

                    let manage_w = ui.available_width().max(120.0);
                    let (manage_rect, manage_resp) =
                        ui.allocate_exact_size(Vec2::new(manage_w, 29.0), Sense::click());
                    let manage_resp = manage_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if manage_resp.hovered() {
                        ui.painter()
                            .rect_filled(manage_rect, 6.0, GLASS_POPUP_HOVER);
                        ui.painter().rect_stroke(
                            manage_rect,
                            6.0,
                            Stroke::new(1.0, ACCENT.gamma_multiply(0.32)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let gear_rect = egui::Rect::from_center_size(
                        egui::pos2(manage_rect.left() + 16.0, manage_rect.center().y),
                        Vec2::splat(14.5),
                    );
                    icons::draw(ui.painter(), gear_rect, Icon::Settings, ACCENT);
                    let manage_galley = ui.fonts_mut(|f| {
                        f.layout_no_wrap(
                            "Gerenciar".to_owned(),
                            FontId::proportional(13.0),
                            if manage_resp.hovered() { TEXT } else { ACCENT },
                        )
                    });
                    ui.painter().galley(
                        egui::pos2(
                            gear_rect.right() + 8.0,
                            manage_rect.center().y - manage_galley.size().y * 0.5,
                        ),
                        manage_galley,
                        TEXT,
                    );
                    if manage_resp.clicked() {
                        chosen = Some(DropdownAction::Manage);
                    }
                });
            });

        let area_rect = area.response.rect;
        #[cfg(test)]
        {
            self.workspace.dropdown_confirm_rect = recorded_confirm_rect;
        }
        ctx.layer_painter(area.response.layer_id).hline(
            (area_rect.left() + 9.0)..=(area_rect.right() - 9.0),
            area_rect.top() + 1.0,
            Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
        );

        if let Some(action) = chosen {
            match action {
                DropdownAction::SelectForConfirm(id) => {
                    self.workspace.dropdown_confirm_id = Some(id);
                    self.workspace.dropdown_just_opened = false;
                    ctx.request_repaint();
                }
                DropdownAction::ConfirmSwitch { id, name } => {
                    self.close_workspace_dropdown();
                    self.request_switch_workspace(&id, name);
                }
                DropdownAction::KeepActive => {
                    self.close_workspace_dropdown();
                }
                DropdownAction::Manage => {
                    self.close_workspace_dropdown();
                    self.open_workspace_manager();
                }
            }
            return;
        }

        let clicked_outside = !self.workspace.dropdown_just_opened
            && ctx.input(|i| i.pointer.any_pressed())
            && ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|pos| !area_rect.contains(pos) && !anchor.contains(pos));

        if clicked_outside {
            self.close_workspace_dropdown();
        } else {
            self.workspace.dropdown_just_opened = false;
        }
    }

    pub(super) fn pending_workspace_switch_modal_ui(&mut self, ctx: &egui::Context) {
        if self.workspace.manager_open {
            return;
        }
        let Some(pending) = self.workspace.pending_switch.clone() else {
            return;
        };

        let mut decision: Option<Option<bool>> = None;
        egui::Modal::new(egui::Id::unique("pending-workspace-switch-modal")).show(ctx, |ui| {
            ui.set_width(450.);
            ui.horizontal(|ui| {
                icons::draw_inline(ui, Icon::StatusError, 18., WARNING);
                ui.add_space(8.);
                ui.heading("Alterações não salvas");
            });
            ui.add_space(8.);
            ui.label(
                RichText::new(format!(
                    "Existem alterações não salvas antes de abrir '{}'",
                    pending.target_name
                ))
                .size(13.)
                .color(TEXT),
            );
            ui.add_space(16.);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Salvar e trocar").strong().color(CANVAS))
                            .fill(ACCENT),
                    )
                    .clicked()
                {
                    decision = Some(Some(true));
                }
                if ui.button("Descartar e trocar").clicked() {
                    decision = Some(Some(false));
                }
                if ui.button("Cancelar").clicked() {
                    decision = Some(None);
                }
            });
        });

        match decision {
            Some(Some(save_dirty)) => {
                self.confirm_pending_workspace_switch(&pending.target_id, save_dirty);
            }
            Some(None) => {
                self.workspace.pending_switch = None;
            }
            None => {}
        }
    }

    pub(super) fn workspace_manager_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.manager_open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let modal_w = (viewport.width() - 64.).clamp(400., 500.);
        let modal_h = (viewport.height() - 88.).clamp(380., 540.);

        enum ManagerAction {
            Select(String),
            Switch { id: String, name: String },
            SaveAndSwitch(String),
            DiscardAndSwitch(String),
            CancelSwitch,
            OpenNewWizard,
            OpenEdit(String),
            AskDelete(String),
            ConfirmDelete(String),
            CancelDelete,
        }

        let mut actions: Vec<ManagerAction> = Vec::new();
        let mut open = self.workspace.manager_open;
        let summaries = self.workspace.summaries.clone();
        let active_id = self.workspace.active.as_ref().map(|m| m.id.clone());
        let selected_id = self
            .workspace
            .selected_workspace_id
            .clone()
            .filter(|id| summaries.iter().any(|s| &s.id == id));
        let pending_switch = self.workspace.pending_switch.clone();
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
                        .fill(WARNING.gamma_multiply(0.12))
                        .stroke(Stroke::new(1., WARNING.gamma_multiply(0.75)))
                        .corner_radius(7)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                icons::draw_inline(ui, Icon::StatusError, 15., WARNING);
                                ui.label(
                                    RichText::new(format!(
                                        "Existem alterações não salvas antes de abrir '{}'",
                                        pending.target_name
                                    ))
                                    .size(12.5)
                                    .color(TEXT),
                                );
                            });
                            ui.add_space(8.);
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

                // Banner de confirmação de exclusão acionado pelo botão inferior "Excluir"
                if let Some(del_id) = &confirm_delete_id
                    && let Some(target_summary) = summaries.iter().find(|s| &s.id == del_id)
                {
                    egui::Frame::new()
                        .fill(ERROR.gamma_multiply(0.14))
                        .stroke(Stroke::new(1., ERROR.gamma_multiply(0.75)))
                        .corner_radius(7)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Excluir workspace '{}'?",
                                    target_summary.name
                                ))
                                .size(12.5)
                                .strong()
                                .color(TEXT),
                            );
                            ui.label(
                                RichText::new(
                                    "Remove apenas metadados; pastas de projetos em disco não serão apagadas",
                                )
                                .size(12.)
                                .color(WARNING),
                            );
                            ui.add_space(8.);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Confirmar exclusão")
                                                .size(12.0)
                                                .strong()
                                                .color(CANVAS),
                                        )
                                        .fill(ERROR)
                                        .stroke(Stroke::new(1., ERROR)),
                                    )
                                    .clicked()
                                {
                                    actions.push(ManagerAction::ConfirmDelete(del_id.clone()));
                                }
                                if ui.button(RichText::new("Cancelar").size(12.0)).clicked() {
                                    actions.push(ManagerAction::CancelDelete);
                                }
                            });
                        });
                    ui.add_space(8.);
                }

                let footer_h = 44.;
                let list_h = (ui.available_height() - footer_h - 12.).max(140.);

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
                                    ui.add_space(16.);
                                    ui.label(
                                        RichText::new(
                                            "Nenhum workspace salvo ainda.\nClique em \"Novo workspace\" abaixo para começar.",
                                        )
                                        .size(12.5)
                                        .color(MUTED),
                                    );
                                    return;
                                }

                                for summary in &summaries {
                                    let is_active = active_id.as_deref() == Some(summary.id.as_str());
                                    let is_selected =
                                        selected_id.as_deref() == Some(summary.id.as_str());

                                    let card_id =
                                        ui.make_persistent_id(("ws-card", summary.id.as_str()));
                                    let prev_hovered = ui.ctx().memory(|m| {
                                        m.data
                                            .get_temp::<bool>(card_id.with("hov"))
                                            .unwrap_or(false)
                                    });

                                    let card_fill = if is_selected {
                                        ACCENT.gamma_multiply(0.18)
                                    } else if prev_hovered {
                                        RAISED
                                    } else {
                                        SURFACE
                                    };
                                    let card_stroke = if is_selected {
                                        Stroke::new(1.25, ACCENT.gamma_multiply(0.85))
                                    } else if prev_hovered {
                                        Stroke::new(1., ACCENT.gamma_multiply(0.35))
                                    } else {
                                        Stroke::new(1., BORDER)
                                    };

                                    let frame_resp = egui::Frame::new()
                                        .fill(card_fill)
                                        .stroke(card_stroke)
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::symmetric(10, 9))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                icons::draw_inline(
                                                    ui,
                                                    Icon::Workspace,
                                                    16.,
                                                    if is_selected || is_active {
                                                        ACCENT
                                                    } else {
                                                        SECONDARY
                                                    },
                                                );
                                                ui.label(
                                                    RichText::new(&summary.name)
                                                        .size(13.5)
                                                        .strong()
                                                        .color(TEXT),
                                                );
                                                if is_active {
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            label(ui, "Ativo", ACCENT, 12.0);
                                                        },
                                                    );
                                                }
                                            });
                                            ui.add_space(4.);
                                            let proj_word = if summary.project_count == 1 {
                                                "projeto"
                                            } else {
                                                "projetos"
                                            };
                                            let subtitle = if summary.cluster_count > 0 {
                                                let cluster_word = if summary.cluster_count == 1 {
                                                    "cluster"
                                                } else {
                                                    "clusters"
                                                };
                                                format!(
                                                    "{} {proj_word} · {} {cluster_word}",
                                                    summary.project_count, summary.cluster_count
                                                )
                                            } else {
                                                format!("{} {proj_word}", summary.project_count)
                                            };
                                            ui.label(
                                                RichText::new(subtitle).size(12.0).color(MUTED),
                                            );
                                        });

                                    let card_resp = ui
                                        .interact(frame_resp.response.rect, card_id, Sense::click())
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(
                                            "Clique para selecionar · Duplo clique para abrir",
                                        );
                                    ui.ctx().memory_mut(|m| {
                                        m.data.insert_temp(card_id.with("hov"), card_resp.hovered());
                                    });

                                    if card_resp.double_clicked() {
                                        actions.push(ManagerAction::Select(summary.id.clone()));
                                        actions.push(ManagerAction::Switch {
                                            id: summary.id.clone(),
                                            name: summary.name.clone(),
                                        });
                                    } else if card_resp.clicked() {
                                        actions.push(ManagerAction::Select(summary.id.clone()));
                                    }

                                    ui.add_space(8.);
                                }
                            });
                    });

                ui.add_space(12.);

                // Barra inferior de ações: Novo workspace | Editar | Excluir
                ui.horizontal(|ui| {
                    let new_btn = ide_primary_button(
                        ui,
                        "Novo workspace",
                        true,
                        Vec2::new(128., 32.),
                    );
                    if new_btn.clicked() {
                        actions.push(ManagerAction::OpenNewWizard);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let has_selection = selected_id.is_some();
                        let delete_btn =
                            ide_danger_button(ui, "Excluir", has_selection, Vec2::new(78., 32.))
                                .on_hover_text(
                                    "Remove o workspace selecionado sem apagar pastas de projetos no disco",
                                )
                                .on_disabled_hover_text("Selecione um workspace na lista acima");
                        if delete_btn.clicked()
                            && let Some(sel) = &selected_id
                        {
                            actions.push(ManagerAction::AskDelete(sel.clone()));
                        }

                        let edit_btn = ui
                            .add_enabled(
                                has_selection,
                                egui::Button::new(
                                    RichText::new("Editar").size(12.).color(if has_selection {
                                        TEXT
                                    } else {
                                        MUTED
                                    }),
                                )
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(78., 32.)),
                            )
                            .on_hover_text(
                                "Editar nome, ID, projetos e clusters do workspace selecionado",
                            )
                            .on_disabled_hover_text("Selecione um workspace na lista acima");
                        if edit_btn.clicked()
                            && let Some(sel) = &selected_id
                        {
                            actions.push(ManagerAction::OpenEdit(sel.clone()));
                        }
                    });
                });
            });

        if !open {
            self.close_workspace_manager();
        }

        for action in actions {
            match action {
                ManagerAction::Select(id) => {
                    if self.workspace.confirm_delete_id.as_deref() != Some(id.as_str()) {
                        self.workspace.confirm_delete_id = None;
                    }
                    self.workspace.selected_workspace_id = Some(id);
                }
                ManagerAction::Switch { id, name } => {
                    self.request_switch_workspace(&id, name);
                }
                ManagerAction::SaveAndSwitch(target_id) => {
                    self.confirm_pending_workspace_switch(&target_id, true);
                }
                ManagerAction::DiscardAndSwitch(target_id) => {
                    self.confirm_pending_workspace_switch(&target_id, false);
                }
                ManagerAction::CancelSwitch => {
                    self.workspace.pending_switch = None;
                }
                ManagerAction::OpenNewWizard => {
                    self.open_new_workspace_wizard();
                }
                ManagerAction::OpenEdit(id) => {
                    if let Err(error) = self.open_edit_workspace(&id) {
                        self.failure(error);
                    }
                }
                ManagerAction::AskDelete(id) => {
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
            }
        }
    }

    pub(super) fn new_workspace_wizard_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.wizard.open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let win_w = (viewport.width() - 48.).clamp(620., 840.);
        let win_h = (viewport.height() - 60.).clamp(440., 610.);

        enum WizardAction {
            PickFolder,
            ToggleProject(PathBuf),
            SelectAllProjects,
            ClearSelectedProjects,
            ToggleCluster(String),
            CreateWithSelection,
            CreateEmpty,
            Cancel,
        }

        let mut actions: Vec<WizardAction> = Vec::new();
        let mut open = self.workspace.wizard.open;
        let clusters: Vec<Cluster> = self
            .workspace
            .importable_global_clusters(&[])
            .into_iter()
            .cloned()
            .collect();
        let discovered = self.workspace.wizard.discovered_projects.clone();
        let scanned_folders = self.workspace.wizard.scanned_folders.clone();
        let selected_count = self.workspace.wizard.selected_project_paths.len();
        let selected_cluster_count = self.workspace.wizard.selected_cluster_ids.len();
        let wizard_error = self.workspace.wizard.error.clone();

        egui::Window::new("Novo Workspace")
            .id(egui::Id::unique("new-workspace-wizard-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .max_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let total_w = ui.available_width().min(win_w);
                ui.set_max_width(total_w);

                ui.horizontal(|ui| {
                    icons::draw_inline(ui, Icon::Workspace, 18., ACCENT);
                    ui.label(
                        RichText::new("Assistente de Novo Workspace")
                            .size(14.5)
                            .strong()
                            .color(TEXT),
                    );
                });
                ui.add_space(8.);

                if let Some(error) = &wizard_error {
                    egui::Frame::new()
                        .fill(ERROR.gamma_multiply(0.14))
                        .stroke(Stroke::new(1., ERROR.gamma_multiply(0.8)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_max_width((total_w - 20.).max(200.));
                            ui.label(RichText::new(error).size(12.).color(ERROR));
                        });
                    ui.add_space(8.);
                }

                let footer_h = 44.;
                let body_h = (ui.available_height() - footer_h - 12.).max(220.);
                let gap = 12.0;
                let left_w = ((total_w - gap) * 0.45).floor().max(220.);
                let right_w = (total_w - left_w - gap).max(220.);

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    // Coluna Esquerda: Nome, seleção de pastas acumulativa e clusters globais
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(left_w);
                            label(ui, "Nome do workspace", MUTED, 12.);
                            ui.add_space(4.);
                            ui.add(
                                TextEdit::singleline(&mut self.workspace.wizard.name)
                                    .hint_text("Ex.: Backend Java 21")
                                    .desired_width((left_w - 4.).max(140.)),
                            );

                            ui.add_space(12.);
                            label(ui, "Projetos por pasta", MUTED, 12.);
                            ui.add_space(4.);
                            ui.label(
                                RichText::new(
                                    "Escolha uma pasta para listar os projetos ao lado. Você pode repetir para acumular projetos de várias pastas",
                                )
                                .size(12.0)
                                .color(SECONDARY),
                            );
                            ui.add_space(8.);
                            let pick_label = if scanned_folders.is_empty() {
                                "Selecionar pasta"
                            } else {
                                "Selecionar outra pasta"
                            };
                            if ide_secondary_button(ui, pick_label, Vec2::new(158., 28.)).clicked()
                            {
                                actions.push(WizardAction::PickFolder);
                            }

                            if !scanned_folders.is_empty() {
                                ui.add_space(8.);
                                label(
                                    ui,
                                    format!(
                                        "{} pasta(s) escaneada(s) · {} projeto(s) selecionado(s)",
                                        scanned_folders.len(),
                                        selected_count
                                    ),
                                    ACCENT,
                                    12.,
                                );
                                egui::ScrollArea::vertical()
                                    .id_salt("wizard-scanned-folders")
                                    .max_height(52.)
                                    .show(ui, |ui| {
                                        for folder in &scanned_folders {
                                            let full = folder.display().to_string();
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("• {full}"))
                                                        .size(12.0)
                                                        .color(MUTED),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(full);
                                        }
                                    });
                            } else {
                                ui.add_space(4.);
                                ui.label(
                                    RichText::new(
                                        "Opcional: você também pode criar um workspace vazio",
                                    )
                                    .size(12.)
                                    .color(MUTED),
                                );
                            }

                            ui.add_space(12.);
                            ui.horizontal(|ui| {
                                icons::draw_inline(ui, Icon::Cluster, 14., ACCENT);
                                label(ui, "Importar clusters globais", MUTED, 12.);
                            });
                            ui.add_space(4.);

                            let clusters_h = (ui.available_height() - 4.).max(80.);
                            let left_inner_w = (left_w - 18.).max(160.);
                            egui::Frame::new()
                                .fill(EDITOR)
                                .stroke(Stroke::new(1., BORDER))
                                .corner_radius(6)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_max_width(left_inner_w);
                                    egui::ScrollArea::vertical()
                                        .id_salt("wizard-clusters-scroll")
                                        .max_height(clusters_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if clusters.is_empty() {
                                                ui.label(
                                                    RichText::new(
                                                        "Nenhum cluster global salvo ainda",
                                                    )
                                                    .size(12.0)
                                                    .color(MUTED),
                                                );
                                                return;
                                            }
                                            for cluster in &clusters {
                                                let mut checked = self
                                                    .workspace
                                                    .wizard
                                                    .is_cluster_selected(&cluster.id);
                                                let accent = rgba_to_color32(cluster.accent_color);
                                                ui.horizontal(|ui| {
                                                    if ui.checkbox(&mut checked, "").changed() {
                                                        actions.push(WizardAction::ToggleCluster(
                                                            cluster.id.clone(),
                                                        ));
                                                    }
                                                    draw_cluster_swatch(
                                                        ui,
                                                        cluster.bg_color,
                                                        cluster.accent_color,
                                                        14.,
                                                    );
                                                    icons::draw_inline(
                                                        ui,
                                                        Icon::Cluster,
                                                        14.,
                                                        accent,
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&cluster.name)
                                                                .size(12.)
                                                                .color(TEXT),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&cluster.name);
                                                    let p_count = cluster.project_paths.len();
                                                    ui.label(
                                                        RichText::new(format!("({p_count})"))
                                                            .size(12.)
                                                            .color(MUTED),
                                                    );
                                                });
                                            }
                                        });
                                });
                        },
                    );

                    // Coluna Direita (painel lateral): Projetos descobertos com checkboxes
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(right_w);
                            ui.allocate_ui_with_layout(
                                Vec2::new(right_w, 28.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    label(ui, "Projetos descobertos", MUTED, 12.);
                                    if !discovered.is_empty() {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ide_secondary_button(
                                                    ui,
                                                    "Limpar",
                                                    Vec2::new(60., 26.),
                                                )
                                                .clicked()
                                                {
                                                    actions
                                                        .push(WizardAction::ClearSelectedProjects);
                                                }
                                                if ide_secondary_button(
                                                    ui,
                                                    "Todos",
                                                    Vec2::new(56., 26.),
                                                )
                                                .clicked()
                                                {
                                                    actions.push(WizardAction::SelectAllProjects);
                                                }
                                            },
                                        );
                                    }
                                },
                            );
                            ui.add_space(4.);

                            let side_h = (ui.available_height() - 4.).max(140.);
                            let right_inner_w = (right_w - 18.).max(160.);
                            egui::Frame::new()
                                .fill(EDITOR)
                                .stroke(Stroke::new(1., BORDER))
                                .corner_radius(7)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_max_width(right_inner_w);
                                    egui::ScrollArea::vertical()
                                        .id_salt("wizard-discovered-projects")
                                        .max_height(side_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if discovered.is_empty() {
                                                ui.add_space(16.);
                                                ui.label(
                                                    RichText::new(
                                                        "Nenhuma pasta selecionada ainda.\n\nClique em \"Selecionar pasta\" para descobrir projetos e marcá-los individualmente, ou crie um workspace vazio",
                                                    )
                                                    .size(12.)
                                                    .color(MUTED),
                                                );
                                                return;
                                            }

                                            for proj in &discovered {
                                                let mut checked = self
                                                    .workspace
                                                    .wizard
                                                    .is_project_selected(&proj.path);
                                                let row_fill = if checked {
                                                    ACCENT.gamma_multiply(0.14)
                                                } else {
                                                    SURFACE
                                                };
                                                let row_stroke = if checked {
                                                    Stroke::new(1., ACCENT.gamma_multiply(0.55))
                                                } else {
                                                    Stroke::new(1., BORDER)
                                                };
                                                let path_str = proj.path.display().to_string();
                                                egui::Frame::new()
                                                    .fill(row_fill)
                                                    .stroke(row_stroke)
                                                    .corner_radius(6)
                                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                                    .show(ui, |ui| {
                                                        ui.set_max_width(
                                                            (right_inner_w - 18.).max(140.),
                                                        );
                                                        ui.horizontal(|ui| {
                                                            if ui
                                                                .checkbox(&mut checked, "")
                                                                .changed()
                                                            {
                                                                actions.push(
                                                                    WizardAction::ToggleProject(
                                                                        proj.path.clone(),
                                                                    ),
                                                                );
                                                            }
                                                            icons::draw_inline(
                                                                ui,
                                                                Icon::Project,
                                                                14.,
                                                                if checked {
                                                                    ACCENT
                                                                } else {
                                                                    SECONDARY
                                                                },
                                                            );
                                                            if let Some(kind) = &proj.kind_label {
                                                                ui.with_layout(
                                                                    Layout::right_to_left(
                                                                        Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        label(
                                                                            ui, kind, ACCENT, 12.0,
                                                                        );
                                                                        ui.with_layout(
                                                                            Layout::left_to_right(
                                                                                Align::Center,
                                                                            ),
                                                                            |ui| {
                                                                                ui.add(
                                                                                    egui::Label::new(
                                                                                        RichText::new(
                                                                                            &proj.name,
                                                                                        )
                                                                                        .size(12.5)
                                                                                        .strong()
                                                                                        .color(TEXT),
                                                                                    )
                                                                                    .truncate(),
                                                                                )
                                                                                .on_hover_text(
                                                                                    &proj.name,
                                                                                );
                                                                            },
                                                                        );
                                                                    },
                                                                );
                                                            } else {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(&proj.name)
                                                                            .size(12.5)
                                                                            .strong()
                                                                            .color(TEXT),
                                                                    )
                                                                    .truncate(),
                                                                )
                                                                .on_hover_text(&proj.name);
                                                            }
                                                        });
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&path_str)
                                                                    .size(12.0)
                                                                    .color(MUTED),
                                                            )
                                                            .truncate(),
                                                        )
                                                        .on_hover_text(&path_str);
                                                    });
                                                ui.add_space(4.);
                                            }
                                        });
                                });
                        },
                    );
                });

                ui.add_space(12.);

                let can_create = !self.workspace.wizard.name.trim().is_empty();
                let has_attachments = selected_count > 0 || selected_cluster_count > 0;

                ui.horizontal(|ui| {
                    if ide_secondary_button(ui, "Cancelar", Vec2::new(92., 32.)).clicked() {
                        actions.push(WizardAction::Cancel);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let primary_label = if selected_count > 0 && selected_cluster_count > 0 {
                            format!(
                                "Criar workspace ({selected_count} proj., {selected_cluster_count} cl.)"
                            )
                        } else if selected_count > 0 {
                            format!("Criar workspace ({selected_count} proj.)")
                        } else if selected_cluster_count > 0 {
                            let c_word = if selected_cluster_count == 1 {
                                "cluster"
                            } else {
                                "clusters"
                            };
                            format!("Criar workspace ({selected_cluster_count} {c_word})")
                        } else {
                            "Criar workspace vazio".to_owned()
                        };
                        if ide_primary_button(ui, &primary_label, can_create, Vec2::new(172., 32.))
                            .clicked()
                        {
                            actions.push(WizardAction::CreateWithSelection);
                        }

                        if has_attachments
                            && ui
                                .add_enabled(
                                    can_create,
                                    egui::Button::new(
                                        RichText::new("Criar vazio").size(12.).color(if can_create {
                                            TEXT
                                        } else {
                                            MUTED
                                        }),
                                    )
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::new(102., 32.)),
                                )
                                .on_hover_text(
                                    "Cria o workspace sem vincular projetos ou clusters selecionados",
                                )
                                .clicked()
                        {
                            actions.push(WizardAction::CreateEmpty);
                        }
                    });
                });
            });

        if !open {
            self.close_new_workspace_wizard();
        }

        for action in actions {
            match action {
                WizardAction::PickFolder => {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Selecionar pasta para buscar projetos")
                        .pick_folder()
                    {
                        match workspace::discover_projects_in_folder(&folder) {
                            Ok(projects) => {
                                self.workspace.wizard.error = None;
                                self.workspace.wizard.add_discovered(folder, projects);
                            }
                            Err(err) => {
                                self.workspace.wizard.error = Some(err);
                            }
                        }
                    }
                }
                WizardAction::ToggleProject(path) => {
                    self.workspace.wizard.toggle_project_selection(&path);
                }
                WizardAction::SelectAllProjects => {
                    let all_paths: Vec<PathBuf> = self
                        .workspace
                        .wizard
                        .discovered_projects
                        .iter()
                        .map(|p| p.path.clone())
                        .collect();
                    for path in all_paths {
                        if !self.workspace.wizard.is_project_selected(&path) {
                            self.workspace.wizard.selected_project_paths.push(path);
                        }
                    }
                }
                WizardAction::ClearSelectedProjects => {
                    self.workspace.wizard.selected_project_paths.clear();
                }
                WizardAction::ToggleCluster(cluster_id) => {
                    self.workspace.wizard.toggle_cluster_selection(&cluster_id);
                }
                WizardAction::CreateWithSelection => {
                    let _ = self.create_workspace_from_wizard(false);
                }
                WizardAction::CreateEmpty => {
                    let _ = self.create_workspace_from_wizard(true);
                }
                WizardAction::Cancel => {
                    self.close_new_workspace_wizard();
                }
            }
        }
    }

    pub(super) fn edit_workspace_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.edit_modal.open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let win_w = (viewport.width() - 48.).clamp(640., 940.);
        let win_h = (viewport.height() - 56.).clamp(480., 660.);

        enum EditAction {
            AddSingleProjectFolder,
            DiscoverProjectsInFolder,
            ToggleDiscoveredNew(PathBuf),
            SelectAllDiscovered,
            ClearSelectedDiscovered,
            ApplySelectedDiscovered,
            ToggleRemoveProject(usize),
            ToggleAttachCluster(String),
            StartNewCluster,
            StartEditCluster(String),
            DeleteGlobalCluster(String),
            ApplyPreset(&'static str),
            ToggleClusterDraftProject(PathBuf),
            SaveClusterDraft,
            CancelClusterDraft,
            SaveWorkspace,
            Cancel,
        }

        let mut actions: Vec<EditAction> = Vec::new();
        let mut open = self.workspace.edit_modal.open;
        let original_id = self.workspace.edit_modal.original_id.clone();
        let summaries = self.workspace.summaries.clone();
        let clusters: Vec<Cluster> = self
            .workspace
            .workspace_visible_clusters(&original_id)
            .into_iter()
            .cloned()
            .collect();
        let discovered = self.workspace.edit_modal.discovered_projects.clone();
        let scanned_folders_count = self.workspace.edit_modal.scanned_folders.len();
        let modal_error = self.workspace.edit_modal.error.clone();
        let cluster_draft_open = self.workspace.edit_modal.cluster_draft_open;

        // Validação ao vivo do ID do workspace
        let trimmed_ws_id = self.workspace.edit_modal.id_input.trim().to_owned();
        let ws_id_validation = if let Err(err) = workspace::validate_workspace_id(&trimmed_ws_id) {
            Err(err)
        } else if trimmed_ws_id != original_id
            && summaries.iter().any(|s| {
                if cfg!(windows) {
                    s.id.eq_ignore_ascii_case(&trimmed_ws_id)
                        && !s.id.eq_ignore_ascii_case(&original_id)
                } else {
                    s.id == trimmed_ws_id
                }
            })
        {
            Err(format!(
                "Já existe outro workspace com o ID '{trimmed_ws_id}'."
            ))
        } else {
            Ok(())
        };

        // Pré-calcula validação de IDs de projetos ativos
        let project_id_errors: Vec<Option<String>> = self
            .workspace
            .edit_modal
            .projects
            .iter()
            .enumerate()
            .map(|(idx, entry)| {
                if entry.removed {
                    return None;
                }
                let cur_pid = entry.id_input.trim();
                if let Err(err) = workspace::validate_project_id(cur_pid) {
                    Some(err)
                } else if self.workspace.edit_modal.projects.iter().enumerate().any(
                    |(other_idx, other)| {
                        other_idx != idx && !other.removed && other.id_input.trim() == cur_pid
                    },
                ) {
                    Some(format!("ID '{cur_pid}' duplicado neste workspace."))
                } else {
                    None
                }
            })
            .collect();
        let all_project_ids_valid = project_id_errors.iter().all(Option::is_none);

        // Snapshot dos projetos ativos para atribuição a clusters
        let active_project_choices: Vec<(PathBuf, String)> = self
            .workspace
            .edit_modal
            .projects
            .iter()
            .filter(|p| !p.removed)
            .map(|p| {
                let display = if p.name_input.trim().is_empty() {
                    p.path
                        .file_name()
                        .unwrap_or(p.path.as_os_str())
                        .to_string_lossy()
                        .into_owned()
                } else {
                    p.name_input.trim().to_owned()
                };
                (p.path.clone(), display)
            })
            .collect();

        let active_proj_count = active_project_choices.len();

        egui::Window::new("Editar Workspace")
            .id(egui::Id::unique("edit-workspace-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .max_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let total_w = ui.available_width().min(win_w);
                ui.set_max_width(total_w);

                // Cabeçalho + Identidade do Workspace (Nome e ID)
                ui.horizontal(|ui| {
                    icons::draw_inline(ui, Icon::Workspace, 18., ACCENT);
                    ui.label(
                        RichText::new("Configurações do Workspace")
                            .size(14.5)
                            .strong()
                            .color(TEXT),
                    );
                });
                ui.add_space(6.);

                let id_frame_inner_w = (total_w - 22.).max(360.);
                let id_gap = 12.0;
                let half_w = ((id_frame_inner_w - id_gap) * 0.5).floor().max(150.);

                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(
                        1.,
                        if ws_id_validation.is_ok() {
                            BORDER
                        } else {
                            ERROR.gamma_multiply(0.7)
                        },
                    ))
                    .corner_radius(7)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(id_frame_inner_w);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = id_gap;

                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 48.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(half_w);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(half_w, 18.),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            label(ui, "Nome do workspace", MUTED, 12.0);
                                        },
                                    );
                                    ui.add_space(4.);
                                    ui.add(
                                        TextEdit::singleline(
                                            &mut self.workspace.edit_modal.name_input,
                                        )
                                        .hint_text("Nome do workspace")
                                        .desired_width((half_w - 6.).max(120.)),
                                    );
                                },
                            );

                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 48.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(half_w);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(half_w, 18.),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            label(ui, "Identificador (ID)", MUTED, 12.0);
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| match &ws_id_validation {
                                                    Ok(()) => {
                                                        draw_id_status_icon(ui, true, "ID válido");
                                                    }
                                                    Err(err) => {
                                                        draw_id_status_icon(
                                                            ui,
                                                            false,
                                                            &format!("ID inválido: {err}"),
                                                        );
                                                    }
                                                },
                                            );
                                        },
                                    );
                                    ui.add_space(4.);
                                    ui.add(
                                        TextEdit::singleline(
                                            &mut self.workspace.edit_modal.id_input,
                                        )
                                        .hint_text("meu-workspace")
                                        .desired_width((half_w - 6.).max(120.)),
                                    );
                                },
                            );
                        });
                    });

                if let Some(err) = &modal_error {
                    ui.add_space(8.);
                    egui::Frame::new()
                        .fill(ERROR.gamma_multiply(0.14))
                        .stroke(Stroke::new(1., ERROR.gamma_multiply(0.8)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_max_width((total_w - 20.).max(200.));
                            ui.label(RichText::new(err).size(12.0).color(ERROR));
                        });
                }

                ui.add_space(8.);

                let footer_h = 44.;
                let body_h = (ui.available_height() - footer_h - 12.).max(220.);
                let col_gap = 12.0;
                let left_w = ((total_w - col_gap) * 0.56).floor().max(300.);
                let right_w = (total_w - left_w - col_gap).max(240.);

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;

                    // Coluna Esquerda: Projetos + Clusters do Workspace (ou editor inline de cluster)
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(left_w);
                            let left_frame_inner_w = (left_w - 18.).max(220.);

                            if cluster_draft_open {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, 28.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        icons::draw_inline(ui, Icon::Cluster, 14., ACCENT);
                                        let header = if self
                                            .workspace
                                            .edit_modal
                                            .cluster_draft
                                            .editing_cluster_id
                                            .is_some()
                                        {
                                            "Editar cluster"
                                        } else {
                                            "Novo cluster"
                                        };
                                        label(ui, header, MUTED, 12.);
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ide_secondary_button(
                                                    ui,
                                                    "Voltar",
                                                    Vec2::new(66., 26.),
                                                )
                                                .clicked()
                                                {
                                                    actions.push(EditAction::CancelClusterDraft);
                                                }
                                            },
                                        );
                                    },
                                );
                                ui.add_space(4.);

                                let draft_h = (ui.available_height() - 4.).max(180.);
                                egui::Frame::new()
                                    .fill(EDITOR)
                                    .stroke(Stroke::new(1., ACCENT.gamma_multiply(0.6)))
                                    .corner_radius(7)
                                    .inner_margin(egui::Margin::same(9))
                                    .show(ui, |ui| {
                                        ui.set_max_width(left_frame_inner_w);
                                        egui::ScrollArea::vertical()
                                            .id_salt("edit-ws-cluster-draft-scroll")
                                            .max_height(draft_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                let draft_inner_w =
                                                    (left_frame_inner_w - 14.).max(180.);
                                                ui.set_max_width(draft_inner_w);

                                                label(ui, "Nome do cluster", MUTED, 12.0);
                                                ui.add_space(4.);
                                                ui.add(
                                                    TextEdit::singleline(
                                                        &mut self
                                                            .workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .name_input,
                                                    )
                                                    .hint_text("Ex.: Microserviços, Core")
                                                    .desired_width((draft_inner_w - 8.).max(140.)),
                                                );

                                                ui.add_space(8.);
                                                label(ui, "Escopo do cluster", MUTED, 12.0);
                                                ui.add_space(4.);
                                                ui.horizontal(|ui| {
                                                    let is_local = self
                                                        .workspace
                                                        .edit_modal
                                                        .cluster_draft
                                                        .is_local;
                                                    let global_btn = egui::Button::new(
                                                        RichText::new("Global")
                                                            .size(12.0)
                                                            .strong()
                                                            .color(if !is_local {
                                                                CANVAS
                                                            } else {
                                                                TEXT
                                                            }),
                                                    )
                                                    .fill(if !is_local { ACCENT } else { RAISED })
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        if !is_local { ACCENT } else { BORDER },
                                                    ))
                                                    .corner_radius(CornerRadius::same(6))
                                                    .min_size(Vec2::new(78., 26.));
                                                    if ui
                                                        .add(global_btn)
                                                        .on_hover_text(
                                                            "Disponível para importação em qualquer workspace",
                                                        )
                                                        .clicked()
                                                    {
                                                        self.workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .is_local = false;
                                                    }

                                                    let local_btn = egui::Button::new(
                                                        RichText::new("Local")
                                                            .size(12.0)
                                                            .strong()
                                                            .color(if is_local {
                                                                CANVAS
                                                            } else {
                                                                TEXT
                                                            }),
                                                    )
                                                    .fill(if is_local { WARNING } else { RAISED })
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        if is_local { WARNING } else { BORDER },
                                                    ))
                                                    .corner_radius(CornerRadius::same(6))
                                                    .min_size(Vec2::new(78., 26.));
                                                    if ui
                                                        .add(local_btn)
                                                        .on_hover_text(
                                                            "Exclusivo deste workspace (não pode ser importado em outros workspaces nem exportado)",
                                                        )
                                                        .clicked()
                                                    {
                                                        self.workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .is_local = true;
                                                    }
                                                });
                                                ui.add_space(4.);
                                                let scope_hint = if self
                                                    .workspace
                                                    .edit_modal
                                                    .cluster_draft
                                                    .is_local
                                                {
                                                    "Cluster local: existe apenas neste workspace e não pode ser exportado"
                                                } else {
                                                    "Cluster global: pode ser importado em outros workspaces"
                                                };
                                                ui.label(
                                                    RichText::new(scope_hint)
                                                        .size(12.0)
                                                        .color(MUTED),
                                                );

                                                ui.add_space(8.);
                                                label(ui, "Paletas prontas", MUTED, 12.0);
                                                ui.add_space(4.);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing =
                                                        Vec2::new(6.0, 6.0);
                                                    for preset in CLUSTER_COLOR_PRESETS {
                                                        let selected = self
                                                            .workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .preset_id
                                                            .as_deref()
                                                            == Some(preset.id);
                                                        let bg = rgba_to_color32(preset.bg_color);
                                                        let accent =
                                                            rgba_to_color32(preset.accent_color);
                                                        let btn = egui::Button::new(
                                                            RichText::new(preset.name)
                                                                .size(12.)
                                                                .color(if selected {
                                                                    TEXT
                                                                } else {
                                                                    accent
                                                                }),
                                                        )
                                                        .fill(bg)
                                                        .stroke(Stroke::new(
                                                            if selected { 1.8 } else { 1.0 },
                                                            accent,
                                                        ))
                                                        .corner_radius(CornerRadius::same(6))
                                                        .min_size(Vec2::new(0., 26.));
                                                        if ui.add(btn).clicked() {
                                                            actions.push(EditAction::ApplyPreset(
                                                                preset.id,
                                                            ));
                                                        }
                                                    }
                                                });

                                                ui.add_space(8.);
                                                label(ui, "Cores personalizadas", MUTED, 12.0);
                                                ui.add_space(4.);
                                                ui.label(
                                                    RichText::new(
                                                        "A cor de destaque define a borda do cluster expandido, o ícone do cluster e o cubo dos projetos internos",
                                                    )
                                                    .size(12.)
                                                    .color(SECONDARY),
                                                );
                                                ui.add_space(4.);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Cor de fundo:")
                                                            .size(12.0)
                                                            .color(SECONDARY),
                                                    );
                                                    let mut bg_c = rgba_to_color32(
                                                        self.workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .bg_color,
                                                    );
                                                    if ui
                                                        .color_edit_button_srgba(&mut bg_c)
                                                        .changed()
                                                    {
                                                        self.workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .bg_color = color32_to_rgba(bg_c);
                                                        self.workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .preset_id = None;
                                                    }
                                                    ui.add_space(8.);
                                                    ui.label(
                                                        RichText::new("Cor de destaque:")
                                                            .size(12.0)
                                                            .color(SECONDARY),
                                                    );
                                                    let mut acc_c = rgba_to_color32(
                                                        self.workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .accent_color,
                                                    );
                                                    if ui
                                                        .color_edit_button_srgba(&mut acc_c)
                                                        .changed()
                                                    {
                                                        self.workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .accent_color = color32_to_rgba(acc_c);
                                                        self.workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .preset_id = None;
                                                    }
                                                });

                                                // Pré-visualização com os projetos realmente marcados
                                                ui.add_space(8.);
                                                label(ui, "Pré-visualização", MUTED, 12.0);
                                                ui.add_space(4.);
                                                let preview_bg = rgba_to_color32(
                                                    self.workspace
                                                        .edit_modal
                                                        .cluster_draft
                                                        .bg_color,
                                                );
                                                let preview_acc = rgba_to_color32(
                                                    self.workspace
                                                        .edit_modal
                                                        .cluster_draft
                                                        .accent_color,
                                                );
                                                let marked_preview_names: Vec<String> = self
                                                    .workspace
                                                    .edit_modal
                                                    .cluster_draft
                                                    .selected_project_paths
                                                    .iter()
                                                    .map(|path| {
                                                        active_project_choices
                                                            .iter()
                                                            .find(|(p, _)| same_file_path(p, path))
                                                            .map(|(_, name)| name.clone())
                                                            .unwrap_or_else(|| {
                                                                path.file_name()
                                                                    .unwrap_or(path.as_os_str())
                                                                    .to_string_lossy()
                                                                    .into_owned()
                                                            })
                                                    })
                                                    .collect();
                                                egui::Frame::new()
                                                    .fill(preview_bg)
                                                    .stroke(Stroke::new(1.2, preview_acc))
                                                    .corner_radius(6)
                                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                                    .show(ui, |ui| {
                                                        ui.set_max_width(
                                                            (draft_inner_w - 20.).max(140.),
                                                        );
                                                        ui.horizontal(|ui| {
                                                            icons::draw_inline(
                                                                ui,
                                                                Icon::Cluster,
                                                                14.,
                                                                preview_acc,
                                                            );
                                                            let preview_name = self
                                                                .workspace
                                                                .edit_modal
                                                                .cluster_draft
                                                                .name_input
                                                                .trim();
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(
                                                                        if preview_name.is_empty() {
                                                                            "Prévia do cluster"
                                                                        } else {
                                                                            preview_name
                                                                        },
                                                                    )
                                                                    .size(12.)
                                                                    .strong()
                                                                    .color(TEXT),
                                                                )
                                                                .truncate(),
                                                            );
                                                        });
                                                        ui.add_space(4.);
                                                        if marked_preview_names.is_empty() {
                                                            ui.horizontal(|ui| {
                                                                ui.add_space(16.);
                                                                ui.label(
                                                                    RichText::new(
                                                                        "Nenhum projeto selecionado",
                                                                    )
                                                                    .size(12.)
                                                                    .color(MUTED),
                                                                );
                                                            });
                                                        } else {
                                                            egui::ScrollArea::vertical()
                                                                .id_salt(
                                                                    "edit-ws-cluster-preview-scroll",
                                                                )
                                                                .max_height(88.)
                                                                .show(ui, |ui| {
                                                                    for proj_name in
                                                                        &marked_preview_names
                                                                    {
                                                                        ui.horizontal(|ui| {
                                                                            ui.add_space(16.);
                                                                            icons::draw_inline(
                                                                                ui,
                                                                                Icon::Project,
                                                                                13.,
                                                                                preview_acc,
                                                                            );
                                                                            ui.add(
                                                                                egui::Label::new(
                                                                                    RichText::new(
                                                                                        proj_name,
                                                                                    )
                                                                                    .size(12.0)
                                                                                    .color(TEXT),
                                                                                )
                                                                                .truncate(),
                                                                            )
                                                                            .on_hover_text(
                                                                                proj_name,
                                                                            );
                                                                        });
                                                                    }
                                                                });
                                                        }
                                                    });

                                                ui.add_space(8.);
                                                label(ui, "Projetos neste cluster", MUTED, 12.0);
                                                ui.add_space(4.);
                                                let editing_cid = self
                                                    .workspace
                                                    .edit_modal
                                                    .cluster_draft
                                                    .editing_cluster_id
                                                    .as_deref();
                                                let eligible_project_choices: Vec<&(
                                                    PathBuf,
                                                    String,
                                                )> = active_project_choices
                                                    .iter()
                                                    .filter(|(p_path, _)| {
                                                        !workspace::is_project_in_other_cluster(
                                                            &self.workspace.clusters,
                                                            &self
                                                                .workspace
                                                                .edit_modal
                                                                .attached_cluster_ids,
                                                            editing_cid,
                                                            p_path,
                                                        )
                                                    })
                                                    .collect();
                                                if active_project_choices.is_empty() {
                                                    ui.label(
                                                        RichText::new(
                                                            "Nenhum projeto ativo neste workspace",
                                                        )
                                                        .size(12.)
                                                        .color(MUTED),
                                                    );
                                                } else if eligible_project_choices.is_empty() {
                                                    ui.label(
                                                        RichText::new(
                                                            "Todos os projetos deste workspace já estão em outros clusters",
                                                        )
                                                        .size(12.)
                                                        .color(MUTED),
                                                    );
                                                } else {
                                                    for (p_path, p_name) in
                                                        eligible_project_choices
                                                    {
                                                        let mut in_cluster = self
                                                            .workspace
                                                            .edit_modal
                                                            .cluster_draft
                                                            .is_project_selected(p_path);
                                                        ui.horizontal(|ui| {
                                                            if ui
                                                                .checkbox(&mut in_cluster, "")
                                                                .changed()
                                                            {
                                                                actions.push(
                                                                    EditAction::ToggleClusterDraftProject(
                                                                        p_path.clone(),
                                                                    ),
                                                                );
                                                            }
                                                            icons::draw_inline(
                                                                ui,
                                                                Icon::Project,
                                                                13.,
                                                                if in_cluster {
                                                                    preview_acc
                                                                } else {
                                                                    SECONDARY
                                                                },
                                                            );
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(p_name)
                                                                        .size(12.0)
                                                                        .color(TEXT),
                                                                )
                                                                .truncate(),
                                                            )
                                                            .on_hover_text(p_name);
                                                        });
                                                    }
                                                }

                                                if let Some(err) =
                                                    &self.workspace.edit_modal.cluster_draft.error
                                                {
                                                    ui.add_space(4.);
                                                    ui.label(
                                                        RichText::new(err).size(12.).color(ERROR),
                                                    );
                                                }

                                                ui.add_space(12.);
                                                ui.horizontal(|ui| {
                                                    if ide_primary_button(
                                                        ui,
                                                        "Salvar cluster",
                                                        true,
                                                        Vec2::new(116., 28.),
                                                    )
                                                    .clicked()
                                                    {
                                                        actions.push(EditAction::SaveClusterDraft);
                                                    }
                                                    if ide_secondary_button(
                                                        ui,
                                                        "Cancelar",
                                                        Vec2::new(78., 28.),
                                                    )
                                                    .clicked()
                                                    {
                                                        actions
                                                            .push(EditAction::CancelClusterDraft);
                                                    }
                                                });
                                            });
                                    });
                            } else {
                                // Cabeçalho da coluna esquerda: Projetos e Clusters do Workspace
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, 28.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        label(ui, "Projetos e clusters", MUTED, 12.);
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ide_secondary_button(
                                                    ui,
                                                    "+ Novo cluster",
                                                    Vec2::new(0., 26.),
                                                )
                                                .on_hover_text("Criar e estilizar um novo cluster")
                                                .clicked()
                                                {
                                                    actions.push(EditAction::StartNewCluster);
                                                }
                                                if ide_secondary_button(
                                                    ui,
                                                    "+ Pasta",
                                                    Vec2::new(0., 26.),
                                                )
                                                .on_hover_text(
                                                    "Adicionar uma pasta de projeto diretamente",
                                                )
                                                .clicked()
                                                {
                                                    actions
                                                        .push(EditAction::AddSingleProjectFolder);
                                                }
                                            },
                                        );
                                    },
                                );
                                ui.add_space(4.);

                                let contents_h = (ui.available_height() - 4.).max(160.);
                                egui::Frame::new()
                                    .fill(EDITOR)
                                    .stroke(Stroke::new(1., BORDER))
                                    .corner_radius(7)
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_max_width(left_frame_inner_w);
                                        egui::ScrollArea::vertical()
                                            .id_salt("edit-ws-contents-scroll")
                                            .max_height(contents_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                let card_outer_w =
                                                    (left_frame_inner_w - 14.).max(200.);
                                                ui.set_max_width(card_outer_w);

                                                // Seção 1: Projetos do Workspace
                                                ui.horizontal(|ui| {
                                                    icons::draw_inline(
                                                        ui,
                                                        Icon::Project,
                                                        13.,
                                                        ACCENT,
                                                    );
                                                    label(
                                                        ui,
                                                        format!("Projetos ({active_proj_count})"),
                                                        SECONDARY,
                                                        12.0,
                                                    );
                                                });
                                                ui.add_space(4.);

                                                if self.workspace.edit_modal.projects.is_empty() {
                                                    ui.label(
                                                        RichText::new(
                                                            "Nenhum projeto neste workspace. Use \"+ Pasta\" acima ou descubra projetos no painel ao lado",
                                                        )
                                                        .size(12.0)
                                                        .color(MUTED),
                                                    );
                                                } else {
                                                    let proj_len =
                                                        self.workspace.edit_modal.projects.len();
                                                    let card_inner_w =
                                                        (card_outer_w - 18.).max(180.);
                                                    for idx in 0..proj_len {
                                                        let removed = self
                                                            .workspace
                                                            .edit_modal
                                                            .projects[idx]
                                                            .removed;
                                                        let path_str = self
                                                            .workspace
                                                            .edit_modal
                                                            .projects[idx]
                                                            .path
                                                            .display()
                                                            .to_string();
                                                        let pid_err = &project_id_errors[idx];

                                                        let card_fill = if removed {
                                                            ERROR.gamma_multiply(0.10)
                                                        } else {
                                                            SURFACE
                                                        };
                                                        let card_stroke = if removed {
                                                            Stroke::new(
                                                                1.,
                                                                ERROR.gamma_multiply(0.45),
                                                            )
                                                        } else if pid_err.is_some() {
                                                            Stroke::new(
                                                                1.,
                                                                ERROR.gamma_multiply(0.8),
                                                            )
                                                        } else {
                                                            Stroke::new(1., BORDER)
                                                        };

                                                        egui::Frame::new()
                                                            .fill(card_fill)
                                                            .stroke(card_stroke)
                                                            .corner_radius(6)
                                                            .inner_margin(egui::Margin::symmetric(
                                                                8, 7,
                                                            ))
                                                            .show(ui, |ui| {
                                                                ui.set_max_width(card_inner_w);
                                                                ui.allocate_ui_with_layout(
                                                                    Vec2::new(card_inner_w, 26.),
                                                                    Layout::right_to_left(
                                                                        Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        let action_clicked =
                                                                            if removed {
                                                                                ide_restore_button(
                                                                                    ui,
                                                                                    "Restaurar",
                                                                                    Vec2::new(
                                                                                        78., 26.,
                                                                                    ),
                                                                                )
                                                                                .clicked()
                                                                            } else {
                                                                                ide_danger_button(
                                                                                    ui,
                                                                                    "Remover",
                                                                                    true,
                                                                                    Vec2::new(
                                                                                        74., 26.,
                                                                                    ),
                                                                                )
                                                                                .clicked()
                                                                            };
                                                                        if action_clicked {
                                                                            actions.push(
                                                                                EditAction::ToggleRemoveProject(
                                                                                    idx,
                                                                                ),
                                                                            );
                                                                        }

                                                                        ui.with_layout(
                                                                            Layout::left_to_right(
                                                                                Align::Center,
                                                                            ),
                                                                            |ui| {
                                                                                icons::draw_inline(
                                                                                    ui,
                                                                                    Icon::Project,
                                                                                    14.,
                                                                                    if removed {
                                                                                        MUTED
                                                                                    } else {
                                                                                        ACCENT
                                                                                    },
                                                                                );
                                                                                ui.add(
                                                                                    egui::Label::new(
                                                                                        RichText::new(
                                                                                            &path_str,
                                                                                        )
                                                                                        .size(12.0)
                                                                                        .color(
                                                                                            MUTED,
                                                                                        ),
                                                                                    )
                                                                                    .truncate(),
                                                                                )
                                                                                .on_hover_text(
                                                                                    &path_str,
                                                                                );
                                                                            },
                                                                        );
                                                                    },
                                                                );

                                                                if removed {
                                                                    ui.add_space(4.);
                                                                    ui.label(
                                                                        RichText::new(
                                                                            "Marcado para remoção ao salvar (arquivos em disco preservados)",
                                                                        )
                                                                        .size(12.0)
                                                                        .color(WARNING),
                                                                    );
                                                                } else {
                                                                    ui.add_space(4.);
                                                                    let field_gap = 8.0;
                                                                    let col_w = ((card_inner_w
                                                                        - field_gap)
                                                                        * 0.5)
                                                                        .floor()
                                                                        .max(80.);
                                                                    ui.horizontal_top(|ui| {
                                                                        ui.spacing_mut()
                                                                            .item_spacing
                                                                            .x = field_gap;

                                                                        ui.allocate_ui_with_layout(
                                                                            Vec2::new(col_w, 46.),
                                                                            Layout::top_down(
                                                                                Align::Min,
                                                                            ),
                                                                            |ui| {
                                                                                ui.set_max_width(
                                                                                    col_w,
                                                                                );
                                                                                ui.allocate_ui_with_layout(
                                                                                    Vec2::new(
                                                                                        col_w, 18.,
                                                                                    ),
                                                                                    Layout::left_to_right(
                                                                                        Align::Center,
                                                                                    ),
                                                                                    |ui| {
                                                                                        label(
                                                                                            ui,
                                                                                            "Nome",
                                                                                            MUTED,
                                                                                            12.,
                                                                                        );
                                                                                    },
                                                                                );
                                                                                ui.add(
                                                                                    TextEdit::singleline(
                                                                                        &mut self
                                                                                            .workspace
                                                                                            .edit_modal
                                                                                            .projects
                                                                                            [idx]
                                                                                            .name_input,
                                                                                    )
                                                                                    .desired_width(
                                                                                        (col_w - 6.)
                                                                                            .max(
                                                                                                70.,
                                                                                            ),
                                                                                    ),
                                                                                );
                                                                            },
                                                                        );

                                                                        ui.allocate_ui_with_layout(
                                                                            Vec2::new(col_w, 46.),
                                                                            Layout::top_down(
                                                                                Align::Min,
                                                                            ),
                                                                            |ui| {
                                                                                ui.set_max_width(
                                                                                    col_w,
                                                                                );
                                                                                ui.allocate_ui_with_layout(
                                                                                    Vec2::new(
                                                                                        col_w, 18.,
                                                                                    ),
                                                                                    Layout::left_to_right(
                                                                                        Align::Center,
                                                                                    ),
                                                                                    |ui| {
                                                                                        label(
                                                                                            ui,
                                                                                            "ID",
                                                                                            MUTED,
                                                                                            12.,
                                                                                        );
                                                                                        ui.with_layout(
                                                                                            Layout::right_to_left(
                                                                                                Align::Center,
                                                                                            ),
                                                                                            |ui| {
                                                                                                match pid_err {
                                                                                                    None => {
                                                                                                        draw_id_status_icon(
                                                                                                            ui,
                                                                                                            true,
                                                                                                            "ID do projeto válido",
                                                                                                        );
                                                                                                    }
                                                                                                    Some(err) => {
                                                                                                        draw_id_status_icon(
                                                                                                            ui,
                                                                                                            false,
                                                                                                            &format!(
                                                                                                                "ID inválido: {err}"
                                                                                                            ),
                                                                                                        );
                                                                                                    }
                                                                                                }
                                                                                            },
                                                                                        );
                                                                                    },
                                                                                );
                                                                                ui.add(
                                                                                    TextEdit::singleline(
                                                                                        &mut self
                                                                                            .workspace
                                                                                            .edit_modal
                                                                                            .projects
                                                                                            [idx]
                                                                                            .id_input,
                                                                                    )
                                                                                    .desired_width(
                                                                                        (col_w - 6.)
                                                                                            .max(
                                                                                                70.,
                                                                                            ),
                                                                                    ),
                                                                                );
                                                                            },
                                                                        );
                                                                    });
                                                                }
                                                            });
                                                        ui.add_space(4.);
                                                    }
                                                }

                                                ui.add_space(8.);
                                                ui.separator();
                                                ui.add_space(8.);

                                                // Seção 2: Clusters do Workspace
                                                ui.horizontal(|ui| {
                                                    icons::draw_inline(
                                                        ui,
                                                        Icon::Cluster,
                                                        13.,
                                                        ACCENT,
                                                    );
                                                    label(
                                                        ui,
                                                        format!("Clusters ({})", clusters.len()),
                                                        SECONDARY,
                                                        12.0,
                                                    );
                                                });
                                                ui.add_space(4.);

                                                if clusters.is_empty() {
                                                    ui.label(
                                                        RichText::new(
                                                            "Nenhum cluster cadastrado para este workspace.\nClique em \"+ Novo cluster\" acima para criar e estilizar um cluster",
                                                        )
                                                        .size(12.0)
                                                        .color(MUTED),
                                                    );
                                                } else {
                                                    let card_inner_w =
                                                        (card_outer_w - 18.).max(180.);
                                                    for cluster in &clusters {
                                                        let mut attached = self
                                                            .workspace
                                                            .edit_modal
                                                            .is_cluster_attached(&cluster.id);
                                                        let bg = rgba_to_color32(cluster.bg_color);
                                                        let accent =
                                                            rgba_to_color32(cluster.accent_color);

                                                        egui::Frame::new()
                                                            .fill(if attached {
                                                                bg
                                                            } else {
                                                                SURFACE
                                                            })
                                                            .stroke(Stroke::new(
                                                                1.,
                                                                if attached {
                                                                    accent
                                                                } else {
                                                                    BORDER
                                                                },
                                                            ))
                                                            .corner_radius(6)
                                                            .inner_margin(egui::Margin::symmetric(
                                                                8, 6,
                                                            ))
                                                            .show(ui, |ui| {
                                                                ui.set_max_width(card_inner_w);
                                                                ui.allocate_ui_with_layout(
                                                                    Vec2::new(card_inner_w, 26.),
                                                                    Layout::right_to_left(
                                                                        Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        let trash_tip =
                                                                            if cluster.is_local() {
                                                                                "Excluir cluster local"
                                                                            } else {
                                                                                "Excluir cluster global"
                                                                            };
                                                                        if icons::small_button(
                                                                            ui,
                                                                            Icon::Trash,
                                                                            trash_tip,
                                                                            22.,
                                                                            ERROR,
                                                                        )
                                                                        .clicked()
                                                                        {
                                                                            actions.push(
                                                                                EditAction::DeleteGlobalCluster(
                                                                                    cluster.id.clone(),
                                                                                ),
                                                                            );
                                                                        }
                                                                        if ide_secondary_button(
                                                                            ui,
                                                                            "Editar",
                                                                            Vec2::new(58., 26.),
                                                                        )
                                                                        .clicked()
                                                                        {
                                                                            actions.push(
                                                                                EditAction::StartEditCluster(
                                                                                    cluster.id.clone(),
                                                                                ),
                                                                            );
                                                                        }

                                                                        let (
                                                                            scope_badge,
                                                                            scope_color,
                                                                            scope_tip,
                                                                        ) = if cluster.is_local() {
                                                                            (
                                                                                "Local",
                                                                                WARNING,
                                                                                "Cluster local (exclusivo deste workspace; não pode ser exportado)",
                                                                            )
                                                                        } else {
                                                                            (
                                                                                "Global",
                                                                                SECONDARY,
                                                                                "Cluster global (pode ser importado em outros workspaces)",
                                                                            )
                                                                        };
                                                                        egui::Frame::new()
                                                                            .fill(
                                                                                scope_color
                                                                                    .gamma_multiply(
                                                                                        0.14,
                                                                                    ),
                                                                            )
                                                                            .stroke(Stroke::new(
                                                                                1.,
                                                                                scope_color
                                                                                    .gamma_multiply(
                                                                                        0.45,
                                                                                    ),
                                                                            ))
                                                                            .corner_radius(
                                                                                CornerRadius::same(
                                                                                    4,
                                                                                ),
                                                                            )
                                                                            .inner_margin(
                                                                                egui::Margin::symmetric(
                                                                                    5, 1,
                                                                                ),
                                                                            )
                                                                            .show(ui, |ui| {
                                                                                ui.label(
                                                                                    RichText::new(
                                                                                        scope_badge,
                                                                                    )
                                                                                    .size(12.)
                                                                                    .color(
                                                                                        scope_color,
                                                                                    ),
                                                                                )
                                                                                .on_hover_text(
                                                                                    scope_tip,
                                                                                );
                                                                            });

                                                                        ui.with_layout(
                                                                            Layout::left_to_right(
                                                                                Align::Center,
                                                                            ),
                                                                            |ui| {
                                                                                if ui
                                                                                    .checkbox(
                                                                                        &mut attached,
                                                                                        "",
                                                                                    )
                                                                                    .on_hover_text(
                                                                                        "Vincular/importar cluster neste workspace",
                                                                                    )
                                                                                    .changed()
                                                                                {
                                                                                    actions.push(
                                                                                        EditAction::ToggleAttachCluster(
                                                                                            cluster.id.clone(),
                                                                                        ),
                                                                                    );
                                                                                }
                                                                                draw_cluster_swatch(
                                                                                    ui,
                                                                                    cluster.bg_color,
                                                                                    cluster.accent_color,
                                                                                    14.,
                                                                                );
                                                                                icons::draw_inline(
                                                                                    ui,
                                                                                    Icon::Cluster,
                                                                                    14.,
                                                                                    accent,
                                                                                );
                                                                                ui.add(
                                                                                    egui::Label::new(
                                                                                        RichText::new(
                                                                                            &cluster.name,
                                                                                        )
                                                                                        .size(12.5)
                                                                                        .strong()
                                                                                        .color(TEXT),
                                                                                    )
                                                                                    .truncate(),
                                                                                )
                                                                                .on_hover_text(
                                                                                    &cluster.name,
                                                                                );
                                                                            },
                                                                        );
                                                                    },
                                                                );
                                                                let p_count =
                                                                    cluster.project_paths.len();
                                                                let p_word = if p_count == 1 {
                                                                    "projeto"
                                                                } else {
                                                                    "projetos"
                                                                };
                                                                let status_desc = if cluster.is_local() {
                                                                    if attached {
                                                                        "local · vinculado"
                                                                    } else {
                                                                        "local · não vinculado"
                                                                    }
                                                                } else if attached {
                                                                    "global · vinculado"
                                                                } else {
                                                                    "global · não vinculado"
                                                                };
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "{p_count} {p_word} · {status_desc}"
                                                                    ))
                                                                    .size(12.0)
                                                                    .color(MUTED),
                                                                );
                                                            });
                                                        ui.add_space(4.);
                                                    }
                                                }
                                            });
                                    });
                            }
                        },
                    );

                    // Coluna Direita: Projetos Descobertos (painel dedicado em altura completa)
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(right_w);
                            let right_frame_inner_w = (right_w - 18.).max(180.);

                            ui.allocate_ui_with_layout(
                                Vec2::new(right_w, 28.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    label(ui, "Projetos descobertos", MUTED, 12.);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let pick_label = if discovered.is_empty() {
                                            "Buscar em pasta"
                                        } else {
                                            "Outra pasta"
                                        };
                                        if ide_secondary_button(
                                            ui,
                                            pick_label,
                                            Vec2::new(0., 26.),
                                        )
                                        .on_hover_text(
                                            "Descobrir projetos em uma pasta (acumula seleções entre pastas)",
                                        )
                                        .clicked()
                                        {
                                            actions.push(EditAction::DiscoverProjectsInFolder);
                                        }
                                    });
                                },
                            );

                            let selected_new_count =
                                self.workspace.edit_modal.selected_new_paths.len();

                            if !discovered.is_empty() {
                                ui.add_space(4.);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(right_w, 26.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        let status_text = if scanned_folders_count > 1 {
                                            format!(
                                                "{selected_new_count} selec. · {scanned_folders_count} pastas"
                                            )
                                        } else {
                                            format!("{selected_new_count} selecionado(s)")
                                        };
                                        label(ui, status_text, ACCENT, 12.);
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ide_secondary_button(
                                                    ui,
                                                    "Limpar",
                                                    Vec2::new(58., 24.),
                                                )
                                                .clicked()
                                                {
                                                    actions
                                                        .push(EditAction::ClearSelectedDiscovered);
                                                }
                                                if ide_secondary_button(
                                                    ui,
                                                    "Todos",
                                                    Vec2::new(54., 24.),
                                                )
                                                .clicked()
                                                {
                                                    actions.push(EditAction::SelectAllDiscovered);
                                                }
                                            },
                                        );
                                    },
                                );
                            }

                            ui.add_space(4.);
                            let add_btn_reserve = 38.0;
                            let discovered_h =
                                (ui.available_height() - add_btn_reserve - 4.).max(140.);

                            egui::Frame::new()
                                .fill(EDITOR)
                                .stroke(Stroke::new(1., BORDER))
                                .corner_radius(7)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_max_width(right_frame_inner_w);
                                    egui::ScrollArea::vertical()
                                        .id_salt("edit-ws-discovered-scroll")
                                        .max_height(discovered_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            let row_outer_w =
                                                (right_frame_inner_w - 14.).max(150.);
                                            ui.set_max_width(row_outer_w);

                                            if discovered.is_empty() {
                                                ui.add_space(12.);
                                                ui.label(
                                                    RichText::new(
                                                        "Nenhuma pasta escaneada ainda.\n\nClique em \"Buscar em pasta\" acima para listar projetos disponíveis e marcá-los individualmente",
                                                    )
                                                    .size(12.0)
                                                    .color(MUTED),
                                                );
                                                return;
                                            }

                                            for proj in &discovered {
                                                let already_in = self
                                                    .workspace
                                                    .edit_modal
                                                    .projects
                                                    .iter()
                                                    .any(|p| {
                                                        !p.removed
                                                            && same_file_path(&p.path, &proj.path)
                                                    });
                                                let mut checked = self
                                                    .workspace
                                                    .edit_modal
                                                    .is_new_path_selected(&proj.path);
                                                let row_fill = if checked {
                                                    ACCENT.gamma_multiply(0.14)
                                                } else {
                                                    SURFACE
                                                };
                                                let row_stroke = if checked {
                                                    Stroke::new(1., ACCENT.gamma_multiply(0.55))
                                                } else {
                                                    Stroke::new(1., BORDER)
                                                };
                                                let path_str = proj.path.display().to_string();

                                                egui::Frame::new()
                                                    .fill(row_fill)
                                                    .stroke(row_stroke)
                                                    .corner_radius(6)
                                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                                    .show(ui, |ui| {
                                                        ui.set_max_width(
                                                            (row_outer_w - 18.).max(130.),
                                                        );
                                                        ui.horizontal(|ui| {
                                                            if already_in {
                                                                draw_id_status_icon(
                                                                    ui,
                                                                    true,
                                                                    "Já está neste workspace",
                                                                );
                                                            } else if ui
                                                                .checkbox(&mut checked, "")
                                                                .changed()
                                                            {
                                                                actions.push(
                                                                    EditAction::ToggleDiscoveredNew(
                                                                        proj.path.clone(),
                                                                    ),
                                                                );
                                                            }
                                                            icons::draw_inline(
                                                                ui,
                                                                Icon::Project,
                                                                13.,
                                                                if already_in {
                                                                    MUTED
                                                                } else if checked {
                                                                    ACCENT
                                                                } else {
                                                                    SECONDARY
                                                                },
                                                            );
                                                            if let Some(kind) = &proj.kind_label {
                                                                ui.with_layout(
                                                                    Layout::right_to_left(
                                                                        Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        label(
                                                                            ui,
                                                                            kind,
                                                                            if already_in {
                                                                                MUTED
                                                                            } else {
                                                                                ACCENT
                                                                            },
                                                                            12.,
                                                                        );
                                                                        ui.with_layout(
                                                                            Layout::left_to_right(
                                                                                Align::Center,
                                                                            ),
                                                                            |ui| {
                                                                                ui.add(
                                                                                    egui::Label::new(
                                                                                        RichText::new(
                                                                                            &proj.name,
                                                                                        )
                                                                                        .size(12.)
                                                                                        .strong()
                                                                                        .color(
                                                                                            if already_in {
                                                                                                MUTED
                                                                                            } else {
                                                                                                TEXT
                                                                                            },
                                                                                        ),
                                                                                    )
                                                                                    .truncate(),
                                                                                )
                                                                                .on_hover_text(
                                                                                    &proj.name,
                                                                                );
                                                                            },
                                                                        );
                                                                    },
                                                                );
                                                            } else {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(&proj.name)
                                                                            .size(12.)
                                                                            .strong()
                                                                            .color(if already_in {
                                                                                MUTED
                                                                            } else {
                                                                                TEXT
                                                                            }),
                                                                    )
                                                                    .truncate(),
                                                                )
                                                                .on_hover_text(&proj.name);
                                                            }
                                                        });
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&path_str)
                                                                    .size(12.0)
                                                                    .color(MUTED),
                                                            )
                                                            .truncate(),
                                                        )
                                                        .on_hover_text(&path_str);
                                                    });
                                                ui.add_space(4.);
                                            }
                                        });
                                });

                            ui.add_space(8.);
                            let can_add = selected_new_count > 0;
                            let add_label = if can_add {
                                format!("Adicionar selecionados ({selected_new_count})")
                            } else {
                                "Adicionar selecionados".to_owned()
                            };
                            if ide_primary_button(
                                ui,
                                &add_label,
                                can_add,
                                Vec2::new(right_w, 30.),
                            )
                            .on_disabled_hover_text(
                                "Marque um ou mais projetos descobertos acima",
                            )
                            .clicked()
                            {
                                actions.push(EditAction::ApplySelectedDiscovered);
                            }
                        },
                    );
                });

                ui.add_space(12.);

                let name_valid = !self.workspace.edit_modal.name_input.trim().is_empty();
                let can_save = name_valid && ws_id_validation.is_ok() && all_project_ids_valid;
                let save_disabled_tip = if !name_valid {
                    "Informe um nome para o workspace"
                } else if ws_id_validation.is_err() {
                    "Corrija o identificador (ID) do workspace (passe o mouse no ícone vermelho)"
                } else {
                    "Corrija os identificadores (IDs) de projeto inválidos ou duplicados"
                };

                ui.horizontal(|ui| {
                    if ide_secondary_button(ui, "Cancelar", Vec2::new(96., 32.)).clicked() {
                        actions.push(EditAction::Cancel);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ide_primary_button(
                            ui,
                            "Salvar alterações",
                            can_save,
                            Vec2::new(148., 32.),
                        )
                        .on_disabled_hover_text(save_disabled_tip)
                        .clicked()
                        {
                            actions.push(EditAction::SaveWorkspace);
                        }
                    });
                });
            });

        if !open {
            self.close_edit_workspace();
        }

        for action in actions {
            match action {
                EditAction::AddSingleProjectFolder => {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Selecionar pasta do projeto")
                        .pick_folder()
                    {
                        let existing_idx = self
                            .workspace
                            .edit_modal
                            .projects
                            .iter()
                            .position(|p| same_file_path(&p.path, &folder));
                        if let Some(idx) = existing_idx {
                            self.workspace.edit_modal.projects[idx].removed = false;
                        } else {
                            let default_id = self.unique_draft_project_id(&folder);
                            let name = folder
                                .file_name()
                                .unwrap_or(folder.as_os_str())
                                .to_string_lossy()
                                .into_owned();
                            self.workspace
                                .edit_modal
                                .projects
                                .push(EditableProjectEntry {
                                    path: folder,
                                    original_id: default_id.clone(),
                                    id_input: default_id,
                                    name_input: name,
                                    removed: false,
                                });
                        }
                        self.workspace.edit_modal.error = None;
                    }
                }
                EditAction::DiscoverProjectsInFolder => {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Selecionar pasta para buscar projetos")
                        .pick_folder()
                    {
                        match workspace::discover_projects_in_folder(&folder) {
                            Ok(projects) => {
                                self.workspace.edit_modal.error = None;
                                self.workspace.edit_modal.add_discovered(folder, projects);
                            }
                            Err(err) => {
                                self.workspace.edit_modal.error = Some(err);
                            }
                        }
                    }
                }
                EditAction::ToggleDiscoveredNew(path) => {
                    self.workspace.edit_modal.toggle_new_path(&path);
                }
                EditAction::SelectAllDiscovered => {
                    let candidates: Vec<PathBuf> = self
                        .workspace
                        .edit_modal
                        .discovered_projects
                        .iter()
                        .filter(|proj| {
                            !self
                                .workspace
                                .edit_modal
                                .projects
                                .iter()
                                .any(|p| !p.removed && same_file_path(&p.path, &proj.path))
                        })
                        .map(|proj| proj.path.clone())
                        .collect();
                    for path in candidates {
                        if !self.workspace.edit_modal.is_new_path_selected(&path) {
                            self.workspace.edit_modal.selected_new_paths.push(path);
                        }
                    }
                }
                EditAction::ClearSelectedDiscovered => {
                    self.workspace.edit_modal.selected_new_paths.clear();
                }
                EditAction::ApplySelectedDiscovered => {
                    let paths = std::mem::take(&mut self.workspace.edit_modal.selected_new_paths);
                    for folder in paths {
                        if let Some(existing) = self
                            .workspace
                            .edit_modal
                            .projects
                            .iter_mut()
                            .find(|p| same_file_path(&p.path, &folder))
                        {
                            existing.removed = false;
                        } else {
                            let default_id = self.unique_draft_project_id(&folder);
                            let name = folder
                                .file_name()
                                .unwrap_or(folder.as_os_str())
                                .to_string_lossy()
                                .into_owned();
                            self.workspace
                                .edit_modal
                                .projects
                                .push(EditableProjectEntry {
                                    path: folder,
                                    original_id: default_id.clone(),
                                    id_input: default_id,
                                    name_input: name,
                                    removed: false,
                                });
                        }
                    }
                }
                EditAction::ToggleRemoveProject(idx) => {
                    if let Some(entry) = self.workspace.edit_modal.projects.get_mut(idx) {
                        entry.removed = !entry.removed;
                    }
                }
                EditAction::ToggleAttachCluster(cluster_id) => {
                    self.workspace
                        .edit_modal
                        .toggle_cluster_attached(&cluster_id);
                }
                EditAction::StartNewCluster => {
                    self.workspace.edit_modal.cluster_draft = ClusterDraftState::new_default();
                    self.workspace.edit_modal.cluster_draft_open = true;
                }
                EditAction::StartEditCluster(cluster_id) => {
                    if let Some(cluster) = self.workspace.find_cluster(&cluster_id).cloned() {
                        self.workspace.edit_modal.cluster_draft =
                            ClusterDraftState::from_cluster(&cluster);
                        self.workspace.edit_modal.cluster_draft_open = true;
                    }
                }
                EditAction::DeleteGlobalCluster(cluster_id) => {
                    self.flush_workspace_persistence();
                    match self.workspace.store.delete_cluster(&cluster_id) {
                        Ok(_) => {
                            self.workspace
                                .edit_modal
                                .attached_cluster_ids
                                .retain(|id| id != &cluster_id);
                            if let Some(active) = self.workspace.active.as_mut() {
                                active.cluster_ids.retain(|id| id != &cluster_id);
                            }
                            self.workspace.refresh_clusters();
                            self.refresh_workspace_summaries();
                        }
                        Err(err) => {
                            self.workspace.edit_modal.error = Some(err);
                        }
                    }
                }
                EditAction::ApplyPreset(preset_id) => {
                    if let Some(preset) = workspace::find_cluster_preset(preset_id) {
                        self.workspace.edit_modal.cluster_draft.apply_preset(preset);
                    }
                }
                EditAction::ToggleClusterDraftProject(path) => {
                    self.workspace
                        .edit_modal
                        .cluster_draft
                        .toggle_project(&path);
                }
                EditAction::SaveClusterDraft => {
                    let _ = self.save_edit_workspace_cluster_draft();
                }
                EditAction::CancelClusterDraft => {
                    self.workspace.edit_modal.cluster_draft_open = false;
                    self.workspace.edit_modal.cluster_draft = ClusterDraftState::default();
                }
                EditAction::SaveWorkspace => {
                    let _ = self.commit_edit_workspace();
                }
                EditAction::Cancel => {
                    self.close_edit_workspace();
                }
            }
        }
    }

    fn unique_draft_project_id(&self, folder: &Path) -> String {
        let base = workspace::default_project_id(folder);
        let exists = |candidate: &str| {
            self.workspace
                .edit_modal
                .projects
                .iter()
                .any(|p| !p.removed && p.id_input.trim() == candidate)
        };
        if !exists(&base) {
            return base;
        }
        for suffix in 2..10_000u32 {
            let candidate = format!("{base}-{suffix}");
            if !exists(&candidate) {
                return candidate;
            }
        }
        format!("{base}-extra")
    }
}

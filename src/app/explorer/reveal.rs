use super::super::BlackHoleApp;
use super::tree::{disk_node_key, expand_ancestors_for_file};
use crate::documents::{
    FileNode, normalized_key_is_same_or_descendant, normalized_path_key, same_file_path,
};
use std::path::Path;

impl BlackHoleApp {
    /// Revela um caminho em disco no Explorador, expandindo os nós ancestrais do projeto
    /// (incluindo o próprio nó diretório caso `target_path` seja uma pasta/raiz de projeto)
    /// e expandindo o cluster pai ativo, quando aplicável.
    pub(in crate::app) fn reveal_path_in_explorer(&mut self, target_path: &Path) -> bool {
        let mut revealed = expand_ancestors_for_file(
            &self.explorer.projects,
            target_path,
            &mut self.explorer.expanded_nodes,
        );

        if let Some(dir_key) =
            find_matching_dir_key_in_projects(&self.explorer.projects, target_path)
        {
            self.explorer.expanded_nodes.insert(dir_key);
            revealed = true;
        }

        if let Some(cluster_id) = self.find_parent_cluster_id_for_path(target_path) {
            self.explorer.expanded_clusters.insert(cluster_id);
            revealed = true;
        }

        revealed
    }

    /// Revela no Explorador o projeto (e cluster pai, se houver) do documento atualmente ativo.
    pub(in crate::app) fn reveal_active_document_in_explorer(&mut self) -> bool {
        let Some(active_path) = self
            .editor
            .active_index()
            .and_then(|idx| self.editor.documents[idx].path.clone())
        else {
            return false;
        };
        self.reveal_path_in_explorer(&active_path)
    }

    pub(in crate::app) fn activate_doc_and_reveal(&mut self, doc_id: u64) {
        self.editor.activate(doc_id);
        self.reveal_active_document_in_explorer();
    }

    pub(in crate::app) fn activate_doc_in_pane(&mut self, pane_id: u64, doc_id: u64) {
        let prev_pane = self.editor.layout.focused_editor;
        let prev_active = self.editor.active;
        self.editor.activate_in_pane(pane_id, doc_id);
        if self.editor.layout.focused_editor != prev_pane || self.editor.active != prev_active {
            self.reveal_active_document_in_explorer();
        }
    }

    pub(in crate::app) fn focus_editor_pane(&mut self, pane_id: u64) {
        let prev_pane = self.editor.layout.focused_editor;
        let prev_active = self.editor.active;
        self.editor.focus_pane(pane_id);
        if self.editor.layout.focused_editor != prev_pane || self.editor.active != prev_active {
            self.reveal_active_document_in_explorer();
        }
    }

    pub(in crate::app) fn jump_to_doc(&mut self, doc_id: u64, line: usize, column: usize) {
        self.editor.jump_to(doc_id, line, column);
        self.reveal_active_document_in_explorer();
    }

    pub(in crate::app) fn close_tab_and_reveal(&mut self, doc_id: u64) {
        let prev_pane = self.editor.layout.focused_editor;
        let prev_active = self.editor.active;
        self.editor.close_tab(doc_id);
        if self.editor.layout.focused_editor != prev_pane || self.editor.active != prev_active {
            self.reveal_active_document_in_explorer();
        }
    }

    pub(in crate::app) fn close_tab_and_persist(&mut self, doc_id: u64) {
        self.close_tab_and_reveal(doc_id);
        self.persist_active_workspace();
    }

    pub(in crate::app) fn close_tab_in_pane_and_reveal(&mut self, pane_id: u64, doc_id: u64) {
        let prev_pane = self.editor.layout.focused_editor;
        let prev_active = self.editor.active;
        self.editor.close_tab_in_pane(pane_id, doc_id);
        if self.editor.layout.focused_editor != prev_pane || self.editor.active != prev_active {
            self.reveal_active_document_in_explorer();
        }
    }

    pub(in crate::app) fn close_empty_editor_pane_and_persist(&mut self, pane_id: u64) {
        let prev_pane = self.editor.layout.focused_editor;
        let prev_active = self.editor.active;
        if self.editor.layout.close_editor_pane(pane_id) {
            self.editor.metrics_cache.evict_pane(pane_id);
            self.editor.code_editor.evict_pane(pane_id);
            self.editor.sync_from_layout();
            if self.editor.layout.focused_editor != prev_pane || self.editor.active != prev_active {
                self.reveal_active_document_in_explorer();
            }
            self.persist_active_workspace();
        }
    }

    pub(in crate::app) fn finalize_editor_navigation(
        &mut self,
        prev_pane: u64,
        prev_active: u64,
        force_reveal: bool,
    ) {
        self.editor.sync_from_layout();
        if force_reveal
            || self.editor.layout.focused_editor != prev_pane
            || self.editor.active != prev_active
        {
            self.reveal_active_document_in_explorer();
        }
        self.persist_active_workspace();
    }

    fn find_parent_cluster_id_for_path(&self, target_path: &Path) -> Option<String> {
        let active_clusters = self.workspace.active_clusters();
        if active_clusters.is_empty() {
            return None;
        }

        let target_key = resolve_target_key(target_path);
        if let Some(project_root) = find_containing_project(&self.explorer.projects, &target_key)
            .or_else(|| {
                canonical_fallback_key(target_path, &target_key).and_then(|canon_key| {
                    find_containing_project(&self.explorer.projects, &canon_key)
                })
            })
        {
            let root_key = normalized_path_key(&project_root.path);
            return active_clusters
                .iter()
                .find(|cluster| {
                    cluster.project_paths.iter().any(|p| {
                        normalized_path_key(p) == root_key || same_file_path(p, &project_root.path)
                    })
                })
                .map(|cluster| cluster.id.clone());
        }

        let mut best_match: Option<(usize, &str)> = None;
        for cluster in &active_clusters {
            for proj_path in &cluster.project_paths {
                let proj_key = normalized_path_key(proj_path);
                if normalized_key_is_same_or_descendant(&proj_key, &target_key)
                    && best_match.is_none_or(|(best_len, _)| proj_key.len() > best_len)
                {
                    best_match = Some((proj_key.len(), cluster.id.as_str()));
                }
            }
        }
        best_match.map(|(_, id)| id.to_owned())
    }
}

fn resolve_target_key(target_path: &Path) -> String {
    if target_path.is_absolute() {
        normalized_path_key(target_path)
    } else if let Ok(canonical) = std::fs::canonicalize(target_path) {
        normalized_path_key(&canonical)
    } else {
        normalized_path_key(target_path)
    }
}

fn canonical_fallback_key(target_path: &Path, initial_key: &str) -> Option<String> {
    if !target_path.is_absolute() {
        return None;
    }
    let canonical = std::fs::canonicalize(target_path).ok()?;
    let canonical_key = normalized_path_key(&canonical);
    (canonical_key != initial_key).then_some(canonical_key)
}

fn find_containing_project<'a>(projects: &'a [FileNode], target_key: &str) -> Option<&'a FileNode> {
    let mut best: Option<(usize, &'a FileNode)> = None;
    for root in projects {
        let root_key = normalized_path_key(&root.path);
        if normalized_key_is_same_or_descendant(&root_key, target_key)
            && best.is_none_or(|(best_len, _)| root_key.len() > best_len)
        {
            best = Some((root_key.len(), root));
        }
    }
    best.map(|(_, root)| root)
}

fn find_matching_dir_key_in_projects(projects: &[FileNode], target_path: &Path) -> Option<String> {
    let initial_key = resolve_target_key(target_path);
    for root in projects {
        if let Some(found) = find_matching_dir_key(root, &initial_key) {
            return Some(found);
        }
    }
    if let Some(canon_key) = canonical_fallback_key(target_path, &initial_key) {
        for root in projects {
            if let Some(found) = find_matching_dir_key(root, &canon_key) {
                return Some(found);
            }
        }
    }
    None
}

fn find_matching_dir_key(node: &FileNode, target_key: &str) -> Option<String> {
    if !node.is_dir {
        return None;
    }
    let node_key = normalized_path_key(&node.path);
    if !normalized_key_is_same_or_descendant(&node_key, target_key) {
        return None;
    }
    if node_key == target_key {
        return Some(disk_node_key(&node.path));
    }
    for child in &node.children {
        if let Some(found) = find_matching_dir_key(child, target_key) {
            return Some(found);
        }
    }
    None
}

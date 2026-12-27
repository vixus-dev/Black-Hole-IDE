use crate::documents::same_normalized_path;
use crate::workspace::DiscoveredProject;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub(in crate::app) struct NewWorkspaceWizardState {
    pub(in crate::app) open: bool,
    pub(in crate::app) name: String,
    pub(in crate::app) scanned_folders: Vec<PathBuf>,
    pub(in crate::app) discovered_projects: Vec<DiscoveredProject>,
    pub(in crate::app) selected_project_paths: Vec<PathBuf>,
    pub(in crate::app) selected_cluster_ids: Vec<String>,
    pub(in crate::app) error: Option<String>,
}

#[allow(dead_code)]
impl NewWorkspaceWizardState {
    pub(in crate::app) fn reset(&mut self) {
        self.name.clear();
        self.scanned_folders.clear();
        self.discovered_projects.clear();
        self.selected_project_paths.clear();
        self.selected_cluster_ids.clear();
        self.error = None;
    }

    pub(in crate::app) fn is_project_selected(&self, path: &Path) -> bool {
        self.selected_project_paths
            .iter()
            .any(|p| same_normalized_path(p, path))
    }

    pub(in crate::app) fn toggle_project_selection(&mut self, path: &Path) {
        if self.is_project_selected(path) {
            self.selected_project_paths
                .retain(|p| !same_normalized_path(p, path));
        } else {
            self.selected_project_paths.push(path.to_path_buf());
        }
    }

    pub(in crate::app) fn add_discovered(
        &mut self,
        folder: PathBuf,
        projects: Vec<DiscoveredProject>,
    ) {
        if !self
            .scanned_folders
            .iter()
            .any(|existing| same_normalized_path(existing, &folder))
        {
            self.scanned_folders.push(folder);
        }
        for project in projects {
            if !self
                .discovered_projects
                .iter()
                .any(|existing| same_normalized_path(&existing.path, &project.path))
            {
                self.discovered_projects.push(project);
            }
        }
    }

    pub(in crate::app) fn is_cluster_selected(&self, cluster_id: &str) -> bool {
        self.selected_cluster_ids.iter().any(|id| id == cluster_id)
    }

    pub(in crate::app) fn toggle_cluster_selection(&mut self, cluster_id: &str) {
        if self.is_cluster_selected(cluster_id) {
            self.selected_cluster_ids.retain(|id| id != cluster_id);
        } else {
            self.selected_cluster_ids.push(cluster_id.to_owned());
        }
    }
}

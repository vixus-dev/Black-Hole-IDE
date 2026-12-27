mod activation;
mod dropdown;
mod edit_actions;
mod edit_cluster_draft_ui;
mod edit_clusters_ui;
mod edit_discovered_ui;
mod edit_projects_ui;
mod edit_ui;
pub(super) mod helpers;
mod lifecycle;
mod manager_ui;
mod tree_scan;
mod wizard_state;
mod wizard_ui;

pub(in crate::app) use wizard_state::NewWorkspaceWizardState;

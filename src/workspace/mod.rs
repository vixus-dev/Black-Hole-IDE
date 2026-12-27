//! Persistência e gerenciamento de Workspaces locais do Black Hole IDE.
//!
//! Layout em disco sob `<root>` (por padrão `%LOCALAPPDATA%\.blackhole` no Windows):
//! - `state.dat`: `schema_version=1`, `last_workspace_id`, `recent_workspace_ids` ordenados.
//! - `workspaces/<workspace-id>/workspace.dat`: manifesto do workspace (projetos e preferências).
//! - `workspaces/<workspace-id>/exports/<workspace-id>.zip`: artefato ZIP exportado do workspace.
//! - `workspaces/<workspace-id>/libs/*.jar`: bibliotecas `.jar` externas do workspace.
//!
//! Este módulo nunca inicia processos Java, nunca persiste sessões/PIDs de JVM ativos
//! (`CA-EP-09`) e nunca apaga pastas de projetos do usuário em disco ao remover projetos
//! ou excluir workspaces.

#![allow(dead_code)]

use std::time::Duration;

mod clusters;
mod codec_manifest;
mod codec_state;
mod export;
mod fs_utils;
mod models;
mod projects;
mod store;
mod workers;

#[cfg(test)]
mod tests;

pub const SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_PERSIST_DEBOUNCE: Duration = Duration::from_millis(120);

/// Retorna quantas vezes `file.sync_all()` foi executado na thread atual por `workspace`.
#[cfg(test)]
pub fn sync_all_count_on_current_thread() -> u64 {
    fs_utils::sync_all_count_on_current_thread()
}

#[allow(unused_imports)]
pub use clusters::{
    attach_cluster, detach_cluster, import_cluster_into_workspace, is_project_in_other_cluster,
    occupied_project_paths_in_other_clusters, validate_cluster_id, validate_cluster_name,
};
#[allow(unused_imports)]
pub use fs_utils::{default_workspace_root, slugify_workspace_id, validate_workspace_id};
#[allow(unused_imports)]
pub use models::{
    CLUSTER_COLOR_PRESETS, Cluster, ClusterColorPreset, DiscoveredProject, MountedProject,
    MountedWorkspace, WorkspaceGlobalState, WorkspaceManifest, WorkspaceProjectRef,
    WorkspaceSettings, WorkspaceStore, WorkspaceSummary, default_cluster_colors,
    find_cluster_preset,
};
#[allow(unused_imports)]
pub use projects::{
    add_project, default_project_id, discover_projects_in_folder, mount_workspace,
    mount_workspace_with_filter, relocate_project, remove_project, rename_project,
    set_project_jdk_home, update_project_identity, validate_project_id,
};
#[allow(unused_imports)]
pub use workers::{
    TreeScanJobKind, TreeScanResponse, WorkspacePersistenceWorker, WorkspaceTreeWorker,
};

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::workspace) use crate::documents::ProjectTreeFilter;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::workspace) use codec_manifest::{
    deserialize_clusters, deserialize_manifest, serialize_clusters, serialize_manifest,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::workspace) use codec_state::{
    deserialize_preferences, deserialize_state, escape_value, path_to_utf8, serialize_preferences,
    serialize_state, unescape_value,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::workspace) use export::{
    crc32_ieee, has_jar_extension, validate_jar_filename, write_zip_file,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::workspace) use fs_utils::{
    atomic_write_bytes, ensure_safe_dir, is_link_or_reparse, resolve_default_root, same_clean_path,
    strip_verbatim_prefix, validate_manifest, validate_workspace_name,
};

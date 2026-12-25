use super::super::BlackHoleApp;
use super::types::{SearchScope, SearchScopeMode};
use crate::{
    documents::{
        FileNode, normalized_key_is_same_or_descendant,
        normalized_path_key as doc_normalized_path_key,
    },
    runtime::jvm_safe_path,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

impl BlackHoleApp {
    pub(in crate::app) fn resolve_search_scope(&self) -> SearchScope {
        match self.ui.search_scope_mode {
            SearchScopeMode::Global => SearchScope::Global,
            SearchScopeMode::Cluster => self.resolve_cluster_search_scope(),
            SearchScopeMode::Project => self.resolve_project_search_scope(),
        }
    }

    fn resolve_project_search_scope(&self) -> SearchScope {
        if let Some(active_doc) = self
            .editor
            .active_index()
            .and_then(|i| self.editor.documents.get(i))
        {
            if let Some(doc_path) = &active_doc.path {
                if let Some(project) = find_project_containing(&self.explorer.projects, doc_path) {
                    return SearchScope::Project {
                        name: project.name.clone(),
                        root: jvm_safe_path(&project.path),
                    };
                }
                return SearchScope::Standalone {
                    doc_id: active_doc.id,
                    name: active_doc.name.clone(),
                };
            }
            return SearchScope::Sample;
        }
        if let Some(sel) = &self.explorer.selected {
            if let Some(disk_path) = &sel.disk_path
                && let Some(project) = find_project_containing(&self.explorer.projects, disk_path)
            {
                return SearchScope::Project {
                    name: project.name.clone(),
                    root: jvm_safe_path(&project.path),
                };
            }
            if sel.key.starts_with("sample://") {
                return SearchScope::Sample;
            }
        }
        if let Some(first) = self.explorer.projects.first() {
            return SearchScope::Project {
                name: first.name.clone(),
                root: jvm_safe_path(&first.path),
            };
        }
        if self.workspace.should_show_sample_demo() {
            SearchScope::Sample
        } else {
            SearchScope::Global
        }
    }

    fn resolve_cluster_search_scope(&self) -> SearchScope {
        let active_clusters = self.workspace.active_clusters();
        if active_clusters.is_empty() {
            return SearchScope::NoCluster {
                message: "Nenhum cluster ativo neste workspace",
            };
        }

        let cluster_for_project = |project_path: &Path| {
            let proj_key = normalized_path_key(project_path);
            active_clusters.iter().copied().find(|cluster| {
                cluster
                    .project_paths
                    .iter()
                    .any(|p| normalized_path_key(p) == proj_key)
            })
        };

        let build_cluster_scope = |cluster: &crate::workspace::Cluster| {
            let member_keys: HashSet<String> = cluster
                .project_paths
                .iter()
                .map(|p| normalized_path_key(p))
                .collect();
            let roots: Vec<PathBuf> = self
                .explorer
                .projects
                .iter()
                .filter(|p| member_keys.contains(&normalized_path_key(&p.path)))
                .map(|p| jvm_safe_path(&p.path))
                .collect();
            SearchScope::Cluster {
                name: cluster.name.clone(),
                roots,
            }
        };

        if let Some(active_doc) = self
            .editor
            .active_index()
            .and_then(|i| self.editor.documents.get(i))
            && let Some(doc_path) = &active_doc.path
        {
            if let Some(project) = find_project_containing(&self.explorer.projects, doc_path)
                && let Some(cluster) = cluster_for_project(&project.path)
            {
                return build_cluster_scope(cluster);
            }
            return SearchScope::NoCluster {
                message: "O projeto atual não pertence a nenhum cluster",
            };
        }

        if let Some(sel) = &self.explorer.selected {
            if let Some(cluster_id) = sel.cluster_id()
                && let Some(cluster) = active_clusters.iter().copied().find(|c| c.id == cluster_id)
            {
                return build_cluster_scope(cluster);
            }
            if let Some(disk_path) = &sel.disk_path {
                if let Some(project) = find_project_containing(&self.explorer.projects, disk_path)
                    && let Some(cluster) = cluster_for_project(&project.path)
                {
                    return build_cluster_scope(cluster);
                }
                return SearchScope::NoCluster {
                    message: "O projeto selecionado não pertence a nenhum cluster",
                };
            }
        }

        if let Some(first_cluster) = active_clusters.first().copied() {
            return build_cluster_scope(first_cluster);
        }

        SearchScope::NoCluster {
            message: "Nenhum cluster ativo neste workspace",
        }
    }
}

pub(super) fn normalized_path_key(path: &Path) -> String {
    doc_normalized_path_key(path)
}

fn find_project_containing<'a>(projects: &'a [FileNode], path: &Path) -> Option<&'a FileNode> {
    let target_key = normalized_path_key(path);
    projects.iter().find(|project| {
        let root_key = normalized_path_key(&project.path);
        normalized_key_is_same_or_descendant(&root_key, &target_key)
    })
}

pub(super) fn path_starts_with_ci(path: &Path, base: &Path) -> bool {
    if path.starts_with(base) {
        return true;
    }
    #[cfg(windows)]
    {
        let p_comps: Vec<String> = path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        let b_comps: Vec<String> = base
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        p_comps.len() >= b_comps.len() && p_comps[..b_comps.len()] == b_comps[..]
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub(in crate::app) fn relative_project_path(root: &Path, file: &Path) -> String {
    let safe_root = jvm_safe_path(root);
    let safe_file = jvm_safe_path(file);
    if let Ok(rel) = safe_file.strip_prefix(&safe_root) {
        return rel.display().to_string();
    }
    #[cfg(windows)]
    {
        let root_comps: Vec<String> = safe_root
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        let file_comps: Vec<std::path::Component<'_>> = safe_file.components().collect();
        if file_comps.len() >= root_comps.len() {
            let prefix_matches = file_comps[..root_comps.len()]
                .iter()
                .zip(&root_comps)
                .all(|(fc, rc)| fc.as_os_str().to_string_lossy().eq_ignore_ascii_case(rc));
            if prefix_matches {
                let mut rel = PathBuf::new();
                for comp in &file_comps[root_comps.len()..] {
                    rel.push(comp.as_os_str());
                }
                return rel.display().to_string();
            }
        }
    }
    safe_file.display().to_string()
}

pub(super) fn sample_relative_path(name: &str) -> String {
    match name {
        "Main.java" => r"src\main\java\dev\blackhole\orbit\Main.java".to_owned(),
        "Greeter.java" => r"src\main\java\dev\blackhole\orbit\Greeter.java".to_owned(),
        _ => name.to_owned(),
    }
}

pub(super) fn language_for_file_name(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "java" => "java",
        "xml" => "xml",
        "rs" => "rs",
        "md" | "markdown" => "md",
        "json" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "html" | "htm" => "html",
        "css" => "css",
        "js" | "jsx" => "js",
        "ts" | "tsx" => "ts",
        "py" => "py",
        "c" => "c",
        "h" => "h",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "sh" => "sh",
        _ => "txt",
    }
}

pub(super) fn is_code_language_for_symbols(language: &str) -> bool {
    matches!(
        language,
        "java" | "rs" | "js" | "ts" | "py" | "c" | "cpp" | "h"
    )
}

use super::super::state::{ExplorerSelection, MissingProjectEntry};
use crate::{
    documents::{
        Document, FileNode, clean_display_path, format_relative_under_root,
        normalized_key_is_same_or_descendant, normalized_path_key, same_file_path,
    },
    icons::Icon,
    theme::{ACCENT, SECONDARY, TEXT, WARNING},
    workspace::{Cluster, WorkspaceProjectRef},
};
use eframe::egui::Color32;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum ExplorerNodeKind {
    Cluster,
    Project,
    MissingProject,
    Folder,
    Package,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ExplorerAction {
    Sample(&'static str),
    Path(PathBuf),
}

pub(in crate::app) struct ExplorerNode {
    pub(in crate::app) key: String,
    pub(in crate::app) name: String,
    pub(in crate::app) kind: ExplorerNodeKind,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::app) is_java_file: bool,
    pub(in crate::app) disk_path: Option<PathBuf>,
    pub(super) normalized_path_key: Option<String>,
    pub(in crate::app) hover: Option<String>,
    pub(super) action: Option<ExplorerAction>,
    pub(in crate::app) children: Vec<ExplorerNode>,
    pub(super) truncated: bool,
}

pub(in crate::app) struct ExplorerClusterNode {
    pub(in crate::app) id: String,
    pub(in crate::app) key: String,
    pub(in crate::app) name: String,
    pub(in crate::app) is_local: bool,
    pub(in crate::app) bg_color: Color32,
    pub(in crate::app) accent_color: Color32,
    pub(in crate::app) projects: Vec<ExplorerNode>,
}

/// Seções do Explorador em ordem estrita:
/// 1. Clusters (contendo seus projetos, recolhíveis/expansíveis)
/// 2. Projetos independentes (fora de clusters)
/// 3. Arquivos isolados (fora de projetos)
pub(in crate::app) struct ExplorerSections {
    pub(in crate::app) clusters: Vec<ExplorerClusterNode>,
    pub(in crate::app) standalone_projects: Vec<ExplorerNode>,
    pub(in crate::app) isolated_files: Vec<ExplorerNode>,
}

impl ExplorerSections {
    pub(in crate::app) fn is_empty(&self) -> bool {
        self.clusters.is_empty()
            && self.standalone_projects.is_empty()
            && self.isolated_files.is_empty()
    }

    #[allow(dead_code)]
    pub(in crate::app) fn ordered_root_kinds(&self) -> Vec<ExplorerNodeKind> {
        let mut kinds = Vec::with_capacity(
            self.clusters.len() + self.standalone_projects.len() + self.isolated_files.len(),
        );
        for _ in &self.clusters {
            kinds.push(ExplorerNodeKind::Cluster);
        }
        for project in &self.standalone_projects {
            kinds.push(project.kind);
        }
        for file in &self.isolated_files {
            kinds.push(file.kind);
        }
        kinds
    }
}

pub(in crate::app) fn rgba_to_color32(rgba: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
}

pub(in crate::app) fn cluster_node_key(cluster_id: &str) -> String {
    format!("cluster://{cluster_id}")
}

pub(in crate::app) fn default_expanded_nodes() -> HashSet<String> {
    HashSet::new()
}

pub(in crate::app) fn disk_node_key(path: &Path) -> String {
    format!("path://{}", path.to_string_lossy())
}

fn is_java_source_root_path(path: &Path) -> bool {
    let mut rev = path.components().rev().filter_map(|c| match c {
        std::path::Component::Normal(s) => s.to_str(),
        _ => None,
    });
    let Some(last) = rev.next() else {
        return false;
    };
    let Some(mid) = rev.next() else {
        return false;
    };
    let Some(first) = rev.next() else {
        return false;
    };
    last.eq_ignore_ascii_case("java")
        && (mid.eq_ignore_ascii_case("main") || mid.eq_ignore_ascii_case("test"))
        && first.eq_ignore_ascii_case("src")
}

fn has_direct_java_file(node: &FileNode) -> bool {
    node.children.iter().any(|c| {
        !c.is_dir
            && c.path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("java"))
    })
}

fn is_structural_dir_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "src" | "main" | "test" | "java" | "resources"
    ) || name.starts_with('.')
}

fn classify_disk_dir(
    node: &FileNode,
    depth: usize,
    under_java_source_root: bool,
    children: &[ExplorerNode],
) -> ExplorerNodeKind {
    if depth == 0 {
        return ExplorerNodeKind::Project;
    }
    if under_java_source_root {
        return ExplorerNodeKind::Package;
    }
    if !is_structural_dir_name(&node.name)
        && (has_direct_java_file(node)
            || (!children.is_empty()
                && children.iter().all(|c| c.kind == ExplorerNodeKind::Package)))
    {
        ExplorerNodeKind::Package
    } else {
        ExplorerNodeKind::Folder
    }
}

fn join_package_names(parent: &str, child: &str) -> String {
    if child.starts_with('.') {
        format!("{parent}{child}")
    } else {
        format!("{parent}.{child}")
    }
}

pub(in crate::app) fn expand_ancestors_for_file(
    projects: &[FileNode],
    file_path: &Path,
    expanded: &mut HashSet<String>,
) -> bool {
    expand_ancestors_for_file_inner(projects, file_path, expanded, None)
}

#[cfg(test)]
pub(in crate::app) fn expand_ancestors_for_file_counted(
    projects: &[FileNode],
    file_path: &Path,
    expanded: &mut HashSet<String>,
) -> (bool, usize) {
    let mut visited = 0usize;
    let found = expand_ancestors_for_file_inner(projects, file_path, expanded, Some(&mut visited));
    (found, visited)
}

fn expand_ancestors_for_file_inner(
    projects: &[FileNode],
    file_path: &Path,
    expanded: &mut HashSet<String>,
    mut visited_nodes: Option<&mut usize>,
) -> bool {
    let initial_key = if file_path.is_absolute() {
        normalized_path_key(file_path)
    } else if let Ok(canonical) = std::fs::canonicalize(file_path) {
        normalized_path_key(&canonical)
    } else {
        normalized_path_key(file_path)
    };

    for root in projects {
        if expand_matching_ancestors(root, &initial_key, expanded, visited_nodes.as_deref_mut()) {
            return true;
        }
    }

    // Fallback raro (máximo 1 syscall) caso `file_path` absoluto contenha link/forma 8.3 não canônica.
    if file_path.is_absolute()
        && let Ok(canonical) = std::fs::canonicalize(file_path)
    {
        let canonical_key = normalized_path_key(&canonical);
        if canonical_key != initial_key {
            for root in projects {
                if expand_matching_ancestors(
                    root,
                    &canonical_key,
                    expanded,
                    visited_nodes.as_deref_mut(),
                ) {
                    return true;
                }
            }
        }
    }
    false
}

fn expand_matching_ancestors(
    node: &FileNode,
    target_key: &str,
    expanded: &mut HashSet<String>,
    mut visited_nodes: Option<&mut usize>,
) -> bool {
    if let Some(counter) = visited_nodes.as_deref_mut() {
        *counter += 1;
    }
    let node_key = normalized_path_key(&node.path);
    if !node.is_dir {
        return node_key == target_key;
    }
    if !normalized_key_is_same_or_descendant(&node_key, target_key) {
        return false;
    }
    if node_key == target_key {
        return true;
    }
    for child in &node.children {
        if expand_matching_ancestors(child, target_key, expanded, visited_nodes.as_deref_mut()) {
            expanded.insert(disk_node_key(&node.path));
            return true;
        }
    }
    false
}

pub(in crate::app) fn build_sample_tree() -> ExplorerNode {
    ExplorerNode {
        key: "sample://orbit-demo".to_owned(),
        name: "orbit-demo".to_owned(),
        kind: ExplorerNodeKind::Project,
        is_java_file: false,
        disk_path: None,
        normalized_path_key: None,
        hover: None,
        action: None,
        truncated: false,
        children: vec![
            ExplorerNode {
                key: "sample://orbit-demo/src/main/java".to_owned(),
                name: "src / main / java".to_owned(),
                kind: ExplorerNodeKind::Folder,
                is_java_file: false,
                disk_path: None,
                normalized_path_key: None,
                hover: None,
                action: None,
                truncated: false,
                children: vec![ExplorerNode {
                    key: "sample://orbit-demo/src/main/java/dev.blackhole.orbit".to_owned(),
                    name: "dev.blackhole.orbit".to_owned(),
                    kind: ExplorerNodeKind::Package,
                    is_java_file: false,
                    disk_path: None,
                    normalized_path_key: None,
                    hover: None,
                    action: None,
                    truncated: false,
                    children: vec![
                        ExplorerNode {
                            key: "sample://orbit-demo/Main.java".to_owned(),
                            name: "Main.java".to_owned(),
                            kind: ExplorerNodeKind::File,
                            is_java_file: true,
                            disk_path: None,
                            normalized_path_key: None,
                            hover: None,
                            action: Some(ExplorerAction::Sample("Main.java")),
                            children: Vec::new(),
                            truncated: false,
                        },
                        ExplorerNode {
                            key: "sample://orbit-demo/Greeter.java".to_owned(),
                            name: "Greeter.java".to_owned(),
                            kind: ExplorerNodeKind::File,
                            is_java_file: true,
                            disk_path: None,
                            normalized_path_key: None,
                            hover: None,
                            action: Some(ExplorerAction::Sample("Greeter.java")),
                            children: Vec::new(),
                            truncated: false,
                        },
                    ],
                }],
            },
            ExplorerNode {
                key: "sample://orbit-demo/pom.xml".to_owned(),
                name: "pom.xml".to_owned(),
                kind: ExplorerNodeKind::File,
                is_java_file: false,
                disk_path: None,
                normalized_path_key: None,
                hover: None,
                action: Some(ExplorerAction::Sample("pom.xml")),
                children: Vec::new(),
                truncated: false,
            },
        ],
    }
}

pub(in crate::app) fn build_disk_tree(
    node: &FileNode,
    depth: usize,
    under_java_source_root: bool,
) -> ExplorerNode {
    let root_info = (node.path.as_path(), node.name.as_str());
    build_disk_tree_inner(node, depth, under_java_source_root, Some(root_info))
}

fn build_disk_tree_inner(
    node: &FileNode,
    depth: usize,
    under_java_source_root: bool,
    root_info: Option<(&Path, &str)>,
) -> ExplorerNode {
    let hover = Some(match root_info {
        Some((root_path, root_name)) => {
            format_relative_under_root(root_path, root_name, &node.path)
        }
        None => clean_display_path(&node.path),
    });
    if node.is_dir {
        let child_under_java_root = under_java_source_root || is_java_source_root_path(&node.path);
        let mut children: Vec<ExplorerNode> = node
            .children
            .iter()
            .map(|child| build_disk_tree_inner(child, depth + 1, child_under_java_root, root_info))
            .collect();
        let kind = classify_disk_dir(node, depth, under_java_source_root, &children);
        if kind == ExplorerNodeKind::Package
            && !node.truncated
            && children.len() == 1
            && children[0].kind == ExplorerNodeKind::Package
        {
            let mut compacted = children.remove(0);
            compacted.name = join_package_names(&node.name, &compacted.name);
            return compacted;
        }
        ExplorerNode {
            key: disk_node_key(&node.path),
            name: node.name.clone(),
            kind,
            is_java_file: false,
            disk_path: Some(node.path.clone()),
            normalized_path_key: Some(normalized_path_key(&node.path)),
            hover,
            action: None,
            children,
            truncated: node.truncated,
        }
    } else {
        let is_java_file = node
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("java"));
        ExplorerNode {
            key: disk_node_key(&node.path),
            name: node.name.clone(),
            kind: ExplorerNodeKind::File,
            is_java_file,
            disk_path: Some(node.path.clone()),
            normalized_path_key: Some(normalized_path_key(&node.path)),
            hover,
            action: Some(ExplorerAction::Path(node.path.clone())),
            children: Vec::new(),
            truncated: false,
        }
    }
}

pub(in crate::app) fn build_missing_project_node(entry: &MissingProjectEntry) -> ExplorerNode {
    let display_name = entry.reference.display_name();
    ExplorerNode {
        key: format!("missing://{}", entry.reference.path.to_string_lossy()),
        name: display_name,
        kind: ExplorerNodeKind::MissingProject,
        is_java_file: false,
        disk_path: Some(entry.reference.path.clone()),
        normalized_path_key: Some(normalized_path_key(&entry.reference.path)),
        hover: Some(format!(
            "Pasta ausente ou inacessível\nCaminho salvo: {}\nMotivo: {}\nClique com o botão direito para realocar a pasta ou remover do workspace.",
            clean_display_path(&entry.reference.path),
            entry.reason
        )),
        action: None,
        children: Vec::new(),
        truncated: false,
    }
}

fn build_isolated_file_node(path: &Path, name: &str) -> ExplorerNode {
    let is_java_file = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("java"));
    ExplorerNode {
        key: disk_node_key(path),
        name: name.to_owned(),
        kind: ExplorerNodeKind::File,
        is_java_file,
        disk_path: Some(path.to_path_buf()),
        normalized_path_key: Some(normalized_path_key(path)),
        hover: Some(clean_display_path(path)),
        action: Some(ExplorerAction::Path(path.to_path_buf())),
        children: Vec::new(),
        truncated: false,
    }
}

fn build_disk_project_node(
    root: &FileNode,
    reference: Option<&WorkspaceProjectRef>,
) -> ExplorerNode {
    let display_name = reference
        .filter(|_| root.is_dir)
        .map(WorkspaceProjectRef::display_name)
        .unwrap_or_else(|| root.name.clone());
    let mut tree = build_disk_tree_inner(root, 0, false, Some((&root.path, &display_name)));
    if root.is_dir {
        tree.name = display_name;
    }
    tree
}

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::app) fn build_explorer_trees(
    projects: &[FileNode],
    missing_projects: &[MissingProjectEntry],
    manifest_order: Option<&[WorkspaceProjectRef]>,
    show_sample_fallback: bool,
) -> Vec<ExplorerNode> {
    let mut trees = Vec::with_capacity(1 + projects.len() + missing_projects.len());
    if show_sample_fallback {
        trees.push(build_sample_tree());
    }

    if let Some(order) = manifest_order {
        let mut used_loaded = vec![false; projects.len()];
        let mut used_missing = vec![false; missing_projects.len()];
        for reference in order {
            if let Some((idx, root)) = projects.iter().enumerate().find(|(idx, root)| {
                !used_loaded[*idx] && same_file_path(&root.path, &reference.path)
            }) {
                used_loaded[idx] = true;
                trees.push(build_disk_project_node(root, Some(reference)));
            } else if let Some((idx, entry)) =
                missing_projects.iter().enumerate().find(|(idx, m)| {
                    !used_missing[*idx] && same_file_path(&m.reference.path, &reference.path)
                })
            {
                used_missing[idx] = true;
                trees.push(build_missing_project_node(entry));
            }
        }
        for (idx, root) in projects.iter().enumerate() {
            if !used_loaded[idx] {
                trees.push(build_disk_tree(root, 0, false));
            }
        }
        for (idx, entry) in missing_projects.iter().enumerate() {
            if !used_missing[idx] {
                trees.push(build_missing_project_node(entry));
            }
        }
    } else {
        for root in projects {
            trees.push(build_disk_tree(root, 0, false));
        }
        for entry in missing_projects {
            trees.push(build_missing_project_node(entry));
        }
    }

    trees
}

/// Constrói as seções do Explorador garantindo a ordenação estrita:
/// 1. Clusters (recolhíveis/expansíveis, contendo seus projetos)
/// 2. Projetos independentes (não pertencentes a nenhum cluster ativo)
/// 3. Arquivos isolados (arquivos abertos ou soltos fora de projetos)
///
/// Usa chaves de caminho normalizadas em memória (zero chamadas `fs::canonicalize`).
pub(in crate::app) fn build_explorer_sections(
    projects: &[FileNode],
    missing_projects: &[MissingProjectEntry],
    manifest_order: Option<&[WorkspaceProjectRef]>,
    active_clusters: &[&Cluster],
    open_documents: &[Document],
    show_sample_fallback: bool,
) -> ExplorerSections {
    let mut raw_projects = Vec::with_capacity(1 + projects.len() + missing_projects.len());
    let mut isolated_files = Vec::new();
    let mut seen_isolated_keys: HashSet<String> = HashSet::new();

    if show_sample_fallback {
        raw_projects.push(build_sample_tree());
    }

    let push_loaded = |root: &FileNode,
                       reference: Option<&WorkspaceProjectRef>,
                       raw_projects: &mut Vec<ExplorerNode>,
                       isolated_files: &mut Vec<ExplorerNode>,
                       seen_isolated: &mut HashSet<String>| {
        let node = build_disk_project_node(root, reference);
        if node.kind == ExplorerNodeKind::File {
            let key = node
                .normalized_path_key
                .clone()
                .unwrap_or_else(|| normalized_path_key(&root.path));
            if seen_isolated.insert(key) {
                isolated_files.push(node);
            }
        } else {
            raw_projects.push(node);
        }
    };

    if let Some(order) = manifest_order {
        let mut loaded_by_key: HashMap<String, Vec<usize>> = HashMap::with_capacity(projects.len());
        for (idx, root) in projects.iter().enumerate() {
            loaded_by_key
                .entry(normalized_path_key(&root.path))
                .or_default()
                .push(idx);
        }
        let mut missing_by_key: HashMap<String, Vec<usize>> =
            HashMap::with_capacity(missing_projects.len());
        for (idx, entry) in missing_projects.iter().enumerate() {
            missing_by_key
                .entry(normalized_path_key(&entry.reference.path))
                .or_default()
                .push(idx);
        }

        let mut used_loaded = vec![false; projects.len()];
        let mut used_missing = vec![false; missing_projects.len()];
        for reference in order {
            let ref_key = normalized_path_key(&reference.path);
            if let Some(idx) = loaded_by_key
                .get(&ref_key)
                .and_then(|indices| indices.iter().copied().find(|&i| !used_loaded[i]))
            {
                used_loaded[idx] = true;
                push_loaded(
                    &projects[idx],
                    Some(reference),
                    &mut raw_projects,
                    &mut isolated_files,
                    &mut seen_isolated_keys,
                );
            } else if let Some(idx) = missing_by_key
                .get(&ref_key)
                .and_then(|indices| indices.iter().copied().find(|&i| !used_missing[i]))
            {
                used_missing[idx] = true;
                raw_projects.push(build_missing_project_node(&missing_projects[idx]));
            }
        }
        for (idx, root) in projects.iter().enumerate() {
            if !used_loaded[idx] {
                push_loaded(
                    root,
                    None,
                    &mut raw_projects,
                    &mut isolated_files,
                    &mut seen_isolated_keys,
                );
            }
        }
        for (idx, entry) in missing_projects.iter().enumerate() {
            if !used_missing[idx] {
                raw_projects.push(build_missing_project_node(entry));
            }
        }
    } else {
        for root in projects {
            push_loaded(
                root,
                None,
                &mut raw_projects,
                &mut isolated_files,
                &mut seen_isolated_keys,
            );
        }
        for entry in missing_projects {
            raw_projects.push(build_missing_project_node(entry));
        }
    }

    // 1. Clusters primeiro — índice O(1) de projeto -> cluster ativo
    let mut project_key_to_cluster: HashMap<String, usize> = HashMap::new();
    for (cluster_idx, cluster) in active_clusters.iter().enumerate() {
        for proj_path in &cluster.project_paths {
            project_key_to_cluster
                .entry(normalized_path_key(proj_path))
                .or_insert(cluster_idx);
        }
    }

    let mut cluster_buckets: Vec<Vec<ExplorerNode>> =
        (0..active_clusters.len()).map(|_| Vec::new()).collect();
    let mut standalone_projects = Vec::new();

    for project_node in raw_projects {
        let matched_cluster_idx = project_node
            .normalized_path_key
            .as_deref()
            .and_then(|key| project_key_to_cluster.get(key).copied());
        if let Some(cluster_idx) = matched_cluster_idx {
            cluster_buckets[cluster_idx].push(project_node);
        } else {
            standalone_projects.push(project_node);
        }
    }

    let clusters: Vec<ExplorerClusterNode> = active_clusters
        .iter()
        .zip(cluster_buckets)
        .map(|(cluster, cluster_projects)| ExplorerClusterNode {
            id: cluster.id.clone(),
            key: cluster_node_key(&cluster.id),
            name: cluster.name.clone(),
            is_local: cluster.is_local(),
            bg_color: rgba_to_color32(cluster.bg_color),
            accent_color: rgba_to_color32(cluster.accent_color),
            projects: cluster_projects,
        })
        .collect();

    // 3. Arquivos isolados por último — documentos em disco abertos fora de qualquer projeto
    if !open_documents.is_empty() {
        let project_root_keys: Vec<String> = projects
            .iter()
            .filter(|p| p.is_dir)
            .map(|p| normalized_path_key(&p.path))
            .chain(
                missing_projects
                    .iter()
                    .map(|m| normalized_path_key(&m.reference.path)),
            )
            .collect();
        for doc in open_documents {
            let Some(doc_path) = doc.path.as_deref() else {
                continue;
            };
            let doc_key = normalized_path_key(doc_path);
            let inside_any = project_root_keys
                .iter()
                .any(|root_key| normalized_key_is_same_or_descendant(root_key, &doc_key));
            if inside_any {
                continue;
            }
            if !seen_isolated_keys.insert(doc_key) {
                continue;
            }
            isolated_files.push(build_isolated_file_node(doc_path, &doc.name));
        }
    }

    ExplorerSections {
        clusters,
        standalone_projects,
        isolated_files,
    }
}

pub(in crate::app) enum ActiveDocumentKey {
    Sample(String),
    Disk(String),
}

impl ActiveDocumentKey {
    pub(in crate::app) fn from_documents(documents: &[Document], active: u64) -> Option<Self> {
        let doc = documents.iter().find(|d| d.id == active)?;
        match &doc.path {
            Some(path) => Some(Self::Disk(normalized_path_key(path))),
            None => Some(Self::Sample(doc.name.clone())),
        }
    }

    pub(in crate::app) fn matches_node(&self, node: &ExplorerNode) -> bool {
        match (self, &node.action) {
            (Self::Sample(active_name), Some(ExplorerAction::Sample(name))) => active_name == name,
            (Self::Disk(active_key), Some(ExplorerAction::Path(_))) => {
                node.normalized_path_key.as_deref() == Some(active_key.as_str())
            }
            _ => false,
        }
    }
}

pub(in crate::app) fn is_java_explorer_selection(sel: &ExplorerSelection) -> bool {
    sel.kind == ExplorerNodeKind::File && sel.name.to_ascii_lowercase().ends_with(".java")
}

pub(in crate::app) fn file_icon_for_name(name: &str) -> (Icon, Color32) {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let icon = match ext.as_str() {
        "java" => Icon::FileJava,
        "xml" | "html" | "htm" => Icon::FileXml,
        "json" => Icon::FileJson,
        "md" | "markdown" => Icon::FileMarkdown,
        "toml" | "yaml" | "yml" | "properties" | "ini" => Icon::FileConfig,
        "zip" | "jar" => Icon::Archive,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "svg" => Icon::FileImage,
        "rs" | "py" | "js" | "jsx" | "ts" | "tsx" | "css" | "scss" | "c" | "h" | "cpp" | "cc"
        | "cxx" | "hpp" => Icon::Code,
        "sh" | "ps1" | "bat" | "cmd" => Icon::Console,
        _ => Icon::File,
    };
    (icon, SECONDARY)
}

pub(super) fn explorer_node_icon_and_color(
    node: &ExplorerNode,
    selected: bool,
    project_accent_override: Option<Color32>,
) -> (Icon, Color32, Color32) {
    match node.kind {
        ExplorerNodeKind::Cluster => (
            Icon::Cluster,
            project_accent_override.unwrap_or(ACCENT),
            TEXT,
        ),
        ExplorerNodeKind::Project => (
            Icon::Project,
            project_accent_override.unwrap_or(ACCENT),
            TEXT,
        ),
        ExplorerNodeKind::MissingProject => (Icon::StatusError, WARNING, WARNING),
        ExplorerNodeKind::Folder => (
            Icon::Folder,
            if selected { ACCENT } else { SECONDARY },
            TEXT,
        ),
        ExplorerNodeKind::Package => (
            Icon::Package,
            if selected { ACCENT } else { SECONDARY },
            TEXT,
        ),
        ExplorerNodeKind::File => {
            let (icon, icon_color) = file_icon_for_name(&node.name);
            if selected {
                (icon, ACCENT, ACCENT)
            } else {
                (icon, icon_color, SECONDARY)
            }
        }
    }
}

pub(in crate::app) fn collect_paths(node: &FileNode, files: &mut Vec<PathBuf>) {
    if node.is_dir {
        for child in &node.children {
            collect_paths(child, files);
        }
    } else {
        files.push(node.path.clone());
    }
}

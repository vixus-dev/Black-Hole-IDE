use super::super::state::{ExplorerSelection, MissingProjectEntry};
use crate::{
    documents::{Document, FileNode, same_file_path},
    icons::Icon,
    theme::{ACCENT, SECONDARY, TEXT, WARNING},
    workspace::WorkspaceProjectRef,
};
use eframe::egui::Color32;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum ExplorerNodeKind {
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
    pub(super) disk_path: Option<PathBuf>,
    pub(super) hover: Option<String>,
    pub(super) action: Option<ExplorerAction>,
    pub(in crate::app) children: Vec<ExplorerNode>,
    pub(super) truncated: bool,
}

pub(in crate::app) fn default_expanded_nodes() -> HashSet<String> {
    HashSet::from([
        "sample://orbit-demo".to_owned(),
        "sample://orbit-demo/src/main/java".to_owned(),
        "sample://orbit-demo/src/main/java/dev.blackhole.orbit".to_owned(),
    ])
}

pub(in crate::app) fn disk_node_key(path: &Path) -> String {
    format!("path://{}", path.to_string_lossy())
}

fn is_java_source_root_path(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    let len = parts.len();
    len >= 3
        && parts[len - 3] == "src"
        && matches!(parts[len - 2].as_str(), "main" | "test")
        && parts[len - 1] == "java"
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

fn classify_disk_dir(
    node: &FileNode,
    depth: usize,
    under_java_source_root: bool,
) -> ExplorerNodeKind {
    if depth == 0 {
        return ExplorerNodeKind::Project;
    }
    if under_java_source_root {
        return ExplorerNodeKind::Package;
    }
    let lower = node.name.to_ascii_lowercase();
    let structural = matches!(
        lower.as_str(),
        "src" | "main" | "test" | "java" | "resources"
    ) || node.name.starts_with('.');
    if !structural && has_direct_java_file(node) {
        ExplorerNodeKind::Package
    } else {
        ExplorerNodeKind::Folder
    }
}

pub(in crate::app) fn expand_project_defaults(root: &FileNode, expanded: &mut HashSet<String>) {
    expanded.insert(disk_node_key(&root.path));
    if root.children.iter().any(|c| c.name == "pom.xml") {
        expand_java_source_chain(root, is_java_source_root_path(&root.path), expanded);
    }
}

fn expand_java_source_chain(
    node: &FileNode,
    under_java_source_root: bool,
    expanded: &mut HashSet<String>,
) {
    for child in &node.children {
        if !child.is_dir {
            continue;
        }
        let lower = child.name.to_ascii_lowercase();
        let next_under_root = under_java_source_root || is_java_source_root_path(&child.path);
        if !under_java_source_root && matches!(lower.as_str(), "src" | "main" | "java") {
            expanded.insert(disk_node_key(&child.path));
            expand_java_source_chain(child, next_under_root, expanded);
        } else if under_java_source_root
            && (has_direct_java_file(child)
                || child.children.iter().filter(|c| c.is_dir).count() == 1)
        {
            expanded.insert(disk_node_key(&child.path));
            expand_java_source_chain(child, true, expanded);
        }
    }
}

pub(in crate::app) fn expand_ancestors_for_file(
    projects: &[FileNode],
    file_path: &Path,
    expanded: &mut HashSet<String>,
) -> bool {
    for root in projects {
        if expand_matching_ancestors(root, file_path, expanded) {
            return true;
        }
    }
    false
}

fn expand_matching_ancestors(
    node: &FileNode,
    file_path: &Path,
    expanded: &mut HashSet<String>,
) -> bool {
    if !node.is_dir {
        return same_file_path(&node.path, file_path);
    }
    let contains = node
        .children
        .iter()
        .any(|child| expand_matching_ancestors(child, file_path, expanded));
    if contains {
        expanded.insert(disk_node_key(&node.path));
    }
    contains
}

pub(in crate::app) fn build_sample_tree() -> ExplorerNode {
    ExplorerNode {
        key: "sample://orbit-demo".to_owned(),
        name: "orbit-demo".to_owned(),
        kind: ExplorerNodeKind::Project,
        is_java_file: false,
        disk_path: None,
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
                hover: None,
                action: None,
                truncated: false,
                children: vec![ExplorerNode {
                    key: "sample://orbit-demo/src/main/java/dev.blackhole.orbit".to_owned(),
                    name: "dev.blackhole.orbit".to_owned(),
                    kind: ExplorerNodeKind::Package,
                    is_java_file: false,
                    disk_path: None,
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
    if node.is_dir {
        let kind = classify_disk_dir(node, depth, under_java_source_root);
        let child_under_java_root = under_java_source_root || is_java_source_root_path(&node.path);
        let children = node
            .children
            .iter()
            .map(|child| build_disk_tree(child, depth + 1, child_under_java_root))
            .collect();
        ExplorerNode {
            key: disk_node_key(&node.path),
            name: node.name.clone(),
            kind,
            is_java_file: false,
            disk_path: Some(node.path.clone()),
            hover: Some(node.path.display().to_string()),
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
            hover: Some(node.path.display().to_string()),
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
        hover: Some(format!(
            "Pasta ausente ou inacessível\nCaminho salvo: {}\nMotivo: {}\nClique com o botão direito para realocar a pasta ou remover do workspace.",
            entry.reference.path.display(),
            entry.reason
        )),
        action: None,
        children: Vec::new(),
        truncated: false,
    }
}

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
                trees.push(build_disk_tree(root, 0, false));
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

pub(super) fn is_explorer_node_selected(
    action: Option<&ExplorerAction>,
    documents: &[Document],
    active: u64,
) -> bool {
    let Some(doc) = documents.iter().find(|d| d.id == active) else {
        return false;
    };
    match action {
        Some(ExplorerAction::Sample(name)) => doc.path.is_none() && doc.name == *name,
        Some(ExplorerAction::Path(path)) => {
            doc.path.as_ref().is_some_and(|p| same_file_path(p, path))
        }
        None => false,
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
    match ext.as_str() {
        "java" => (Icon::FileJava, Color32::from_rgb(106, 168, 255)),
        "xml" | "html" | "htm" => (Icon::FileXml, Color32::from_rgb(242, 158, 56)),
        "json" => (Icon::FileJson, Color32::from_rgb(240, 204, 102)),
        "md" | "markdown" => (Icon::FileMarkdown, Color32::from_rgb(122, 198, 245)),
        "toml" | "yaml" | "yml" | "properties" | "ini" => {
            (Icon::FileConfig, Color32::from_rgb(176, 152, 240))
        }
        "zip" | "jar" => (Icon::Archive, WARNING),
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "svg" => {
            (Icon::FileImage, Color32::from_rgb(138, 212, 184))
        }
        "rs" => (Icon::Code, Color32::from_rgb(235, 134, 92)),
        "py" => (Icon::Code, Color32::from_rgb(95, 179, 238)),
        "js" | "jsx" => (Icon::Code, Color32::from_rgb(240, 204, 102)),
        "ts" | "tsx" => (Icon::Code, Color32::from_rgb(88, 166, 255)),
        "css" | "scss" => (Icon::Code, Color32::from_rgb(122, 198, 245)),
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" => (Icon::Code, Color32::from_rgb(120, 175, 245)),
        "sh" | "ps1" | "bat" | "cmd" => (Icon::Console, Color32::from_rgb(148, 215, 176)),
        _ => (Icon::File, SECONDARY),
    }
}

pub(super) fn explorer_node_icon_and_color(
    node: &ExplorerNode,
    selected: bool,
) -> (Icon, Color32, Color32) {
    match node.kind {
        ExplorerNodeKind::Project => (Icon::Project, ACCENT, TEXT),
        ExplorerNodeKind::MissingProject => (Icon::StatusError, WARNING, WARNING),
        ExplorerNodeKind::Folder => (Icon::Folder, SECONDARY, TEXT),
        ExplorerNodeKind::Package => (Icon::Package, WARNING, TEXT),
        ExplorerNodeKind::File => {
            let (icon, icon_color) = file_icon_for_name(&node.name);
            let text_color = if selected { ACCENT } else { SECONDARY };
            (icon, icon_color, text_color)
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

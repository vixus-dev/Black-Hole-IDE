use super::jdk::jvm_safe_path;
use super::types::{BuildMode, ProjectKey, SourceInput};
use super::workspace::is_symlink_or_reparse;
use crate::documents::{
    Document, FileNode, MAX_FILE_BYTES, MAX_TREE_DEPTH, MAX_TREE_NODES, same_file_path,
};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct StagedSource {
    pub(super) file_path: PathBuf,
    pub(super) name: String,
    pub(super) text: String,
}

pub(super) fn resolve_project_key(active_doc: &Document, projects: &[FileNode]) -> ProjectKey {
    if let Some(doc_path) = &active_doc.path {
        let safe_doc = jvm_safe_path(doc_path);
        for project in projects {
            let safe_root = jvm_safe_path(&project.path);
            if safe_doc.starts_with(&safe_root) {
                return ProjectKey::Directory(safe_root);
            }
        }
        if let Some(parent) = safe_doc.parent() {
            return ProjectKey::Directory(parent.to_path_buf());
        }
    }
    if active_doc.path.is_none() {
        return ProjectKey::InMemorySample;
    }
    if let Some(first_project) = projects.first() {
        return ProjectKey::Directory(jvm_safe_path(&first_project.path));
    }
    ProjectKey::InMemorySample
}

pub(super) fn doc_belongs_to_project(doc: &Document, project_key: &ProjectKey) -> bool {
    match (project_key, &doc.path) {
        (ProjectKey::InMemorySample, None) => true,
        (ProjectKey::Directory(root), Some(path)) => {
            jvm_safe_path(path).starts_with(jvm_safe_path(root))
        }
        _ => false,
    }
}

pub(super) fn detect_maven_module(
    root: &Path,
    active_doc_path: Option<&Path>,
) -> Option<(PathBuf, PathBuf)> {
    let safe_root = jvm_safe_path(root);
    if let Some(doc_path) = active_doc_path {
        let safe_doc = jvm_safe_path(doc_path);
        let mut cursor = safe_doc.parent();
        while let Some(dir) = cursor {
            if !dir.starts_with(&safe_root) && !same_file_path(dir, &safe_root) {
                break;
            }
            if dir.join("pom.xml").is_file() {
                let workspace_root = if safe_root.join("pom.xml").is_file() {
                    safe_root
                } else {
                    dir.to_path_buf()
                };
                return Some((workspace_root, dir.to_path_buf()));
            }
            if same_file_path(dir, &safe_root) {
                break;
            }
            cursor = dir.parent();
        }
    }
    if safe_root.join("pom.xml").is_file() {
        return Some((safe_root.clone(), safe_root));
    }
    None
}

fn infer_source_root_from_package(file_path: &Path, source_text: &str) -> Option<PathBuf> {
    let mut dir = file_path.parent()?.to_path_buf();
    if let Some(pkg) = parse_package_name(source_text) {
        let segments: Vec<&str> = pkg.split('.').collect();
        for seg in segments.iter().rev() {
            let folder_name = dir.file_name()?.to_string_lossy();
            if !folder_name.eq_ignore_ascii_case(seg) {
                return None;
            }
            dir = dir.parent()?.to_path_buf();
        }
        return Some(jvm_safe_path(&dir));
    }
    None
}

fn find_standard_java_root_ancestor(root: &Path, file_path: &Path) -> Option<PathBuf> {
    let safe_root = jvm_safe_path(root);
    let safe_file = jvm_safe_path(file_path);
    let mut cursor = safe_file.parent();
    while let Some(dir) = cursor {
        if !dir.starts_with(&safe_root) && !same_file_path(dir, &safe_root) {
            break;
        }
        let parts: Vec<String> = dir
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
                _ => None,
            })
            .collect();
        let len = parts.len();
        if len >= 3
            && parts[len - 3] == "src"
            && matches!(parts[len - 2].as_str(), "main" | "test")
            && parts[len - 1] == "java"
        {
            return Some(jvm_safe_path(dir));
        }
        if same_file_path(dir, &safe_root) {
            break;
        }
        cursor = dir.parent();
    }
    None
}

pub(super) fn detect_source_roots(root: &Path, active_doc: &Document) -> Vec<PathBuf> {
    fn push_unique(roots: &mut Vec<PathBuf>, cand: PathBuf) {
        if cand.is_dir() && !roots.iter().any(|r| same_file_path(r, &cand)) {
            roots.push(cand);
        }
    }

    let safe_root = jvm_safe_path(root);
    let mut roots: Vec<PathBuf> = Vec::new();

    if let Some(doc_path) = &active_doc.path
        && active_doc.language() == "java"
    {
        if let Some(std_root) = find_standard_java_root_ancestor(&safe_root, doc_path) {
            push_unique(&mut roots, std_root);
        } else if let Some(pkg_root) = infer_source_root_from_package(doc_path, &active_doc.text)
            && (pkg_root.starts_with(&safe_root) || same_file_path(&pkg_root, &safe_root))
        {
            push_unique(&mut roots, pkg_root);
        }
    }

    let std_main = safe_root.join("src").join("main").join("java");
    if std_main.is_dir() {
        push_unique(&mut roots, std_main);
    } else if roots.is_empty() {
        let std_src = safe_root.join("src");
        if std_src.is_dir() {
            push_unique(&mut roots, std_src);
        }
    }

    if roots.is_empty() {
        push_unique(&mut roots, safe_root);
    }
    roots
}

pub(super) fn collect_project_sources(
    project_key: &ProjectKey,
    build_mode: &BuildMode,
    all_docs: &[Document],
) -> Result<Vec<SourceInput>, String> {
    match project_key {
        ProjectKey::InMemorySample => {
            let mut out = Vec::new();
            for doc in all_docs {
                if doc.path.is_none() && doc.language() == "java" {
                    out.push(SourceInput {
                        path: None,
                        name: doc.name.clone(),
                        text: doc.text.clone(),
                    });
                }
            }
            Ok(out)
        }
        ProjectKey::Directory(root) => {
            let scan_roots: Vec<PathBuf> = match build_mode {
                BuildMode::BaseJavac { source_roots, .. }
                | BuildMode::Maven { source_roots, .. }
                    if !source_roots.is_empty() =>
                {
                    source_roots.clone()
                }
                _ => vec![root.clone()],
            };

            let mut disk_java_files = Vec::new();
            for scan_root in &scan_roots {
                let is_project_root = same_file_path(scan_root, root);
                collect_java_files_recursive_scoped(
                    scan_root,
                    0,
                    is_project_root,
                    &mut disk_java_files,
                )?;
            }

            let mut out = Vec::new();
            for path in disk_java_files {
                if out
                    .iter()
                    .any(|s: &SourceInput| s.path.as_ref().is_some_and(|p| same_file_path(p, &path)))
                {
                    continue;
                }
                if let Some(open_doc) = all_docs
                    .iter()
                    .find(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, &path)))
                {
                    out.push(SourceInput {
                        path: Some(jvm_safe_path(&path)),
                        name: open_doc.name.clone(),
                        text: open_doc.text.clone(),
                    });
                    continue;
                }
                let metadata = fs::metadata(&path).map_err(|error| {
                    format!(
                        "Não foi possível consultar o código-fonte {}: {error}.",
                        path.display()
                    )
                })?;
                if metadata.len() > MAX_FILE_BYTES {
                    return Err(format!(
                        "O arquivo {} excede o limite de 2 MiB permitido para compilação.",
                        path.display()
                    ));
                }
                let text = fs::read_to_string(&path).map_err(|error| {
                    format!(
                        "Não foi possível ler o código-fonte {}: {error}.",
                        path.display()
                    )
                })?;
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                out.push(SourceInput {
                    path: Some(jvm_safe_path(&path)),
                    name,
                    text,
                });
            }
            for doc in all_docs {
                if let Some(doc_path) = &doc.path
                    && doc.language() == "java"
                    && scan_roots
                        .iter()
                        .any(|sr| jvm_safe_path(doc_path).starts_with(jvm_safe_path(sr)))
                    && !out
                        .iter()
                        .any(|s| s.path.as_ref().is_some_and(|p| same_file_path(p, doc_path)))
                {
                    out.push(SourceInput {
                        path: Some(jvm_safe_path(doc_path)),
                        name: doc.name.clone(),
                        text: doc.text.clone(),
                    });
                }
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
pub(super) fn collect_java_files_recursive(
    dir: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    collect_java_files_recursive_scoped(dir, depth, true, out)
}

fn collect_java_files_recursive_scoped(
    dir: &Path,
    depth: usize,
    skip_non_source_top_dirs: bool,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth > MAX_TREE_DEPTH || out.len() >= MAX_TREE_NODES {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|error| {
        format!(
            "Não foi possível listar o diretório do projeto {}: {error}.",
            dir.display()
        )
    })?;
    for entry in entries.flatten() {
        if out.len() >= MAX_TREE_NODES {
            break;
        }
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        let lower = name_str.to_ascii_lowercase();
        if name_str.starts_with('.') || matches!(lower.as_str(), "target" | "node_modules") {
            continue;
        }
        if skip_non_source_top_dirs
            && depth == 0
            && matches!(
                lower.as_str(),
                "build"
                    | "out"
                    | "dist"
                    | "docs"
                    | "doc"
                    | "examples"
                    | "example"
                    | "fixtures"
                    | "fixture"
                    | "scripts"
                    | "script"
                    | "vendor"
                    | "venv"
                    | "bin"
                    | "obj"
            )
        {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_symlink_or_reparse(&metadata) {
            continue;
        }
        if metadata.is_dir() {
            collect_java_files_recursive_scoped(&path, depth + 1, false, out)?;
        } else if metadata.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("java"))
        {
            out.push(jvm_safe_path(&path));
        }
    }
    Ok(())
}

pub(super) fn resolve_main_class(
    sources: &[StagedSource],
    main_source_hint: Option<&str>,
) -> Result<String, String> {
    if let Some(hint) = main_source_hint
        && let Some(src) = sources.iter().find(|s| s.name.eq_ignore_ascii_case(hint))
        && has_main_method(&src.text)
    {
        return Ok(qualified_class_name(&src.name, &src.text));
    }
    for src in sources {
        if has_main_method(&src.text) {
            return Ok(qualified_class_name(&src.name, &src.text));
        }
    }
    Err("Nenhum método 'public static void main(String[] args)' foi encontrado nos arquivos Java do projeto.".to_owned())
}

fn qualified_class_name(file_name: &str, text: &str) -> String {
    let simple = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Main");
    if let Some(pkg) = parse_package_name(text) {
        format!("{pkg}.{simple}")
    } else {
        simple.to_owned()
    }
}

fn strip_comments_and_strings(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '/' {
            if let Some(&'/') = chars.peek() {
                chars.next();
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            } else if let Some(&'*') = chars.peek() {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\n' {
                        out.push('\n');
                    } else if c == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
        } else if ch == '"' || ch == '\'' {
            let quote = ch;
            out.push(' ');
            while let Some(c) = chars.next() {
                if c == '\\' {
                    chars.next();
                } else if c == quote {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

pub(super) fn is_valid_java_identifier(segment: &str) -> bool {
    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

pub(super) fn parse_package_name(source: &str) -> Option<String> {
    let stripped = strip_comments_and_strings(source);
    for line in stripped.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("package ")
            && let Some(semi) = rest.find(';')
        {
            let pkg: String = rest[..semi]
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if !pkg.is_empty() && pkg.split('.').all(is_valid_java_identifier) {
                return Some(pkg);
            }
        }
    }
    None
}

fn has_main_method(source: &str) -> bool {
    let stripped = strip_comments_and_strings(source);
    let normalized = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    normalized.contains("static void main(String[]")
        || normalized.contains("static void main(String...")
        || normalized.contains("static void main(String []")
        || normalized.contains("void main()")
}

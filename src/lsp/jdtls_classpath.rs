//! Resolução de `sourcePaths` e `referencedLibraries` por projeto (Maven vs Java simples).

use super::utf16::path_to_file_uri;
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, ProjectKind, ProjectMetadata, detect_project_kind,
    load_project_metadata,
};
use crate::runtime::jvm_safe_path;
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

const MAX_CLASS_SCAN_DEPTH: usize = 12;

/// Descrição de entrada de um projeto montado no workspace para configuração LSP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectLspInput {
    pub name: String,
    pub root: PathBuf,
    pub jdk_home: Option<PathBuf>,
}

/// Perfil LSP resolvido para um projeto específico do workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedProjectLspProfile {
    pub name: String,
    pub root: PathBuf,
    pub folder_uri: String,
    pub kind: ProjectKind,
    pub source_paths: Vec<String>,
    pub referenced_libraries: Vec<String>,
}

/// Resolve tipo (Maven vs Java simples), `sourcePaths` e `referencedLibraries` de um projeto.
pub fn resolve_project_lsp_profile(
    project: &ProjectLspInput,
    workspace_libs: &[PathBuf],
    include_workspace_libs_fallback: bool,
) -> Result<ResolvedProjectLspProfile, String> {
    let safe_root = jvm_safe_path(&project.root);
    let folder_uri = path_to_file_uri(&safe_root)?;
    let metadata = load_project_metadata(&safe_root).ok().flatten();
    let kind = detect_project_kind(&safe_root, metadata.as_ref());

    let (source_paths, referenced_libraries) = match kind {
        ProjectKind::Maven => (Vec::new(), Vec::new()),
        ProjectKind::Java => {
            let sources = detect_simple_java_source_paths(&safe_root);
            let libs = collect_simple_java_referenced_libraries(
                &safe_root,
                metadata.as_ref(),
                workspace_libs,
                include_workspace_libs_fallback,
            );
            (sources, libs)
        }
    };

    Ok(ResolvedProjectLspProfile {
        name: project.name.clone(),
        root: safe_root,
        folder_uri,
        kind,
        source_paths,
        referenced_libraries,
    })
}

/// Detecta `sourcePaths` para Java simples seguindo a convenção do `runtime`:
/// `src/main/java` e/ou `src/test/java` quando presentes (sem symlinks/junções), senão `src/`, senão `.`.
pub fn detect_simple_java_source_paths(project_root: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    let has_main = is_safe_subdir(project_root, &["src", "main", "java"]);
    let has_test = is_safe_subdir(project_root, &["src", "test", "java"]);

    if has_main || has_test {
        if has_main {
            paths.push("src/main/java".to_owned());
        }
        if has_test {
            paths.push("src/test/java".to_owned());
        }
        return paths;
    }

    if is_safe_subdir(project_root, &["src"]) {
        paths.push("src".to_owned());
        return paths;
    }

    paths.push(".".to_owned());
    paths
}

/// Coleta `referencedLibraries` de `<projeto>/lib/*.jar` e de `.black-hole/project.dat`
/// (`CopyToLib`, `Reference` e `WorkspaceLib`), com fallback opcional para `workspace_libs` globais.
pub fn collect_simple_java_referenced_libraries(
    project_root: &Path,
    metadata: Option<&ProjectMetadata>,
    workspace_libs: &[PathBuf],
    include_workspace_libs_fallback: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Some(meta) = metadata {
        for entry in &meta.classpath {
            collect_classpath_entry_safe(project_root, entry, &mut out, &mut seen);
        }
    }

    collect_project_lib_dir_jars(project_root, &mut out, &mut seen);

    if include_workspace_libs_fallback {
        for lib in workspace_libs {
            if let Some(safe) = sanitize_jar_file(lib) {
                push_lib_if_new(&mut out, &mut seen, &safe);
            }
        }
    }

    out
}

fn collect_classpath_entry_safe(
    project_root: &Path,
    entry: &ClasspathEntry,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let raw = entry.path.to_string_lossy();
    if raw.trim().is_empty() || contains_control_chars(&raw) {
        return;
    }

    let candidate = match entry.kind {
        ClasspathEntryKind::CopyToLib => {
            if !is_strict_relative_path(&entry.path)
                || has_symlink_component_under(project_root, &entry.path)
            {
                return;
            }
            project_root.join(&entry.path)
        }
        ClasspathEntryKind::Reference | ClasspathEntryKind::WorkspaceLib => {
            if entry.path.is_relative() {
                if has_symlink_component_under(project_root, &entry.path) {
                    return;
                }
                project_root.join(&entry.path)
            } else {
                entry.path.clone()
            }
        }
    };

    let Ok(meta) = fs::symlink_metadata(&candidate) else {
        return;
    };
    if is_link_or_reparse(&meta) {
        return;
    }
    let Ok(canonical) = fs::canonicalize(&candidate) else {
        return;
    };
    let Ok(canon_meta) = fs::symlink_metadata(&canonical) else {
        return;
    };
    if is_link_or_reparse(&canon_meta) {
        return;
    }

    let safe = jvm_safe_path(&canonical);
    let safe_str = safe.to_string_lossy();
    if contains_control_chars(&safe_str) {
        return;
    }

    if entry.kind == ClasspathEntryKind::CopyToLib {
        let Ok(canon_root) = fs::canonicalize(project_root) else {
            return;
        };
        let safe_root = jvm_safe_path(&canon_root);
        if !safe.starts_with(&safe_root) {
            return;
        }
    }

    if canon_meta.is_file() {
        if has_jar_extension(&safe) {
            push_lib_if_new(out, seen, &safe);
        }
    } else if canon_meta.is_dir() {
        let mut jars = Vec::new();
        collect_direct_jars_sorted(&safe, &mut jars);
        if dir_contains_class_file_safe(&safe, 0) {
            push_lib_if_new(out, seen, &safe);
        }
        for jar in jars {
            push_lib_if_new(out, seen, &jar);
        }
    }
}

fn collect_project_lib_dir_jars(
    project_root: &Path,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let lib_dir = project_root.join("lib");
    let Ok(meta) = fs::symlink_metadata(&lib_dir) else {
        return;
    };
    if !meta.is_dir() || is_link_or_reparse(&meta) {
        return;
    }
    let Ok(canonical) = fs::canonicalize(&lib_dir) else {
        return;
    };
    let Ok(canon_meta) = fs::symlink_metadata(&canonical) else {
        return;
    };
    if !canon_meta.is_dir() || is_link_or_reparse(&canon_meta) {
        return;
    }

    let mut jars = Vec::new();
    collect_direct_jars_sorted(&jvm_safe_path(&canonical), &mut jars);
    for jar in jars {
        push_lib_if_new(out, seen, &jar);
    }
}

fn collect_direct_jars_sorted(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut jars = Vec::new();
    for entry in entries.flatten() {
        if let Some(safe) = sanitize_jar_file(&entry.path()) {
            jars.push(safe);
        }
    }
    jars.sort();
    out.extend(jars);
}

fn sanitize_jar_file(path: &Path) -> Option<PathBuf> {
    let raw = path.to_string_lossy();
    if raw.is_empty() || contains_control_chars(&raw) {
        return None;
    }
    if !has_jar_extension(path) {
        return None;
    }
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || is_link_or_reparse(&meta) {
        return None;
    }
    let canonical = fs::canonicalize(path).ok()?;
    let canon_meta = fs::symlink_metadata(&canonical).ok()?;
    if !canon_meta.is_file() || is_link_or_reparse(&canon_meta) {
        return None;
    }
    let safe = jvm_safe_path(&canonical);
    let safe_str = safe.to_string_lossy();
    if contains_control_chars(&safe_str) {
        return None;
    }
    Some(safe)
}

fn is_safe_subdir(project_root: &Path, segments: &[&str]) -> bool {
    let mut cursor = project_root.to_path_buf();
    for seg in segments {
        cursor.push(seg);
        let Ok(meta) = fs::symlink_metadata(&cursor) else {
            return false;
        };
        if !meta.is_dir() || is_link_or_reparse(&meta) {
            return false;
        }
    }
    true
}

fn has_jar_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jar"))
}

fn contains_control_chars(raw: &str) -> bool {
    raw.contains('\0') || raw.contains('\r') || raw.contains('\n')
}

fn is_strict_relative_path(path: &Path) -> bool {
    if path.is_absolute() || path.has_root() {
        return false;
    }
    let mut has_normal = false;
    for comp in path.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => return false,
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
        }
    }
    has_normal
}

fn has_symlink_component_under(base: &Path, rel: &Path) -> bool {
    let mut cursor = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::CurDir => continue,
            Component::Normal(seg) => {
                cursor.push(seg);
                if let Ok(meta) = fs::symlink_metadata(&cursor)
                    && is_link_or_reparse(&meta)
                {
                    return true;
                }
            }
            _ => return true,
        }
    }
    false
}

fn dir_contains_class_file_safe(dir: &Path, depth: usize) -> bool {
    if depth > MAX_CLASS_SCAN_DEPTH {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link_or_reparse(&meta) {
            continue;
        }
        if meta.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("class"))
        {
            return true;
        }
        if meta.is_dir() && dir_contains_class_file_safe(&path, depth + 1) {
            return true;
        }
    }
    false
}

fn push_lib_if_new(out: &mut Vec<String>, seen: &mut HashSet<String>, path: &Path) {
    let clean = jvm_safe_path(path);
    let display = clean.to_string_lossy().replace('\\', "/");
    let key = if cfg!(windows) {
        display.to_ascii_lowercase()
    } else {
        display.clone()
    };
    if seen.insert(key) {
        out.push(escape_glob_literal_path(&display));
    }
}

fn escape_glob_literal_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        match ch {
            '[' | ']' | '{' | '}' | '*' | '?' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

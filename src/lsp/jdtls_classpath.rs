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
/// `src/main/java` (+ `src/test/java` se existir), senão `src/`, senão `.`.
pub fn detect_simple_java_source_paths(project_root: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    let main_java = project_root.join("src").join("main").join("java");
    let test_java = project_root.join("src").join("test").join("java");

    if main_java.is_dir() {
        paths.push("src/main/java".to_owned());
        if test_java.is_dir() {
            paths.push("src/test/java".to_owned());
        }
        return paths;
    }

    if project_root.join("src").is_dir() {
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
            if let Some(resolved) = resolve_classpath_entry_safe(project_root, entry) {
                push_lib_if_new(&mut out, &mut seen, &resolved);
            }
        }
    }

    let lib_dir = project_root.join("lib");
    if let Ok(meta) = fs::symlink_metadata(&lib_dir)
        && meta.is_dir()
        && !is_link_or_reparse(&meta)
        && let Ok(entries) = fs::read_dir(&lib_dir)
    {
        let mut jars = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if is_valid_jar_file(&path) {
                jars.push(jvm_safe_path(&path));
            }
        }
        jars.sort();
        for jar in jars {
            push_lib_if_new(&mut out, &mut seen, &jar);
        }
    }

    if include_workspace_libs_fallback {
        for lib in workspace_libs {
            if is_valid_jar_file(lib) {
                push_lib_if_new(&mut out, &mut seen, &jvm_safe_path(lib));
            }
        }
    }

    out
}

fn resolve_classpath_entry_safe(project_root: &Path, entry: &ClasspathEntry) -> Option<PathBuf> {
    let raw = entry.path.to_string_lossy();
    if raw.trim().is_empty() || raw.contains('\0') {
        return None;
    }
    let candidate = match entry.kind {
        ClasspathEntryKind::CopyToLib => {
            if entry.path.is_absolute()
                || entry.path.components().any(|c| {
                    matches!(
                        c,
                        Component::ParentDir | Component::RootDir | Component::Prefix(_)
                    )
                })
            {
                return None;
            }
            project_root.join(&entry.path)
        }
        ClasspathEntryKind::Reference | ClasspathEntryKind::WorkspaceLib => {
            if entry.path.is_relative() {
                project_root.join(&entry.path)
            } else {
                entry.path.clone()
            }
        }
    };

    let meta = fs::symlink_metadata(&candidate).ok()?;
    if is_link_or_reparse(&meta) {
        return None;
    }
    let canonical = fs::canonicalize(&candidate).ok()?;
    let canon_meta = fs::symlink_metadata(&canonical).ok()?;
    if is_link_or_reparse(&canon_meta) {
        return None;
    }
    if canon_meta.is_file() {
        let has_jar_ext = canonical
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jar"));
        if !has_jar_ext {
            return None;
        }
    } else if !canon_meta.is_dir() {
        return None;
    }
    Some(jvm_safe_path(&canonical))
}

fn is_valid_jar_file(path: &Path) -> bool {
    let has_jar_ext = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jar"));
    if !has_jar_ext {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    meta.is_file() && !is_link_or_reparse(&meta)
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
        out.push(display);
    }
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

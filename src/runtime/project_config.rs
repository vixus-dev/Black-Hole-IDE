use super::java_source::file_stamp_from_metadata;
use super::jdk::jvm_safe_path;
use super::types::{JdkInfo, ProjectKey};
use super::workspace::is_symlink_or_reparse;
use crate::documents::same_file_path;
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, ProjectMetadata, load_project_metadata,
};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

/// Configuração efetiva de runtime resolvida para um projeto específico.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ResolvedProjectRuntimeConfig {
    /// Precedência: `WorkspaceProjectRef.jdk_home` -> `ProjectMetadata.jdk_home` -> `workspace.jdk_home` -> `None`.
    pub(super) jdk_home_override: Option<PathBuf>,
    pub(super) java_release: Option<JavaVersionSpec>,
    pub(super) project_classpath: Vec<PathBuf>,
    pub(super) project_classpath_hash: Option<u64>,
}

impl ResolvedProjectRuntimeConfig {
    pub(super) fn java_release_major(&self) -> Option<u16> {
        self.java_release.map(|spec| spec.major)
    }
}

pub(super) fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    hash_bytes_into(&mut hash, bytes);
    hash
}

pub(super) fn hash_bytes_into(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

pub(super) fn merge_classpath_entries(base: &[PathBuf], extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::with_capacity(base.len() + extra.len());
    for entry in base.iter().chain(extra.iter()) {
        let safe = jvm_safe_path(entry);
        if !out.iter().any(|existing| same_file_path(existing, &safe)) {
            out.push(safe);
        }
    }
    out
}

pub(super) fn sanitize_workspace_libs(libs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::with_capacity(libs.len());
    for raw_path in libs {
        if let Some(safe) = sanitize_jar_file(raw_path) {
            push_dedup_path(&mut out, safe);
        }
    }
    out
}

pub(super) fn compute_workspace_libs_hash(libs: &[PathBuf]) -> Option<u64> {
    compute_classpath_entries_hash(libs)
}

/// Resolve JDK efetivo, versão alvo Java e classpath próprio de um projeto.
pub(super) fn resolve_project_runtime_config(
    project_key: &ProjectKey,
    workspace_project_jdk: Option<&Path>,
    workspace_jdk_home: Option<&Path>,
) -> Result<ResolvedProjectRuntimeConfig, String> {
    let ProjectKey::Directory(project_root) = project_key else {
        return Ok(ResolvedProjectRuntimeConfig {
            jdk_home_override: workspace_jdk_home.map(jvm_safe_path),
            java_release: None,
            project_classpath: Vec::new(),
            project_classpath_hash: None,
        });
    };

    let metadata = load_project_metadata(project_root)?;
    let jdk_home_override = workspace_project_jdk
        .or_else(|| metadata.as_ref().and_then(|meta| meta.jdk_home.as_deref()))
        .or(workspace_jdk_home)
        .map(jvm_safe_path);

    let java_release = metadata.as_ref().map(|meta| meta.java_version);
    let project_classpath = collect_project_classpath(project_root, metadata.as_ref());
    let project_classpath_hash = compute_classpath_entries_hash(&project_classpath);

    Ok(ResolvedProjectRuntimeConfig {
        jdk_home_override,
        java_release,
        project_classpath,
        project_classpath_hash,
    })
}

/// Verifica antes de invocar `javac` se o JDK efetivo suporta a versão alvo do projeto.
pub(super) fn ensure_compatible_jdk_release(
    jdk: &JdkInfo,
    java_release: Option<JavaVersionSpec>,
) -> Result<(), String> {
    let Some(target) = java_release else {
        return Ok(());
    };
    if target.major > jdk.major_version {
        return Err(format!(
            "A versão Java alvo do projeto ({}) é maior que a versão suportada pelo JDK efetivo (JDK {} em {}). Selecione um JDK {} ou superior para o projeto/workspace, ou reduza a versão alvo em .black-hole/project.dat.",
            target.display_label(),
            jdk.version,
            jdk.home.display(),
            target.display_code()
        ));
    }
    Ok(())
}

/// Coleta e sanitiza entradas declaradas em `ProjectMetadata.classpath`
/// (arquivos `.jar` e diretórios com `.jar`/`.class`) mais `<projeto>/lib/*.jar`.
pub(super) fn collect_project_classpath(
    project_root: &Path,
    metadata: Option<&ProjectMetadata>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();

    if let Some(meta) = metadata {
        for entry in &meta.classpath {
            collect_declared_classpath_entry(project_root, entry, &mut out);
        }
    }

    collect_project_lib_dir_jars(project_root, &mut out);
    out
}

fn collect_declared_classpath_entry(
    project_root: &Path,
    entry: &ClasspathEntry,
    out: &mut Vec<PathBuf>,
) {
    let raw_str = entry.path.to_string_lossy();
    if raw_str.trim().is_empty()
        || raw_str.contains('\0')
        || raw_str.contains('\r')
        || raw_str.contains('\n')
    {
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
    if is_symlink_or_reparse(&meta) {
        return;
    }
    let Ok(canonical) = fs::canonicalize(&candidate) else {
        return;
    };
    let Ok(canon_meta) = fs::symlink_metadata(&canonical) else {
        return;
    };
    if is_symlink_or_reparse(&canon_meta) {
        return;
    }

    if entry.kind == ClasspathEntryKind::CopyToLib {
        let Ok(canon_root) = fs::canonicalize(project_root) else {
            return;
        };
        let safe_root = jvm_safe_path(&canon_root);
        let safe_cand = jvm_safe_path(&canonical);
        if !safe_cand.starts_with(&safe_root) {
            return;
        }
    }

    let safe = jvm_safe_path(&canonical);
    let safe_str = safe.to_string_lossy();
    if safe_str.contains('\0') || safe_str.contains('\r') || safe_str.contains('\n') {
        return;
    }

    if canon_meta.is_file() {
        if has_jar_extension(&safe) {
            push_dedup_path(out, safe);
        }
    } else if canon_meta.is_dir() {
        let mut jars = Vec::new();
        collect_direct_jars_sorted(&safe, &mut jars);
        let has_classes = dir_contains_class_file_safe(&safe, 0);
        if has_classes {
            push_dedup_path(out, safe);
        }
        for jar in jars {
            push_dedup_path(out, jar);
        }
    }
}

fn collect_project_lib_dir_jars(project_root: &Path, out: &mut Vec<PathBuf>) {
    let lib_dir = project_root.join("lib");
    let Ok(meta) = fs::symlink_metadata(&lib_dir) else {
        return;
    };
    if !meta.is_dir() || is_symlink_or_reparse(&meta) {
        return;
    }
    let Ok(canonical) = fs::canonicalize(&lib_dir) else {
        return;
    };
    let Ok(canon_meta) = fs::symlink_metadata(&canonical) else {
        return;
    };
    if !canon_meta.is_dir() || is_symlink_or_reparse(&canon_meta) {
        return;
    }
    let mut jars = Vec::new();
    collect_direct_jars_sorted(&jvm_safe_path(&canonical), &mut jars);
    for jar in jars {
        push_dedup_path(out, jar);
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
    for jar in jars {
        push_dedup_path(out, jar);
    }
}

fn sanitize_jar_file(raw_path: &Path) -> Option<PathBuf> {
    let raw_str = raw_path.to_string_lossy();
    if raw_str.is_empty()
        || raw_str.contains('\0')
        || raw_str.contains('\r')
        || raw_str.contains('\n')
    {
        return None;
    }
    if !has_jar_extension(raw_path) {
        return None;
    }
    let meta = fs::symlink_metadata(raw_path).ok()?;
    if !meta.is_file() || is_symlink_or_reparse(&meta) {
        return None;
    }
    let canonical = fs::canonicalize(raw_path).ok()?;
    let canon_meta = fs::symlink_metadata(&canonical).ok()?;
    if !canon_meta.is_file() || is_symlink_or_reparse(&canon_meta) {
        return None;
    }
    let safe = jvm_safe_path(&canonical);
    let safe_str = safe.to_string_lossy();
    if safe_str.contains('\0') || safe_str.contains('\r') || safe_str.contains('\n') {
        return None;
    }
    Some(safe)
}

fn has_jar_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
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
                    && is_symlink_or_reparse(&meta)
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
    if depth > 12 {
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
        if is_symlink_or_reparse(&meta) {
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

fn push_dedup_path(out: &mut Vec<PathBuf>, safe: PathBuf) {
    if !out.iter().any(|existing| same_file_path(existing, &safe)) {
        out.push(safe);
    }
}

pub(super) fn compute_classpath_entries_hash(entries: &[PathBuf]) -> Option<u64> {
    if entries.is_empty() {
        return None;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    hash_bytes_into(&mut hash, &(entries.len() as u64).to_le_bytes());
    for entry in entries {
        let safe = jvm_safe_path(entry);
        let path_str = safe.to_string_lossy();
        #[cfg(windows)]
        let normalized = path_str.to_ascii_lowercase();
        #[cfg(not(windows))]
        let normalized = path_str.into_owned();
        hash_bytes_into(&mut hash, normalized.as_bytes());
        hash_bytes_into(&mut hash, &[0]);

        match fs::symlink_metadata(&safe) {
            Ok(meta) if meta.is_file() && !is_symlink_or_reparse(&meta) => {
                let len = meta.len();
                hash_bytes_into(&mut hash, &[1]);
                hash_bytes_into(&mut hash, &len.to_le_bytes());
                if let Ok(modified) = meta.modified()
                    && let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH)
                {
                    hash_bytes_into(&mut hash, &dur.as_secs().to_le_bytes());
                    hash_bytes_into(&mut hash, &dur.subsec_nanos().to_le_bytes());
                } else {
                    hash_bytes_into(&mut hash, &[0xfe]);
                }
                hash_jar_tail_into(&mut hash, &safe, len);
            }
            Ok(meta) if meta.is_dir() && !is_symlink_or_reparse(&meta) => {
                hash_bytes_into(&mut hash, &[2]);
                hash_classpath_dir_contents(&mut hash, &safe);
            }
            _ => {
                hash_bytes_into(&mut hash, &[0xff]);
            }
        }
    }
    Some(hash)
}

fn hash_classpath_dir_contents(hash: &mut u64, base: &Path) {
    const MAX_DIR_DEPTH: usize = 12;
    const MAX_DIR_FILES: usize = 10_000;

    fn collect(base: &Path, dir: &Path, depth: usize, out: &mut Vec<(String, u64, u64, u32)>) {
        if depth > MAX_DIR_DEPTH || out.len() >= MAX_DIR_FILES {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if out.len() >= MAX_DIR_FILES {
                break;
            }
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_symlink_or_reparse(&meta) {
                continue;
            }
            if meta.is_dir() {
                collect(base, &path, depth + 1, out);
            } else if meta.is_file()
                && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    e.eq_ignore_ascii_case("class") || e.eq_ignore_ascii_case("jar")
                })
                && let Ok(rel) = path.strip_prefix(base)
                && let Some(stamp) = file_stamp_from_metadata(&meta)
            {
                let rel_key = rel.to_string_lossy().replace('\\', "/");
                out.push((
                    rel_key,
                    stamp.len,
                    stamp.modified_secs,
                    stamp.modified_nanos,
                ));
            }
        }
    }

    let mut files = Vec::new();
    collect(base, base, 0, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    hash_bytes_into(hash, &(files.len() as u64).to_le_bytes());
    for (rel, len, secs, nanos) in files {
        hash_bytes_into(hash, rel.as_bytes());
        hash_bytes_into(hash, &[0]);
        hash_bytes_into(hash, &len.to_le_bytes());
        hash_bytes_into(hash, &secs.to_le_bytes());
        hash_bytes_into(hash, &nanos.to_le_bytes());
    }
}

fn hash_jar_tail_into(hash: &mut u64, path: &Path, len: u64) {
    const MAX_SAMPLE_BYTES: usize = 64 * 1024;
    let Ok(mut file) = File::open(path) else {
        hash_bytes_into(hash, &[0xfd]);
        return;
    };
    if len > MAX_SAMPLE_BYTES as u64
        && file
            .seek(SeekFrom::Start(len - MAX_SAMPLE_BYTES as u64))
            .is_err()
    {
        hash_bytes_into(hash, &[0xfc]);
        return;
    }
    let mut buf = [0u8; 8192];
    let mut remaining = len.min(MAX_SAMPLE_BYTES as u64) as usize;
    while remaining > 0 {
        let to_read = remaining.min(buf.len());
        match file.read(&mut buf[..to_read]) {
            Ok(0) => break,
            Ok(n) => {
                hash_bytes_into(hash, &buf[..n]);
                remaining -= n;
            }
            Err(_) => {
                hash_bytes_into(hash, &[0xfb]);
                break;
            }
        }
    }
}

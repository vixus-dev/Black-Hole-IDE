use super::build::{BuildError, SnapshotCacheMeta};
use super::jdk::jvm_safe_path;
use super::snapshot_cache::max_existing_snapshot_numbers;
use super::snapshot_meta::{PersistedSnapshotMeta, write_snapshot_meta};
use super::types::{ProjectKey, SnapshotSummary};
use super::{advance_build_number_past, advance_sequence_past, next_build_number, next_sequence};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

#[cfg(windows)]
pub fn mark_directory_hidden(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0002;
    const FILE_ATTRIBUTE_NOT_CONTENT_INDEXED: u32 = 0x2000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileAttributesW(lpFileName: *const u16) -> u32;
        fn SetFileAttributesW(lpFileName: *const u16, dwFileAttributes: u32) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if wide[..wide.len() - 1].contains(&0) {
        return;
    }
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 buffer that outlives both Win32 calls.
    unsafe {
        let current = GetFileAttributesW(wide.as_ptr());
        let base = if current == u32::MAX { 0 } else { current };
        let _ = SetFileAttributesW(
            wide.as_ptr(),
            base | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
        );
    }
}

#[cfg(not(windows))]
pub fn mark_directory_hidden(_path: &Path) {}

fn ensure_hidden_workspace_dir(base_root: &Path) -> Result<PathBuf, String> {
    let black_hole_dir = base_root.join(".black-hole");
    fs::create_dir_all(&black_hole_dir).map_err(|error| {
        format!(
            "Não foi possível preparar pasta oculta {}: {error}.",
            black_hole_dir.display()
        )
    })?;
    mark_directory_hidden(&black_hole_dir);
    let gitignore = black_hole_dir.join(".gitignore");
    if !gitignore.exists() {
        let _ = fs::write(&gitignore, "*\n");
    }
    Ok(black_hole_dir)
}

pub fn session_hidden_root() -> Result<PathBuf, String> {
    let root = std::env::temp_dir().join(format!("black-hole-ide-session-{}", std::process::id()));
    fs::create_dir_all(&root).map_err(|error| {
        format!(
            "Não foi possível criar diretório temporário da sessão {}: {error}.",
            root.display()
        )
    })?;
    mark_directory_hidden(&root);
    Ok(jvm_safe_path(&root))
}

pub(super) fn prepare_build_root(project_key: &ProjectKey) -> Result<PathBuf, String> {
    match project_key {
        ProjectKey::Directory(project_root) => {
            if let Ok(hidden) = ensure_hidden_workspace_dir(project_root) {
                let probe = hidden.join(".write-probe");
                if OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&probe)
                    .is_ok()
                {
                    let _ = fs::remove_file(&probe);
                    return Ok(jvm_safe_path(&hidden.join("build")));
                }
            }
            let fallback = session_hidden_root()?
                .join("fallback-projects")
                .join(project_key.display_name());
            let hidden = ensure_hidden_workspace_dir(&fallback)?;
            Ok(jvm_safe_path(&hidden.join("build")))
        }
        ProjectKey::InMemorySample => {
            let sample_root = session_hidden_root()?.join("orbit-demo");
            let hidden = ensure_hidden_workspace_dir(&sample_root)?;
            Ok(jvm_safe_path(&hidden.join("build")))
        }
    }
}

pub(super) fn is_symlink_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub(super) fn copy_dir_contents(src: &Path, dst: &Path) -> Result<(), String> {
    copy_compiled_dir_contents(src, dst, false)
}

pub(super) fn copy_compiled_dir_contents(
    src: &Path,
    dst: &Path,
    class_files_only: bool,
) -> Result<(), String> {
    copy_dir_filtered(src, dst, class_files_only, 0)
}

fn copy_dir_filtered(
    src: &Path,
    dst: &Path,
    class_files_only: bool,
    depth: usize,
) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|error| {
        format!(
            "Não foi possível criar diretório {}: {error}.",
            dst.display()
        )
    })?;
    let entries = fs::read_dir(src).map_err(|error| {
        format!(
            "Não foi possível listar diretório {}: {error}.",
            src.display()
        )
    })?;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("Erro ao ler entrada em {}: {error}.", src.display()))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if class_files_only {
            let lower = name_str.to_ascii_lowercase();
            if name_str.starts_with('.')
                || (depth == 0
                    && matches!(
                        lower.as_str(),
                        "target" | "node_modules" | "out" | "bin" | "build"
                    ))
            {
                continue;
            }
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|error| format!("Não foi possível consultar {}: {error}.", path.display()))?;
        if is_symlink_or_reparse(&meta) {
            continue;
        }
        let target = dst.join(&name);
        if meta.is_dir() {
            copy_dir_filtered(&path, &target, class_files_only, depth + 1)?;
        } else if meta.is_file() {
            let is_class = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("class"));
            let is_java = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("java"));
            if (class_files_only && !is_class) || is_java {
                continue;
            }
            fs::copy(&path, &target).map_err(|error| {
                format!(
                    "Não foi possível copiar {} para {}: {error}.",
                    path.display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
}

pub(super) fn promote_staging_snapshot(
    build_root: &Path,
    staging_dir: &Path,
    project_key: &ProjectKey,
    display_name: &str,
    main_class: String,
    extra_classpath: Vec<PathBuf>,
    cache_meta: Option<&SnapshotCacheMeta>,
) -> Result<SnapshotSummary, BuildError> {
    let snapshots_dir = build_root.join("snapshots");
    fs::create_dir_all(&snapshots_dir).map_err(|error| {
        let _ = fs::remove_dir_all(staging_dir);
        BuildError::Infrastructure(format!(
            "Não foi possível preparar pasta de snapshots {}: {error}.",
            snapshots_dir.display()
        ))
    })?;

    let (max_dir_num, max_build_num) = max_existing_snapshot_numbers(&snapshots_dir);
    if max_dir_num > 0 {
        advance_sequence_past(max_dir_num);
    }
    if max_build_num > 0 {
        advance_build_number_past(max_build_num);
    }

    let mut snapshot_id = next_sequence();
    while snapshots_dir.join(format!("snap-{snapshot_id}")).exists() {
        snapshot_id = next_sequence();
    }
    let build_number = next_build_number().max(max_build_num.saturating_add(1));

    if let Some(meta) = cache_meta {
        let persisted = PersistedSnapshotMeta {
            build_number,
            main_class: main_class.clone(),
            jdk_home: meta.jdk_home.clone(),
            java_release: meta.java_release,
            pom_hash: meta.pom_hash,
            resources_hash: meta.resources_hash,
            workspace_libs_hash: meta.workspace_libs_hash,
            project_classpath_hash: meta.project_classpath_hash,
            extra_classpath: extra_classpath.clone(),
            file_hashes: meta.file_hashes.clone(),
            file_meta: meta.file_meta.clone(),
        };
        if let Err(error) = write_snapshot_meta(staging_dir, &persisted) {
            let _ = fs::remove_dir_all(staging_dir);
            return Err(BuildError::Infrastructure(error));
        }
    }

    let final_snapshot_dir = snapshots_dir.join(format!("snap-{snapshot_id}"));
    fs::rename(staging_dir, &final_snapshot_dir).map_err(|error| {
        let _ = fs::remove_dir_all(staging_dir);
        BuildError::Infrastructure(format!(
            "Não foi possível promover snapshot de compilação {}: {error}.",
            final_snapshot_dir.display()
        ))
    })?;

    let classes_dir = jvm_safe_path(&final_snapshot_dir.join("classes"));
    Ok(SnapshotSummary {
        id: snapshot_id,
        build_number,
        project_key: project_key.clone(),
        project_name: display_name.to_owned(),
        main_class,
        classes_dir,
        extra_classpath,
    })
}

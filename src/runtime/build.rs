use super::diagnostics::parse_javac_diagnostics;
use super::java_source::{
    DiskSourceCacheEntry, StagedSource, file_stamp_from_metadata, is_valid_java_identifier,
    normalized_path_key, parse_package_name, resolve_main_class_from_inputs,
};
use super::jdk::{configure_child_command, jvm_safe_path};
use super::maven::{compile_maven_snapshot, pom_declares_external_dependencies, probe_maven};
use super::next_sequence;
use super::types::{
    BuildMode, CompileDiagnostic, JdkInfo, ProjectKey, RunTargetPlan, SnapshotSummary, SourceInput,
};
use super::workspace::{is_symlink_or_reparse, prepare_build_root, promote_staging_snapshot};
use crate::documents::same_file_path;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_INCREMENTAL_OVERLAY_LAYERS: usize = 6;
const MAX_MAVEN_INCREMENTAL_JAVAC_FILES: usize = 32;

#[derive(Clone, Debug)]
pub(super) struct SnapshotCacheMeta {
    pub(super) jdk_home: PathBuf,
    pub(super) pom_hash: Option<u64>,
    pub(super) resources_hash: Option<u64>,
    pub(super) workspace_libs_hash: Option<u64>,
    pub(super) file_hashes: HashMap<String, u64>,
    pub(super) file_meta: HashMap<String, DiskSourceCacheEntry>,
}

pub(super) struct CompiledSnapshot {
    pub(super) summary: SnapshotSummary,
    pub(super) maven_cp: Option<Vec<PathBuf>>,
}

pub(super) enum BuildError {
    CompileFailed {
        diagnostics: Vec<CompileDiagnostic>,
        raw_stderr: String,
    },
    Infrastructure(String),
}

pub(super) fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    hash_bytes_into(&mut hash, bytes);
    hash
}

fn hash_bytes_into(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

pub(super) fn sanitize_workspace_libs(libs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::with_capacity(libs.len());
    for raw_path in libs {
        let raw_str = raw_path.to_string_lossy();
        if raw_str.is_empty()
            || raw_str.contains('\0')
            || raw_str.contains('\r')
            || raw_str.contains('\n')
        {
            continue;
        }
        let is_jar = raw_path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"));
        if !is_jar {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(raw_path) else {
            continue;
        };
        if !meta.is_file() || is_symlink_or_reparse(&meta) {
            continue;
        }
        let Ok(canonical) = fs::canonicalize(raw_path) else {
            continue;
        };
        let Ok(canon_meta) = fs::symlink_metadata(&canonical) else {
            continue;
        };
        if !canon_meta.is_file() || is_symlink_or_reparse(&canon_meta) {
            continue;
        }
        let safe = jvm_safe_path(&canonical);
        let safe_str = safe.to_string_lossy();
        if safe_str.contains('\0') || safe_str.contains('\r') || safe_str.contains('\n') {
            continue;
        }
        if !out.iter().any(|existing| same_file_path(existing, &safe)) {
            out.push(safe);
        }
    }
    out
}

pub(super) fn compute_workspace_libs_hash(libs: &[PathBuf]) -> Option<u64> {
    if libs.is_empty() {
        return None;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    hash_bytes_into(&mut hash, &(libs.len() as u64).to_le_bytes());
    for lib in libs {
        let safe = jvm_safe_path(lib);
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
            _ => {
                hash_bytes_into(&mut hash, &[0xff]);
            }
        }
    }
    Some(hash)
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

pub(super) fn source_cache_key(src: &SourceInput) -> String {
    match &src.path {
        Some(p) => p.to_string_lossy().into_owned(),
        None => format!("mem://{}", src.name),
    }
}

pub(super) fn compute_source_hashes(sources: &[SourceInput]) -> HashMap<String, u64> {
    let mut map = HashMap::with_capacity(sources.len());
    for src in sources {
        let hash = src
            .content_hash
            .unwrap_or_else(|| fnv1a_64(src.text.as_bytes()));
        map.insert(source_cache_key(src), hash);
    }
    map
}

pub(super) fn collect_source_disk_meta(
    sources: &[SourceInput],
) -> HashMap<String, DiskSourceCacheEntry> {
    let mut map = HashMap::new();
    for src in sources {
        if let (Some(path), Some(stamp), Some(content_hash)) =
            (&src.path, src.disk_stamp, src.content_hash)
        {
            map.insert(
                normalized_path_key(path),
                DiskSourceCacheEntry {
                    stamp,
                    content_hash,
                    package_name: src.package_name.clone(),
                    has_main: src.has_main.unwrap_or(false),
                },
            );
        }
    }
    map
}

pub(super) fn detect_resource_dirs(
    project_key: &ProjectKey,
    build_mode: &BuildMode,
) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_if_dir = |candidate: PathBuf| {
        if candidate.is_dir() {
            let safe = jvm_safe_path(&candidate);
            if !dirs.iter().any(|existing| same_file_path(existing, &safe)) {
                dirs.push(safe);
            }
        }
    };
    match build_mode {
        BuildMode::Maven {
            module_dir,
            target_source,
            ..
        } => {
            let is_test = target_source.as_deref().is_some_and(|p| {
                p.to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase()
                    .contains("/src/test/java/")
            });
            if is_test {
                push_if_dir(module_dir.join("src").join("test").join("resources"));
            }
            push_if_dir(module_dir.join("src").join("main").join("resources"));
        }
        BuildMode::BaseJavac { .. } => {
            if let ProjectKey::Directory(root) = project_key {
                push_if_dir(root.join("src").join("main").join("resources"));
            }
        }
    }
    dirs
}

pub(super) fn compute_resources_hash(
    project_key: &ProjectKey,
    build_mode: &BuildMode,
) -> Option<u64> {
    let dirs = detect_resource_dirs(project_key, build_mode);
    if dirs.is_empty() {
        return None;
    }

    const MAX_RESOURCE_DEPTH: usize = 12;
    const MAX_RESOURCE_FILES: usize = 10_000;

    fn collect_stamps(
        base: &Path,
        dir: &Path,
        depth: usize,
        out: &mut Vec<(String, u64, u64, u32)>,
    ) {
        if depth > MAX_RESOURCE_DEPTH || out.len() >= MAX_RESOURCE_FILES {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if out.len() >= MAX_RESOURCE_FILES {
                break;
            }
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_symlink_or_reparse(&meta) {
                continue;
            }
            if meta.is_dir() {
                collect_stamps(base, &path, depth + 1, out);
            } else if meta.is_file()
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

    let mut entries = Vec::new();
    for dir in &dirs {
        collect_stamps(dir, dir, 0, &mut entries);
    }
    if entries.is_empty() {
        return None;
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    hash_bytes_into(&mut hash, &(entries.len() as u64).to_le_bytes());
    for (rel, len, secs, nanos) in entries {
        hash_bytes_into(&mut hash, rel.as_bytes());
        hash_bytes_into(&mut hash, &[0]);
        hash_bytes_into(&mut hash, &len.to_le_bytes());
        hash_bytes_into(&mut hash, &secs.to_le_bytes());
        hash_bytes_into(&mut hash, &nanos.to_le_bytes());
    }
    Some(hash)
}

pub(super) fn compute_pom_hash(build_mode: &BuildMode) -> Option<u64> {
    match build_mode {
        BuildMode::Maven { module_dir, .. } => {
            let bytes = fs::read(module_dir.join("pom.xml")).ok()?;
            Some(fnv1a_64(&bytes))
        }
        BuildMode::BaseJavac { .. } => None,
    }
}

fn count_overlay_dirs(extra_classpath: &[PathBuf]) -> usize {
    extra_classpath.iter().filter(|p| p.is_dir()).count()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compile_project_snapshot(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    current_hashes: &HashMap<String, u64>,
    current_file_meta: &HashMap<String, DiskSourceCacheEntry>,
    current_pom_hash: Option<u64>,
    current_resources_hash: Option<u64>,
    workspace_libs: &[PathBuf],
    current_workspace_libs_hash: Option<u64>,
    prev_snapshot: Option<(&SnapshotSummary, &SnapshotCacheMeta)>,
    cached_maven_cp: Option<Vec<PathBuf>>,
    log: &dyn Fn(String),
) -> Result<CompiledSnapshot, BuildError> {
    match &plan.build_mode {
        BuildMode::Maven {
            workspace_root,
            module_dir,
            source_roots,
            target_source,
        } => {
            if let Some(incremental) = try_compile_maven_incremental_javac(
                jdk,
                plan,
                module_dir,
                source_roots,
                current_hashes,
                current_file_meta,
                current_pom_hash,
                current_resources_hash,
                workspace_libs,
                current_workspace_libs_hash,
                prev_snapshot,
                cached_maven_cp.as_deref(),
                log,
            ) {
                return Ok(incremental);
            }
            match probe_maven(workspace_root, module_dir) {
                Some(mvn_bin) => compile_maven_snapshot(
                    jdk,
                    plan,
                    &mvn_bin,
                    workspace_root,
                    module_dir,
                    current_hashes,
                    current_file_meta,
                    current_pom_hash,
                    current_resources_hash,
                    workspace_libs,
                    current_workspace_libs_hash,
                    cached_maven_cp,
                    log,
                ),
                None => {
                    if pom_declares_external_dependencies(&module_dir.join("pom.xml")) {
                        Err(BuildError::Infrastructure(
                            "Projeto Maven detectado (pom.xml com dependências), mas o executável Maven (mvn/mvnw) não foi encontrado no PATH ou MAVEN_HOME.".to_owned(),
                        ))
                    } else {
                        log(
                            "Maven (mvn) não encontrado no sistema; usando motor base (javac) como fallback…"
                                .to_owned(),
                        );
                        compile_base_javac_snapshot(
                            jdk,
                            plan,
                            source_roots,
                            target_source.as_deref(),
                            current_hashes,
                            current_file_meta,
                            current_pom_hash,
                            current_resources_hash,
                            workspace_libs,
                            current_workspace_libs_hash,
                            prev_snapshot,
                            log,
                        )
                    }
                }
            }
        }
        BuildMode::BaseJavac {
            source_roots,
            target_source,
        } => compile_base_javac_snapshot(
            jdk,
            plan,
            source_roots,
            target_source.as_deref(),
            current_hashes,
            current_file_meta,
            current_pom_hash,
            current_resources_hash,
            workspace_libs,
            current_workspace_libs_hash,
            prev_snapshot,
            log,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn try_compile_maven_incremental_javac(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    module_dir: &Path,
    source_roots: &[PathBuf],
    current_hashes: &HashMap<String, u64>,
    current_file_meta: &HashMap<String, DiskSourceCacheEntry>,
    current_pom_hash: Option<u64>,
    current_resources_hash: Option<u64>,
    workspace_libs: &[PathBuf],
    current_workspace_libs_hash: Option<u64>,
    prev_snapshot: Option<(&SnapshotSummary, &SnapshotCacheMeta)>,
    cached_maven_cp: Option<&[PathBuf]>,
    log: &dyn Fn(String),
) -> Option<CompiledSnapshot> {
    let (prev_snap, prev_meta) = prev_snapshot?;
    if prev_meta.pom_hash != current_pom_hash
        || prev_meta.resources_hash != current_resources_hash
        || prev_meta.workspace_libs_hash != current_workspace_libs_hash
        || !prev_snap.classes_dir.is_dir()
        || !prev_snap.extra_classpath.iter().all(|p| p.exists())
        || count_overlay_dirs(&prev_snap.extra_classpath) >= MAX_INCREMENTAL_OVERLAY_LAYERS
        || !prev_meta
            .file_hashes
            .keys()
            .all(|k| current_hashes.contains_key(k))
    {
        return None;
    }

    let needs_deps = pom_declares_external_dependencies(&module_dir.join("pom.xml"));
    let has_dep_jars = cached_maven_cp.is_some_and(|cp| !cp.is_empty())
        || prev_snap.extra_classpath.iter().any(|p| p.is_file());
    if needs_deps && !has_dep_jars {
        return None;
    }

    let build_root = prepare_build_root(&plan.project_key).ok()?;
    let seq = next_sequence();
    let staging_dir = build_root.join(format!("staging-{seq}"));
    let staging_classes = staging_dir.join("classes");
    if fs::create_dir_all(&staging_classes).is_err() {
        return None;
    }

    let Ok(staged_sources) = materialize_sources(&plan.project_key, &staging_dir, &plan.sources)
    else {
        let _ = fs::remove_dir_all(&staging_dir);
        return None;
    };

    let changed_sources: Vec<StagedSource<'_>> = plan
        .sources
        .iter()
        .zip(staged_sources.iter())
        .filter(|(src_input, _)| {
            let key = source_cache_key(src_input);
            match (prev_meta.file_hashes.get(&key), current_hashes.get(&key)) {
                (Some(old_h), Some(new_h)) => old_h != new_h,
                _ => true,
            }
        })
        .map(|(_, staged)| staged.clone())
        .collect();

    if changed_sources.is_empty() || changed_sources.len() > MAX_MAVEN_INCREMENTAL_JAVAC_FILES {
        let _ = fs::remove_dir_all(&staging_dir);
        return None;
    }

    let mut effective_sourcepath: Vec<PathBuf> = Vec::new();
    let materialized_src = staging_dir.join("src");
    if materialized_src.is_dir() {
        effective_sourcepath.push(jvm_safe_path(&materialized_src));
    }
    for root in source_roots {
        if root.is_dir() {
            let safe = jvm_safe_path(root);
            if !effective_sourcepath
                .iter()
                .any(|existing| same_file_path(existing, &safe))
            {
                effective_sourcepath.push(safe);
            }
        }
    }

    let mut overlay_extra_cp = merge_classpath_entries(
        std::slice::from_ref(&prev_snap.classes_dir),
        &prev_snap.extra_classpath,
    );
    if let Some(deps) = cached_maven_cp {
        overlay_extra_cp = merge_classpath_entries(&overlay_extra_cp, deps);
    }
    overlay_extra_cp = merge_classpath_entries(&overlay_extra_cp, workspace_libs);

    let compile_cp =
        merge_classpath_entries(std::slice::from_ref(&staging_classes), &overlay_extra_cp);

    if run_javac_compile(
        jdk,
        &staging_dir,
        &staging_classes,
        &compile_cp,
        &effective_sourcepath,
        &changed_sources,
    )
    .is_err()
    {
        let _ = fs::remove_dir_all(&staging_dir);
        return None;
    }

    let Ok(main_class) =
        resolve_main_class_from_inputs(&plan.sources, plan.main_source_hint.as_deref())
    else {
        let _ = fs::remove_dir_all(&staging_dir);
        return None;
    };

    log(format!(
        "Compilação incremental Maven (javac): {} de {} arquivo(s) recompilado(s) sem invocar mvn (overlay sem cópia).",
        changed_sources.len(),
        staged_sources.len()
    ));

    let cache_meta = SnapshotCacheMeta {
        jdk_home: jdk.home.clone(),
        pom_hash: current_pom_hash,
        resources_hash: current_resources_hash,
        workspace_libs_hash: current_workspace_libs_hash,
        file_hashes: current_hashes.clone(),
        file_meta: current_file_meta.clone(),
    };
    let summary = promote_staging_snapshot(
        &build_root,
        &staging_dir,
        &plan.project_key,
        &plan.display_name,
        main_class,
        overlay_extra_cp,
        Some(&cache_meta),
    )
    .ok()?;
    Some(CompiledSnapshot {
        summary,
        maven_cp: cached_maven_cp.map(|cp| cp.to_vec()),
    })
}

#[allow(clippy::too_many_arguments)]
fn compile_base_javac_snapshot(
    jdk: &JdkInfo,
    plan: &RunTargetPlan,
    source_roots: &[PathBuf],
    target_source: Option<&Path>,
    current_hashes: &HashMap<String, u64>,
    current_file_meta: &HashMap<String, DiskSourceCacheEntry>,
    current_pom_hash: Option<u64>,
    current_resources_hash: Option<u64>,
    workspace_libs: &[PathBuf],
    current_workspace_libs_hash: Option<u64>,
    prev_snapshot: Option<(&SnapshotSummary, &SnapshotCacheMeta)>,
    log: &dyn Fn(String),
) -> Result<CompiledSnapshot, BuildError> {
    let build_root = prepare_build_root(&plan.project_key).map_err(BuildError::Infrastructure)?;
    let seq = next_sequence();
    let staging_dir = build_root.join(format!("staging-{seq}"));
    let staging_classes = staging_dir.join("classes");
    fs::create_dir_all(&staging_classes).map_err(|error| {
        BuildError::Infrastructure(format!(
            "Não foi possível criar diretório de staging {}: {error}.",
            staging_classes.display()
        ))
    })?;

    let staged_sources = materialize_sources(&plan.project_key, &staging_dir, &plan.sources)
        .map_err(BuildError::Infrastructure)?;

    let mut effective_sourcepath: Vec<PathBuf> = Vec::new();
    let materialized_src = staging_dir.join("src");
    if materialized_src.is_dir() {
        effective_sourcepath.push(jvm_safe_path(&materialized_src));
    }
    for root in source_roots {
        if root.is_dir() {
            let safe = jvm_safe_path(root);
            if !effective_sourcepath
                .iter()
                .any(|existing| same_file_path(existing, &safe))
            {
                effective_sourcepath.push(safe);
            }
        }
    }

    let resource_dirs = detect_resource_dirs(&plan.project_key, &plan.build_mode);
    let base_extra_cp = merge_classpath_entries(workspace_libs, &resource_dirs);

    // Compilação incremental por overlay sem cópia: se nenhum arquivo foi removido e apenas parte
    // dos fontes mudou, compila só os alterados em staging_classes e reaproveita o snapshot anterior no classpath.
    let mut compiled_incrementally = false;
    let mut final_extra_classpath = base_extra_cp.clone();
    if let Some((prev_snap, prev_meta)) = prev_snapshot
        && prev_meta.workspace_libs_hash == current_workspace_libs_hash
        && prev_meta.resources_hash == current_resources_hash
        && prev_snap.classes_dir.is_dir()
        && prev_snap.extra_classpath.iter().all(|p| p.exists())
        && count_overlay_dirs(&prev_snap.extra_classpath) < MAX_INCREMENTAL_OVERLAY_LAYERS
        && prev_meta
            .file_hashes
            .keys()
            .all(|k| current_hashes.contains_key(k))
    {
        let changed_sources: Vec<StagedSource<'_>> = plan
            .sources
            .iter()
            .zip(staged_sources.iter())
            .filter(|(src_input, _)| {
                let key = source_cache_key(src_input);
                match (prev_meta.file_hashes.get(&key), current_hashes.get(&key)) {
                    (Some(old_h), Some(new_h)) => old_h != new_h,
                    _ => true,
                }
            })
            .map(|(_, staged)| staged.clone())
            .collect();

        if !changed_sources.is_empty() && changed_sources.len() < staged_sources.len() {
            let mut overlay_extra_cp = merge_classpath_entries(
                std::slice::from_ref(&prev_snap.classes_dir),
                &prev_snap.extra_classpath,
            );
            overlay_extra_cp = merge_classpath_entries(&overlay_extra_cp, &base_extra_cp);
            let incremental_cp =
                merge_classpath_entries(std::slice::from_ref(&staging_classes), &overlay_extra_cp);
            if run_javac_compile(
                jdk,
                &staging_dir,
                &staging_classes,
                &incremental_cp,
                &effective_sourcepath,
                &changed_sources,
            )
            .is_ok()
            {
                compiled_incrementally = true;
                final_extra_classpath = overlay_extra_cp;
                log(format!(
                    "Compilação incremental: {} de {} arquivo(s) recompilado(s) (overlay sem cópia).",
                    changed_sources.len(),
                    staged_sources.len()
                ));
            } else {
                // Limpa staging_classes para tentar compilação limpa completa.
                let _ = fs::remove_dir_all(&staging_classes);
                let _ = fs::create_dir_all(&staging_classes);
            }
        }
    }

    if !compiled_incrementally {
        let first_attempt = run_javac_compile(
            jdk,
            &staging_dir,
            &staging_classes,
            &base_extra_cp,
            &effective_sourcepath,
            &staged_sources,
        );

        if let Err(first_err) = first_attempt {
            // Fallback focado: se o projeto tem múltiplos arquivos e algum arquivo não referenciado
            // quebrou a compilação, tenta compilar apenas a classe alvo com -sourcepath.
            let target_staged = find_target_staged_source(
                &staged_sources,
                target_source,
                plan.main_source_hint.as_deref(),
            );
            if staged_sources.len() > 1
                && let Some(target_src) = target_staged
                && !effective_sourcepath.is_empty()
            {
                let _ = fs::remove_dir_all(&staging_classes);
                let _ = fs::create_dir_all(&staging_classes);
                let focused_sources = vec![target_src.clone()];
                if run_javac_compile(
                    jdk,
                    &staging_dir,
                    &staging_classes,
                    &base_extra_cp,
                    &effective_sourcepath,
                    &focused_sources,
                )
                .is_ok()
                {
                    log(format!(
                        "Compilação focada em '{}' concluída via -sourcepath (outros arquivos não referenciados foram ignorados).",
                        target_src.source.name
                    ));
                } else {
                    let _ = fs::remove_dir_all(&staging_dir);
                    return Err(first_err);
                }
            } else {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(first_err);
            }
        }
    }

    let main_class =
        match resolve_main_class_from_inputs(&plan.sources, plan.main_source_hint.as_deref()) {
            Ok(main_class) => main_class,
            Err(reason) => {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(BuildError::Infrastructure(reason));
            }
        };

    let cache_meta = SnapshotCacheMeta {
        jdk_home: jdk.home.clone(),
        pom_hash: current_pom_hash,
        resources_hash: current_resources_hash,
        workspace_libs_hash: current_workspace_libs_hash,
        file_hashes: current_hashes.clone(),
        file_meta: current_file_meta.clone(),
    };
    let summary = promote_staging_snapshot(
        &build_root,
        &staging_dir,
        &plan.project_key,
        &plan.display_name,
        main_class,
        final_extra_classpath,
        Some(&cache_meta),
    )?;
    Ok(CompiledSnapshot {
        summary,
        maven_cp: None,
    })
}

fn find_target_staged_source<'a>(
    staged_sources: &'a [StagedSource<'a>],
    target_source: Option<&Path>,
    main_source_hint: Option<&str>,
) -> Option<&'a StagedSource<'a>> {
    if let Some(target_path) = target_source
        && let Some(found) = staged_sources
            .iter()
            .find(|s| same_file_path(&s.file_path, target_path))
    {
        return Some(found);
    }
    if let Some(hint) = main_source_hint
        && let Some(found) = staged_sources
            .iter()
            .find(|s| s.source.name.eq_ignore_ascii_case(hint))
    {
        return Some(found);
    }
    None
}

fn run_javac_compile(
    jdk: &JdkInfo,
    staging_dir: &Path,
    staging_classes: &Path,
    classpath: &[PathBuf],
    sourcepath: &[PathBuf],
    sources: &[StagedSource<'_>],
) -> Result<(), BuildError> {
    let argfile_path = staging_dir.join("javac.args");
    write_javac_argfile(
        &argfile_path,
        staging_classes,
        classpath,
        sourcepath,
        sources,
    )
    .map_err(BuildError::Infrastructure)?;

    let mut cmd = Command::new(&jdk.javac_bin);
    configure_child_command(&mut cmd);
    let argfile_arg = format!("@{}", jvm_safe_path(&argfile_path).display());
    cmd.args([
        "-J-Dfile.encoding=UTF-8",
        "-J-Dstdout.encoding=UTF-8",
        "-J-Dstderr.encoding=UTF-8",
        "-encoding",
        "UTF-8",
        "-Xlint:none",
        &argfile_arg,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let output = cmd.output().map_err(|error| {
        BuildError::Infrastructure(format!(
            "Falha ao iniciar javac em {}: {error}.",
            jdk.javac_bin.display()
        ))
    })?;

    if !output.status.success() {
        let raw_stderr = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let diagnostics = parse_javac_diagnostics(&raw_stderr);
        return Err(BuildError::CompileFailed {
            diagnostics,
            raw_stderr,
        });
    }
    Ok(())
}

fn materialize_sources<'a>(
    project_key: &ProjectKey,
    staging_dir: &Path,
    sources: &'a [SourceInput],
) -> Result<Vec<StagedSource<'a>>, String> {
    let mut out = Vec::with_capacity(sources.len());
    let materialized_root = staging_dir.join("src");

    for src in sources {
        if !src.name.to_ascii_lowercase().ends_with(".java") {
            continue;
        }
        let file_path = match (&src.path, project_key) {
            (Some(disk_path), ProjectKey::Directory(_)) if src.from_disk => {
                jvm_safe_path(disk_path)
            }
            (Some(disk_path), ProjectKey::Directory(_)) if disk_path.is_file() => {
                let disk_text = fs::read_to_string(disk_path).ok();
                if disk_text.as_deref() == Some(src.text.as_str()) {
                    jvm_safe_path(disk_path)
                } else {
                    write_staged_source(&materialized_root, &src.name, &src.text)?
                }
            }
            _ => write_staged_source(&materialized_root, &src.name, &src.text)?,
        };
        out.push(StagedSource {
            file_path,
            source: src,
        });
    }
    if out.is_empty() {
        return Err("Nenhum código-fonte .java disponível para compilação.".to_owned());
    }
    Ok(out)
}

fn write_staged_source(root: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let safe_name = Path::new(name)
        .file_name()
        .ok_or_else(|| format!("Nome de arquivo Java inválido: {name}."))?;
    let mut target_dir = root.to_path_buf();
    if let Some(pkg) = parse_package_name(text) {
        for segment in pkg.split('.') {
            if is_valid_java_identifier(segment) {
                target_dir.push(segment);
            }
        }
    }
    fs::create_dir_all(&target_dir).map_err(|error| {
        format!(
            "Não foi possível criar pasta de fontes em {}: {error}.",
            target_dir.display()
        )
    })?;
    let destination = target_dir.join(safe_name);
    fs::write(&destination, text.as_bytes()).map_err(|error| {
        format!(
            "Não foi possível materializar o arquivo {}: {error}.",
            destination.display()
        )
    })?;
    Ok(jvm_safe_path(&destination))
}

fn write_javac_argfile(
    argfile_path: &Path,
    classes_dir: &Path,
    classpath: &[PathBuf],
    sourcepath: &[PathBuf],
    sources: &[StagedSource<'_>],
) -> Result<(), String> {
    let mut content = String::new();
    content.push_str("-d ");
    content.push_str(&quote_argfile_path(&jvm_safe_path(classes_dir))?);
    content.push('\n');
    if !classpath.is_empty() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let joined: String = classpath
            .iter()
            .map(|p| jvm_safe_path(p).to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(sep);
        content.push_str("-cp ");
        content.push_str(&quote_argfile_path(Path::new(&joined))?);
        content.push('\n');
    }
    if !sourcepath.is_empty() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let joined: String = sourcepath
            .iter()
            .map(|p| jvm_safe_path(p).to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(sep);
        content.push_str("-sourcepath ");
        content.push_str(&quote_argfile_path(Path::new(&joined))?);
        content.push('\n');
    }
    for src in sources {
        content.push_str(&quote_argfile_path(&src.file_path)?);
        content.push('\n');
    }
    let mut file = File::create(argfile_path).map_err(|error| {
        format!(
            "Não foi possível criar argfile {}: {error}.",
            argfile_path.display()
        )
    })?;
    file.write_all(content.as_bytes()).map_err(|error| {
        format!(
            "Não foi possível gravar argfile {}: {error}.",
            argfile_path.display()
        )
    })
}

pub(super) fn quote_argfile_path(path: &Path) -> Result<String, String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(format!(
            "O caminho contém caracteres de controle inválidos para o compilador: {}.",
            path.display()
        ));
    }
    let mut escaped = String::with_capacity(raw.len() + 8);
    escaped.push('"');
    for ch in raw.chars() {
        if ch == '\\' || ch == '"' {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('"');
    Ok(escaped)
}

use super::build::{BuildError, SnapshotCacheMeta, fnv1a_64};
use super::java_source::{parse_package_name, resolve_main_class};
use super::jdk::jvm_safe_path;
use super::maven::{
    pom_declares_external_dependencies, probe_maven, resolve_maven_runtime_classpath,
};
use super::next_sequence;
use super::types::{BuildMode, JdkInfo, ProjectKey, RunTargetPlan, SnapshotSummary, SourceInput};
use super::workspace::{
    copy_compiled_dir_contents, copy_dir_contents, is_symlink_or_reparse, prepare_build_root,
    promote_staging_snapshot,
};
use crate::documents::same_file_path;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const ECLIPSE_ERROR_MARKER: &[u8] = b"Unresolved compilation problem";

#[derive(Clone, Debug)]
pub(super) struct PersistedSnapshotMeta {
    pub(super) build_number: u64,
    pub(super) main_class: String,
    pub(super) jdk_home: PathBuf,
    pub(super) pom_hash: Option<u64>,
    pub(super) extra_classpath: Vec<PathBuf>,
    pub(super) file_hashes: HashMap<String, u64>,
}

pub(super) struct ReusedSnapshot {
    pub(super) summary: SnapshotSummary,
    pub(super) cache_meta: SnapshotCacheMeta,
    pub(super) message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IdeBuildOrigin {
    Maven,
    Gradle,
    IntelliJ,
    EclipseVsCode,
    NetBeans,
    Javac,
}

impl IdeBuildOrigin {
    fn label(self) -> &'static str {
        match self {
            Self::Maven => "Maven",
            Self::Gradle => "Gradle",
            Self::IntelliJ => "IntelliJ IDEA",
            Self::EclipseVsCode => "Eclipse / VS Code",
            Self::NetBeans => "NetBeans",
            Self::Javac => "javac",
        }
    }
}

struct ExternalBuildCandidate {
    origin: IdeBuildOrigin,
    classes_dir: PathBuf,
    extra_classpath: Vec<PathBuf>,
    main_class_mtime: SystemTime,
    class_files_only: bool,
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_hex_string(s: &str) -> Option<String> {
    String::from_utf8(decode_hex(s)?).ok()
}

pub(super) fn write_snapshot_meta(
    snap_dir: &Path,
    meta: &PersistedSnapshotMeta,
) -> Result<(), String> {
    let mut content = String::new();
    content.push_str("version=1\n");
    content.push_str(&format!("build_number={}\n", meta.build_number));
    content.push_str(&format!(
        "main_class_hex={}\n",
        encode_hex(meta.main_class.as_bytes())
    ));
    content.push_str(&format!(
        "jdk_home_hex={}\n",
        encode_hex(meta.jdk_home.to_string_lossy().as_bytes())
    ));
    if let Some(pom_h) = meta.pom_hash {
        content.push_str(&format!("pom_hash={pom_h:016x}\n"));
    }
    for cp in &meta.extra_classpath {
        content.push_str(&format!(
            "extra_cp_hex={}\n",
            encode_hex(cp.to_string_lossy().as_bytes())
        ));
    }
    let mut entries: Vec<(&String, &u64)> = meta.file_hashes.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    for (key, hash) in entries {
        content.push_str(&format!(
            "file={hash:016x}:{}\n",
            encode_hex(key.as_bytes())
        ));
    }
    let meta_path = snap_dir.join("snapshot.meta");
    fs::write(&meta_path, content.as_bytes()).map_err(|error| {
        format!(
            "Não foi possível gravar metadados do snapshot {}: {error}.",
            meta_path.display()
        )
    })
}

pub(super) fn read_snapshot_meta(snap_dir: &Path) -> Option<PersistedSnapshotMeta> {
    let meta_path = snap_dir.join("snapshot.meta");
    let raw = fs::read_to_string(&meta_path).ok()?;
    let mut version: Option<u32> = None;
    let mut build_number: Option<u64> = None;
    let mut main_class: Option<String> = None;
    let mut jdk_home: Option<PathBuf> = None;
    let mut pom_hash: Option<u64> = None;
    let mut extra_classpath = Vec::new();
    let mut file_hashes = HashMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        match key {
            "version" => version = val.parse::<u32>().ok(),
            "build_number" => build_number = val.parse::<u64>().ok(),
            "main_class_hex" => main_class = decode_hex_string(val),
            "main_class" => main_class = Some(val.to_owned()),
            "jdk_home_hex" => jdk_home = decode_hex_string(val).map(PathBuf::from),
            "pom_hash" => pom_hash = u64::from_str_radix(val, 16).ok(),
            "extra_cp_hex" => {
                if let Some(cp) = decode_hex_string(val) {
                    extra_classpath.push(PathBuf::from(cp));
                }
            }
            "file" => {
                if let Some((hash_hex, path_hex)) = val.split_once(':')
                    && let Ok(hash) = u64::from_str_radix(hash_hex, 16)
                    && let Some(path_key) = decode_hex_string(path_hex)
                {
                    file_hashes.insert(path_key, hash);
                }
            }
            _ => {}
        }
    }

    if version != Some(1) {
        return None;
    }
    Some(PersistedSnapshotMeta {
        build_number: build_number?,
        main_class: main_class?,
        jdk_home: jdk_home?,
        pom_hash,
        extra_classpath,
        file_hashes,
    })
}

pub(super) fn parse_snapshot_dir_number(name: &str) -> Option<u64> {
    let lower = name.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("snap-")
        .or_else(|| lower.strip_prefix("snap_"))
        .or_else(|| lower.strip_prefix("snapshot-"))
        .or_else(|| lower.strip_prefix("snapshot_"))
        .or_else(|| lower.strip_prefix("snapshot "))
        .or_else(|| lower.strip_prefix("snapshot"))?;
    let trimmed = rest.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok()
}

pub(super) fn max_existing_snapshot_numbers(snapshots_dir: &Path) -> (u64, u64) {
    let Ok(entries) = fs::read_dir(snapshots_dir) else {
        return (0, 0);
    };
    let mut max_dir_num = 0u64;
    let mut max_build_num = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        if let Some(num) = parse_snapshot_dir_number(&name.to_string_lossy()) {
            max_dir_num = max_dir_num.max(num);
            max_build_num = max_build_num.max(num);
        }
        if let Some(meta) = read_snapshot_meta(&path) {
            max_build_num = max_build_num.max(meta.build_number);
        }
    }
    (max_dir_num, max_build_num)
}

pub(super) fn jdk_max_class_major(jdk: &JdkInfo) -> Option<u16> {
    let raw = jdk.version.trim();
    let mut digits_buf = String::new();
    let mut nums = Vec::new();
    for ch in raw.chars() {
        if ch.is_ascii_digit() {
            digits_buf.push(ch);
        } else if !digits_buf.is_empty() {
            if let Ok(v) = digits_buf.parse::<u16>() {
                nums.push(v);
            }
            digits_buf.clear();
        }
    }
    if !digits_buf.is_empty()
        && let Ok(v) = digits_buf.parse::<u16>()
    {
        nums.push(v);
    }
    let feature = match nums.as_slice() {
        [1, minor, ..] if *minor >= 5 => *minor,
        [major, ..] if *major >= 5 => *major,
        _ => return None,
    };
    Some(44u16.saturating_add(feature))
}

pub(super) fn validate_class_file(path: &Path, max_major_version: Option<u16>) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    if bytes.len() < 10 {
        return false;
    }
    if bytes[0..4] != [0xCA, 0xFE, 0xBA, 0xBE] {
        return false;
    }
    let major = u16::from_be_bytes([bytes[6], bytes[7]]);
    if major < 45 {
        return false;
    }
    if let Some(max_major) = max_major_version
        && major > max_major
    {
        return false;
    }
    !bytes
        .windows(ECLIPSE_ERROR_MARKER.len())
        .any(|w| w == ECLIPSE_ERROR_MARKER)
}

pub(super) fn main_class_to_rel_path(main_class: &str) -> PathBuf {
    let mut rel = PathBuf::new();
    for seg in main_class.split('.') {
        if !seg.is_empty() {
            rel.push(seg);
        }
    }
    rel.set_extension("class");
    rel
}

fn expected_class_rel_path(src: &SourceInput) -> Option<PathBuf> {
    if !src.name.to_ascii_lowercase().ends_with(".java") {
        return None;
    }
    let stem = Path::new(&src.name).file_stem()?.to_str()?;
    let mut rel = PathBuf::new();
    if let Some(pkg) = parse_package_name(&src.text) {
        for seg in pkg.split('.') {
            rel.push(seg);
        }
    }
    rel.push(format!("{stem}.class"));
    Some(rel)
}

fn normalize_cache_key(key: &str) -> String {
    #[cfg(windows)]
    {
        key.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        key.to_owned()
    }
}

pub(super) fn source_hashes_match(a: &HashMap<String, u64>, b: &HashMap<String, u64>) -> bool {
    if a.len() != b.len() {
        return false;
    }
    if a == b {
        return true;
    }
    let norm_a: HashMap<String, u64> = a
        .iter()
        .map(|(k, &v)| (normalize_cache_key(k), v))
        .collect();
    let norm_b: HashMap<String, u64> = b
        .iter()
        .map(|(k, &v)| (normalize_cache_key(k), v))
        .collect();
    norm_a == norm_b
}

fn all_sources_match_disk(sources: &[SourceInput]) -> bool {
    if sources.is_empty() {
        return false;
    }
    for src in sources {
        let Some(disk_path) = &src.path else {
            return false;
        };
        if !disk_path.is_file() {
            return false;
        }
        if !src.from_disk {
            let Ok(disk_text) = fs::read_to_string(disk_path) else {
                return false;
            };
            if disk_text != src.text {
                return false;
            }
        }
    }
    true
}

fn is_classes_dir_fresh_for_sources(
    classes_dir: &Path,
    build_mode: &BuildMode,
    sources: &[SourceInput],
    main_class: &str,
    max_major: Option<u16>,
) -> Option<SystemTime> {
    if !classes_dir.is_dir() || !all_sources_match_disk(sources) {
        return None;
    }
    let main_class_file = classes_dir.join(main_class_to_rel_path(main_class));
    if !validate_class_file(&main_class_file, max_major) {
        return None;
    }
    let main_class_mtime = fs::metadata(&main_class_file).ok()?.modified().ok()?;

    if let BuildMode::Maven { module_dir, .. } = build_mode {
        let pom = module_dir.join("pom.xml");
        if pom.is_file()
            && let Ok(pom_meta) = fs::metadata(&pom)
            && let Ok(pom_mtime) = pom_meta.modified()
            && pom_mtime > main_class_mtime
        {
            return None;
        }
    }

    for src in sources {
        if !src.name.to_ascii_lowercase().ends_with(".java") {
            continue;
        }
        let src_path = src.path.as_deref()?;
        let src_mtime = fs::metadata(src_path).ok()?.modified().ok()?;
        if let Some(rel_class) = expected_class_rel_path(src) {
            let class_path = classes_dir.join(rel_class);
            if class_path.is_file() {
                if !validate_class_file(&class_path, max_major) {
                    return None;
                }
                let class_mtime = fs::metadata(&class_path).ok()?.modified().ok()?;
                if src_mtime > class_mtime {
                    return None;
                }
                continue;
            }
        }
        if src_mtime > main_class_mtime {
            return None;
        }
    }

    Some(main_class_mtime)
}

fn legacy_javac_args_sources_still_exist(snap_dir: &Path) -> bool {
    let args_path = snap_dir.join("javac.args");
    let Ok(content) = fs::read_to_string(&args_path) else {
        return true;
    };
    let snap_src_prefix = jvm_safe_path(&snap_dir.join("src"));
    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('"') || !trimmed.ends_with('"') || trimmed.len() < 2 {
            continue;
        }
        let inner = &trimmed[1..trimmed.len() - 1];
        let unescaped = inner.replace(r"\\", r"\").replace(r#"\""#, "\"");
        if unescaped.to_ascii_lowercase().ends_with(".java") {
            let p = PathBuf::from(&unescaped);
            if !p.starts_with(&snap_src_prefix) && !p.is_file() {
                return false;
            }
        }
    }
    true
}

fn list_disk_snapshot_dirs(project_root: &Path) -> Vec<(u64, PathBuf)> {
    let snapshots_dir = project_root
        .join(".black-hole")
        .join("build")
        .join("snapshots");
    let Ok(entries) = fs::read_dir(&snapshots_dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(u64, SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.to_ascii_lowercase().starts_with("staging") {
            continue;
        }
        let num = parse_snapshot_dir_number(&name_str).unwrap_or(0);
        let mtime = fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        dirs.push((num, mtime, jvm_safe_path(&path)));
    }
    dirs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    dirs.into_iter().map(|(num, _, path)| (num, path)).collect()
}

fn snapshot_classes_dir(snap_dir: &Path) -> Option<PathBuf> {
    let classes = snap_dir.join("classes");
    if classes.is_dir() {
        return Some(jvm_safe_path(&classes));
    }
    if dir_contains_any_class_file(snap_dir, 0) {
        return Some(jvm_safe_path(snap_dir));
    }
    None
}

fn dir_contains_any_class_file(dir: &Path, depth: usize) -> bool {
    if depth > 6 {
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
        if meta.is_dir() && dir_contains_any_class_file(&path, depth + 1) {
            return true;
        }
    }
    false
}

fn resolve_maven_cp_cached(
    project_key: &ProjectKey,
    workspace_root: &Path,
    module_dir: &Path,
    pom_hash: Option<u64>,
    jdk: &JdkInfo,
    cached_maven_cp: Option<&[PathBuf]>,
    log: &dyn Fn(String),
) -> Result<Vec<PathBuf>, ()> {
    if !pom_declares_external_dependencies(&module_dir.join("pom.xml")) {
        return Ok(Vec::new());
    }
    if let Some(cached) = cached_maven_cp
        && cached.iter().all(|p| p.exists())
    {
        return Ok(cached.to_vec());
    }

    let cp_cache_file = pom_hash.and_then(|h| {
        let build_root = prepare_build_root(project_key).ok()?;
        Some(build_root.join(format!("maven-cp-{h:016x}.txt")))
    });
    if let Some(cache_file) = &cp_cache_file
        && cache_file.is_file()
        && let Ok(raw) = fs::read_to_string(cache_file)
    {
        let entries: Vec<PathBuf> = raw
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
        if entries.iter().all(|p| p.exists()) {
            return Ok(entries);
        }
    }

    if let Some(mvn_bin) = probe_maven(workspace_root, module_dir) {
        let is_submodule = !same_file_path(workspace_root, module_dir);
        let module_rel = if is_submodule {
            module_dir
                .strip_prefix(workspace_root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        } else {
            None
        };
        let run_dir = if module_rel.is_some() {
            workspace_root
        } else {
            module_dir
        };
        let temp_cp = std::env::temp_dir().join(format!(
            "black-hole-maven-cp-{}-{}.tmp",
            std::process::id(),
            next_sequence()
        ));
        log("Resolvendo classpath das dependências Maven para reutilizar compilação…".to_owned());
        let resolved = resolve_maven_runtime_classpath(
            &mvn_bin,
            jdk,
            run_dir,
            module_rel.as_deref(),
            &temp_cp,
        );
        let _ = fs::remove_file(&temp_cp);
        if let Some(deps) = resolved {
            if let Some(cache_file) = &cp_cache_file {
                let text = deps
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("\n");
                let _ = fs::write(cache_file, text.as_bytes());
            }
            return Ok(deps);
        }
    }

    let mut fallback_jars = Vec::new();
    for dir in [
        module_dir.join("target").join("dependency"),
        module_dir.join("target").join("lib"),
        module_dir.join("lib"),
        module_dir.join("libs"),
    ] {
        collect_jars_in_dir(&dir, &mut fallback_jars);
    }
    if !fallback_jars.is_empty() {
        return Ok(fallback_jars);
    }

    Err(())
}

pub(super) fn resolve_maven_cp_for_snapshot_run(
    snapshot: &SnapshotSummary,
    jdk: &JdkInfo,
    log: &dyn Fn(String),
) -> Option<Vec<PathBuf>> {
    let ProjectKey::Directory(root) = &snapshot.project_key else {
        return None;
    };
    let module_dir = snapshot
        .classes_dir
        .parent()
        .and_then(|p| p.parent())
        .filter(|dir| dir.starts_with(root) && dir.join("pom.xml").is_file())
        .unwrap_or(root.as_path());
    let pom = module_dir.join("pom.xml");
    if !pom.is_file() || !pom_declares_external_dependencies(&pom) {
        return None;
    }
    let pom_hash = fs::read(&pom).ok().map(|b| fnv1a_64(&b));
    resolve_maven_cp_cached(
        &snapshot.project_key,
        root,
        module_dir,
        pom_hash,
        jdk,
        None,
        log,
    )
    .ok()
}

pub(super) fn find_reusable_black_hole_snapshot(
    plan: &RunTargetPlan,
    jdk: &JdkInfo,
    current_hashes: &HashMap<String, u64>,
    current_pom_hash: Option<u64>,
    cached_maven_cp: Option<&[PathBuf]>,
    log: &dyn Fn(String),
) -> Option<ReusedSnapshot> {
    let ProjectKey::Directory(project_root) = &plan.project_key else {
        return None;
    };
    let resolved_main = resolve_main_class(
        plan.sources
            .iter()
            .map(|s| (s.name.as_str(), s.text.as_str())),
        plan.main_source_hint.as_deref(),
    )
    .ok()?;
    let max_major = jdk_max_class_major(jdk);

    for (dir_num, snap_dir) in list_disk_snapshot_dirs(project_root) {
        let Some(classes_dir) = snapshot_classes_dir(&snap_dir) else {
            continue;
        };
        let main_class_file = classes_dir.join(main_class_to_rel_path(&resolved_main));
        if !validate_class_file(&main_class_file, max_major) {
            continue;
        }

        if let Some(meta) = read_snapshot_meta(&snap_dir) {
            if meta.pom_hash != current_pom_hash {
                continue;
            }
            if !source_hashes_match(&meta.file_hashes, current_hashes) {
                continue;
            }
            if !meta.extra_classpath.iter().all(|p| p.exists()) {
                continue;
            }
            let summary = SnapshotSummary {
                id: next_sequence(),
                build_number: meta.build_number,
                project_key: plan.project_key.clone(),
                project_name: plan.display_name.clone(),
                main_class: resolved_main,
                classes_dir,
                extra_classpath: meta.extra_classpath,
            };
            let cache_meta = SnapshotCacheMeta {
                jdk_home: meta.jdk_home,
                pom_hash: current_pom_hash,
                file_hashes: current_hashes.clone(),
            };
            return Some(ReusedSnapshot {
                message: format!(
                    "Snapshot anterior da Black Hole encontrado (Build #{}): nenhuma alteração detectada — executando sem recompilar.",
                    summary.build_number
                ),
                summary,
                cache_meta,
            });
        }

        // Snapshot legado (versão mais antiga da Black Hole sem snapshot.meta)
        if !legacy_javac_args_sources_still_exist(&snap_dir) {
            continue;
        }
        if is_classes_dir_fresh_for_sources(
            &classes_dir,
            &plan.build_mode,
            &plan.sources,
            &resolved_main,
            max_major,
        )
        .is_none()
        {
            continue;
        }

        let extra_classpath = match &plan.build_mode {
            BuildMode::Maven {
                workspace_root,
                module_dir,
                ..
            } => {
                let Ok(deps) = resolve_maven_cp_cached(
                    &plan.project_key,
                    workspace_root,
                    module_dir,
                    current_pom_hash,
                    jdk,
                    cached_maven_cp,
                    log,
                ) else {
                    continue;
                };
                deps
            }
            BuildMode::BaseJavac { .. } => collect_project_local_jars(project_root, None),
        };

        let build_number = if dir_num > 0 { dir_num } else { 1 };
        let summary = SnapshotSummary {
            id: next_sequence(),
            build_number,
            project_key: plan.project_key.clone(),
            project_name: plan.display_name.clone(),
            main_class: resolved_main,
            classes_dir,
            extra_classpath,
        };
        let cache_meta = SnapshotCacheMeta {
            jdk_home: jdk.home.clone(),
            pom_hash: current_pom_hash,
            file_hashes: current_hashes.clone(),
        };
        return Some(ReusedSnapshot {
            message: format!(
                "Snapshot anterior da Black Hole encontrado (Build #{}, formato legado): nenhuma alteração detectada — executando sem recompilar.",
                summary.build_number
            ),
            summary,
            cache_meta,
        });
    }

    None
}

pub(super) fn load_latest_snapshot_for_incremental(
    project_key: &ProjectKey,
    display_name: &str,
    jdk: &JdkInfo,
) -> Option<(SnapshotSummary, SnapshotCacheMeta)> {
    let ProjectKey::Directory(project_root) = project_key else {
        return None;
    };
    let max_major = jdk_max_class_major(jdk);
    for (dir_num, snap_dir) in list_disk_snapshot_dirs(project_root) {
        let Some(classes_dir) = snapshot_classes_dir(&snap_dir) else {
            continue;
        };
        if let Some(meta) = read_snapshot_meta(&snap_dir) {
            if !meta.extra_classpath.iter().all(|p| p.exists()) {
                continue;
            }
            let summary = SnapshotSummary {
                id: next_sequence(),
                build_number: meta.build_number,
                project_key: project_key.clone(),
                project_name: display_name.to_owned(),
                main_class: meta.main_class,
                classes_dir,
                extra_classpath: meta.extra_classpath,
            };
            let cache_meta = SnapshotCacheMeta {
                jdk_home: meta.jdk_home,
                pom_hash: meta.pom_hash,
                file_hashes: meta.file_hashes,
            };
            return Some((summary, cache_meta));
        }

        if let Some(main_class) = find_any_valid_main_class(&classes_dir, max_major) {
            let summary = SnapshotSummary {
                id: next_sequence(),
                build_number: if dir_num > 0 { dir_num } else { 1 },
                project_key: project_key.clone(),
                project_name: display_name.to_owned(),
                main_class,
                classes_dir,
                extra_classpath: Vec::new(),
            };
            let cache_meta = SnapshotCacheMeta {
                jdk_home: jdk.home.clone(),
                pom_hash: None,
                file_hashes: HashMap::new(),
            };
            return Some((summary, cache_meta));
        }
    }
    None
}

fn find_any_valid_main_class(classes_dir: &Path, max_major: Option<u16>) -> Option<String> {
    let mut stack = vec![classes_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_symlink_or_reparse(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("class"))
                && !path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains('$'))
                && validate_class_file(&path, max_major)
                && class_file_declares_main(&path)
                && let Ok(rel) = path.strip_prefix(classes_dir)
            {
                let mut parts: Vec<String> = rel
                    .components()
                    .filter_map(|c| match c {
                        std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                        _ => None,
                    })
                    .collect();
                if let Some(last) = parts.last_mut()
                    && let Some(stem) = last.strip_suffix(".class")
                {
                    *last = stem.to_owned();
                    return Some(parts.join("."));
                }
            }
        }
    }
    None
}

fn class_file_declares_main(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let has_main = bytes.windows(4).any(|w| w == b"main");
    let has_sig = bytes
        .windows(b"([Ljava/lang/String;)V".len())
        .any(|w| w == b"([Ljava/lang/String;)V")
        || bytes.windows(b"()V".len()).any(|w| w == b"()V");
    has_main && has_sig
}

fn push_unique_path(list: &mut Vec<PathBuf>, path: PathBuf) {
    let safe = jvm_safe_path(&path);
    if safe.exists() && !list.iter().any(|existing| same_file_path(existing, &safe)) {
        list.push(safe);
    }
}

fn collect_jars_in_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jar"))
        {
            push_unique_path(out, path);
        }
    }
}

fn collect_project_local_jars(project_root: &Path, module_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut jars = Vec::new();
    let mut dirs = vec![
        project_root.join("lib"),
        project_root.join("libs"),
        project_root.join("dist").join("lib"),
    ];
    if let Some(mod_dir) = module_dir
        && !same_file_path(mod_dir, project_root)
    {
        dirs.push(mod_dir.join("lib"));
        dirs.push(mod_dir.join("libs"));
        dirs.push(mod_dir.join("target").join("dependency"));
        dirs.push(mod_dir.join("target").join("lib"));
    } else {
        dirs.push(project_root.join("target").join("dependency"));
        dirs.push(project_root.join("target").join("lib"));
    }
    for dir in dirs {
        collect_jars_in_dir(&dir, &mut jars);
    }
    jars
}

fn extract_xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let pattern = format!("{attr}={quote}");
        if let Some(start) = tag.find(&pattern) {
            let rest = &tag[start + pattern.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

fn parse_eclipse_classpath(base_dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let cp_file = base_dir.join(".classpath");
    let Ok(raw) = fs::read_to_string(&cp_file) else {
        return (Vec::new(), Vec::new());
    };
    let mut outputs = Vec::new();
    let mut libs = Vec::new();
    let mut rest = raw.as_str();
    while let Some(pos) = rest.find("<classpathentry") {
        let after = &rest[pos..];
        let Some(end) = after.find('>') else {
            break;
        };
        let tag = &after[..=end];
        if let (Some(kind), Some(path)) =
            (extract_xml_attr(tag, "kind"), extract_xml_attr(tag, "path"))
        {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                let candidate = if Path::new(trimmed).is_absolute() {
                    PathBuf::from(trimmed)
                } else {
                    base_dir.join(trimmed)
                };
                if kind == "output" && candidate.is_dir() {
                    push_unique_path(&mut outputs, candidate);
                } else if kind == "lib" && candidate.exists() {
                    push_unique_path(&mut libs, candidate);
                }
            }
        }
        rest = &after[end + 1..];
    }
    (outputs, libs)
}

fn ancestor_dirs_up_to(start: Option<&Path>, root: &Path) -> Vec<PathBuf> {
    let safe_root = jvm_safe_path(root);
    let mut dirs = Vec::new();
    if let Some(target) = start {
        let safe_target = jvm_safe_path(target);
        let mut cursor = if safe_target.is_dir() {
            Some(safe_target.as_path())
        } else {
            safe_target.parent()
        };
        while let Some(dir) = cursor {
            if !dir.starts_with(&safe_root) && !same_file_path(dir, &safe_root) {
                break;
            }
            push_unique_path(&mut dirs, dir.to_path_buf());
            if same_file_path(dir, &safe_root) {
                break;
            }
            cursor = dir.parent();
        }
    }
    push_unique_path(&mut dirs, safe_root);
    dirs
}

fn is_test_source(path: Option<&Path>) -> bool {
    let Some(p) = path else {
        return false;
    };
    let normalized = p.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    normalized.contains("/src/test/java/")
}

fn collect_external_build_candidates(
    project_root: &Path,
    build_mode: &BuildMode,
    sources: &[SourceInput],
    main_class: &str,
    max_major: Option<u16>,
) -> Vec<ExternalBuildCandidate> {
    let (target_source, source_roots, maven_module_dir) = match build_mode {
        BuildMode::Maven {
            module_dir,
            source_roots,
            target_source,
            ..
        } => (
            target_source.as_deref(),
            source_roots.as_slice(),
            Some(module_dir.as_path()),
        ),
        BuildMode::BaseJavac {
            source_roots,
            target_source,
        } => (target_source.as_deref(), source_roots.as_slice(), None),
    };

    let test_mode = is_test_source(target_source);
    let search_dirs = ancestor_dirs_up_to(target_source, project_root);
    let mut raw_candidates: Vec<(IdeBuildOrigin, PathBuf, Vec<PathBuf>, bool)> = Vec::new();

    for dir in &search_dirs {
        let local_jars = collect_project_local_jars(project_root, Some(dir));

        // 1. Maven
        let target_classes = dir.join("target").join("classes");
        let target_test_classes = dir.join("target").join("test-classes");
        if test_mode && target_test_classes.is_dir() {
            let mut extra = local_jars.clone();
            if target_classes.is_dir() {
                push_unique_path(&mut extra, target_classes.clone());
            }
            raw_candidates.push((IdeBuildOrigin::Maven, target_test_classes, extra, false));
        }
        if target_classes.is_dir() {
            raw_candidates.push((
                IdeBuildOrigin::Maven,
                target_classes,
                local_jars.clone(),
                false,
            ));
        }

        // 2. Gradle
        let gradle_main = dir.join("build").join("classes").join("java").join("main");
        let gradle_legacy = dir.join("build").join("classes").join("main");
        let gradle_resources = dir.join("build").join("resources").join("main");
        let gradle_test = dir.join("build").join("classes").join("java").join("test");
        let gradle_test_resources = dir.join("build").join("resources").join("test");
        if test_mode && gradle_test.is_dir() {
            let mut extra = local_jars.clone();
            if gradle_main.is_dir() {
                push_unique_path(&mut extra, gradle_main.clone());
            }
            if gradle_test_resources.is_dir() {
                push_unique_path(&mut extra, gradle_test_resources.clone());
            }
            if gradle_resources.is_dir() {
                push_unique_path(&mut extra, gradle_resources.clone());
            }
            raw_candidates.push((IdeBuildOrigin::Gradle, gradle_test, extra, false));
        }
        for gdir in [gradle_main, gradle_legacy] {
            if gdir.is_dir() {
                let mut extra = local_jars.clone();
                if gradle_resources.is_dir() {
                    push_unique_path(&mut extra, gradle_resources.clone());
                }
                raw_candidates.push((IdeBuildOrigin::Gradle, gdir, extra, false));
            }
        }

        // 3. IntelliJ IDEA (out/production/<module>, out/production, out/classes)
        let intellij_prod = dir.join("out").join("production");
        if intellij_prod.is_dir() {
            let mut module_dirs = Vec::new();
            if let Ok(entries) = fs::read_dir(&intellij_prod) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        module_dirs.push(jvm_safe_path(&p));
                    }
                }
            }
            for mod_dir in &module_dirs {
                let mut extra = local_jars.clone();
                for sibling in &module_dirs {
                    if !same_file_path(sibling, mod_dir) {
                        push_unique_path(&mut extra, sibling.clone());
                    }
                }
                raw_candidates.push((IdeBuildOrigin::IntelliJ, mod_dir.clone(), extra, false));
            }
            raw_candidates.push((
                IdeBuildOrigin::IntelliJ,
                intellij_prod,
                local_jars.clone(),
                false,
            ));
        }
        let intellij_classes = dir.join("out").join("classes");
        if intellij_classes.is_dir() {
            raw_candidates.push((
                IdeBuildOrigin::IntelliJ,
                intellij_classes,
                local_jars.clone(),
                false,
            ));
        }

        // 4. Eclipse / VS Code (.classpath + bin/)
        let (eclipse_outputs, eclipse_libs) = parse_eclipse_classpath(dir);
        for out_dir in eclipse_outputs {
            let mut extra = eclipse_libs.clone();
            for j in &local_jars {
                push_unique_path(&mut extra, j.clone());
            }
            raw_candidates.push((IdeBuildOrigin::EclipseVsCode, out_dir, extra, false));
        }
        let bin_dir = dir.join("bin");
        if bin_dir.is_dir() {
            let mut extra = eclipse_libs;
            for j in &local_jars {
                push_unique_path(&mut extra, j.clone());
            }
            raw_candidates.push((IdeBuildOrigin::EclipseVsCode, bin_dir, extra, false));
        }

        // 5. NetBeans / Ant / Generic
        let nb_classes = dir.join("build").join("classes");
        if nb_classes.is_dir() {
            raw_candidates.push((
                IdeBuildOrigin::NetBeans,
                nb_classes,
                local_jars.clone(),
                false,
            ));
        }
        for generic_dir in [
            dir.join("classes"),
            dir.join("dist").join("classes"),
            dir.join("out"),
        ] {
            if generic_dir.is_dir() {
                raw_candidates.push((
                    IdeBuildOrigin::Javac,
                    generic_dir,
                    local_jars.clone(),
                    false,
                ));
            }
        }
    }

    // 6. Compilação javac in-place nas source_roots ou na raiz do projeto
    let root_jars = collect_project_local_jars(project_root, maven_module_dir);
    for sr in source_roots {
        if sr.is_dir() {
            raw_candidates.push((IdeBuildOrigin::Javac, sr.clone(), root_jars.clone(), true));
        }
    }
    raw_candidates.push((
        IdeBuildOrigin::Javac,
        project_root.to_path_buf(),
        root_jars,
        true,
    ));

    let mut seen_dirs = Vec::<PathBuf>::new();
    let mut valid_candidates = Vec::new();
    for (origin, classes_dir, extra_classpath, class_files_only) in raw_candidates {
        let safe_dir = jvm_safe_path(&classes_dir);
        if seen_dirs
            .iter()
            .any(|existing| same_file_path(existing, &safe_dir))
        {
            continue;
        }
        seen_dirs.push(safe_dir.clone());
        if let Some(main_class_mtime) =
            is_classes_dir_fresh_for_sources(&safe_dir, build_mode, sources, main_class, max_major)
        {
            valid_candidates.push(ExternalBuildCandidate {
                origin,
                classes_dir: safe_dir,
                extra_classpath,
                main_class_mtime,
                class_files_only,
            });
        }
    }

    valid_candidates.sort_by_key(|a| std::cmp::Reverse(a.main_class_mtime));
    valid_candidates
}

pub(super) fn import_reusable_external_build(
    plan: &RunTargetPlan,
    jdk: &JdkInfo,
    current_hashes: &HashMap<String, u64>,
    current_pom_hash: Option<u64>,
    cached_maven_cp: Option<&[PathBuf]>,
    log: &dyn Fn(String),
) -> Result<Option<ReusedSnapshot>, BuildError> {
    let ProjectKey::Directory(project_root) = &plan.project_key else {
        return Ok(None);
    };
    let Ok(resolved_main) = resolve_main_class(
        plan.sources
            .iter()
            .map(|s| (s.name.as_str(), s.text.as_str())),
        plan.main_source_hint.as_deref(),
    ) else {
        return Ok(None);
    };
    let max_major = jdk_max_class_major(jdk);
    let candidates = collect_external_build_candidates(
        project_root,
        &plan.build_mode,
        &plan.sources,
        &resolved_main,
        max_major,
    );

    for candidate in candidates {
        let mut extra_classpath = candidate.extra_classpath;
        if let BuildMode::Maven {
            workspace_root,
            module_dir,
            ..
        } = &plan.build_mode
        {
            let Ok(maven_deps) = resolve_maven_cp_cached(
                &plan.project_key,
                workspace_root,
                module_dir,
                current_pom_hash,
                jdk,
                cached_maven_cp,
                log,
            ) else {
                continue;
            };
            for dep in maven_deps {
                push_unique_path(&mut extra_classpath, dep);
            }
        }

        let build_root =
            prepare_build_root(&plan.project_key).map_err(BuildError::Infrastructure)?;
        let seq = next_sequence();
        let staging_dir = build_root.join(format!("staging-{seq}"));
        let staging_classes = staging_dir.join("classes");

        let copy_res = if candidate.class_files_only {
            copy_compiled_dir_contents(&candidate.classes_dir, &staging_classes, true)
        } else {
            copy_dir_contents(&candidate.classes_dir, &staging_classes)
        };
        if let Err(err) = copy_res {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(BuildError::Infrastructure(err));
        }

        let cache_meta = SnapshotCacheMeta {
            jdk_home: jdk.home.clone(),
            pom_hash: current_pom_hash,
            file_hashes: current_hashes.clone(),
        };
        let summary = promote_staging_snapshot(
            &build_root,
            &staging_dir,
            &plan.project_key,
            &plan.display_name,
            resolved_main,
            extra_classpath,
            Some(&cache_meta),
        )?;
        let message = format!(
            "Compilação anterior ({}) detectada em {} — executando (Build #{}) sem recompilar.",
            candidate.origin.label(),
            candidate.classes_dir.display(),
            summary.build_number
        );
        return Ok(Some(ReusedSnapshot {
            summary,
            cache_meta,
            message,
        }));
    }

    Ok(None)
}

/// Descoberta rápida para `prepare_run_preflight` (thread de UI):
/// não executa subprocessos (`mvn`/`javac`) nem varre a árvore inteira do projeto.
pub(super) fn discover_last_valid_snapshot_fast(
    project_key: &ProjectKey,
    main_source_hint: Option<&str>,
    active_doc_path: Option<&Path>,
    open_java_docs: &[SourceInput],
) -> Option<SnapshotSummary> {
    let ProjectKey::Directory(project_root) = project_key else {
        return None;
    };
    let display_name = project_key.display_name();

    let hint_main = resolve_main_class(
        open_java_docs
            .iter()
            .map(|s| (s.name.as_str(), s.text.as_str())),
        main_source_hint,
    )
    .ok();

    for (dir_num, snap_dir) in list_disk_snapshot_dirs(project_root) {
        let Some(classes_dir) = snapshot_classes_dir(&snap_dir) else {
            continue;
        };
        if let Some(meta) = read_snapshot_meta(&snap_dir) {
            let chosen_main = hint_main
                .as_deref()
                .filter(|m| validate_class_file(&classes_dir.join(main_class_to_rel_path(m)), None))
                .map(str::to_owned)
                .unwrap_or(meta.main_class);
            if validate_class_file(
                &classes_dir.join(main_class_to_rel_path(&chosen_main)),
                None,
            ) {
                return Some(SnapshotSummary {
                    id: next_sequence(),
                    build_number: meta.build_number,
                    project_key: project_key.clone(),
                    project_name: display_name,
                    main_class: chosen_main,
                    classes_dir,
                    extra_classpath: meta.extra_classpath,
                });
            }
        }
        let chosen_main = hint_main
            .as_deref()
            .filter(|m| validate_class_file(&classes_dir.join(main_class_to_rel_path(m)), None))
            .map(str::to_owned)
            .or_else(|| find_any_valid_main_class(&classes_dir, None));
        if let Some(main_class) = chosen_main {
            return Some(SnapshotSummary {
                id: next_sequence(),
                build_number: if dir_num > 0 { dir_num } else { 1 },
                project_key: project_key.clone(),
                project_name: display_name,
                main_class,
                classes_dir,
                extra_classpath: Vec::new(),
            });
        }
    }

    let search_dirs = ancestor_dirs_up_to(active_doc_path, project_root);
    let mut candidate_dirs: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for dir in &search_dirs {
        let local_jars = collect_project_local_jars(project_root, Some(dir));
        candidate_dirs.push((dir.join("target").join("classes"), local_jars.clone()));
        candidate_dirs.push((
            dir.join("build").join("classes").join("java").join("main"),
            local_jars.clone(),
        ));
        candidate_dirs.push((
            dir.join("build").join("classes").join("main"),
            local_jars.clone(),
        ));
        let intellij_prod = dir.join("out").join("production");
        if let Ok(entries) = fs::read_dir(&intellij_prod) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    candidate_dirs.push((entry.path(), local_jars.clone()));
                }
            }
        }
        candidate_dirs.push((intellij_prod, local_jars.clone()));
        let (eclipse_outputs, eclipse_libs) = parse_eclipse_classpath(dir);
        for out_dir in eclipse_outputs {
            let mut extra = eclipse_libs.clone();
            for j in &local_jars {
                push_unique_path(&mut extra, j.clone());
            }
            candidate_dirs.push((out_dir, extra));
        }
        candidate_dirs.push((dir.join("bin"), local_jars.clone()));
        candidate_dirs.push((dir.join("build").join("classes"), local_jars));
    }

    if let Some(target_main) = hint_main {
        let rel_main = main_class_to_rel_path(&target_main);
        for (classes_dir, extra_classpath) in &candidate_dirs {
            if validate_class_file(&classes_dir.join(&rel_main), None) {
                return Some(SnapshotSummary {
                    id: next_sequence(),
                    build_number: 1,
                    project_key: project_key.clone(),
                    project_name: display_name,
                    main_class: target_main,
                    classes_dir: jvm_safe_path(classes_dir),
                    extra_classpath: extra_classpath.clone(),
                });
            }
        }
    }

    for (classes_dir, extra_classpath) in candidate_dirs {
        if classes_dir.is_dir()
            && let Some(found_main) = find_any_valid_main_class(&classes_dir, None)
        {
            return Some(SnapshotSummary {
                id: next_sequence(),
                build_number: 1,
                project_key: project_key.clone(),
                project_name: display_name,
                main_class: found_main,
                classes_dir: jvm_safe_path(&classes_dir),
                extra_classpath,
            });
        }
    }

    None
}

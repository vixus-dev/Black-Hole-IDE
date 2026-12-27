use super::java_source::{DiskSourceCacheEntry, normalized_path_key};
use super::types::FileStamp;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub(super) struct PersistedSnapshotMeta {
    pub(super) build_number: u64,
    pub(super) main_class: String,
    pub(super) jdk_home: PathBuf,
    pub(super) java_release: Option<u16>,
    pub(super) pom_hash: Option<u64>,
    pub(super) resources_hash: Option<u64>,
    pub(super) workspace_libs_hash: Option<u64>,
    pub(super) project_classpath_hash: Option<u64>,
    pub(super) extra_classpath: Vec<PathBuf>,
    pub(super) file_hashes: HashMap<String, u64>,
    pub(super) file_meta: HashMap<String, DiskSourceCacheEntry>,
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
    if let Some(release) = meta.java_release {
        content.push_str(&format!("java_release={release}\n"));
    }
    if let Some(pom_h) = meta.pom_hash {
        content.push_str(&format!("pom_hash={pom_h:016x}\n"));
    }
    if let Some(res_h) = meta.resources_hash {
        content.push_str(&format!("resources_hash={res_h:016x}\n"));
    }
    if let Some(libs_h) = meta.workspace_libs_hash {
        content.push_str(&format!("workspace_libs_hash={libs_h:016x}\n"));
    }
    if let Some(cp_h) = meta.project_classpath_hash {
        content.push_str(&format!("project_classpath_hash={cp_h:016x}\n"));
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
    let mut meta_entries: Vec<(&String, &DiskSourceCacheEntry)> = meta.file_meta.iter().collect();
    meta_entries.sort_by(|a, b| a.0.cmp(b.0));
    for (key, info) in meta_entries {
        let pkg_hex = info
            .package_name
            .as_deref()
            .map(|p| encode_hex(p.as_bytes()))
            .unwrap_or_default();
        let has_main_flag = if info.has_main { 1 } else { 0 };
        content.push_str(&format!(
            "fmeta={:016x}:{}:{}:{}:{}:{}:{}\n",
            info.content_hash,
            info.stamp.len,
            info.stamp.modified_secs,
            info.stamp.modified_nanos,
            has_main_flag,
            pkg_hex,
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
    let mut java_release: Option<u16> = None;
    let mut pom_hash: Option<u64> = None;
    let mut resources_hash: Option<u64> = None;
    let mut workspace_libs_hash: Option<u64> = None;
    let mut project_classpath_hash: Option<u64> = None;
    let mut extra_classpath = Vec::new();
    let mut file_hashes = HashMap::new();
    let mut file_meta = HashMap::new();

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
            "java_release" => java_release = val.parse::<u16>().ok(),
            "pom_hash" => pom_hash = u64::from_str_radix(val, 16).ok(),
            "resources_hash" => resources_hash = u64::from_str_radix(val, 16).ok(),
            "workspace_libs_hash" => workspace_libs_hash = u64::from_str_radix(val, 16).ok(),
            "project_classpath_hash" => {
                project_classpath_hash = u64::from_str_radix(val, 16).ok();
            }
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
            "fmeta" => {
                let mut parts = val.splitn(7, ':');
                if let (
                    Some(hash_hex),
                    Some(len_s),
                    Some(secs_s),
                    Some(nanos_s),
                    Some(main_s),
                    Some(pkg_hex),
                    Some(path_hex),
                ) = (
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                ) && let (Ok(content_hash), Ok(len), Ok(modified_secs), Ok(modified_nanos)) = (
                    u64::from_str_radix(hash_hex, 16),
                    len_s.parse::<u64>(),
                    secs_s.parse::<u64>(),
                    nanos_s.parse::<u32>(),
                ) && let Some(path_key) = decode_hex_string(path_hex)
                {
                    let package_name = if pkg_hex.is_empty() {
                        None
                    } else {
                        decode_hex_string(pkg_hex)
                    };
                    let has_main = main_s == "1";
                    file_meta.insert(
                        normalized_path_key(Path::new(&path_key)),
                        DiskSourceCacheEntry {
                            stamp: FileStamp {
                                len,
                                modified_secs,
                                modified_nanos,
                            },
                            content_hash,
                            package_name,
                            has_main,
                        },
                    );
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
        java_release,
        pom_hash,
        resources_hash,
        workspace_libs_hash,
        project_classpath_hash,
        extra_classpath,
        file_hashes,
        file_meta,
    })
}

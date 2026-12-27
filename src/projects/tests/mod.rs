pub(super) use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

mod java_template;
mod maven_catalog;
mod maven_template;
mod metadata;
mod post_create;
mod presets;
mod properties;
mod scaffold;

pub(super) fn assert_plan_matches_disk_exactly(plan: &[PlannedFile], project_root: &Path) {
    let disk_tree = collect_disk_tree(project_root);
    let mut expected = BTreeMap::new();
    for item in plan {
        let key = item.relative_display_path();
        match &item.kind {
            PlannedFileKind::Directory => {
                expected.insert(key, DiskEntrySnapshot::Dir);
            }
            PlannedFileKind::TextFile { content } => {
                expected.insert(key, DiskEntrySnapshot::File(content.as_bytes().to_vec()));
            }
            PlannedFileKind::BinaryCopy { source } => {
                expected.insert(key, DiskEntrySnapshot::File(fs::read(source).unwrap()));
            }
        }
    }
    assert_eq!(disk_tree, expected);
}

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn temp_project_dir(label: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "black-hole-projects-{}-{}-{seq}",
        label,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

/// Coleta recursivamente todos os diretórios e arquivos sob `root` (caminhos relativos com `/`)
/// para comparar 1-para-1 com o plano retornado por `plan_project_files`.
pub(super) fn collect_disk_tree(root: &Path) -> BTreeMap<String, DiskEntrySnapshot> {
    let mut out = BTreeMap::new();
    collect_recursive(root, root, &mut out);
    out
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum DiskEntrySnapshot {
    Dir,
    File(Vec<u8>),
}

fn collect_recursive(root: &Path, current: &Path, out: &mut BTreeMap<String, DiskEntrySnapshot>) {
    for entry in fs::read_dir(current).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap()
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            out.insert(rel, DiskEntrySnapshot::Dir);
            collect_recursive(root, &path, out);
        } else {
            out.insert(rel, DiskEntrySnapshot::File(fs::read(&path).unwrap()));
        }
    }
}

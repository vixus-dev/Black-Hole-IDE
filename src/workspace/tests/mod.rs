use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) use super::*;

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

pub(super) fn temp_fixture(label: &str) -> PathBuf {
    let dir = std::env::current_dir()
        .unwrap()
        .join("target")
        .join("workspace-tests")
        .join(format!(
            "{label}-{}-{}",
            std::process::id(),
            NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
        ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

mod clusters_and_workers;
mod storage;

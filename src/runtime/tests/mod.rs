use super::java_source::{self, collect_java_files_recursive, parse_package_name};
use super::*;
use crate::documents::{Document, read_project_tree};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

mod core;
mod jdk;
mod libs;
mod maven;
mod preflight;
mod snapshots;

fn test_root(label: &str) -> PathBuf {
    let seq = next_sequence();
    let dir = std::env::current_dir()
        .unwrap()
        .join("target/runtime-tests")
        .join(format!("{label}-{}-{seq}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    jvm_safe_path(&dir)
}

fn wait_until<F>(timeout: Duration, mut condition: F) -> bool
where
    F: FnMut() -> bool,
{
    let start = Instant::now();
    while start.elapsed() < timeout {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    condition()
}

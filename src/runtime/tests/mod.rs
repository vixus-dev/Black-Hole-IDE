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
mod project_classpath;
mod project_runtime;
mod snapshots;

pub(super) fn build_test_jar_with_release(
    jdk: &JdkInfo,
    work_dir: &Path,
    jar_path: &Path,
    pkg_rel: &str,
    file_name: &str,
    source: &str,
) {
    let src_dir = work_dir.join("src").join(pkg_rel);
    let classes_dir = work_dir.join("classes");
    let _ = fs::remove_dir_all(&classes_dir);
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&classes_dir).unwrap();
    let java_file = src_dir.join(file_name);
    fs::write(&java_file, source).unwrap();

    let javac_status = std::process::Command::new(&jdk.javac_bin)
        .args(["--release", "8", "-encoding", "UTF-8", "-d"])
        .arg(&classes_dir)
        .arg(&java_file)
        .status()
        .unwrap();
    assert!(javac_status.success(), "javac failed compiling helper jar");

    let jar_bin = jdk
        .home
        .join("bin")
        .join(if cfg!(windows) { "jar.exe" } else { "jar" });
    if let Some(parent) = jar_path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let jar_status = std::process::Command::new(&jar_bin)
        .arg("cf")
        .arg(jar_path)
        .arg("-C")
        .arg(&classes_dir)
        .arg(".")
        .status()
        .unwrap();
    assert!(jar_status.success(), "jar tool failed creating helper jar");
    assert!(jar_path.is_file());
}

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

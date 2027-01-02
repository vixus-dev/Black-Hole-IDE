//! Java 21 compilation, snapshot isolation, and multi-instance process runtime.

mod build;
mod coordinator;
mod diagnostics;
mod java_source;
mod jdk;
mod launcher;
mod maven;
mod output;
mod process_job;
mod project_config;
mod snapshot_cache;
mod snapshot_meta;
mod timing;
mod types;
mod worker;
mod worker_build;
mod workspace;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_BUILD_NUMBER: AtomicU64 = AtomicU64::new(1);

fn next_sequence() -> u64 {
    NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

fn advance_sequence_past(min_existing: u64) {
    NEXT_SEQUENCE.fetch_max(min_existing.saturating_add(1), Ordering::Relaxed);
}

fn next_instance_id() -> RunInstanceId {
    NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed)
}

fn next_build_number() -> u64 {
    NEXT_BUILD_NUMBER.fetch_add(1, Ordering::Relaxed)
}

fn advance_build_number_past(min_existing: u64) {
    NEXT_BUILD_NUMBER.fetch_max(min_existing.saturating_add(1), Ordering::Relaxed);
}

pub use coordinator::ExecutionCoordinator;
#[allow(unused_imports)]
pub use diagnostics::parse_javac_diagnostics;
#[allow(unused_imports)]
pub(crate) use jdk::configure_child_command;
#[allow(unused_imports)]
pub use jdk::{
    JdkDiscoveryHandle, discover_installed_jdks, discover_installed_jdks_async,
    discover_jdks_in_roots, discover_jdks_in_roots_async, jvm_safe_path, parse_jdk_major_version,
    probe_jdk, select_preferred_jdk, select_preferred_jdk_index, validate_jdk_home,
};
#[allow(unused_imports)]
pub(crate) use maven::probe_system_maven;
#[allow(unused_imports)]
pub use output::InstanceOutputBuffer;
#[allow(unused_imports)]
pub(crate) use process_job::kill_process_tree_fallback;
#[cfg(windows)]
#[allow(unused_imports)]
pub(crate) use process_job::win_job::ProcessJob;
pub use timing::InstanceTimingSnapshot;
#[allow(unused_imports)]
pub use types::{
    BuildMode, CompileDiagnostic, DEFAULT_WINDOWS_JDK_HOME, JdkDiscoveryResult, JdkInfo,
    MAX_OUTPUT_BYTES, MAX_OUTPUT_LINES, ProjectKey, RunInstanceId, RunPreflight, RunState,
    RunTargetPlan, RuntimeEvent, SnapshotId, SnapshotSummary, SourceInput, StreamKind,
    TerminalEntry, WakeCallback,
};
#[allow(unused_imports)]
pub use workspace::{mark_directory_hidden, session_hidden_root};

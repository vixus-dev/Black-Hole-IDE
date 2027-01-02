//! Gerenciador extensível de ferramentas e dependências externas da IDE (primeiro provedor: Eclipse JDT LS).
//!
//! Mantém fronteira estrita de domínio/infraestrutura (sem dependência de `egui`/`eframe` ou `crate::app`).

#[allow(dead_code)]
mod curl_downloader;
#[allow(dead_code)]
mod installer;
#[allow(dead_code)]
mod jdtls;
#[allow(dead_code)]
mod jdtls_jdk;
#[allow(dead_code)]
mod manager;
#[allow(dead_code)]
mod manifest;
#[allow(dead_code)]
mod registry;
#[allow(dead_code)]
mod sha256;
#[allow(dead_code)]
mod tar_extractor;
#[allow(dead_code)]
mod types;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use curl_downloader::SystemCurlDownloader;
#[allow(unused_imports)]
pub use installer::{ToolInstallOutcome, install_tool_with_staging};
#[allow(unused_imports)]
pub use jdtls::{
    JDTLS_DOWNLOAD_URL, JDTLS_PINNED_VERSION, JDTLS_SHA256, JdtlsDetectionHandle,
    JdtlsDetectionOutcome, JdtlsInstallSource, JdtlsInstallation, JdtlsSearchConfig,
    JdtlsToolProvider, default_jdtls_managed_dir, default_tools_root, detect_jdtls_async,
    detect_jdtls_installation, detect_jdtls_with_config, standard_jdtls_standalone_dirs,
    validate_jdtls_home,
};
#[allow(unused_imports)]
pub use jdtls_jdk::{
    JDTLS_MIN_JDK_MAJOR, JdtlsJdkSelection, JdtlsJdkSelectionHandle, select_jdtls_jdk,
    select_jdtls_jdk_async, select_jdtls_jdk_from_discovery, select_jdtls_jdk_in_roots,
};
#[allow(unused_imports)]
pub use manager::{ToolInstallHandle, ToolManager};
#[allow(unused_imports)]
pub use manifest::{
    TOOL_MANIFEST_FILENAME, TOOL_MANIFEST_SCHEMA_VERSION, ToolManifest, deserialize_manifest,
    read_manifest_in_dir, serialize_manifest, write_manifest_atomic,
};
#[allow(unused_imports)]
pub use registry::ToolRegistry;
#[allow(unused_imports)]
pub use sha256::{Sha256, sha256_bytes, sha256_file_with_cancel, sha256_hex};
#[allow(unused_imports)]
pub use tar_extractor::SystemTarExtractor;
#[allow(unused_imports)]
pub use types::{
    DownloadProgress, ExtractProgress, ToolArchiveFormat, ToolCancelHandle, ToolDownloader,
    ToolError, ToolExtractor, ToolId, ToolInstallEvent, ToolInstallStage, ToolProvider, ToolSpec,
};

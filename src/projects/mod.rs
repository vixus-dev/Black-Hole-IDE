//! Modelos de projeto, catálogo de versões Java (1.8–25) e persistência de metadados por projeto.
//!
//! Mantém fronteira estrita de domínio/infraestrutura (sem dependência de `egui`/`eframe` ou `crate::app`),
//! preparada para receber futuros provedores multilinguagem.

#[cfg_attr(not(test), allow(dead_code))]
mod fs_io;
#[cfg_attr(not(test), allow(dead_code))]
mod metadata;
#[cfg_attr(not(test), allow(dead_code))]
mod model;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use metadata::{
    MAX_CLASSPATH_ENTRIES, MAX_DESCRIPTION_LEN, MAX_PROJECT_METADATA_BYTES,
    deserialize_project_metadata, load_project_metadata, load_project_metadata_file,
    project_metadata_path, save_project_metadata, serialize_project_metadata,
    validate_project_metadata,
};
#[allow(unused_imports)]
pub use model::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, MAX_SUPPORTED_JAVA_MAJOR,
    MIN_SUPPORTED_JAVA_MAJOR, PROJECT_METADATA_SCHEMA_VERSION, ProjectKind, ProjectMetadata,
    SUPPORTED_JAVA_VERSIONS,
};

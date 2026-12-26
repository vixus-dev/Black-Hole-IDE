//! Modelos de projeto, catálogo de versões Java (1.8–25), metadados e motor de scaffolding.
//!
//! Mantém fronteira estrita de domínio/infraestrutura (sem dependência de `egui`/`eframe` ou `crate::app`),
//! preparada para receber futuros provedores multilinguagem.

#[cfg_attr(not(test), allow(dead_code))]
mod fs_io;
#[cfg_attr(not(test), allow(dead_code))]
mod java_template;
#[cfg_attr(not(test), allow(dead_code))]
mod metadata;
#[cfg_attr(not(test), allow(dead_code))]
mod model;
#[cfg_attr(not(test), allow(dead_code))]
mod scaffold;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use java_template::JavaProjectConfig;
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
    MIN_SUPPORTED_JAVA_MAJOR, PROJECT_METADATA_SCHEMA_VERSION, ProjectCreationMode, ProjectKind,
    ProjectMetadata, SUPPORTED_JAVA_VERSIONS,
};
#[allow(unused_imports)]
pub use scaffold::{
    MAX_JAVA_PACKAGE_LEN, MAX_PROJECT_NAME_LEN, PlannedFile, PlannedFileKind,
    ProjectScaffoldProvider, materialize_project, plan_project_files, resolve_project_root,
    scaffold_project, validate_java_package, validate_planned_files, validate_project_name,
    validate_target_dir_syntax,
};

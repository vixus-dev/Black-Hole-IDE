//! Modelos de projeto, catálogo de versões Java (1.8–25), metadados e motor de scaffolding.
//!
//! Mantém fronteira estrita de domínio/infraestrutura (sem dependência de `egui`/`eframe` ou `crate::app`),
//! preparada para receber futuros provedores multilinguagem.

#[cfg_attr(not(test), allow(dead_code))]
mod fs_io;
#[cfg_attr(not(test), allow(dead_code))]
mod java_template;
#[cfg_attr(not(test), allow(dead_code))]
mod maven_catalog;
#[cfg_attr(not(test), allow(dead_code))]
mod maven_template;
#[cfg_attr(not(test), allow(dead_code))]
mod metadata;
#[cfg_attr(not(test), allow(dead_code))]
mod model;
#[cfg_attr(not(test), allow(dead_code))]
mod post_create;
#[cfg_attr(not(test), allow(dead_code))]
mod presets;
#[cfg_attr(not(test), allow(dead_code))]
mod properties;
#[cfg_attr(not(test), allow(dead_code))]
mod scaffold;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use fs_io::{canonicalize_project_root, default_projects_base_dir};
#[allow(unused_imports)]
pub use java_template::JavaProjectConfig;
#[allow(unused_imports)]
pub use maven_catalog::{
    LOMBOK_VERSION, MAVEN_COMPILER_PLUGIN_VERSION, MAVEN_SUREFIRE_PLUGIN_VERSION,
    MavenCatalogDependency, MavenCatalogModule, MavenCompatibilityIssue, MavenCoordinate,
    MavenModuleCatalogProvider, MavenModuleCategory, MavenScope, MavenSpecialEffect,
    OFFLINE_MAVEN_MODULES, OfflineMavenCatalog, SPRING_BOOT_PARENT_VERSION,
    recommended_java_for_modules, validate_maven_coordinate_part,
    validate_maven_module_compatibility, validate_maven_version,
};
#[allow(unused_imports)]
pub use maven_template::{
    DEFAULT_MAVEN_GROUP_ID, DEFAULT_MAVEN_VERSION, MavenProjectConfig, escape_xml_text,
    slugify_maven_artifact_id,
};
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
pub use post_create::{
    CreationToolsAvailability, PostCreateEvent, PostCreateJobId, PostCreateJobSummary,
    PostCreateRequest, PostCreateStep, PostCreateStepOutcome, PostCreateWorker, ToolAvailability,
    ToolProbeHandle, ToolProbeSources, probe_creation_tools, probe_creation_tools_async,
    probe_creation_tools_with, probe_creation_tools_with_async,
};
#[allow(unused_imports)]
pub use presets::{
    BUILTIN_JAVA_21_CLI_ID, BUILTIN_MAVEN_21_STANDARD_ID, BUILTIN_SPRING_BOOT_WEB_21_ID,
    MAX_PRESET_FILE_BYTES, MAX_PRESET_ID_LEN, MAX_PRESET_MANUAL_DEPS, MAX_PRESET_MODULES,
    MAX_PRESET_NAME_LEN, PROJECT_PRESET_SCHEMA_VERSION, ProjectPreset, ProjectPresetStore,
    builtin_presets, deserialize_project_preset, export_preset_to_file, find_builtin_preset,
    is_builtin_preset_id, parse_bhpreset_file, serialize_project_preset, slugify_preset_id,
    validate_preset_id, validate_preset_name, validate_project_preset,
};
#[allow(unused_imports)]
pub use properties::{
    LoadedProjectProperties, ProjectPropertiesUpdate, apply_project_properties_update,
    detect_project_kind, load_project_properties,
};
#[allow(unused_imports)]
pub use scaffold::{
    MAX_JAVA_PACKAGE_LEN, MAX_PROJECT_NAME_LEN, PlannedFile, PlannedFileKind,
    ProjectScaffoldProvider, materialize_project, plan_project_files, resolve_project_root,
    scaffold_project, validate_java_package, validate_planned_files, validate_project_name,
    validate_target_dir_syntax,
};

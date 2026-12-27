use super::ProjectPreset;
use crate::projects::maven_template::{DEFAULT_MAVEN_GROUP_ID, DEFAULT_MAVEN_VERSION};
use crate::projects::model::{JavaVersionSpec, ProjectCreationMode, ProjectKind};

/// Identificador reservado do preset nativo *Java 21 CLI (Simples)*.
pub const BUILTIN_JAVA_21_CLI_ID: &str = "builtin-java-21-cli";

/// Identificador reservado do preset nativo *Maven Java 21 Padrão*.
pub const BUILTIN_MAVEN_21_STANDARD_ID: &str = "builtin-maven-21-standard";

/// Identificador reservado do preset nativo *Spring Boot Web API (Java 21)*.
pub const BUILTIN_SPRING_BOOT_WEB_21_ID: &str = "builtin-spring-boot-web-21";

const BUILTIN_IDS: [&str; 3] = [
    BUILTIN_JAVA_21_CLI_ID,
    BUILTIN_MAVEN_21_STANDARD_ID,
    BUILTIN_SPRING_BOOT_WEB_21_ID,
];

/// Indica se `id` pertence a um dos presets nativos de fábrica (somente leitura).
pub fn is_builtin_preset_id(id: &str) -> bool {
    let trimmed = id.trim();
    BUILTIN_IDS
        .iter()
        .any(|builtin_id| builtin_id.eq_ignore_ascii_case(trimmed))
}

/// Retorna a lista ordenada dos presets nativos de fábrica da IDE.
pub fn builtin_presets() -> Vec<ProjectPreset> {
    vec![
        java_21_cli_simple(),
        maven_21_standard(),
        spring_boot_web_21(),
    ]
}

/// Procura um preset nativo pelo seu identificador.
pub fn find_builtin_preset(id: &str) -> Option<ProjectPreset> {
    let trimmed = id.trim();
    builtin_presets()
        .into_iter()
        .find(|preset| preset.id.eq_ignore_ascii_case(trimmed))
}

fn java_21_cli_simple() -> ProjectPreset {
    let mut preset = ProjectPreset::new(
        BUILTIN_JAVA_21_CLI_ID,
        "Java 21 CLI (Simples)",
        ProjectKind::Java,
        ProjectCreationMode::Simple,
        JavaVersionSpec::JAVA_21,
    );
    preset.is_builtin = true;
    preset.create_main = true;
    preset.create_gitignore = false;
    preset.create_readme = false;
    preset
}

fn maven_21_standard() -> ProjectPreset {
    let mut preset = ProjectPreset::new(
        BUILTIN_MAVEN_21_STANDARD_ID,
        "Maven Java 21 Padrão",
        ProjectKind::Maven,
        ProjectCreationMode::Advanced,
        JavaVersionSpec::JAVA_21,
    );
    preset.is_builtin = true;
    preset.create_main = true;
    preset.use_group = true;
    preset.group_id = Some(DEFAULT_MAVEN_GROUP_ID.to_owned());
    preset.artifact_version = Some(DEFAULT_MAVEN_VERSION.to_owned());
    preset.create_gitignore = true;
    preset.create_readme = true;
    preset
}

fn spring_boot_web_21() -> ProjectPreset {
    let mut preset = ProjectPreset::new(
        BUILTIN_SPRING_BOOT_WEB_21_ID,
        "Spring Boot Web API (Java 21)",
        ProjectKind::Maven,
        ProjectCreationMode::Advanced,
        JavaVersionSpec::JAVA_21,
    );
    preset.is_builtin = true;
    preset.create_main = true;
    preset.use_group = true;
    preset.group_id = Some(DEFAULT_MAVEN_GROUP_ID.to_owned());
    preset.artifact_version = Some(DEFAULT_MAVEN_VERSION.to_owned());
    preset.selected_modules = vec!["spring-boot-web".to_owned()];
    preset.create_gitignore = true;
    preset.create_readme = true;
    preset
}

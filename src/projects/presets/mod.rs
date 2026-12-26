mod builtins;
mod codec;
mod store;

use super::fs_io::validate_path_field;
use super::maven_catalog::{
    MavenCompatibilityIssue, MavenCoordinate, resolve_catalog_modules,
    validate_maven_module_compatibility, validate_maven_version,
};
use super::metadata::{MAX_CLASSPATH_ENTRIES, MAX_DESCRIPTION_LEN};
use super::model::{ClasspathEntry, JavaVersionSpec, ProjectCreationMode, ProjectKind};
use super::scaffold::{
    is_forbidden_filename_char, is_reserved_windows_name, validate_java_package,
};
use crate::workspace::validate_cluster_id;
use std::path::{Component, Path, PathBuf};

pub use builtins::{
    BUILTIN_JAVA_21_CLI_ID, BUILTIN_MAVEN_21_STANDARD_ID, BUILTIN_SPRING_BOOT_WEB_21_ID,
    builtin_presets, find_builtin_preset, is_builtin_preset_id,
};
pub use codec::{deserialize_project_preset, serialize_project_preset};
pub use store::{ProjectPresetStore, export_preset_to_file, parse_bhpreset_file};

/// Versão atual do schema de presets persistidos (`.dat` e `.bhpreset`).
pub const PROJECT_PRESET_SCHEMA_VERSION: u32 = 1;

/// Limite máximo de tamanho aceito para arquivos `.dat` e `.bhpreset` (512 KiB).
pub const MAX_PRESET_FILE_BYTES: u64 = 512 * 1024;

/// Comprimento máximo em bytes UTF-8 para o identificador de um preset.
pub const MAX_PRESET_ID_LEN: usize = 64;
const MAX_PRESET_SLUG_LEN: usize = 48;

/// Comprimento máximo em bytes UTF-8 para o nome exibido de um preset ou cluster associado.
pub const MAX_PRESET_NAME_LEN: usize = 128;

/// Limite defensivo de módulos Maven em um único preset.
pub const MAX_PRESET_MODULES: usize = 64;

/// Limite defensivo de dependências Maven manuais em um único preset.
pub const MAX_PRESET_MANUAL_DEPS: usize = 256;

/// Especificação reutilizável de criação de projeto (Java ou Maven) salva globalmente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectPreset {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub is_builtin: bool,
    pub kind: ProjectKind,
    pub mode: ProjectCreationMode,
    pub java_version: JavaVersionSpec,
    pub jdk_home: Option<PathBuf>,
    pub create_main: bool,
    pub description: Option<String>,
    pub use_group: bool,
    pub group_id: Option<String>,
    pub artifact_version: Option<String>,
    pub selected_modules: Vec<String>,
    pub manual_dependencies: Vec<MavenCoordinate>,
    pub classpath: Vec<ClasspathEntry>,
    pub create_gitignore: bool,
    pub create_readme: bool,
    pub run_git_init: bool,
    pub generate_maven_wrapper: bool,
    pub default_base_dir: Option<PathBuf>,
    pub default_cluster_id: Option<String>,
    pub default_cluster_name: Option<String>,
}

impl ProjectPreset {
    /// Cria um preset de usuário com identificador explícito e defaults coerentes com o modo.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        kind: ProjectKind,
        mode: ProjectCreationMode,
        java_version: JavaVersionSpec,
    ) -> Self {
        let is_advanced = mode == ProjectCreationMode::Advanced;
        Self {
            schema_version: PROJECT_PRESET_SCHEMA_VERSION,
            id: id.into(),
            name: name.into(),
            is_builtin: false,
            kind,
            mode,
            java_version,
            jdk_home: None,
            create_main: true,
            description: None,
            use_group: false,
            group_id: None,
            artifact_version: None,
            selected_modules: Vec::new(),
            manual_dependencies: Vec::new(),
            classpath: Vec::new(),
            create_gitignore: is_advanced,
            create_readme: is_advanced,
            run_git_init: false,
            generate_maven_wrapper: false,
            default_base_dir: None,
            default_cluster_id: None,
            default_cluster_name: None,
        }
    }

    /// Cria um rascunho de preset sem ID definido (o [`ProjectPresetStore`] aloca um slug único).
    pub fn draft(
        name: impl Into<String>,
        kind: ProjectKind,
        mode: ProjectCreationMode,
        java_version: JavaVersionSpec,
    ) -> Self {
        Self::new(String::new(), name, kind, mode, java_version)
    }

    /// Verifica incompatibilidades entre os módulos Maven do preset e sua versão Java.
    pub fn compatibility_issues(&self) -> Vec<MavenCompatibilityIssue> {
        if self.kind != ProjectKind::Maven || self.mode == ProjectCreationMode::Simple {
            return Vec::new();
        }
        validate_maven_module_compatibility(&self.selected_modules, self.java_version)
    }
}

/// Valida se um identificador de preset é seguro como nome de arquivo em Windows e POSIX.
pub fn validate_preset_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("O identificador do preset não pode estar vazio.".to_owned());
    }
    if id.len() > MAX_PRESET_ID_LEN {
        return Err(format!(
            "O identificador do preset excede {MAX_PRESET_ID_LEN} bytes."
        ));
    }
    if id.trim() != id || id.starts_with('.') || id.ends_with('.') {
        return Err(format!(
            "Identificador de preset inválido (espaços ou pontos nas extremidades): '{id}'."
        ));
    }
    if id == "." || id == ".." || id.contains("..") {
        return Err(format!(
            "Identificador de preset inválido (sequência de navegação '..'): '{id}'."
        ));
    }
    for ch in id.chars() {
        if ch == '\0' || ch.is_control() || is_forbidden_filename_char(ch) {
            return Err(format!(
                "Identificador de preset contém caractere proibido: '{id}'."
            ));
        }
    }
    let mut components = Path::new(id).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(format!(
                "Identificador de preset deve ser um único segmento de caminho: '{id}'."
            ));
        }
    }
    if is_reserved_windows_name(id) {
        return Err(format!(
            "Identificador de preset usa nome reservado do Windows: '{id}'."
        ));
    }
    Ok(())
}

/// Valida o nome exibido de um preset (não vazio, sem NUL ou quebras de linha, tamanho limitado).
pub fn validate_preset_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("O nome do preset não pode estar vazio.".to_owned());
    }
    if trimmed.contains('\0') || trimmed.contains('\r') || trimmed.contains('\n') {
        return Err("O nome do preset contém caractere de controle inválido.".to_owned());
    }
    if trimmed.len() > MAX_PRESET_NAME_LEN {
        return Err(format!(
            "O nome do preset excede o limite de {MAX_PRESET_NAME_LEN} bytes."
        ));
    }
    Ok(trimmed)
}

/// Gera um slug ASCII seguro e determinístico para o identificador de um preset.
pub fn slugify_preset_id(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;

    for ch in name.chars() {
        if let Some(ascii) = fold_to_ascii_alnum(ch) {
            slug.push(ascii);
            last_dash = false;
        } else if (ch.is_whitespace() || matches!(ch, '-' | '_' | '.' | '/' | '\\'))
            && !slug.is_empty()
            && !last_dash
        {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= MAX_PRESET_SLUG_LEN {
            break;
        }
    }

    let trimmed = slug.trim_matches('-').to_owned();
    let base = if trimmed.is_empty() {
        "preset".to_owned()
    } else {
        trimmed
    };

    if is_reserved_windows_name(&base) {
        format!("preset-{base}")
    } else {
        base
    }
}

/// Valida todos os campos e invariantes de segurança de um [`ProjectPreset`].
pub fn validate_project_preset(preset: &ProjectPreset) -> Result<(), String> {
    if preset.schema_version != PROJECT_PRESET_SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada no preset: {} (esperado {PROJECT_PRESET_SCHEMA_VERSION}).",
            preset.schema_version
        ));
    }

    validate_preset_id(&preset.id)?;
    let _ = validate_preset_name(&preset.name)?;

    let expected_spec =
        JavaVersionSpec::from_major(preset.java_version.major).ok_or_else(|| {
            format!(
                "Versão Java fora da faixa suportada (1.8 a 25) no preset: {}.",
                preset.java_version.major
            )
        })?;
    if expected_spec != preset.java_version {
        return Err(format!(
            "Flag LTS inconsistente para Java {} no preset.",
            preset.java_version.major
        ));
    }

    if let Some(jdk_home) = preset.jdk_home.as_deref() {
        validate_path_field(jdk_home, "jdk_home", false)?;
    }

    if let Some(description) = preset.description.as_deref() {
        if description.contains('\0') {
            return Err("A descrição do preset contém byte NUL inválido.".to_owned());
        }
        if description.len() > MAX_DESCRIPTION_LEN {
            return Err(format!(
                "A descrição do preset excede o limite de {MAX_DESCRIPTION_LEN} bytes."
            ));
        }
    }

    if let Some(group_id) = preset.group_id.as_deref() {
        validate_java_package(group_id)?;
    }

    if let Some(artifact_version) = preset.artifact_version.as_deref() {
        validate_maven_version(artifact_version)?;
    }

    if preset.selected_modules.len() > MAX_PRESET_MODULES {
        return Err(format!(
            "O preset excede o limite máximo de {MAX_PRESET_MODULES} módulos Maven."
        ));
    }
    let _ = resolve_catalog_modules(&preset.selected_modules)?;

    if preset.manual_dependencies.len() > MAX_PRESET_MANUAL_DEPS {
        return Err(format!(
            "O preset excede o limite máximo de {MAX_PRESET_MANUAL_DEPS} dependências manuais."
        ));
    }
    for coord in &preset.manual_dependencies {
        coord.validate()?;
    }

    if preset.classpath.len() > MAX_CLASSPATH_ENTRIES {
        return Err(format!(
            "O preset excede o limite máximo de {MAX_CLASSPATH_ENTRIES} entradas de classpath."
        ));
    }
    for (index, entry) in preset.classpath.iter().enumerate() {
        validate_path_field(&entry.path, &format!("classpath.{index}.path"), true)?;
    }

    if let Some(base_dir) = preset.default_base_dir.as_deref() {
        validate_path_field(base_dir, "default_base_dir", true)?;
    }

    if let Some(cluster_id) = preset.default_cluster_id.as_deref() {
        validate_cluster_id(cluster_id)?;
    }

    if let Some(cluster_name) = preset.default_cluster_name.as_deref() {
        validate_cluster_name_text(cluster_name)?;
    }

    Ok(())
}

pub(super) fn validate_cluster_name_text(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("O nome do cluster padrão do preset não pode estar vazio.".to_owned());
    }
    if trimmed.contains('\0') || trimmed.contains('\r') || trimmed.contains('\n') {
        return Err("O nome do cluster padrão do preset contém caractere inválido.".to_owned());
    }
    if trimmed.len() > MAX_PRESET_NAME_LEN {
        return Err(format!(
            "O nome do cluster padrão do preset excede o limite de {MAX_PRESET_NAME_LEN} bytes."
        ));
    }
    Ok(trimmed)
}

fn fold_to_ascii_alnum(ch: char) -> Option<char> {
    if ch.is_ascii_alphanumeric() {
        return Some(ch.to_ascii_lowercase());
    }
    match ch {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' | 'Å' => {
            Some('a')
        }
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => Some('e'),
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => Some('i'),
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => Some('o'),
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => Some('u'),
        'ç' | 'Ç' => Some('c'),
        'ñ' | 'Ñ' => Some('n'),
        'ý' | 'ÿ' | 'Ý' => Some('y'),
        _ => None,
    }
}

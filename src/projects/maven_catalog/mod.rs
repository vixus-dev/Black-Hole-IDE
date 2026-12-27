use super::model::JavaVersionSpec;
use std::collections::HashSet;

mod offline_data;

pub use offline_data::{
    LOMBOK_VERSION, MAVEN_COMPILER_PLUGIN_VERSION, MAVEN_SUREFIRE_PLUGIN_VERSION,
    OFFLINE_MAVEN_MODULES, SPRING_BOOT_PARENT_VERSION,
};

const MAX_MAVEN_COORD_PART_LEN: usize = 128;
const MAX_MAVEN_VERSION_LEN: usize = 64;
const MAX_MAVEN_DEP_DESCRIPTION_LEN: usize = 256;

/// Categoria funcional dos módulos curados no catálogo Maven offline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MavenModuleCategory {
    Productivity,
    SpringBoot,
    Testing,
    JsonAndLogging,
    Database,
}

impl MavenModuleCategory {
    pub const fn all() -> [Self; 5] {
        [
            Self::Productivity,
            Self::SpringBoot,
            Self::Testing,
            Self::JsonAndLogging,
            Self::Database,
        ]
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Productivity => "Produtividade & Ferramentas",
            Self::SpringBoot => "Spring Boot",
            Self::Testing => "Testes",
            Self::JsonAndLogging => "JSON & Logs",
            Self::Database => "Banco de Dados (JDBC)",
        }
    }
}

/// Escopo Maven de uma dependência no `pom.xml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum MavenScope {
    #[default]
    Compile,
    Provided,
    Runtime,
    Test,
}

impl MavenScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compile => "compile",
            Self::Provided => "provided",
            Self::Runtime => "runtime",
            Self::Test => "test",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "compile" => Some(Self::Compile),
            "provided" => Some(Self::Provided),
            "runtime" => Some(Self::Runtime),
            "test" => Some(Self::Test),
            _ => None,
        }
    }

    /// Retorna o valor de `<scope>` a ser escrito no XML (`None` para `compile`, padrão do Maven).
    pub const fn xml_scope(self) -> Option<&'static str> {
        match self {
            Self::Compile => None,
            Self::Provided | Self::Runtime | Self::Test => Some(self.as_str()),
        }
    }
}

/// Coordenada Maven validada (`groupId`, `artifactId`, `version` opcional, escopo e descrição).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MavenCoordinate {
    pub group_id: String,
    pub artifact_id: String,
    pub version: Option<String>,
    pub scope: MavenScope,
    pub optional: bool,
    pub description: Option<String>,
}

impl MavenCoordinate {
    pub fn new(
        group_id: impl Into<String>,
        artifact_id: impl Into<String>,
        version: Option<String>,
        scope: MavenScope,
    ) -> Self {
        Self {
            group_id: group_id.into(),
            artifact_id: artifact_id.into(),
            version,
            scope,
            optional: false,
            description: None,
        }
    }

    /// Define ou limpa a descrição opcional da dependência (trim; vazio vira `None`).
    pub fn with_description(mut self, description: Option<String>) -> Self {
        self.description = description.and_then(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });
        self
    }

    /// Faz parsing e validação estrita de uma coordenada manual no formato
    /// `groupId:artifactId:version` com escopo opcional.
    pub fn parse_manual(raw: &str, scope: Option<MavenScope>) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(
                "A coordenada Maven não pode estar vazia. Use o formato groupId:artifactId:version."
                    .to_owned(),
            );
        }
        if raw != trimmed {
            return Err(format!(
                "A coordenada Maven não pode ter espaços nas extremidades: '{raw}'."
            ));
        }

        let parts: Vec<&str> = trimmed.split(':').collect();
        if parts.len() != 3 {
            return Err(format!(
                "Coordenada Maven inválida '{raw}'. Informe exatamente no formato groupId:artifactId:version."
            ));
        }

        let group_id = validate_maven_coordinate_part(parts[0], "groupId")?;
        let artifact_id = validate_maven_coordinate_part(parts[1], "artifactId")?;
        let version = validate_maven_version(parts[2])?;

        Ok(Self::new(
            group_id,
            artifact_id,
            Some(version.to_owned()),
            scope.unwrap_or_default(),
        ))
    }

    /// Valida todos os campos da coordenada para inclusão segura no `pom.xml`.
    pub fn validate(&self) -> Result<(), String> {
        validate_maven_coordinate_part(&self.group_id, "groupId")?;
        validate_maven_coordinate_part(&self.artifact_id, "artifactId")?;
        if let Some(version) = self.version.as_deref() {
            validate_maven_version(version)?;
        }
        if let Some(description) = self.description.as_deref() {
            validate_maven_description(description)?;
        }
        Ok(())
    }
}

/// Dependência declarada por um módulo estático do catálogo offline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MavenCatalogDependency {
    pub group_id: &'static str,
    pub artifact_id: &'static str,
    pub version: Option<&'static str>,
    pub scope: MavenScope,
    pub optional: bool,
}

impl MavenCatalogDependency {
    pub(super) const fn new(
        group_id: &'static str,
        artifact_id: &'static str,
        version: Option<&'static str>,
        scope: MavenScope,
    ) -> Self {
        Self {
            group_id,
            artifact_id,
            version,
            scope,
            optional: false,
        }
    }

    pub(super) const fn optional_runtime(
        group_id: &'static str,
        artifact_id: &'static str,
    ) -> Self {
        Self {
            group_id,
            artifact_id,
            version: None,
            scope: MavenScope::Runtime,
            optional: true,
        }
    }

    pub fn to_coordinate(self) -> MavenCoordinate {
        MavenCoordinate {
            group_id: self.group_id.to_owned(),
            artifact_id: self.artifact_id.to_owned(),
            version: self.version.map(str::to_owned),
            scope: self.scope,
            optional: self.optional,
            description: None,
        }
    }
}

/// Efeito estrutural aplicado ao scaffolding e ao `pom.xml` por um módulo do catálogo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MavenSpecialEffect {
    LombokAnnotationProcessor,
    DotenvFiles,
    SpringBootApp,
    TestingLayout,
}

/// Entrada individual do catálogo curado offline de módulos Maven.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MavenCatalogModule {
    pub id: &'static str,
    pub name: &'static str,
    pub category: MavenModuleCategory,
    pub summary: &'static str,
    pub min_java_major: Option<u16>,
    pub recommended_java: Option<JavaVersionSpec>,
    pub dependencies: &'static [MavenCatalogDependency],
    pub effects: &'static [MavenSpecialEffect],
}

impl MavenCatalogModule {
    pub fn has_effect(&self, effect: MavenSpecialEffect) -> bool {
        self.effects.contains(&effect)
    }

    pub fn min_java_spec(&self) -> Option<JavaVersionSpec> {
        self.min_java_major.and_then(JavaVersionSpec::from_major)
    }
}

/// Abstração de provedor de catálogo de dependências/módulos Maven, preparada para receber
/// busca online no Marketplace de Dependências sem acoplar o motor de scaffolding.
pub trait MavenModuleCatalogProvider {
    fn provider_id(&self) -> &'static str;
    fn modules(&self) -> &[MavenCatalogModule];

    fn find_module(&self, id: &str) -> Option<&MavenCatalogModule> {
        let needle = id.trim();
        self.modules()
            .iter()
            .find(|module| module.id.eq_ignore_ascii_case(needle))
    }

    fn search_modules(&self, query: &str) -> Vec<&MavenCatalogModule> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.modules().iter().collect();
        }
        self.modules()
            .iter()
            .filter(|module| {
                module.id.to_ascii_lowercase().contains(&needle)
                    || module.name.to_ascii_lowercase().contains(&needle)
                    || module.summary.to_ascii_lowercase().contains(&needle)
                    || module
                        .category
                        .display_name()
                        .to_ascii_lowercase()
                        .contains(&needle)
                    || module.dependencies.iter().any(|dep| {
                        dep.group_id.to_ascii_lowercase().contains(&needle)
                            || dep.artifact_id.to_ascii_lowercase().contains(&needle)
                    })
            })
            .collect()
    }
}

/// Implementação offline curada do catálogo de módulos Maven da Black Hole IDE.
#[derive(Clone, Copy, Debug, Default)]
pub struct OfflineMavenCatalog;

impl MavenModuleCatalogProvider for OfflineMavenCatalog {
    fn provider_id(&self) -> &'static str {
        "offline-curated-maven"
    }

    fn modules(&self) -> &[MavenCatalogModule] {
        OFFLINE_MAVEN_MODULES
    }
}

/// Incompatibilidade detectada entre um módulo Maven selecionado e a versão Java escolhida.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MavenCompatibilityIssue {
    pub module_id: &'static str,
    pub module_name: &'static str,
    pub selected_java: JavaVersionSpec,
    pub min_java: JavaVersionSpec,
    pub recommended_java: JavaVersionSpec,
    pub message: String,
    pub suggested_action: String,
}

/// Valida compatibilidade entre os módulos selecionados e a versão Java configurada.
pub fn validate_maven_module_compatibility<S: AsRef<str>>(
    module_ids: &[S],
    java_version: JavaVersionSpec,
) -> Vec<MavenCompatibilityIssue> {
    let catalog = OfflineMavenCatalog;
    let mut seen = HashSet::new();
    let mut issues = Vec::new();

    for raw_id in module_ids {
        let key = raw_id.as_ref().trim().to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        let Some(module) = catalog.find_module(&key) else {
            continue;
        };
        let Some(min_java) = module.min_java_spec() else {
            continue;
        };
        if java_version.major >= min_java.major {
            continue;
        }
        let recommended_java = module.recommended_java.unwrap_or(min_java);
        let message = format!(
            "{} exige {} ou superior (selecionado: {}).",
            module.name,
            min_java.display_label(),
            java_version.display_label()
        );
        let suggested_action = format!(
            "Alterar versão Java para {} ou superior.",
            recommended_java.display_label()
        );
        issues.push(MavenCompatibilityIssue {
            module_id: module.id,
            module_name: module.name,
            selected_java: java_version,
            min_java,
            recommended_java,
            message,
            suggested_action,
        });
    }

    issues
}

/// Retorna a versão Java recomendada mínima capaz de atender a todos os módulos selecionados
/// caso a versão atual seja incompatível com algum deles.
pub fn recommended_java_for_modules<S: AsRef<str>>(
    module_ids: &[S],
    current: JavaVersionSpec,
) -> Option<JavaVersionSpec> {
    let issues = validate_maven_module_compatibility(module_ids, current);
    issues.into_iter().map(|issue| issue.recommended_java).max()
}

/// Resolve módulos do catálogo offline a partir de seus IDs, rejeitando IDs desconhecidos.
pub(super) fn resolve_catalog_modules<S: AsRef<str>>(
    module_ids: &[S],
) -> Result<Vec<&'static MavenCatalogModule>, String> {
    let mut seen = HashSet::new();
    let mut resolved = Vec::new();
    for raw_id in module_ids {
        let trimmed = raw_id.as_ref().trim();
        if trimmed.is_empty() {
            return Err("ID de módulo Maven selecionado não pode estar vazio.".to_owned());
        }
        let key = trimmed.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        let module = OFFLINE_MAVEN_MODULES
            .iter()
            .find(|entry| entry.id.eq_ignore_ascii_case(&key))
            .ok_or_else(|| format!("Módulo Maven desconhecido no catálogo: '{trimmed}'."))?;
        resolved.push(module);
    }
    Ok(resolved)
}

/// Valida um `groupId` ou `artifactId` Maven (`[A-Za-z0-9._-]`, sem `..` ou pontos extremos).
pub fn validate_maven_coordinate_part<'a>(raw: &'a str, field: &str) -> Result<&'a str, String> {
    let label = format!("O campo Maven '{field}'");
    validate_maven_token(raw, &label, MAX_MAVEN_COORD_PART_LEN, false)
}

/// Valida uma string de versão Maven (`[A-Za-z0-9._+-]`, sem espaços ou `..`).
pub fn validate_maven_version(raw: &str) -> Result<&str, String> {
    validate_maven_token(raw, "A versão Maven", MAX_MAVEN_VERSION_LEN, true)
}

fn validate_maven_token<'a>(
    raw: &'a str,
    label: &str,
    max_len: usize,
    allow_plus: bool,
) -> Result<&'a str, String> {
    if raw.trim().is_empty() {
        return Err(format!("{label} não pode estar vazio(a)."));
    }
    if raw.trim() != raw {
        return Err(format!(
            "{label} não pode ter espaços nas extremidades: '{raw}'."
        ));
    }
    if raw.len() > max_len {
        return Err(format!("{label} excede o limite de {max_len} bytes."));
    }
    if raw.starts_with('.') || raw.ends_with('.') || raw.contains("..") {
        return Err(format!(
            "{label} contém ponto inicial, final ou '..' inválido: '{raw}'."
        ));
    }
    for ch in raw.chars() {
        let valid = ch.is_ascii_alphanumeric()
            || ch == '.'
            || ch == '-'
            || ch == '_'
            || (allow_plus && ch == '+');
        if !valid {
            return Err(format!(
                "{label} contém caractere inválido '{ch}' em '{raw}'."
            ));
        }
    }
    Ok(raw)
}

fn validate_maven_description(raw: &str) -> Result<(), String> {
    if raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(
            "A descrição da dependência Maven não pode conter NUL ou quebras de linha.".to_owned(),
        );
    }
    if raw.len() > MAX_MAVEN_DEP_DESCRIPTION_LEN {
        return Err(format!(
            "A descrição da dependência Maven excede o limite de {MAX_MAVEN_DEP_DESCRIPTION_LEN} bytes."
        ));
    }
    Ok(())
}

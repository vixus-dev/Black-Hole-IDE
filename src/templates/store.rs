use super::builtins::{builtin_templates, find_builtin_template, is_builtin_template_id};
use super::fs_io::{
    atomic_write_bytes, dir_exists_and_validate, ensure_not_link_or_dir, ensure_safe_dir,
    is_link_or_reparse,
};
use super::model::{
    CodeTemplate, MAX_TEMPLATE_FILE_BYTES, PostfixContext, PostfixExprKind,
    TEMPLATE_STORE_SCHEMA_VERSION, TemplateCatalogEntry, TemplateMode, TemplateOrigin,
    normalize_shortcut, validate_code_template, validate_template_id,
};
use crate::workspace::default_workspace_root;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Override persistido sobre um template embutido oficial.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuiltinTemplateOverride {
    pub shortcut: String,
    pub description: String,
    pub mode: TemplateMode,
    #[serde(default)]
    pub postfix_context: PostfixContext,
    pub body: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

impl BuiltinTemplateOverride {
    fn from_template(template: &CodeTemplate) -> Self {
        Self {
            shortcut: template.shortcut.clone(),
            description: template.description.clone(),
            mode: template.mode,
            postfix_context: template.postfix_context,
            body: template.body.clone(),
            enabled: template.enabled,
        }
    }

    fn apply_to(&self, id: &str) -> CodeTemplate {
        CodeTemplate {
            id: id.to_owned(),
            shortcut: self.shortcut.clone(),
            description: self.description.clone(),
            mode: self.mode,
            postfix_context: if self.mode == TemplateMode::Prefix {
                PostfixContext::Any
            } else {
                self.postfix_context
            },
            body: self.body.clone(),
            enabled: self.enabled,
            is_builtin: true,
        }
    }
}

/// Estado serializável global de templates (overrides de embutidos + templates personalizados).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PersistedTemplatesState {
    pub schema_version: u32,
    #[serde(default)]
    pub builtin_overrides: BTreeMap<String, BuiltinTemplateOverride>,
    #[serde(default)]
    pub custom_templates: Vec<CodeTemplate>,
}

impl Default for PersistedTemplatesState {
    fn default() -> Self {
        Self {
            schema_version: TEMPLATE_STORE_SCHEMA_VERSION,
            builtin_overrides: BTreeMap::new(),
            custom_templates: Vec::new(),
        }
    }
}

/// Catálogo resolvido de templates (embutidos curados + overrides + personalizados).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateCatalog {
    state: PersistedTemplatesState,
}

impl TemplateCatalog {
    pub fn from_defaults() -> Self {
        Self {
            state: PersistedTemplatesState::default(),
        }
    }

    pub fn from_persisted_state(state: PersistedTemplatesState) -> Result<Self, String> {
        if state.schema_version != TEMPLATE_STORE_SCHEMA_VERSION {
            return Err(format!(
                "Versão de schema de templates não suportada: {}.",
                state.schema_version
            ));
        }
        for (id, ov) in &state.builtin_overrides {
            if !is_builtin_template_id(id) {
                return Err(format!(
                    "Override referencia template embutido desconhecido: '{id}'."
                ));
            }
            validate_code_template(&ov.apply_to(id))?;
        }
        let mut seen_custom_ids = HashSet::new();
        for custom in &state.custom_templates {
            validate_template_id(&custom.id)?;
            if is_builtin_template_id(&custom.id) {
                return Err(format!(
                    "Template personalizado usa identificador reservado: '{}'.",
                    custom.id
                ));
            }
            if !seen_custom_ids.insert(custom.id.to_ascii_lowercase()) {
                return Err(format!(
                    "Identificador de template personalizado duplicado: '{}'.",
                    custom.id
                ));
            }
            validate_code_template(custom)?;
        }
        Ok(Self { state })
    }

    pub fn persisted_state(&self) -> &PersistedTemplatesState {
        &self.state
    }

    /// Lista todos os templates do catálogo (embutidos com eventual override + personalizados).
    pub fn list_entries(&self) -> Vec<TemplateCatalogEntry> {
        let mut entries = Vec::new();
        for builtin in builtin_templates() {
            if let Some(ov) = self.state.builtin_overrides.get(&builtin.id) {
                entries.push(TemplateCatalogEntry {
                    template: ov.apply_to(&builtin.id),
                    origin: TemplateOrigin::BuiltinOverridden,
                });
            } else {
                entries.push(TemplateCatalogEntry {
                    template: builtin,
                    origin: TemplateOrigin::Builtin,
                });
            }
        }
        let mut customs = self.state.custom_templates.clone();
        customs.sort_by(|a, b| {
            a.shortcut
                .to_ascii_lowercase()
                .cmp(&b.shortcut.to_ascii_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        for mut custom in customs {
            custom.is_builtin = false;
            entries.push(TemplateCatalogEntry {
                template: custom,
                origin: TemplateOrigin::Custom,
            });
        }
        entries
    }

    pub fn find_by_id(&self, id: &str) -> Option<TemplateCatalogEntry> {
        self.list_entries()
            .into_iter()
            .find(|entry| entry.template.id == id)
    }

    /// Retorna templates Prefix ativos cujo atalho casa com `prefix` (vazio lista todos ativos).
    pub fn matching_prefix(&self, prefix: &str) -> Vec<CodeTemplate> {
        let needle = prefix.trim().to_ascii_lowercase();
        let mut matches: Vec<CodeTemplate> = self
            .list_entries()
            .into_iter()
            .map(|entry| entry.template)
            .filter(|tpl| {
                tpl.enabled
                    && tpl.mode == TemplateMode::Prefix
                    && (needle.is_empty() || tpl.shortcut.to_ascii_lowercase().starts_with(&needle))
            })
            .collect();
        matches.sort_by(|a, b| {
            let a_exact = !needle.is_empty() && a.shortcut.eq_ignore_ascii_case(&needle);
            let b_exact = !needle.is_empty() && b.shortcut.eq_ignore_ascii_case(&needle);
            b_exact.cmp(&a_exact).then_with(|| {
                a.shortcut
                    .to_ascii_lowercase()
                    .cmp(&b.shortcut.to_ascii_lowercase())
            })
        });
        matches
    }

    /// Retorna templates Postfix ativos compatíveis com `expr_kind` e prefixo após `.`.
    pub fn matching_postfix(
        &self,
        shortcut_prefix: &str,
        expr_kind: PostfixExprKind,
    ) -> Vec<CodeTemplate> {
        let needle = normalize_shortcut(shortcut_prefix).to_ascii_lowercase();
        let mut matches: Vec<CodeTemplate> = self
            .list_entries()
            .into_iter()
            .map(|entry| entry.template)
            .filter(|tpl| {
                tpl.enabled
                    && tpl.mode == TemplateMode::Postfix
                    && tpl.postfix_context.matches_expr_kind(expr_kind)
                    && (needle.is_empty() || tpl.shortcut.to_ascii_lowercase().starts_with(&needle))
            })
            .collect();
        matches.sort_by(|a, b| {
            let a_exact = !needle.is_empty() && a.shortcut.eq_ignore_ascii_case(&needle);
            let b_exact = !needle.is_empty() && b.shortcut.eq_ignore_ascii_case(&needle);
            b_exact.cmp(&a_exact).then_with(|| {
                a.shortcut
                    .to_ascii_lowercase()
                    .cmp(&b.shortcut.to_ascii_lowercase())
            })
        });
        matches
    }

    /// Ativa ou desativa um template (embutido ou personalizado).
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        if let Some(builtin) = find_builtin_template(id) {
            let mut current = self
                .state
                .builtin_overrides
                .get(id)
                .map_or_else(|| builtin.clone(), |ov| ov.apply_to(id));
            current.enabled = enabled;
            if current == builtin {
                self.state.builtin_overrides.remove(id);
            } else {
                self.state.builtin_overrides.insert(
                    id.to_owned(),
                    BuiltinTemplateOverride::from_template(&current),
                );
            }
            return Ok(());
        }
        if let Some(custom) = self
            .state
            .custom_templates
            .iter_mut()
            .find(|item| item.id == id)
        {
            custom.enabled = enabled;
            return Ok(());
        }
        Err(format!("Template '{id}' não encontrado no catálogo."))
    }

    /// Cria ou atualiza um template personalizado, ou registra override sobre um embutido existente.
    pub fn upsert_template(&mut self, mut template: CodeTemplate) -> Result<CodeTemplate, String> {
        template.shortcut = normalize_shortcut(&template.shortcut);
        if template.mode == TemplateMode::Prefix {
            template.postfix_context = PostfixContext::Any;
        }
        validate_code_template(&template)?;

        if let Some(builtin) = find_builtin_template(&template.id) {
            template.is_builtin = true;
            if template == builtin {
                self.state.builtin_overrides.remove(&template.id);
            } else {
                self.state.builtin_overrides.insert(
                    template.id.clone(),
                    BuiltinTemplateOverride::from_template(&template),
                );
            }
            return Ok(template);
        }

        template.is_builtin = false;
        if template.id.trim().is_empty() {
            template.id = self.allocate_custom_id(&template.shortcut, template.mode);
        } else {
            validate_template_id(&template.id)?;
            if is_builtin_template_id(&template.id) {
                return Err(format!(
                    "O identificador '{}' pertence a um template embutido.",
                    template.id
                ));
            }
        }

        if let Some(existing) = self
            .state
            .custom_templates
            .iter_mut()
            .find(|item| item.id == template.id)
        {
            *existing = template.clone();
        } else {
            self.state.custom_templates.push(template.clone());
        }
        Ok(template)
    }

    /// Duplica qualquer template (embutido ou personalizado) como novo template personalizado.
    pub fn duplicate_template(
        &mut self,
        source_id: &str,
        new_shortcut: Option<&str>,
    ) -> Result<CodeTemplate, String> {
        let source = self
            .find_by_id(source_id)
            .ok_or_else(|| format!("Template '{source_id}' não encontrado para duplicação."))?
            .template;
        let shortcut = new_shortcut
            .map(normalize_shortcut)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}_copy", source.shortcut));
        let mut copy = CodeTemplate::new_custom(
            String::new(),
            shortcut,
            format!("{} (cópia)", source.description),
            source.mode,
            source.postfix_context,
            source.body,
        );
        copy.enabled = source.enabled;
        self.upsert_template(copy)
    }

    /// Remove um template personalizado (rejeita templates embutidos).
    pub fn delete_custom(&mut self, id: &str) -> Result<(), String> {
        if is_builtin_template_id(id) {
            return Err(
                "Templates embutidos não podem ser excluídos; desative-os ou restaure o padrão."
                    .to_owned(),
            );
        }
        let before = self.state.custom_templates.len();
        self.state.custom_templates.retain(|item| item.id != id);
        if self.state.custom_templates.len() == before {
            return Err(format!("Template personalizado '{id}' não encontrado."));
        }
        Ok(())
    }

    /// Restaura um template embutido individual ao seu valor padrão de fábrica.
    pub fn restore_builtin(&mut self, id: &str) -> Result<(), String> {
        if !is_builtin_template_id(id) {
            return Err(format!(
                "O template '{id}' não é um template embutido restaurável."
            ));
        }
        self.state.builtin_overrides.remove(id);
        Ok(())
    }

    /// Restaura todos os templates embutidos aos padrões originais (mantendo personalizados).
    pub fn restore_all_builtins(&mut self) {
        self.state.builtin_overrides.clear();
    }

    /// Restaura todo o catálogo ao estado de fábrica (opcionalmente removendo personalizados).
    pub fn reset_to_defaults(&mut self, remove_custom: bool) {
        self.state.builtin_overrides.clear();
        if remove_custom {
            self.state.custom_templates.clear();
        }
    }

    fn allocate_custom_id(&self, shortcut: &str, mode: TemplateMode) -> String {
        let slug_base: String = shortcut
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                    ch.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let prefix = format!("custom-{}-{}", mode.as_str(), slug_base);
        let used: HashSet<String> = self
            .state
            .custom_templates
            .iter()
            .map(|t| t.id.to_ascii_lowercase())
            .collect();
        if !used.contains(&prefix) && !is_builtin_template_id(&prefix) {
            return prefix;
        }
        let mut suffix = 2usize;
        loop {
            let candidate = format!("{prefix}-{suffix}");
            if !used.contains(&candidate) && !is_builtin_template_id(&candidate) {
                return candidate;
            }
            suffix += 1;
        }
    }
}

/// Armazenamento global de templates em `<root>/templates/catalog.json` (sem tocar pastas de projetos).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateStore {
    root: PathBuf,
}

impl TemplateStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn default_global() -> Self {
        Self::new(default_workspace_root())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn templates_dir(&self) -> PathBuf {
        self.root.join("templates")
    }

    pub fn catalog_file_path(&self) -> PathBuf {
        self.templates_dir().join("catalog.json")
    }

    /// Carrega o catálogo global do disco, retornando padrões de fábrica se o arquivo não existir.
    pub fn load_catalog(&self) -> Result<TemplateCatalog, String> {
        let dir = self.templates_dir();
        if dir_exists_and_validate(&dir)? {
            let path = self.catalog_file_path();
            match fs::symlink_metadata(&path) {
                Ok(meta) => {
                    if is_link_or_reparse(&meta) || !meta.is_file() {
                        return Err(format!(
                            "Arquivo de templates inválido ou link simbólico: {}.",
                            path.display()
                        ));
                    }
                    if meta.len() > MAX_TEMPLATE_FILE_BYTES {
                        return Err(format!(
                            "Arquivo de templates excede o limite de {MAX_TEMPLATE_FILE_BYTES} bytes: {}.",
                            path.display()
                        ));
                    }
                    let mut file = File::open(&path).map_err(|err| {
                        format!("Não foi possível abrir {}: {err}.", path.display())
                    })?;
                    let mut raw = String::new();
                    file.read_to_string(&mut raw).map_err(|err| {
                        format!("Não foi possível ler {}: {err}.", path.display())
                    })?;
                    let state: PersistedTemplatesState =
                        serde_json::from_str(&raw).map_err(|err| {
                            format!(
                                "Falha ao interpretar catálogo de templates em {}: {err}.",
                                path.display()
                            )
                        })?;
                    TemplateCatalog::from_persisted_state(state)
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    Ok(TemplateCatalog::from_defaults())
                }
                Err(err) => Err(format!(
                    "Não foi possível consultar {}: {err}.",
                    path.display()
                )),
            }
        } else {
            Ok(TemplateCatalog::from_defaults())
        }
    }

    /// Salva overrides e templates personalizados globalmente de forma atômica.
    pub fn save_catalog(&self, catalog: &TemplateCatalog) -> Result<(), String> {
        let _ = TemplateCatalog::from_persisted_state(catalog.persisted_state().clone())?;
        let dir = self.templates_dir();
        ensure_safe_dir(&dir)?;
        let path = self.catalog_file_path();
        ensure_not_link_or_dir(&path)?;
        let json = serde_json::to_string_pretty(catalog.persisted_state())
            .map_err(|err| format!("Falha ao serializar catálogo de templates: {err}."))?;
        if json.len() as u64 > MAX_TEMPLATE_FILE_BYTES {
            return Err(format!(
                "Catálogo de templates serializado excede {MAX_TEMPLATE_FILE_BYTES} bytes."
            ));
        }
        atomic_write_bytes(&path, json.as_bytes())
    }

    /// Restaura o catálogo ao padrão e persiste imediatamente no armazenamento global.
    pub fn restore_defaults_and_save(
        &self,
        remove_custom: bool,
    ) -> Result<TemplateCatalog, String> {
        let mut catalog = self
            .load_catalog()
            .unwrap_or_else(|_| TemplateCatalog::from_defaults());
        catalog.reset_to_defaults(remove_custom);
        self.save_catalog(&catalog)?;
        Ok(catalog)
    }
}

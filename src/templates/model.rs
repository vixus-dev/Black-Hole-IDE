use std::ops::Range;

/// Versão atual do schema de persistência global do catálogo de templates.
pub const TEMPLATE_STORE_SCHEMA_VERSION: u32 = 1;

/// Limite máximo de tamanho aceito para o arquivo global de templates (1 MiB).
pub const MAX_TEMPLATE_FILE_BYTES: u64 = 1024 * 1024;

/// Comprimento máximo em bytes UTF-8 para o identificador de um template.
pub const MAX_TEMPLATE_ID_LEN: usize = 80;

/// Comprimento máximo em bytes UTF-8 para o atalho de um template.
pub const MAX_TEMPLATE_SHORTCUT_LEN: usize = 64;

/// Comprimento máximo em bytes UTF-8 para a descrição de um template.
pub const MAX_TEMPLATE_DESCRIPTION_LEN: usize = 256;

/// Comprimento máximo em bytes UTF-8 para o corpo de um template.
pub const MAX_TEMPLATE_BODY_LEN: usize = 32 * 1024;

/// Modo de ativação/expansão do template de código.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum TemplateMode {
    /// Template ativado antes do cursor (ex.: `sysout`, `fori`, `main`).
    Prefix,
    /// Template ativado após `.` reescrevendo `${expr}` (ex.: `.for`, `.fori`, `.ifn`).
    Postfix,
}

impl TemplateMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prefix => "prefix",
            Self::Postfix => "postfix",
        }
    }

    pub fn label_pt(self) -> &'static str {
        match self {
            Self::Prefix => "Prefix",
            Self::Postfix => "Postfix",
        }
    }
}

/// Filtro de compatibilidade da expressão alvo para templates Postfix.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PostfixContext {
    /// Qualquer expressão Java válida (ex.: `.sout`, `.var`, `.return`, `.try`, `.cast`, `.par`).
    #[default]
    Any,
    /// Expressão numérica inteira/primitiva compatível com contagem (ex.: `.fori`, `.forr`).
    Numeric,
    /// Expressão booleana (ex.: `.if`).
    Boolean,
    /// Array ou `Iterable` / `Collection` (ex.: `.for`).
    IterableOrArray,
    /// Referência anulável (exclui tipos primitivos conhecidos; ex.: `.ifn`, `.inn`).
    Reference,
}

impl PostfixContext {
    pub const ALL: [Self; 5] = [
        Self::Any,
        Self::Numeric,
        Self::Boolean,
        Self::IterableOrArray,
        Self::Reference,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Numeric => "numeric",
            Self::Boolean => "boolean",
            Self::IterableOrArray => "iterable_or_array",
            Self::Reference => "reference",
        }
    }

    pub fn label_pt(self) -> &'static str {
        match self {
            Self::Any => "Qualquer expressão",
            Self::Numeric => "Numérico (int, long, ...)",
            Self::Boolean => "Booleano (boolean, Boolean)",
            Self::IterableOrArray => "Iterable ou Array",
            Self::Reference => "Referência (não primitivo)",
        }
    }
}

/// Classificação inferida de uma expressão Java capturada antes do `.` no modo Postfix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PostfixExprKind {
    /// Tipo ainda não determinado estaticamente sem servidor semântico.
    #[default]
    Unknown,
    Numeric,
    Boolean,
    IterableOrArray,
    Reference,
}

impl PostfixContext {
    /// Verifica se o filtro do template Postfix é compatível com a expressão analisada.
    pub fn matches_expr_kind(self, kind: PostfixExprKind) -> bool {
        matches!(
            (self, kind),
            (Self::Any, _)
                | (_, PostfixExprKind::Unknown)
                | (Self::Numeric, PostfixExprKind::Numeric)
                | (Self::Boolean, PostfixExprKind::Boolean)
                | (Self::IterableOrArray, PostfixExprKind::IterableOrArray)
                | (
                    Self::Reference,
                    PostfixExprKind::Reference | PostfixExprKind::IterableOrArray
                )
        )
    }
}

/// Origem de um template listado no catálogo resolvido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateOrigin {
    Builtin,
    BuiltinOverridden,
    Custom,
}

/// Definição completa de um template de código Java (Prefix ou Postfix).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CodeTemplate {
    pub id: String,
    pub shortcut: String,
    pub description: String,
    pub mode: TemplateMode,
    #[serde(default)]
    pub postfix_context: PostfixContext,
    pub body: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub is_builtin: bool,
}

fn default_true() -> bool {
    true
}

impl CodeTemplate {
    /// Cria um novo template de usuário com identificador explícito (ou vazio para alocação automática).
    pub fn new_custom(
        id: impl Into<String>,
        shortcut: impl Into<String>,
        description: impl Into<String>,
        mode: TemplateMode,
        postfix_context: PostfixContext,
        body: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            shortcut: normalize_shortcut(shortcut.into().as_str()),
            description: description.into(),
            mode,
            postfix_context: if mode == TemplateMode::Prefix {
                PostfixContext::Any
            } else {
                postfix_context
            },
            body: body.into(),
            enabled: true,
            is_builtin: false,
        }
    }

    /// Retorna o atalho formatado para exibição (com `.` prefixado no modo Postfix).
    pub fn display_shortcut(&self) -> String {
        match self.mode {
            TemplateMode::Prefix => self.shortcut.clone(),
            TemplateMode::Postfix => format!(".{}", self.shortcut),
        }
    }
}

/// Entrada resolvida do catálogo incluindo origem (`Builtin`, `BuiltinOverridden`, `Custom`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateCatalogEntry {
    pub template: CodeTemplate,
    pub origin: TemplateOrigin,
}

/// Ocorrência individual de um campo vinculado dentro do texto expandido (bytes UTF-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabstopOccurrence {
    pub byte_range: Range<usize>,
}

/// Grupo espelhado de tabstop na expansão, compartilhado por todas as ocorrências do mesmo nome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabstopGroup {
    pub id: String,
    pub initial_value: String,
    pub suggestions: Vec<String>,
    pub occurrences: Vec<TabstopOccurrence>,
}

/// Resultado pronto de uma expansão de template para inserção e Edição Vinculada (`#50`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateExpansion {
    pub text: String,
    pub cursor_offset: usize,
    pub tabstops: Vec<TabstopGroup>,
}

/// Contexto opcional para expandir um template em uma posição do documento.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TemplateExpandContext<'a> {
    pub source: &'a str,
    pub cursor_byte: usize,
    pub base_indent: &'a str,
    pub postfix_expr: Option<&'a str>,
    pub line_ending: Option<&'a str>,
}

/// Normaliza o atalho removendo espaços e eventual `.` inicial no caso Postfix.
pub fn normalize_shortcut(raw: &str) -> String {
    raw.trim().trim_start_matches('.').to_owned()
}

/// Valida identificador de template para uso seguro como chave persistida.
pub fn validate_template_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("O identificador do template não pode estar vazio.".to_owned());
    }
    if id.len() > MAX_TEMPLATE_ID_LEN {
        return Err(format!(
            "O identificador do template excede {MAX_TEMPLATE_ID_LEN} bytes."
        ));
    }
    if id.trim() != id || id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return Err(format!("Identificador de template inválido: '{id}'."));
    }
    if !id
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
    {
        return Err(format!(
            "O identificador do template aceita apenas ASCII alfanumérico, '-' e '_': '{id}'."
        ));
    }
    Ok(())
}

/// Valida campos estruturais de um [`CodeTemplate`].
pub fn validate_code_template(template: &CodeTemplate) -> Result<(), String> {
    let shortcut = template.shortcut.trim();
    if shortcut.is_empty() {
        return Err("O atalho do template não pode estar vazio.".to_owned());
    }
    if shortcut.len() > MAX_TEMPLATE_SHORTCUT_LEN {
        return Err(format!(
            "O atalho do template excede {MAX_TEMPLATE_SHORTCUT_LEN} bytes."
        ));
    }
    if !shortcut
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
        || !shortcut
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
    {
        return Err(format!(
            "Atalho de template inválido '{shortcut}': deve iniciar com letra ou '_' e conter apenas letras, dígitos, '_' ou '-'."
        ));
    }
    let desc = template.description.trim();
    if desc.is_empty() {
        return Err("A descrição do template não pode estar vazia.".to_owned());
    }
    if desc.len() > MAX_TEMPLATE_DESCRIPTION_LEN {
        return Err(format!(
            "A descrição do template excede {MAX_TEMPLATE_DESCRIPTION_LEN} bytes."
        ));
    }
    if template.body.is_empty() {
        return Err("O corpo do template não pode estar vazio.".to_owned());
    }
    if template.body.len() > MAX_TEMPLATE_BODY_LEN {
        return Err(format!(
            "O corpo do template excede {MAX_TEMPLATE_BODY_LEN} bytes."
        ));
    }
    super::parser::validate_template_syntax(&template.body, template.mode)?;
    Ok(())
}

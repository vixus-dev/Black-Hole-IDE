//! Motor de Templates de Código Java (Prefix e Postfix), análise de escopo por recência,
//! catálogo curado embutido e persistência global.
//!
//! Mantém fronteira estrita de domínio (sem dependência de `eframe`/`egui` ou `crate::app`).

#![allow(dead_code)]

mod builtins;
mod fs_io;
mod model;
mod parser;
mod scope;
mod scope_java;
mod scope_lexer;
mod scope_types;
mod store;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use builtins::{builtin_templates, find_builtin_template, is_builtin_template_id};
#[allow(unused_imports)]
pub use model::{
    CodeTemplate, MAX_TEMPLATE_BODY_LEN, MAX_TEMPLATE_DESCRIPTION_LEN, MAX_TEMPLATE_FILE_BYTES,
    MAX_TEMPLATE_ID_LEN, MAX_TEMPLATE_SHORTCUT_LEN, PostfixContext, PostfixExprKind,
    TEMPLATE_STORE_SCHEMA_VERSION, TabstopGroup, TabstopOccurrence, TemplateCatalogEntry,
    TemplateExpandContext, TemplateExpansion, TemplateMode, TemplateOrigin, normalize_shortcut,
    validate_code_template, validate_template_id,
};
#[allow(unused_imports)]
pub use parser::{
    ParsedTemplate, TemplateSegment, expand_template, parse_template_body, validate_template_syntax,
};
#[allow(unused_imports)]
pub use scope::{
    IterationInference, PostfixTrigger, PrefixTrigger, ScopeSnapshot, ScopedVariable,
    analyze_scope, extract_postfix_trigger, extract_prefix_trigger, is_inside_comment_or_string,
    line_base_indent,
};
#[allow(unused_imports)]
pub use store::{BuiltinTemplateOverride, PersistedTemplatesState, TemplateCatalog, TemplateStore};

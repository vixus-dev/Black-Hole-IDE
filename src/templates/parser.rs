use super::model::{
    CodeTemplate, TabstopGroup, TabstopOccurrence, TemplateExpandContext, TemplateExpansion,
    TemplateMode,
};
use super::scope::{IterationInference, ScopeSnapshot, analyze_scope};
use std::collections::HashMap;

/// Segmento AST resultante do parsing de um corpo de template estilo Eclipse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateSegment {
    Text(String),
    Cursor,
    Expr,
    ElementType,
    IterableElement,
    KeyType,
    ValueType,
    Field {
        name: String,
        default_value: Option<String>,
    },
    LocalVar {
        name: String,
        type_constraints: Vec<String>,
    },
}

/// Corpo parseado e validado de um template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedTemplate {
    pub segments: Vec<TemplateSegment>,
}

/// Valida a sintaxe de variáveis e diretivas de um corpo de template.
pub fn validate_template_syntax(body: &str, mode: TemplateMode) -> Result<(), String> {
    let parsed = parse_template_body(body)?;
    if mode == TemplateMode::Prefix
        && parsed
            .segments
            .iter()
            .any(|seg| matches!(seg, TemplateSegment::Expr))
    {
        return Err("A variável '${expr}' é exclusiva de templates Postfix.".to_owned());
    }
    Ok(())
}

/// Faz o parsing de um corpo de template estilo Eclipse (`${cursor}`, `${expr}`, `${nome:var(Tipo)}`, etc.).
pub fn parse_template_body(body: &str) -> Result<ParsedTemplate, String> {
    let mut segments = Vec::new();
    let mut text_buf = String::new();
    let bytes = body.as_bytes();
    let mut idx = 0usize;

    while idx < bytes.len() {
        if bytes[idx] == b'$' {
            if idx + 1 < bytes.len() && bytes[idx + 1] == b'$' {
                text_buf.push('$');
                idx += 2;
                continue;
            }
            if idx + 1 < bytes.len() && bytes[idx + 1] == b'{' {
                if !text_buf.is_empty() {
                    segments.push(TemplateSegment::Text(std::mem::take(&mut text_buf)));
                }
                let close_rel = body[idx + 2..]
                    .find('}')
                    .ok_or_else(|| "Variável '${...}' sem chave de fechamento '}'.".to_owned())?;
                let inner = &body[idx + 2..idx + 2 + close_rel];
                let seg = parse_variable_tag(inner)?;
                segments.push(seg);
                idx += 2 + close_rel + 1;
                continue;
            }
        }
        let ch = body[idx..].chars().next().unwrap_or('$');
        text_buf.push(ch);
        idx += ch.len_utf8();
    }

    if !text_buf.is_empty() {
        segments.push(TemplateSegment::Text(text_buf));
    }

    Ok(ParsedTemplate { segments })
}

fn parse_variable_tag(raw: &str) -> Result<TemplateSegment, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Variável de template vazia '${}' não é permitida.".to_owned());
    }
    match trimmed {
        "cursor" => return Ok(TemplateSegment::Cursor),
        "expr" => return Ok(TemplateSegment::Expr),
        "element_type" => return Ok(TemplateSegment::ElementType),
        "iterable_element" => return Ok(TemplateSegment::IterableElement),
        "key_type" => return Ok(TemplateSegment::KeyType),
        "value_type" => return Ok(TemplateSegment::ValueType),
        _ => {}
    }

    if let Some((raw_name, raw_spec)) = trimmed.split_once(':') {
        let name = validate_var_name(raw_name.trim())?;
        let spec = raw_spec.trim();
        if spec == "localVar" {
            return Ok(TemplateSegment::LocalVar {
                name,
                type_constraints: Vec::new(),
            });
        }
        if let Some(constraints) = parse_var_constraints(spec)? {
            return Ok(TemplateSegment::LocalVar {
                name,
                type_constraints: constraints,
            });
        }
        return Ok(TemplateSegment::Field {
            name,
            default_value: Some(spec.to_owned()),
        });
    }

    let name = validate_var_name(trimmed)?;
    Ok(TemplateSegment::Field {
        name,
        default_value: None,
    })
}

fn validate_var_name(name: &str) -> Result<String, String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        || !name
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
    {
        return Err(format!(
            "Nome de variável inválido no template: '${{{name}}}'."
        ));
    }
    Ok(name.to_owned())
}

fn parse_var_constraints(spec: &str) -> Result<Option<Vec<String>>, String> {
    let rest = if let Some(inner) = spec.strip_prefix("var(") {
        inner
    } else if let Some(inner) = spec.strip_prefix("localVar(") {
        inner
    } else {
        return Ok(None);
    };
    let inner = rest
        .strip_suffix(')')
        .ok_or_else(|| format!("Especificação de tipo sem ')' em '{spec}'."))?;
    let mut constraints = Vec::new();
    for item in inner.split(',') {
        let cleaned = item.trim();
        if !cleaned.is_empty() {
            constraints.push(cleaned.to_owned());
        }
    }
    Ok(Some(constraints))
}

/// Expande um [`CodeTemplate`] no contexto fornecido, preservando indentação e montando tabstops.
pub fn expand_template(
    template: &CodeTemplate,
    ctx: TemplateExpandContext<'_>,
) -> Result<TemplateExpansion, String> {
    let parsed = parse_template_body(&template.body)?;
    if template.mode == TemplateMode::Postfix && ctx.postfix_expr.is_none() {
        return Err("Templates Postfix exigem expressão capturada antes do ponto.".to_owned());
    }

    let scope = if ctx.source.is_empty() {
        ScopeSnapshot::default()
    } else {
        analyze_scope(ctx.source, ctx.cursor_byte)
    };

    let iteration = infer_iteration_context(&parsed, &scope, ctx.postfix_expr);
    let line_ending = ctx
        .line_ending
        .unwrap_or_else(|| detect_line_ending(ctx.source));

    let mut out = String::new();
    let mut cursor_offset: Option<usize> = None;
    let mut groups: Vec<TabstopGroup> = Vec::new();
    let mut group_indices: HashMap<String, usize> = HashMap::new();

    for segment in &parsed.segments {
        match segment {
            TemplateSegment::Text(text) => {
                push_with_indent(&mut out, text, ctx.base_indent, line_ending);
            }
            TemplateSegment::Cursor => {
                if cursor_offset.is_none() {
                    cursor_offset = Some(out.len());
                }
            }
            TemplateSegment::Expr => {
                if let Some(expr) = ctx.postfix_expr {
                    out.push_str(expr);
                }
            }
            TemplateSegment::ElementType => {
                emit_tabstop(
                    &mut out,
                    &mut groups,
                    &mut group_indices,
                    "element_type",
                    &iteration.element_type,
                    Vec::new(),
                );
            }
            TemplateSegment::IterableElement => {
                emit_tabstop(
                    &mut out,
                    &mut groups,
                    &mut group_indices,
                    "iterable_element",
                    &iteration.element_name,
                    Vec::new(),
                );
            }
            TemplateSegment::KeyType => {
                emit_tabstop(
                    &mut out,
                    &mut groups,
                    &mut group_indices,
                    "key_type",
                    &iteration.key_type,
                    Vec::new(),
                );
            }
            TemplateSegment::ValueType => {
                emit_tabstop(
                    &mut out,
                    &mut groups,
                    &mut group_indices,
                    "value_type",
                    &iteration.value_type,
                    Vec::new(),
                );
            }
            TemplateSegment::Field {
                name,
                default_value,
            } => {
                let fallback = default_value.as_deref().unwrap_or(name.as_str());
                emit_tabstop(
                    &mut out,
                    &mut groups,
                    &mut group_indices,
                    name,
                    fallback,
                    Vec::new(),
                );
            }
            TemplateSegment::LocalVar {
                name,
                type_constraints,
            } => {
                let suggestions = scope.candidates_for(type_constraints);
                let initial = suggestions
                    .first()
                    .map_or(name.as_str(), String::as_str)
                    .to_owned();
                emit_tabstop(
                    &mut out,
                    &mut groups,
                    &mut group_indices,
                    name,
                    &initial,
                    suggestions,
                );
            }
        }
    }

    Ok(TemplateExpansion {
        cursor_offset: cursor_offset.unwrap_or(out.len()),
        text: out,
        tabstops: groups,
    })
}

fn infer_iteration_context(
    parsed: &ParsedTemplate,
    scope: &ScopeSnapshot,
    postfix_expr: Option<&str>,
) -> IterationInference {
    if let Some(expr) = postfix_expr {
        return scope.infer_iteration_info(expr);
    }
    for segment in &parsed.segments {
        if let TemplateSegment::LocalVar {
            type_constraints, ..
        } = segment
            && type_constraints.iter().any(|c| {
                matches!(
                    c.as_str(),
                    "Iterable" | "Collection" | "List" | "Set" | "array" | "Map"
                )
            })
            && let Some(candidate) = scope.candidates_for(type_constraints).into_iter().next()
        {
            return scope.infer_iteration_info(&candidate);
        }
    }
    IterationInference::default()
}

fn emit_tabstop(
    out: &mut String,
    groups: &mut Vec<TabstopGroup>,
    group_indices: &mut HashMap<String, usize>,
    id: &str,
    initial_value: &str,
    suggestions: Vec<String>,
) {
    let group_idx = if let Some(&existing) = group_indices.get(id) {
        existing
    } else {
        let new_idx = groups.len();
        groups.push(TabstopGroup {
            id: id.to_owned(),
            initial_value: initial_value.to_owned(),
            suggestions,
            occurrences: Vec::new(),
        });
        group_indices.insert(id.to_owned(), new_idx);
        new_idx
    };

    let start = out.len();
    let value_to_emit = &groups[group_idx].initial_value;
    out.push_str(value_to_emit);
    let end = out.len();
    groups[group_idx].occurrences.push(TabstopOccurrence {
        byte_range: start..end,
    });
}

fn push_with_indent(out: &mut String, text: &str, base_indent: &str, line_ending: &str) {
    let normalized = text.replace("\r\n", "\n");
    let mut parts = normalized.split('\n').peekable();
    let mut first = true;
    while let Some(part) = parts.next() {
        if !first {
            out.push_str(line_ending);
            let is_truly_empty_line = part.is_empty() && parts.peek().is_some();
            if !base_indent.is_empty() && !is_truly_empty_line {
                out.push_str(base_indent);
            }
        }
        out.push_str(part);
        first = false;
    }
}

fn detect_line_ending(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

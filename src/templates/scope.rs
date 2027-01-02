use super::model::PostfixExprKind;
use super::scope_java::{
    find_matching_paren, is_statement_start, looks_like_method_header, maybe_record_citation,
    parse_param_or_header_decls, parse_statement_declarations, record_citations_excluding,
    record_citations_in_slice, upsert_scope_var,
};
use super::scope_lexer::{TokKind, floor_char_boundary, is_escaped_at, tokenize_java};
use super::scope_types::{
    classify_scoped_variable, is_numeric_literal, iteration_from_variable, simple_type_name,
    singularize_identifier, variable_matches_constraint,
};
use std::collections::HashMap;
use std::ops::Range;

/// Variável visível no escopo Java analisado, com recência de declaração/citação.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopedVariable {
    pub name: String,
    pub raw_type: String,
    pub base_type: String,
    pub is_array: bool,
    pub type_args: Vec<String>,
    pub declared_offset: usize,
    pub last_seen_offset: usize,
}

/// Inferência de tipos e nomes de elemento para iterações (`foreach` / `formap` / `.for`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IterationInference {
    pub element_type: String,
    pub element_name: String,
    pub key_type: String,
    pub value_type: String,
}

impl Default for IterationInference {
    fn default() -> Self {
        Self {
            element_type: "Object".to_owned(),
            element_name: "item".to_owned(),
            key_type: "Object".to_owned(),
            value_type: "Object".to_owned(),
        }
    }
}

/// Resultado da análise de escopo até a posição do cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScopeSnapshot {
    pub variables: Vec<ScopedVariable>,
}

impl ScopeSnapshot {
    /// Retorna nomes das variáveis compatíveis ordenados por recência (última citada/declarada primeiro).
    pub fn candidates_for(&self, type_constraints: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for var in &self.variables {
            if (type_constraints.is_empty()
                || type_constraints
                    .iter()
                    .any(|constraint| variable_matches_constraint(var, constraint)))
                && !out.contains(&var.name)
            {
                out.push(var.name.clone());
            }
        }
        out
    }

    pub fn find_variable(&self, name: &str) -> Option<&ScopedVariable> {
        self.variables.iter().find(|var| var.name == name)
    }

    /// Classifica a expressão capturada antes do `.` para filtrar templates Postfix.
    pub fn infer_expr_kind(&self, expr: &str) -> PostfixExprKind {
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            return PostfixExprKind::Unknown;
        }
        if matches!(trimmed, "true" | "false")
            || trimmed.starts_with('!')
            || trimmed.contains("==")
            || trimmed.contains("!=")
            || trimmed.contains("&&")
            || trimmed.contains("||")
        {
            return PostfixExprKind::Boolean;
        }
        if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
            return PostfixExprKind::Reference;
        }
        if is_numeric_literal(trimmed) {
            return PostfixExprKind::Numeric;
        }
        if trimmed.starts_with("new ") {
            if trimmed.contains('[') {
                return PostfixExprKind::IterableOrArray;
            }
            if let Some(after_new) = trimmed.strip_prefix("new ") {
                let ctor_base = after_new.split(['<', '(', '[']).next().unwrap_or("").trim();
                let simple = simple_type_name(ctor_base);
                if matches!(
                    simple,
                    "ArrayList"
                        | "LinkedList"
                        | "HashSet"
                        | "TreeSet"
                        | "LinkedHashSet"
                        | "ArrayDeque"
                        | "Vector"
                ) {
                    return PostfixExprKind::IterableOrArray;
                }
            }
            return PostfixExprKind::Reference;
        }
        if let Some(var) = self.find_variable(trimmed) {
            return classify_scoped_variable(var);
        }
        PostfixExprKind::Unknown
    }

    /// Infere tipo e nome de elemento para laços sobre uma variável ou expressão.
    pub fn infer_iteration_info(&self, expr_or_var: &str) -> IterationInference {
        let trimmed = expr_or_var.trim();
        if let Some(var) = self.find_variable(trimmed) {
            return iteration_from_variable(var);
        }
        if let Some(inner) = trimmed.strip_prefix("new ")
            && let Some(bracket_idx) = inner.find('[')
        {
            let elem = inner[..bracket_idx].trim();
            if !elem.is_empty() {
                return IterationInference {
                    element_type: elem.to_owned(),
                    element_name: "item".to_owned(),
                    ..IterationInference::default()
                };
            }
        }
        let suggested = singularize_identifier(trimmed).unwrap_or_else(|| "item".to_owned());
        IterationInference {
            element_name: suggested,
            ..IterationInference::default()
        }
    }
}

/// Gatilho Postfix detectado imediatamente antes do cursor (`<expr>.<prefix>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostfixTrigger {
    pub expr: String,
    pub expr_kind: PostfixExprKind,
    pub shortcut_prefix: String,
    pub replace_range: Range<usize>,
    pub base_indent: String,
}

/// Gatilho Prefix detectado imediatamente antes do cursor (`<prefix>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrefixTrigger {
    pub prefix: String,
    pub replace_range: Range<usize>,
    pub base_indent: String,
}

/// Retorna a indentação inicial (espaços/tabs) da linha contendo `byte_offset`.
pub fn line_base_indent(source: &str, byte_offset: usize) -> &str {
    let clamped = floor_char_boundary(source, byte_offset);
    let line_start = source[..clamped].rfind('\n').map_or(0, |idx| idx + 1);
    let rest = &source[line_start..clamped];
    let indent_len = rest
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    &source[line_start..line_start + indent_len]
}

/// Verifica se `cursor_byte` está dentro de um comentário (`//`, `/*`) ou literal de string/char.
pub fn is_inside_comment_or_string(source: &str, cursor_byte: usize) -> bool {
    let clamped = floor_char_boundary(source, cursor_byte);
    tokenize_java(&source[..clamped]).ended_in_comment_or_string
}

/// Analisa declarações e citações em `source[..cursor_byte]` retornando variáveis por recência.
pub fn analyze_scope(source: &str, cursor_byte: usize) -> ScopeSnapshot {
    let clamped = floor_char_boundary(source, cursor_byte);
    let lexed = tokenize_java(&source[..clamped]);
    let tokens = &lexed.tokens;
    let mut scopes: Vec<Vec<ScopedVariable>> = vec![Vec::new()];
    let mut pending_block_vars: Vec<ScopedVariable> = Vec::new();
    let mut idx = 0usize;

    while idx < tokens.len() {
        let tok = &tokens[idx];
        match &tok.kind {
            TokKind::Punct('{') => {
                let mut frame = Vec::new();
                frame.append(&mut pending_block_vars);
                scopes.push(frame);
                idx += 1;
            }
            TokKind::Punct('}') => {
                pending_block_vars.clear();
                if scopes.len() > 1 {
                    scopes.pop();
                }
                idx += 1;
            }
            TokKind::Punct('(') => {
                if let Some(close_idx) = find_matching_paren(tokens, idx) {
                    let is_for = idx > 0 && tokens[idx - 1].is_ident("for");
                    let is_try = idx > 0 && tokens[idx - 1].is_ident("try");
                    let is_catch = idx > 0 && tokens[idx - 1].is_ident("catch");
                    let is_method_params = looks_like_method_header(tokens, idx, close_idx);
                    if is_for || is_try || is_catch || is_method_params {
                        let inner = &tokens[idx + 1..close_idx];
                        let extracted = parse_param_or_header_decls(inner, is_for);
                        for var in extracted {
                            pending_block_vars.push(var);
                        }
                        if !is_method_params {
                            record_citations_in_slice(inner, &mut scopes);
                        }
                        idx = close_idx + 1;
                        continue;
                    }
                }
                idx += 1;
            }
            _ => {
                if is_statement_start(tokens, idx)
                    && let Some((decls, next_idx)) = parse_statement_declarations(tokens, idx)
                {
                    let declared_names: Vec<&str> = decls.iter().map(|d| d.name.as_str()).collect();
                    record_citations_excluding(
                        &tokens[idx..next_idx],
                        &declared_names,
                        &mut scopes,
                    );
                    if let Some(top) = scopes.last_mut() {
                        for var in decls {
                            upsert_scope_var(top, var);
                        }
                    }
                    idx = next_idx;
                    continue;
                }
                maybe_record_citation(tokens, idx, &mut scopes);
                idx += 1;
            }
        }
    }

    let mut all_vars: Vec<ScopedVariable> = Vec::new();
    let mut seen_names: HashMap<String, usize> = HashMap::new();
    for frame in scopes.iter().rev() {
        for var in frame {
            if !seen_names.contains_key(&var.name) {
                seen_names.insert(var.name.clone(), all_vars.len());
                all_vars.push(var.clone());
            }
        }
    }
    all_vars.sort_by(|a, b| {
        b.last_seen_offset
            .cmp(&a.last_seen_offset)
            .then_with(|| b.declared_offset.cmp(&a.declared_offset))
            .then_with(|| a.name.cmp(&b.name))
    });
    ScopeSnapshot {
        variables: all_vars,
    }
}

/// Detecta um gatilho Postfix (`<expr>.<prefix>`) antes de `cursor_byte`.
pub fn extract_postfix_trigger(source: &str, cursor_byte: usize) -> Option<PostfixTrigger> {
    let clamped = floor_char_boundary(source, cursor_byte);
    if is_inside_comment_or_string(source, clamped) {
        return None;
    }

    let line_start = source[..clamped].rfind('\n').map_or(0, |idx| idx + 1);
    let line_prefix = &source[line_start..clamped];
    let bytes = line_prefix.as_bytes();
    let mut prefix_start = line_prefix.len();
    while prefix_start > 0 {
        let ch = bytes[prefix_start - 1];
        if ch.is_ascii_alphanumeric() || ch == b'_' {
            prefix_start -= 1;
        } else {
            break;
        }
    }
    let shortcut_prefix = &line_prefix[prefix_start..];
    if !shortcut_prefix.is_empty()
        && shortcut_prefix
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_digit)
    {
        return None;
    }
    if prefix_start == 0 || bytes[prefix_start - 1] != b'.' {
        return None;
    }
    let dot_idx = prefix_start - 1;
    let expr_start_rel = find_postfix_expr_start(line_prefix, dot_idx)?;
    let expr = line_prefix[expr_start_rel..dot_idx].trim();
    if expr.is_empty() {
        return None;
    }
    let trim_lead = line_prefix[expr_start_rel..dot_idx]
        .bytes()
        .take_while(|b| b.is_ascii_whitespace())
        .count();
    let replace_start = line_start + expr_start_rel + trim_lead;
    let base_indent = line_base_indent(source, replace_start).to_owned();
    let scope = analyze_scope(source, replace_start);
    let expr_kind = scope.infer_expr_kind(expr);

    Some(PostfixTrigger {
        expr: expr.to_owned(),
        expr_kind,
        shortcut_prefix: shortcut_prefix.to_owned(),
        replace_range: replace_start..clamped,
        base_indent,
    })
}

/// Detecta um gatilho Prefix (`<ident_prefix>`) antes de `cursor_byte` (fora de `.`, comentários ou strings).
pub fn extract_prefix_trigger(source: &str, cursor_byte: usize) -> Option<PrefixTrigger> {
    let clamped = floor_char_boundary(source, cursor_byte);
    if is_inside_comment_or_string(source, clamped) {
        return None;
    }
    let line_start = source[..clamped].rfind('\n').map_or(0, |idx| idx + 1);
    let line_prefix = &source[line_start..clamped];
    let bytes = line_prefix.as_bytes();
    let mut start = line_prefix.len();
    while start > 0 {
        let ch = bytes[start - 1];
        if ch.is_ascii_alphanumeric() || ch == b'_' {
            start -= 1;
        } else {
            break;
        }
    }
    let prefix = &line_prefix[start..];
    if prefix.is_empty()
        || !prefix
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
    {
        return None;
    }
    if start > 0 && bytes[start - 1] == b'.' {
        return None;
    }
    let replace_start = line_start + start;
    Some(PrefixTrigger {
        prefix: prefix.to_owned(),
        replace_range: replace_start..clamped,
        base_indent: line_base_indent(source, replace_start).to_owned(),
    })
}

fn find_postfix_expr_start(line: &str, dot_idx: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut pos = dot_idx;
    while pos > 0 && bytes[pos - 1].is_ascii_whitespace() {
        pos -= 1;
    }
    if pos == 0 {
        return None;
    }

    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut angle_depth = 0usize;
    let mut in_string = false;
    let mut in_char = false;

    while pos > 0 {
        pos -= 1;
        let ch = bytes[pos];
        if in_string {
            if ch == b'"' && !is_escaped_at(bytes, pos) {
                in_string = false;
            }
            continue;
        }
        if in_char {
            if ch == b'\'' && !is_escaped_at(bytes, pos) {
                in_char = false;
            }
            continue;
        }
        match ch {
            b'"' => in_string = true,
            b'\'' => in_char = true,
            b')' => paren_depth += 1,
            b'(' => {
                if paren_depth == 0 {
                    pos += 1;
                    break;
                }
                paren_depth -= 1;
            }
            b']' => bracket_depth += 1,
            b'[' => {
                if bracket_depth == 0 {
                    pos += 1;
                    break;
                }
                bracket_depth -= 1;
            }
            b'}' => brace_depth += 1,
            b'{' => {
                if brace_depth == 0 {
                    pos += 1;
                    break;
                }
                brace_depth -= 1;
            }
            _ if paren_depth > 0 || bracket_depth > 0 || brace_depth > 0 => {}
            b'>' if angle_depth > 0 || matches!(bytes.get(pos + 1), Some(b'(' | b'>')) => {
                angle_depth += 1;
            }
            b'<' if angle_depth > 0 => {
                angle_depth -= 1;
            }
            _ if angle_depth > 0 => {}
            b';' | b',' | b'=' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^' | b'!'
            | b'?' | b':' | b'<' | b'>' | b'~' => {
                pos += 1;
                break;
            }
            _ if ch.is_ascii_whitespace() => {
                let mut look = pos;
                while look > 0 && bytes[look - 1].is_ascii_whitespace() {
                    look -= 1;
                }
                let prev_word = previous_word_slice(line, look);
                if prev_word == "new" {
                    pos = look - "new".len();
                    break;
                }
                if line[look..dot_idx].trim_start().starts_with('.') {
                    continue;
                }
                pos += 1;
                break;
            }
            _ => {}
        }
    }

    let candidate = line[pos..dot_idx].trim();
    if candidate.is_empty() {
        None
    } else {
        Some(pos)
    }
}

fn previous_word_slice(line: &str, end_idx: usize) -> &str {
    let bytes = line.as_bytes();
    let mut start = end_idx;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    &line[start..end_idx]
}

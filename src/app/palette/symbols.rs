use super::symbol_vars::{
    extract_first_paren_group, extract_java_like_variables, extract_js_variables,
    extract_param_variables, extract_paren_signature, extract_python_symbols,
    extract_rust_variables, find_matching_paren, find_top_level_paren, is_control_or_expr_keyword,
    is_ident_char, is_identifier, strip_angle_brackets, tokenize_words_and_punct,
};
use super::types::{ClassKind, ExtractedSymbol, PaletteSymbolKind};

#[derive(Clone, Debug, PartialEq, Eq)]
enum ScopeKind {
    Class,
    Method,
    Other,
}

/// Extrai classes, métodos e variáveis de um arquivo de código-fonte preservando os números de linha (1-based).
pub(super) fn extract_symbols_from_source(language: &str, source: &str) -> Vec<ExtractedSymbol> {
    if language == "py" {
        return extract_python_symbols(source);
    }
    extract_c_like_symbols(language, source)
}

pub(super) fn strip_comments_and_strings_preserving_lines(
    source: &str,
    hash_comments: bool,
) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if hash_comments && ch == '#' {
            for c in chars.by_ref() {
                if c == '\n' {
                    out.push('\n');
                    break;
                }
            }
            continue;
        }
        if !hash_comments && ch == '/' {
            if let Some(&'/') = chars.peek() {
                chars.next();
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            } else if let Some(&'*') = chars.peek() {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\n' {
                        out.push('\n');
                    } else if c == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
        }
        if ch == '"' || ch == '\'' || ch == '`' {
            let quote = ch;
            out.push(' ');
            while let Some(c) = chars.next() {
                if c == '\n' {
                    out.push('\n');
                    if quote != '`' {
                        break;
                    }
                } else if c == '\\' {
                    if let Some(escaped) = chars.next()
                        && escaped == '\n'
                    {
                        out.push('\n');
                    }
                } else if c == quote {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn extract_c_like_symbols(language: &str, source: &str) -> Vec<ExtractedSymbol> {
    let cleaned = strip_comments_and_strings_preserving_lines(source, false);
    let mut out = Vec::new();
    let mut scopes: Vec<(usize, ScopeKind)> = Vec::new();
    let mut depth = 0usize;
    let mut paren_depth = 0usize;
    let mut stmt = String::new();
    let mut stmt_line = 1usize;
    let mut current_line = 1usize;

    let chars = cleaned.chars();
    for ch in chars {
        if ch == '\n' {
            current_line += 1;
            if !stmt.is_empty() && !stmt.ends_with(' ') {
                stmt.push(' ');
            }
            continue;
        }

        if ch == '(' {
            paren_depth += 1;
            if stmt.is_empty() {
                stmt_line = current_line;
            }
            stmt.push(ch);
            continue;
        }
        if ch == ')' {
            paren_depth = paren_depth.saturating_sub(1);
            if stmt.is_empty() {
                stmt_line = current_line;
            }
            stmt.push(ch);
            continue;
        }

        if paren_depth == 0 && (ch == '{' || ch == ';') {
            let opens_block = ch == '{';
            let trimmed = stmt.trim();
            if !trimmed.is_empty() {
                let in_class = matches!(scopes.last(), Some((_, ScopeKind::Class)));
                let in_method = scopes.iter().any(|(_, k)| *k == ScopeKind::Method);
                let new_scope = analyze_c_like_statement(
                    language,
                    trimmed,
                    stmt_line,
                    opens_block,
                    depth,
                    in_class,
                    in_method,
                    &mut out,
                );
                if opens_block {
                    depth += 1;
                    scopes.push((depth, new_scope));
                }
            } else if opens_block {
                depth += 1;
                scopes.push((depth, ScopeKind::Other));
            }
            stmt.clear();
            continue;
        }

        if ch == '}' {
            stmt.clear();
            if let Some((scope_depth, _)) = scopes.last()
                && *scope_depth == depth
            {
                scopes.pop();
            }
            depth = depth.saturating_sub(1);
            continue;
        }

        if stmt.is_empty() && ch.is_whitespace() {
            continue;
        }
        if stmt.is_empty() {
            stmt_line = current_line;
        }
        if ch.is_whitespace() {
            if !stmt.ends_with(' ') {
                stmt.push(' ');
            }
        } else {
            stmt.push(ch);
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn analyze_c_like_statement(
    language: &str,
    stmt: &str,
    line: usize,
    opens_block: bool,
    depth: usize,
    in_class: bool,
    in_method: bool,
    out: &mut Vec<ExtractedSymbol>,
) -> ScopeKind {
    let cleaned = strip_leading_annotations(stmt);
    if cleaned.is_empty() {
        return ScopeKind::Other;
    }

    // 1. Declarações de classes / interfaces / records / enums / structs / traits
    if opens_block
        && let Some((class_kind, name, record_params)) = detect_type_declaration(language, &cleaned)
    {
        out.push(ExtractedSymbol {
            name: name.clone(),
            display_title: name,
            detail: class_kind.label().to_owned(),
            kind: PaletteSymbolKind::Class(class_kind),
            line,
        });
        if let Some(params) = record_params {
            extract_param_variables(&params, line, out);
        }
        return ScopeKind::Class;
    }

    // 2. Métodos / Funções
    let can_be_method = match language {
        "java" => in_class || depth > 0,
        "rs" | "js" | "ts" | "c" | "cpp" | "h" => true,
        _ => false,
    };
    if can_be_method
        && let Some((name, sig, is_method_body)) =
            detect_method_declaration(language, &cleaned, opens_block, in_class)
    {
        out.push(ExtractedSymbol {
            name: name.clone(),
            display_title: format!("{name}{sig}"),
            detail: String::new(),
            kind: PaletteSymbolKind::Method,
            line,
        });
        return if is_method_body {
            ScopeKind::Method
        } else {
            ScopeKind::Other
        };
    }

    // 3. Variáveis (campos de classe ou variáveis locais)
    if !opens_block {
        match language {
            "rs" => extract_rust_variables(&cleaned, line, out),
            "js" | "ts" => extract_js_variables(&cleaned, line, out),
            _ => {
                if in_class || in_method || depth == 0 {
                    extract_java_like_variables(&cleaned, line, out);
                }
            }
        }
    }

    ScopeKind::Other
}

fn strip_leading_annotations(stmt: &str) -> String {
    let mut s = stmt.trim();
    loop {
        if s.starts_with("@interface") {
            break;
        }
        if let Some(rest) = s.strip_prefix('@') {
            let mut idx = 0usize;
            for (i, ch) in rest.char_indices() {
                if is_ident_char(ch) || ch == '.' {
                    idx = i + ch.len_utf8();
                } else {
                    break;
                }
            }
            let after_name = rest[idx..].trim_start();
            if let Some(after_paren) = after_name.strip_prefix('(') {
                let mut depth = 1usize;
                let mut end = after_paren.len();
                for (i, ch) in after_paren.char_indices() {
                    match ch {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                end = i + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                s = after_paren[end..].trim_start();
            } else {
                s = after_name;
            }
        } else {
            break;
        }
    }
    s.to_owned()
}

fn detect_type_declaration(
    language: &str,
    stmt: &str,
) -> Option<(ClassKind, String, Option<String>)> {
    let tokens = tokenize_words_and_punct(stmt);
    if tokens.iter().any(|t| t == "new" || t == "=") {
        return None;
    }
    for (idx, tok) in tokens.iter().enumerate() {
        let kind = match (language, tok.as_str()) {
            ("java", "class") => Some(ClassKind::Class),
            ("java", "interface") | ("java", "@interface") => Some(ClassKind::Interface),
            ("java", "record") => Some(ClassKind::Record),
            ("java", "enum") => Some(ClassKind::Enum),
            ("rs", "struct") => Some(ClassKind::Class),
            ("rs", "enum") => Some(ClassKind::Enum),
            ("rs", "trait") => Some(ClassKind::Interface),
            ("js" | "ts", "class") => Some(ClassKind::Class),
            ("js" | "ts", "interface") => Some(ClassKind::Interface),
            ("js" | "ts", "enum") => Some(ClassKind::Enum),
            ("c" | "cpp" | "h", "class") | ("c" | "cpp" | "h", "struct") => Some(ClassKind::Class),
            ("c" | "cpp" | "h", "enum") => Some(ClassKind::Enum),
            _ => None,
        };
        if let Some(ck) = kind
            && let Some(name) = tokens.get(idx + 1)
            && is_identifier(name)
        {
            let record_params = if ck == ClassKind::Record {
                extract_first_paren_group(stmt)
            } else {
                None
            };
            return Some((ck, name.clone(), record_params));
        }
    }
    None
}

fn detect_method_declaration(
    language: &str,
    stmt: &str,
    opens_block: bool,
    in_class: bool,
) -> Option<(String, String, bool)> {
    if !opens_block && !(language == "java" && in_class) {
        return None;
    }
    let trimmed = stmt.trim();
    if trimmed.starts_with("package ")
        || trimmed.starts_with("import ")
        || trimmed.starts_with("return ")
        || trimmed.starts_with("throw ")
        || trimmed.starts_with("new ")
        || trimmed.starts_with("else ")
    {
        return None;
    }

    if language == "rs" {
        let tokens = tokenize_words_and_punct(trimmed);
        if let Some(pos) = tokens.iter().position(|t| t == "fn")
            && let Some(name) = tokens.get(pos + 1)
            && is_identifier(name)
        {
            let sig = extract_paren_signature(trimmed, name).unwrap_or_else(|| "()".to_owned());
            return Some((name.clone(), sig, opens_block));
        }
        return None;
    }

    if matches!(language, "js" | "ts") && !in_class && !trimmed.contains("function ") {
        return None;
    }

    let paren_open = find_top_level_paren(trimmed)?;
    let before_paren = trimmed[..paren_open].trim();
    if before_paren.is_empty()
        || before_paren.contains('=')
        || before_paren.contains('.')
        || before_paren.contains("->")
        || before_paren.contains("::")
    {
        return None;
    }

    let cleaned_before = strip_angle_brackets(before_paren);
    let words: Vec<&str> = cleaned_before.split_whitespace().collect();
    let method_name = (*words.last()?)
        .trim_end_matches(|c: char| !is_ident_char(c))
        .trim_start_matches(|c: char| !is_ident_char(c));
    if !is_identifier(method_name) || is_control_or_expr_keyword(method_name) {
        return None;
    }
    if words
        .iter()
        .any(|w| matches!(*w, "new" | "return" | "throw" | "yield" | "case"))
    {
        return None;
    }

    // Em Java fora de cabeçalho de método, chamadas/abstract devem ter ou abertura `{` ou retorno/modificador
    if !opens_block && words.len() < 2 {
        return None;
    }

    let close_paren = find_matching_paren(trimmed, paren_open)?;
    let raw_params = trimmed[paren_open + 1..close_paren].trim();
    let compact_params = if raw_params.is_empty() {
        "()".to_owned()
    } else if raw_params.len() > 28 {
        format!("({}…)", raw_params[..26].trim_end())
    } else {
        format!("({raw_params})")
    };

    Some((method_name.to_owned(), compact_params, opens_block))
}

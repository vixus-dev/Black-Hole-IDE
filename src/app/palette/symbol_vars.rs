use super::symbols::strip_comments_and_strings_preserving_lines;
use super::types::{ClassKind, ExtractedSymbol, PaletteSymbolKind};

pub(super) fn extract_java_like_variables(stmt: &str, line: usize, out: &mut Vec<ExtractedSymbol>) {
    let trimmed = stmt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("package ")
        || trimmed.starts_with("import ")
        || trimmed.starts_with("return")
        || trimmed.starts_with("throw")
        || trimmed.starts_with("break")
        || trimmed.starts_with("continue")
        || trimmed.starts_with("assert")
        || trimmed.starts_with("yield")
        || trimmed.starts_with("super")
        || trimmed.starts_with("this")
        || trimmed.starts_with("delete")
    {
        return;
    }

    // Divide múltiplas declarações separadas por vírgula no nível superior (ex: int a = 1, b = 2;)
    let parts = split_top_level_commas(trimmed);
    let mut base_type: Option<String> = None;

    for (idx, part) in parts.iter().enumerate() {
        let lhs = part.split('=').next().unwrap_or(part).trim();
        if lhs.is_empty() || lhs.contains('(') || lhs.contains('.') || lhs.contains("->") {
            if idx == 0 {
                return;
            }
            continue;
        }
        let no_generics = strip_angle_brackets(lhs);
        let tokens: Vec<&str> = no_generics
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .collect();
        if idx == 0 {
            if tokens.len() < 2 {
                return;
            }
            let Some(&last) = tokens.last() else {
                return;
            };
            let var_name = last.trim_end_matches("[]").trim();
            if !is_identifier(var_name) || is_control_or_expr_keyword(var_name) {
                return;
            }
            let type_tokens: Vec<&str> = tokens[..tokens.len() - 1]
                .iter()
                .copied()
                .filter(|t| !is_java_modifier(t))
                .collect();
            if type_tokens.is_empty() {
                return;
            }
            let type_str = type_tokens.join(" ");
            if is_control_or_expr_keyword(&type_str) {
                return;
            }
            base_type = Some(type_str.clone());
            out.push(ExtractedSymbol {
                name: var_name.to_owned(),
                display_title: var_name.to_owned(),
                detail: format!(": {type_str}"),
                kind: PaletteSymbolKind::Variable,
                line,
            });
        } else if let Some(type_str) = &base_type
            && tokens.len() == 1
        {
            let var_name = tokens[0].trim_end_matches("[]").trim();
            if is_identifier(var_name) && !is_control_or_expr_keyword(var_name) {
                out.push(ExtractedSymbol {
                    name: var_name.to_owned(),
                    display_title: var_name.to_owned(),
                    detail: format!(": {type_str}"),
                    kind: PaletteSymbolKind::Variable,
                    line,
                });
            }
        }
    }
}

pub(super) fn extract_param_variables(params: &str, line: usize, out: &mut Vec<ExtractedSymbol>) {
    for part in split_top_level_commas(params) {
        let no_generics = strip_angle_brackets(part.trim());
        let tokens: Vec<&str> = no_generics.split_whitespace().collect();
        if tokens.len() >= 2
            && let Some(&name) = tokens.last()
            && is_identifier(name)
        {
            let type_str = tokens[..tokens.len() - 1].join(" ");
            out.push(ExtractedSymbol {
                name: name.to_owned(),
                display_title: name.to_owned(),
                detail: format!(": {type_str}"),
                kind: PaletteSymbolKind::Variable,
                line,
            });
        }
    }
}

pub(super) fn extract_rust_variables(stmt: &str, line: usize, out: &mut Vec<ExtractedSymbol>) {
    let trimmed = stmt.trim();
    if let Some(rest) = trimmed.strip_prefix("let ") {
        let rest = rest
            .trim_start()
            .strip_prefix("mut ")
            .unwrap_or(rest)
            .trim_start();
        let lhs = rest.split('=').next().unwrap_or(rest);
        let name = lhs.split(':').next().unwrap_or(lhs).trim();
        if is_identifier(name) {
            let ty = lhs
                .split(':')
                .nth(1)
                .map(|t| format!(": {}", t.trim()))
                .unwrap_or_default();
            out.push(ExtractedSymbol {
                name: name.to_owned(),
                display_title: name.to_owned(),
                detail: ty,
                kind: PaletteSymbolKind::Variable,
                line,
            });
        }
    } else if let Some(rest) = trimmed
        .strip_prefix("const ")
        .or_else(|| trimmed.strip_prefix("pub const "))
        .or_else(|| trimmed.strip_prefix("static "))
        .or_else(|| trimmed.strip_prefix("pub static "))
    {
        let rest = rest
            .trim_start()
            .strip_prefix("mut ")
            .unwrap_or(rest)
            .trim_start();
        let name = rest.split(':').next().unwrap_or(rest).trim();
        if is_identifier(name) {
            out.push(ExtractedSymbol {
                name: name.to_owned(),
                display_title: name.to_owned(),
                detail: String::new(),
                kind: PaletteSymbolKind::Variable,
                line,
            });
        }
    }
}

pub(super) fn extract_js_variables(stmt: &str, line: usize, out: &mut Vec<ExtractedSymbol>) {
    let trimmed = stmt.trim();
    let rest = trimmed
        .strip_prefix("const ")
        .or_else(|| trimmed.strip_prefix("let "))
        .or_else(|| trimmed.strip_prefix("var "))
        .or_else(|| trimmed.strip_prefix("export const "))
        .or_else(|| trimmed.strip_prefix("export let "));
    if let Some(rest) = rest {
        let lhs = rest.split('=').next().unwrap_or(rest);
        let name = lhs.split(':').next().unwrap_or(lhs).trim();
        if is_identifier(name) {
            out.push(ExtractedSymbol {
                name: name.to_owned(),
                display_title: name.to_owned(),
                detail: String::new(),
                kind: PaletteSymbolKind::Variable,
                line,
            });
        }
    }
}

pub(super) fn extract_python_symbols(source: &str) -> Vec<ExtractedSymbol> {
    let cleaned = strip_comments_and_strings_preserving_lines(source, true);
    let mut out = Vec::new();
    for (idx, line_str) in cleaned.lines().enumerate() {
        let line = idx + 1;
        let trimmed = line_str.trim();
        if let Some(rest) = trimmed.strip_prefix("class ") {
            let name = rest.split(|c: char| !is_ident_char(c)).next().unwrap_or("");
            if is_identifier(name) {
                out.push(ExtractedSymbol {
                    name: name.to_owned(),
                    display_title: name.to_owned(),
                    detail: "Classe".to_owned(),
                    kind: PaletteSymbolKind::Class(ClassKind::Class),
                    line,
                });
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("def ")
            .or_else(|| trimmed.strip_prefix("async def "))
        {
            if let Some(paren) = rest.find('(') {
                let name = rest[..paren].trim();
                let sig = extract_paren_signature(rest, name).unwrap_or_else(|| "()".to_owned());
                if is_identifier(name) {
                    out.push(ExtractedSymbol {
                        name: name.to_owned(),
                        display_title: format!("{name}{sig}"),
                        detail: String::new(),
                        kind: PaletteSymbolKind::Method,
                        line,
                    });
                }
            }
        } else if let Some(eq_idx) = trimmed.find('=')
            && !trimmed[eq_idx..].starts_with("==")
        {
            let lhs = trimmed[..eq_idx].trim();
            let lhs = lhs.strip_prefix("self.").unwrap_or(lhs).trim();
            let name = lhs.split(':').next().unwrap_or(lhs).trim();
            if is_identifier(name) && !is_control_or_expr_keyword(name) {
                out.push(ExtractedSymbol {
                    name: name.to_owned(),
                    display_title: name.to_owned(),
                    detail: String::new(),
                    kind: PaletteSymbolKind::Variable,
                    line,
                });
            }
        }
    }
    out
}

pub(super) fn tokenize_words_and_punct(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in input.chars() {
        if is_ident_char(ch) || ch == '@' {
            current.push(ch);
        } else {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            if !ch.is_whitespace() {
                tokens.push(ch.to_string());
            }
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

pub(super) fn find_top_level_paren(s: &str) -> Option<usize> {
    let mut angle_depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '<' => angle_depth += 1,
            '>' => angle_depth = angle_depth.saturating_sub(1),
            '(' if angle_depth == 0 => return Some(idx),
            _ => {}
        }
    }
    None
}

pub(super) fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (rel_idx, ch) in s[open_idx..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_idx + rel_idx);
                }
            }
            _ => {}
        }
    }
    None
}

pub(super) fn extract_first_paren_group(s: &str) -> Option<String> {
    let open = s.find('(')?;
    let close = find_matching_paren(s, open)?;
    Some(s[open + 1..close].trim().to_owned())
}

pub(super) fn extract_paren_signature(s: &str, name: &str) -> Option<String> {
    let pos = s.find(name)?;
    let after = &s[pos + name.len()..];
    let open_rel = after.find('(')?;
    let close_rel = find_matching_paren(after, open_rel)?;
    let raw = after[open_rel + 1..close_rel].trim();
    if raw.is_empty() {
        Some("()".to_owned())
    } else if raw.len() > 28 {
        Some(format!("({}…)", raw[..26].trim_end()))
    } else {
        Some(format!("({raw})"))
    }
}

pub(super) fn strip_angle_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '<' => depth += 1,
            '>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    out.push(' ');
                }
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut angle = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '<' => angle += 1,
            '>' => angle = angle.saturating_sub(1),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            ',' if angle == 0 && paren == 0 && bracket == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

pub(super) fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

pub(super) fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_alphabetic() || first == '_' || first == '$') && chars.all(is_ident_char)
}

pub(super) fn is_control_or_expr_keyword(s: &str) -> bool {
    matches!(
        s,
        "if" | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "default"
            | "try"
            | "catch"
            | "finally"
            | "synchronized"
            | "return"
            | "throw"
            | "throws"
            | "new"
            | "assert"
            | "break"
            | "continue"
            | "yield"
            | "super"
            | "this"
            | "instanceof"
            | "class"
            | "interface"
            | "enum"
            | "record"
            | "package"
            | "import"
    )
}

fn is_java_modifier(s: &str) -> bool {
    matches!(
        s,
        "public"
            | "private"
            | "protected"
            | "static"
            | "final"
            | "volatile"
            | "transient"
            | "abstract"
            | "synchronized"
            | "native"
            | "strictfp"
            | "sealed"
            | "non-sealed"
    )
}

use super::scope::ScopedVariable;
use super::scope_lexer::{TokKind, Token};
use super::scope_types::simple_type_name;

const JAVA_MODIFIERS: &[&str] = &[
    "public",
    "private",
    "protected",
    "static",
    "final",
    "volatile",
    "transient",
    "abstract",
    "synchronized",
    "native",
    "strictfp",
];

const JAVA_NON_TYPE_KEYWORDS: &[&str] = &[
    "return",
    "throw",
    "new",
    "if",
    "else",
    "for",
    "while",
    "do",
    "switch",
    "case",
    "default",
    "break",
    "continue",
    "try",
    "catch",
    "finally",
    "package",
    "import",
    "class",
    "interface",
    "enum",
    "record",
    "extends",
    "implements",
    "throws",
    "assert",
    "yield",
    "true",
    "false",
    "null",
    "this",
    "super",
    "instanceof",
    "void",
];

pub(super) fn find_matching_paren(tokens: &[Token], open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, tok) in tokens[open_idx..].iter().enumerate() {
        match tok.kind {
            TokKind::Punct('(') => depth += 1,
            TokKind::Punct(')') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(open_idx + offset);
                }
            }
            _ => {}
        }
    }
    None
}

pub(super) fn looks_like_method_header(
    tokens: &[Token],
    open_idx: usize,
    close_idx: usize,
) -> bool {
    if open_idx == 0 {
        return false;
    }
    let Some(prev_name) = tokens[open_idx - 1].as_ident() else {
        return false;
    };
    if is_control_or_non_type_keyword(prev_name) {
        return false;
    }
    let mut scan = close_idx + 1;
    if tokens.get(scan).is_some_and(|t| t.is_ident("throws")) {
        scan += 1;
        while let Some(tok) = tokens.get(scan) {
            if matches!(tok.kind, TokKind::Punct('{') | TokKind::Punct(';')) {
                break;
            }
            scan += 1;
        }
    }
    tokens
        .get(scan)
        .is_some_and(|t| matches!(t.kind, TokKind::Punct('{')))
}

pub(super) fn is_statement_start(tokens: &[Token], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    matches!(
        tokens[idx - 1].kind,
        TokKind::Punct(';') | TokKind::Punct('{') | TokKind::Punct('}')
    )
}

pub(super) fn parse_param_or_header_decls(
    inner: &[Token],
    is_for_header: bool,
) -> Vec<ScopedVariable> {
    let segment = if is_for_header {
        if let Some(semi) = inner
            .iter()
            .position(|t| matches!(t.kind, TokKind::Punct(';')))
        {
            &inner[..semi]
        } else if let Some(colon) = inner
            .iter()
            .position(|t| matches!(t.kind, TokKind::Punct(':')))
        {
            &inner[..colon]
        } else {
            return Vec::new();
        }
    } else {
        inner
    };

    if is_for_header {
        return parse_decl_group(segment, true);
    }

    let mut result = Vec::new();
    let mut start = 0usize;
    let mut angle_depth = 0usize;
    let mut paren_depth = 0usize;
    for (idx, tok) in segment.iter().enumerate() {
        match tok.kind {
            TokKind::Punct('<') => angle_depth += 1,
            TokKind::Punct('>') => angle_depth = angle_depth.saturating_sub(1),
            TokKind::Punct('(') => paren_depth += 1,
            TokKind::Punct(')') => paren_depth = paren_depth.saturating_sub(1),
            TokKind::Punct(',') if angle_depth == 0 && paren_depth == 0 => {
                result.extend(parse_decl_group(&segment[start..idx], false));
                start = idx + 1;
            }
            _ => {}
        }
    }
    result.extend(parse_decl_group(&segment[start..], false));
    result
}

pub(super) fn parse_statement_declarations(
    tokens: &[Token],
    start_idx: usize,
) -> Option<(Vec<ScopedVariable>, usize)> {
    let mut idx = start_idx;
    let mut angle_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut brace_depth = 0usize;
    while idx < tokens.len() {
        match tokens[idx].kind {
            TokKind::Punct('<') => angle_depth += 1,
            TokKind::Punct('>') => angle_depth = angle_depth.saturating_sub(1),
            TokKind::Punct('(') => paren_depth += 1,
            TokKind::Punct(')') => paren_depth = paren_depth.saturating_sub(1),
            TokKind::Punct('{') => brace_depth += 1,
            TokKind::Punct('}') => {
                if brace_depth == 0 {
                    return None;
                }
                brace_depth -= 1;
            }
            TokKind::Punct(';') if angle_depth == 0 && paren_depth == 0 && brace_depth == 0 => {
                let decls = parse_decl_group(&tokens[start_idx..idx], true);
                if decls.is_empty() {
                    return None;
                }
                return Some((decls, idx + 1));
            }
            _ => {}
        }
        idx += 1;
    }
    None
}

fn parse_decl_group(slice: &[Token], allow_initializers: bool) -> Vec<ScopedVariable> {
    let mut idx = skip_annotations_and_modifiers(slice, 0);
    if idx >= slice.len() {
        return Vec::new();
    }
    if let Some(first) = slice[idx].as_ident()
        && is_control_or_non_type_keyword(first)
    {
        return Vec::new();
    }

    let Some((mut raw_type, after_type)) = parse_java_type(slice, idx) else {
        return Vec::new();
    };
    idx = after_type;
    if idx >= slice.len() {
        return Vec::new();
    }

    // Rejeita expressões como `foo.bar()` ou `a = b`.
    if !matches!(slice[idx].kind, TokKind::Ident(_)) {
        return Vec::new();
    }

    let mut decls = Vec::new();
    while idx < slice.len() {
        let Some(name) = slice[idx].as_ident() else {
            break;
        };
        if is_control_or_non_type_keyword(name) {
            break;
        }
        let declared_offset = slice[idx].start;
        idx += 1;

        let mut var_type = raw_type.clone();
        while idx + 1 < slice.len()
            && matches!(slice[idx].kind, TokKind::Punct('['))
            && matches!(slice[idx + 1].kind, TokKind::Punct(']'))
        {
            var_type.push_str("[]");
            idx += 2;
        }

        let mut init_start = None;
        if idx < slice.len() && matches!(slice[idx].kind, TokKind::Punct('=')) {
            if !allow_initializers {
                return Vec::new();
            }
            idx += 1;
            init_start = Some(idx);
        }

        let mut angle_depth = 0usize;
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        let mut brace_depth = 0usize;
        let mut init_end = idx;
        while idx < slice.len() {
            match slice[idx].kind {
                TokKind::Punct('<') => angle_depth += 1,
                TokKind::Punct('>') => angle_depth = angle_depth.saturating_sub(1),
                TokKind::Punct('(') => paren_depth += 1,
                TokKind::Punct(')') => paren_depth = paren_depth.saturating_sub(1),
                TokKind::Punct('[') => bracket_depth += 1,
                TokKind::Punct(']') => bracket_depth = bracket_depth.saturating_sub(1),
                TokKind::Punct('{') => brace_depth += 1,
                TokKind::Punct('}') => brace_depth = brace_depth.saturating_sub(1),
                TokKind::Punct(',')
                    if angle_depth == 0
                        && paren_depth == 0
                        && bracket_depth == 0
                        && brace_depth == 0 =>
                {
                    init_end = idx;
                    idx += 1;
                    break;
                }
                _ => {}
            }
            idx += 1;
            init_end = idx;
        }

        if var_type == "var"
            && let Some(start) = init_start
            && let Some(inferred) = infer_var_initializer_type(&slice[start..init_end])
        {
            var_type = inferred;
        }

        if let Some(var) = build_scoped_var(name, &var_type, declared_offset) {
            decls.push(var);
        }

        if raw_type == "var" && decls.len() == 1 {
            raw_type = decls[0].raw_type.clone();
        }
    }

    decls
}

fn skip_annotations_and_modifiers(slice: &[Token], mut idx: usize) -> usize {
    loop {
        if idx >= slice.len() {
            return idx;
        }
        if matches!(slice[idx].kind, TokKind::Punct('@')) {
            idx += 1;
            if idx < slice.len() && matches!(slice[idx].kind, TokKind::Ident(_)) {
                idx += 1;
                while idx + 1 < slice.len()
                    && matches!(slice[idx].kind, TokKind::Punct('.'))
                    && matches!(slice[idx + 1].kind, TokKind::Ident(_))
                {
                    idx += 2;
                }
                if idx < slice.len()
                    && matches!(slice[idx].kind, TokKind::Punct('('))
                    && let Some(close) = find_matching_paren(slice, idx)
                {
                    idx = close + 1;
                }
                continue;
            }
        }
        if let Some(word) = slice[idx].as_ident()
            && JAVA_MODIFIERS.contains(&word)
        {
            idx += 1;
            continue;
        }
        break;
    }
    idx
}

fn parse_java_type(slice: &[Token], mut idx: usize) -> Option<(String, usize)> {
    let first = slice.get(idx)?.as_ident()?;
    let mut out = String::from(first);
    idx += 1;

    while idx + 1 < slice.len()
        && matches!(slice[idx].kind, TokKind::Punct('.'))
        && slice[idx + 1].as_ident().is_some()
    {
        out.push('.');
        out.push_str(slice[idx + 1].as_ident().unwrap_or(""));
        idx += 2;
    }

    if idx < slice.len() && matches!(slice[idx].kind, TokKind::Punct('<')) {
        let mut depth = 0usize;
        let generic_start = idx;
        while idx < slice.len() {
            match slice[idx].kind {
                TokKind::Punct('<') => depth += 1,
                TokKind::Punct('>') => {
                    depth = depth.saturating_sub(1);
                    idx += 1;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            idx += 1;
        }
        if depth != 0 {
            return None;
        }
        out.push_str(&format_token_range(&slice[generic_start..idx]));
    }

    while idx + 1 < slice.len()
        && matches!(slice[idx].kind, TokKind::Punct('['))
        && matches!(slice[idx + 1].kind, TokKind::Punct(']'))
    {
        out.push_str("[]");
        idx += 2;
    }

    if idx + 2 < slice.len()
        && matches!(slice[idx].kind, TokKind::Punct('.'))
        && matches!(slice[idx + 1].kind, TokKind::Punct('.'))
        && matches!(slice[idx + 2].kind, TokKind::Punct('.'))
    {
        out.push_str("[]");
        idx += 3;
    }

    Some((out, idx))
}

fn format_token_range(tokens: &[Token]) -> String {
    let mut out = String::new();
    for tok in tokens {
        match &tok.kind {
            TokKind::Ident(s) => {
                if out.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '?' || c == '>') {
                    out.push(' ');
                }
                out.push_str(s);
            }
            TokKind::Punct(',') => out.push_str(", "),
            TokKind::Punct(ch) => out.push(*ch),
            TokKind::Number | TokKind::StringLit | TokKind::CharLit => {}
        }
    }
    out
}

fn infer_var_initializer_type(init: &[Token]) -> Option<String> {
    let first = init.first()?;
    if first.is_ident("new") {
        let (ty, _) = parse_java_type(init, 1)?;
        return Some(ty);
    }
    match first.kind {
        TokKind::StringLit => Some("String".to_owned()),
        TokKind::Number => Some("int".to_owned()),
        TokKind::CharLit => Some("char".to_owned()),
        TokKind::Ident(ref s) if s == "true" || s == "false" => Some("boolean".to_owned()),
        TokKind::Ident(ref base) if matches!(base.as_str(), "List" | "Set" | "Map") => {
            if init
                .get(1)
                .is_some_and(|t| matches!(t.kind, TokKind::Punct('.')))
            {
                return Some(base.clone());
            }
            None
        }
        _ => None,
    }
}

fn build_scoped_var(name: &str, raw_type: &str, declared_offset: usize) -> Option<ScopedVariable> {
    if name.is_empty() || raw_type.is_empty() {
        return None;
    }
    let is_array = raw_type.ends_with("[]");
    let no_array = raw_type.trim_end_matches("[]").trim();
    let (base_full, type_args) = split_generic_args(no_array);
    let base_type = simple_type_name(base_full).to_owned();
    Some(ScopedVariable {
        name: name.to_owned(),
        raw_type: raw_type.to_owned(),
        base_type,
        is_array,
        type_args,
        declared_offset,
        last_seen_offset: declared_offset,
    })
}

fn split_generic_args(ty: &str) -> (&str, Vec<String>) {
    let Some(open) = ty.find('<') else {
        return (ty.trim(), Vec::new());
    };
    let Some(close) = ty.rfind('>') else {
        return (ty[..open].trim(), Vec::new());
    };
    if close <= open {
        return (ty[..open].trim(), Vec::new());
    }
    let inner = &ty[open + 1..close];
    let mut args = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in inner.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let arg = inner[start..idx].trim();
                if !arg.is_empty() {
                    args.push(arg.to_owned());
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        args.push(tail.to_owned());
    }
    (ty[..open].trim(), args)
}

pub(super) fn upsert_scope_var(frame: &mut Vec<ScopedVariable>, var: ScopedVariable) {
    if let Some(existing) = frame.iter_mut().find(|item| item.name == var.name) {
        *existing = var;
    } else {
        frame.push(var);
    }
}

pub(super) fn record_citations_in_slice(slice: &[Token], scopes: &mut [Vec<ScopedVariable>]) {
    for idx in 0..slice.len() {
        maybe_record_citation(slice, idx, scopes);
    }
}

pub(super) fn record_citations_excluding(
    slice: &[Token],
    excluded_names: &[&str],
    scopes: &mut [Vec<ScopedVariable>],
) {
    for (idx, tok) in slice.iter().enumerate() {
        if let Some(name) = tok.as_ident()
            && !excluded_names.contains(&name)
        {
            maybe_record_citation(slice, idx, scopes);
        }
    }
}

pub(super) fn maybe_record_citation(
    tokens: &[Token],
    idx: usize,
    scopes: &mut [Vec<ScopedVariable>],
) {
    let Some(name) = tokens[idx].as_ident() else {
        return;
    };
    if is_control_or_non_type_keyword(name) {
        return;
    }
    let is_member_after_dot = idx > 0
        && matches!(tokens[idx - 1].kind, TokKind::Punct('.'))
        && !(idx >= 2 && (tokens[idx - 2].is_ident("this") || tokens[idx - 2].is_ident("super")));
    if is_member_after_dot {
        return;
    }
    if tokens
        .get(idx + 1)
        .is_some_and(|t| matches!(t.kind, TokKind::Punct('(')))
    {
        return;
    }

    let offset = tokens[idx].start;
    for frame in scopes.iter_mut().rev() {
        if let Some(var) = frame.iter_mut().find(|item| item.name == name) {
            if offset > var.last_seen_offset {
                var.last_seen_offset = offset;
            }
            break;
        }
    }
}

fn is_control_or_non_type_keyword(word: &str) -> bool {
    JAVA_NON_TYPE_KEYWORDS.contains(&word) || JAVA_MODIFIERS.contains(&word)
}

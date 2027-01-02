use super::model::PostfixExprKind;
use super::scope::{IterationInference, ScopedVariable};

pub(super) fn variable_matches_constraint(var: &ScopedVariable, constraint: &str) -> bool {
    let trimmed = constraint.trim();
    if trimmed.is_empty() || trimmed == "localVar" {
        return true;
    }
    let base = var.base_type.as_str();
    match trimmed {
        "array" => var.is_array,
        "int" => {
            !var.is_array
                && matches!(
                    base,
                    "int" | "Integer" | "short" | "Short" | "byte" | "Byte"
                )
        }
        "long" => !var.is_array && matches!(base, "long" | "Long" | "int" | "Integer"),
        "Number" | "numeric" => {
            !var.is_array
                && matches!(
                    base,
                    "int"
                        | "Integer"
                        | "long"
                        | "Long"
                        | "double"
                        | "Double"
                        | "float"
                        | "Float"
                        | "short"
                        | "Short"
                        | "byte"
                        | "Byte"
                        | "BigInteger"
                        | "BigDecimal"
                )
        }
        "boolean" => !var.is_array && matches!(base, "boolean" | "Boolean"),
        "String" => !var.is_array && matches!(base, "String" | "CharSequence" | "StringBuilder"),
        "Iterable" => !var.is_array && is_iterable_type_name(base),
        "Collection" => !var.is_array && is_collection_type_name(base),
        "List" => !var.is_array && matches!(base, "List" | "ArrayList" | "LinkedList" | "Vector"),
        "Set" => !var.is_array && matches!(base, "Set" | "HashSet" | "TreeSet" | "LinkedHashSet"),
        "Map" => {
            !var.is_array
                && matches!(
                    base,
                    "Map"
                        | "HashMap"
                        | "LinkedHashMap"
                        | "TreeMap"
                        | "ConcurrentHashMap"
                        | "Properties"
                )
        }
        "AutoCloseable" | "Closeable" => {
            !var.is_array
                && matches!(
                    base,
                    "AutoCloseable"
                        | "Closeable"
                        | "Scanner"
                        | "BufferedReader"
                        | "BufferedWriter"
                        | "InputStream"
                        | "OutputStream"
                        | "FileInputStream"
                        | "FileOutputStream"
                        | "Reader"
                        | "Writer"
                        | "Connection"
                        | "PreparedStatement"
                        | "Statement"
                        | "ResultSet"
                        | "Socket"
                        | "ServerSocket"
                )
        }
        other => !var.is_array && simple_type_name(other) == base,
    }
}

pub(super) fn classify_scoped_variable(var: &ScopedVariable) -> PostfixExprKind {
    if var.is_array || is_iterable_type_name(&var.base_type) {
        return PostfixExprKind::IterableOrArray;
    }
    match var.base_type.as_str() {
        "int" | "Integer" | "long" | "Long" | "short" | "Short" | "byte" | "Byte" | "double"
        | "Double" | "float" | "Float" => PostfixExprKind::Numeric,
        "boolean" | "Boolean" => PostfixExprKind::Boolean,
        _ => PostfixExprKind::Reference,
    }
}

pub(super) fn iteration_from_variable(var: &ScopedVariable) -> IterationInference {
    let mut info = IterationInference {
        element_name: singularize_identifier(&var.name).unwrap_or_else(|| "item".to_owned()),
        ..IterationInference::default()
    };

    if var.is_array {
        let elem = var.raw_type.trim_end_matches("[]").trim();
        if !elem.is_empty() {
            info.element_type = elem.to_owned();
        }
        return info;
    }

    if matches!(
        var.base_type.as_str(),
        "Map" | "HashMap" | "LinkedHashMap" | "TreeMap" | "ConcurrentHashMap"
    ) && var.type_args.len() >= 2
    {
        info.key_type = clean_wildcard_type(&var.type_args[0]);
        info.value_type = clean_wildcard_type(&var.type_args[1]);
        info.element_type = format!("Map.Entry<{}, {}>", info.key_type, info.value_type);
        info.element_name = "entry".to_owned();
        return info;
    }

    if let Some(first_arg) = var.type_args.first() {
        info.element_type = clean_wildcard_type(first_arg);
    }
    info
}

fn clean_wildcard_type(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(after) = trimmed.strip_prefix("? extends ") {
        return after.trim().to_owned();
    }
    if trimmed.starts_with('?') {
        return "Object".to_owned();
    }
    trimmed.to_owned()
}

pub(super) fn singularize_identifier(raw: &str) -> Option<String> {
    let cleaned = raw.trim();
    if cleaned.is_empty()
        || !cleaned
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    if cleaned == "children" {
        return Some("child".to_owned());
    }
    if cleaned == "people" {
        return Some("person".to_owned());
    }
    if let Some(stem) = cleaned.strip_suffix("ies")
        && stem.len() >= 2
    {
        return Some(format!("{stem}y"));
    }
    if let Some(stem) = cleaned.strip_suffix("ses")
        && stem.len() >= 2
    {
        return Some(format!("{stem}s"));
    }
    if let Some(stem) = cleaned.strip_suffix('s')
        && stem.len() >= 2
        && !cleaned.ends_with("ss")
    {
        return Some(stem.to_owned());
    }
    None
}

pub(super) fn is_numeric_literal(raw: &str) -> bool {
    let trimmed = raw.trim_end_matches(['l', 'L', 'f', 'F', 'd', 'D']);
    !trimmed.is_empty()
        && trimmed.chars().all(|ch| ch.is_ascii_digit() || ch == '_')
        && trimmed.chars().any(|ch| ch.is_ascii_digit())
}

pub(super) fn simple_type_name(raw: &str) -> &str {
    let without_generics = raw.split('<').next().unwrap_or(raw).trim();
    without_generics
        .rsplit('.')
        .next()
        .unwrap_or(without_generics)
        .trim()
}

fn is_iterable_type_name(base: &str) -> bool {
    matches!(base, "Iterable") || is_collection_type_name(base)
}

fn is_collection_type_name(base: &str) -> bool {
    matches!(
        base,
        "Collection"
            | "List"
            | "ArrayList"
            | "LinkedList"
            | "Set"
            | "HashSet"
            | "TreeSet"
            | "LinkedHashSet"
            | "Queue"
            | "Deque"
            | "ArrayDeque"
            | "Vector"
            | "Stack"
    )
}

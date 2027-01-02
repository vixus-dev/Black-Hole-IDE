use super::model::{AssistProposal, ProposalKind, ProposalSource};
use crate::lsp::{COMPLETION_ITEM_TAG_DEPRECATED, CompletionItem, INSERT_TEXT_FORMAT_SNIPPET};
use crate::settings::{AssistMethodArgMode, IdePreferences};
use crate::templates::{TabstopGroup, TabstopOccurrence, TemplateExpansion, analyze_scope};

/// Converte um [`CompletionItem`] LSP em [`AssistProposal`] pronto para filtragem e exibição.
pub(in crate::app) fn proposal_from_lsp(
    item: CompletionItem,
    source_rank: usize,
) -> AssistProposal {
    let deprecated = item.is_deprecated();
    let not_visible = detect_not_visible(&item);
    let kind = classify_lsp_kind(&item);
    let (signature_or_params, return_type, origin_or_desc) = extract_display_parts(&item, kind);
    let documentation = item
        .documentation
        .as_ref()
        .map(|doc| doc.as_text().trim().to_owned())
        .filter(|s| !s.is_empty());
    let full_signature = build_full_signature(&item, &signature_or_params, &return_type);
    let filter_text = item
        .filter_text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| base_label_name(&item.label))
        .to_owned();
    let sort_text = item
        .sort_text
        .clone()
        .unwrap_or_else(|| item.label.to_ascii_lowercase());
    let preselect = item.preselect.unwrap_or(false);
    let resolved = documentation.is_some();
    let id = format!("lsp:{source_rank}:{}:{sort_text}", item.label);

    AssistProposal {
        id,
        label: item.label.clone(),
        filter_text,
        sort_text,
        kind,
        signature_or_params,
        return_type,
        origin_or_desc,
        documentation,
        full_signature,
        deprecated,
        not_visible,
        preselect,
        source_rank,
        resolved,
        source: ProposalSource::Lsp(Box::new(item)),
    }
}

pub(in crate::app) fn resolve_cache_key(item: &CompletionItem) -> String {
    format!(
        "{}|{}|{}",
        item.label,
        item.detail.as_deref().unwrap_or(""),
        item.sort_text.as_deref().unwrap_or("")
    )
}

fn detect_not_visible(item: &CompletionItem) -> bool {
    if let Some(data) = item.data.as_ref()
        && let Some(obj) = data.as_object()
        && (obj.get("notVisible").and_then(|v| v.as_bool()) == Some(true)
            || obj.get("visible").and_then(|v| v.as_bool()) == Some(false)
            || obj.get("accessible").and_then(|v| v.as_bool()) == Some(false))
    {
        return true;
    }
    if let Some(detail) = item.detail.as_deref() {
        let lower = detail.to_ascii_lowercase();
        if lower.contains("(not visible)") || lower.contains("[not visible]") {
            return true;
        }
    }
    false
}

fn classify_lsp_kind(item: &CompletionItem) -> ProposalKind {
    match item.kind {
        Some(2..=4) => ProposalKind::Method,
        Some(5) | Some(10) => ProposalKind::Field,
        Some(6) => {
            if item
                .detail
                .as_deref()
                .is_some_and(|d| d.to_ascii_lowercase().contains("parameter"))
            {
                ProposalKind::Parameter
            } else {
                ProposalKind::LocalVariable
            }
        }
        Some(7) | Some(22) => {
            let is_abstract = item
                .detail
                .as_deref()
                .is_some_and(|d| d.to_ascii_lowercase().contains("abstract "));
            if is_abstract {
                ProposalKind::AbstractClass
            } else {
                ProposalKind::Class
            }
        }
        Some(8) => ProposalKind::Interface,
        Some(9) => ProposalKind::Package,
        Some(13) => ProposalKind::Enum,
        Some(14) => ProposalKind::Keyword,
        Some(15) => ProposalKind::PrefixTemplate,
        Some(20) | Some(21) => ProposalKind::Constant,
        _ => {
            let _ = COMPLETION_ITEM_TAG_DEPRECATED;
            ProposalKind::Other
        }
    }
}

fn base_label_name(label: &str) -> &str {
    label
        .split(['(', ':', ' '])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(label)
}

fn extract_display_parts(
    item: &CompletionItem,
    kind: ProposalKind,
) -> (Option<String>, Option<String>, Option<String>) {
    let mut sig = item
        .label_details
        .as_ref()
        .and_then(|d| d.detail.clone())
        .filter(|s| !s.trim().is_empty());
    let mut ret = None;
    let mut origin = item
        .label_details
        .as_ref()
        .and_then(|d| d.description.clone())
        .filter(|s| !s.trim().is_empty());

    if sig.is_none()
        && let Some(paren_idx) = item.label.find('(')
        && let Some(close_idx) = item.label[paren_idx..].rfind(')')
    {
        sig = Some(item.label[paren_idx..=paren_idx + close_idx].to_owned());
    }

    if let Some(detail) = item
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some((left, right)) = detail.split_once(" : ") {
            if sig.is_none() && left.contains('(') {
                sig = Some(left.trim().to_owned());
            }
            if ret.is_none() && !right.trim().is_empty() {
                ret = Some(right.trim().to_owned());
            }
        } else if kind == ProposalKind::Method {
            if let Some(space_idx) = detail.find(' ') {
                let first = detail[..space_idx].trim();
                let rest = detail[space_idx + 1..].trim();
                if ret.is_none() && !first.is_empty() && !first.contains('(') {
                    ret = Some(first.to_owned());
                }
                if origin.is_none() && !rest.is_empty() {
                    origin = Some(rest.to_owned());
                }
            } else if origin.is_none() {
                origin = Some(detail.to_owned());
            }
        } else if matches!(
            kind,
            ProposalKind::Class
                | ProposalKind::AbstractClass
                | ProposalKind::Interface
                | ProposalKind::Enum
        ) {
            if origin.is_none() {
                origin = Some(detail.to_owned());
            }
        } else if ret.is_none() {
            ret = Some(detail.to_owned());
        }
    }

    (sig, ret, origin)
}

fn build_full_signature(
    item: &CompletionItem,
    signature_or_params: &Option<String>,
    return_type: &Option<String>,
) -> Option<String> {
    if let Some(detail) = item
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(detail.to_owned());
    }
    let mut out = item.label.clone();
    if let Some(sig) = signature_or_params
        && !out.contains('(')
    {
        out.push_str(sig);
    }
    if let Some(ret) = return_type {
        out.push_str(" -> ");
        out.push_str(ret);
    }
    Some(out)
}

/// Constrói a [`TemplateExpansion`] para um item LSP, gerando placeholders de argumentos
/// navegáveis via `LinkedEditSession` quando aplicável.
pub(in crate::app) fn build_lsp_item_expansion(
    item: &CompletionItem,
    kind: ProposalKind,
    signature_or_params: Option<&str>,
    source: &str,
    cursor_byte: usize,
    prefs: &IdePreferences,
) -> TemplateExpansion {
    let raw_text = item
        .text_edit
        .as_ref()
        .map(|te| te.new_text())
        .or(item.insert_text.as_deref())
        .unwrap_or(&item.label);

    let is_snippet = item.insert_text_format == Some(INSERT_TEXT_FORMAT_SNIPPET);
    if is_snippet {
        return expand_lsp_snippet(
            raw_text,
            signature_or_params.or(item.detail.as_deref()),
            source,
            cursor_byte,
            prefs,
        );
    }

    if kind == ProposalKind::Method && !raw_text.contains('(') {
        let params = extract_params_from_signature(signature_or_params.or(item.detail.as_deref()));
        return build_method_call_expansion(raw_text, &params, source, cursor_byte, prefs);
    }

    TemplateExpansion {
        text: raw_text.to_owned(),
        cursor_offset: raw_text.len(),
        tabstops: Vec::new(),
    }
}

#[derive(Clone, Debug)]
struct MethodParamSpec {
    type_name: Option<String>,
    param_name: String,
}

fn extract_params_from_signature(sig: Option<&str>) -> Vec<MethodParamSpec> {
    let Some(raw) = sig else {
        return Vec::new();
    };
    let Some(open) = raw.find('(') else {
        return Vec::new();
    };
    let Some(close_rel) = raw[open + 1..].rfind(')') else {
        return Vec::new();
    };
    let inner = raw[open + 1..open + 1 + close_rel].trim();
    if inner.is_empty() {
        return Vec::new();
    }

    split_top_level_commas(inner)
        .into_iter()
        .filter_map(|part| {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                return None;
            }
            if let Some(last_ws) = trimmed.rfind(char::is_whitespace) {
                let ty = trimmed[..last_ws].trim().to_owned();
                let name = trimmed[last_ws + 1..].trim().to_owned();
                Some(MethodParamSpec {
                    type_name: (!ty.is_empty()).then_some(ty),
                    param_name: name,
                })
            } else {
                Some(MethodParamSpec {
                    type_name: None,
                    param_name: trimmed.to_owned(),
                })
            }
        })
        .collect()
}

fn split_top_level_commas(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth_angle = 0usize;
    let mut depth_paren = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '<' => depth_angle += 1,
            '>' => depth_angle = depth_angle.saturating_sub(1),
            '(' => depth_paren += 1,
            ')' => depth_paren = depth_paren.saturating_sub(1),
            ',' if depth_angle == 0 && depth_paren == 0 => {
                parts.push(&input[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&input[start..]);
    parts
}

fn build_method_call_expansion(
    method_name: &str,
    params: &[MethodParamSpec],
    source: &str,
    cursor_byte: usize,
    prefs: &IdePreferences,
) -> TemplateExpansion {
    if params.is_empty() {
        let text = format!("{method_name}()");
        return TemplateExpansion {
            cursor_offset: text.len(),
            text,
            tabstops: Vec::new(),
        };
    }
    if !prefs.assist_fill_method_args {
        let text = format!("{method_name}()");
        return TemplateExpansion {
            cursor_offset: method_name.len() + 1,
            text,
            tabstops: Vec::new(),
        };
    }

    let scope = (prefs.assist_method_arg_mode == AssistMethodArgMode::BestGuess)
        .then(|| analyze_scope(source, cursor_byte));

    let mut text = String::from(method_name);
    text.push('(');
    let mut tabstops = Vec::with_capacity(params.len());

    for (idx, param) in params.iter().enumerate() {
        if idx > 0 {
            text.push_str(", ");
        }
        let mut suggestions = Vec::new();
        let initial_value = if let Some(ref snap) = scope {
            let constraints = param
                .type_name
                .as_deref()
                .map(|ty| vec![ty.to_owned()])
                .unwrap_or_default();
            suggestions = snap.candidates_for(&constraints);
            suggestions
                .first()
                .cloned()
                .unwrap_or_else(|| param.param_name.clone())
        } else {
            param.param_name.clone()
        };

        let start = text.len();
        text.push_str(&initial_value);
        let end = text.len();
        tabstops.push(TabstopGroup {
            id: format!("arg_{idx}"),
            initial_value,
            suggestions,
            occurrences: vec![TabstopOccurrence {
                byte_range: start..end,
            }],
        });
    }
    text.push(')');
    let cursor_offset = text.len();
    TemplateExpansion {
        text,
        cursor_offset,
        tabstops,
    }
}

fn expand_lsp_snippet(
    raw: &str,
    signature_hint: Option<&str>,
    source: &str,
    cursor_byte: usize,
    prefs: &IdePreferences,
) -> TemplateExpansion {
    let param_specs = extract_params_from_signature(signature_hint);
    let scope = (prefs.assist_method_arg_mode == AssistMethodArgMode::BestGuess)
        .then(|| analyze_scope(source, cursor_byte));

    if !prefs.assist_fill_method_args
        && let Some(open) = raw.find('(')
        && raw.ends_with(')')
        && raw[open + 1..raw.len() - 1].contains("${")
    {
        let prefix = &raw[..open];
        let text = format!("{prefix}()");
        return TemplateExpansion {
            cursor_offset: prefix.len() + 1,
            text,
            tabstops: Vec::new(),
        };
    }

    let mut out = String::with_capacity(raw.len());
    let mut tabstops: Vec<(u32, TabstopGroup)> = Vec::new();
    let mut exit_offset: Option<usize> = None;
    let mut arg_index = 0usize;
    let bytes = raw.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && matches!(bytes[i + 1], b'$' | b'\\' | b'}') {
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if bytes[i] == b'$' {
            if raw[i..].starts_with("$0") {
                exit_offset = Some(out.len());
                i += 2;
                continue;
            }
            if raw[i..].starts_with("${")
                && let Some(close_rel) = raw[i + 2..].find('}')
            {
                let inner = &raw[i + 2..i + 2 + close_rel];
                if let Some((num_raw, default_raw)) = inner.split_once(':') {
                    if let Ok(num) = num_raw.trim().parse::<u32>() {
                        if num == 0 {
                            exit_offset = Some(out.len());
                        } else {
                            let mut suggestions = Vec::new();
                            let initial_value = if let Some(ref snap) = scope {
                                let constraints = param_specs
                                    .get(arg_index)
                                    .and_then(|p| p.type_name.clone())
                                    .map(|t| vec![t])
                                    .unwrap_or_default();
                                suggestions = snap.candidates_for(&constraints);
                                suggestions
                                    .first()
                                    .cloned()
                                    .unwrap_or_else(|| default_raw.to_owned())
                            } else {
                                default_raw.to_owned()
                            };
                            arg_index += 1;
                            let start = out.len();
                            out.push_str(&initial_value);
                            let end = out.len();
                            push_snippet_tabstop(
                                &mut tabstops,
                                num,
                                initial_value,
                                suggestions,
                                start..end,
                            );
                        }
                        i += 2 + close_rel + 1;
                        continue;
                    }
                } else if let Ok(num) = inner.trim().parse::<u32>() {
                    if num == 0 {
                        exit_offset = Some(out.len());
                    } else {
                        let pos = out.len();
                        push_snippet_tabstop(
                            &mut tabstops,
                            num,
                            String::new(),
                            Vec::new(),
                            pos..pos,
                        );
                    }
                    i += 2 + close_rel + 1;
                    continue;
                }
            }
        }
        let ch = raw[i..].chars().next().expect("valid char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }

    tabstops.sort_by_key(|(num, _)| *num);
    TemplateExpansion {
        cursor_offset: exit_offset.unwrap_or(out.len()),
        text: out,
        tabstops: tabstops.into_iter().map(|(_, g)| g).collect(),
    }
}

fn push_snippet_tabstop(
    groups: &mut Vec<(u32, TabstopGroup)>,
    num: u32,
    initial_value: String,
    suggestions: Vec<String>,
    byte_range: std::ops::Range<usize>,
) {
    if let Some((_, existing)) = groups.iter_mut().find(|(n, _)| *n == num) {
        existing.occurrences.push(TabstopOccurrence { byte_range });
    } else {
        groups.push((
            num,
            TabstopGroup {
                id: format!("snippet_{num}"),
                initial_value,
                suggestions,
                occurrences: vec![TabstopOccurrence { byte_range }],
            },
        ));
    }
}

use super::model::{AssistProposal, ProposalKind};
use crate::settings::{AssistSortOrder, IdePreferences};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::app) enum MatchTier {
    Exact = 0,
    ExactPrefix = 1,
    CaseInsensitivePrefix = 2,
    CamelCase = 3,
    Subword = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct MatchScore {
    pub(in crate::app) tier: MatchTier,
    pub(in crate::app) span_penalty: usize,
}

/// Avalia se `candidate` corresponde a `query` respeitando flags de *camelCase* e *subword*.
pub(in crate::app) fn match_candidate(
    query: &str,
    candidate: &str,
    match_camel_case: bool,
    match_subword: bool,
) -> Option<MatchScore> {
    if query.is_empty() {
        return Some(MatchScore {
            tier: MatchTier::ExactPrefix,
            span_penalty: 0,
        });
    }
    if candidate.is_empty() {
        return None;
    }

    if candidate == query {
        return Some(MatchScore {
            tier: MatchTier::Exact,
            span_penalty: 0,
        });
    }
    if candidate.starts_with(query) {
        return Some(MatchScore {
            tier: MatchTier::ExactPrefix,
            span_penalty: candidate.len().saturating_sub(query.len()),
        });
    }

    let query_lower = query.to_ascii_lowercase();
    let cand_lower = candidate.to_ascii_lowercase();
    if cand_lower.starts_with(&query_lower) {
        return Some(MatchScore {
            tier: MatchTier::CaseInsensitivePrefix,
            span_penalty: candidate.len().saturating_sub(query.len()),
        });
    }

    if match_camel_case && let Some(penalty) = match_camel_case_humps(query, candidate) {
        return Some(MatchScore {
            tier: MatchTier::CamelCase,
            span_penalty: penalty,
        });
    }

    if match_subword && let Some(penalty) = match_subword_segment(&query_lower, candidate) {
        return Some(MatchScore {
            tier: MatchTier::Subword,
            span_penalty: penalty,
        });
    }

    None
}

fn subword_start_indices(candidate: &str) -> Vec<usize> {
    let chars: Vec<(usize, char)> = candidate.char_indices().collect();
    let mut starts = Vec::new();
    for (pos, &(byte_idx, ch)) in chars.iter().enumerate() {
        if !ch.is_alphanumeric() {
            continue;
        }
        if pos == 0 {
            starts.push(byte_idx);
            continue;
        }
        let prev = chars[pos - 1].1;
        let next = chars.get(pos + 1).map(|&(_, c)| c);
        let after_sep = !prev.is_alphanumeric();
        let lower_to_upper = prev.is_lowercase() && ch.is_uppercase();
        let upper_run_to_lower =
            prev.is_uppercase() && ch.is_uppercase() && next.is_some_and(char::is_lowercase);
        if after_sep || lower_to_upper || upper_run_to_lower {
            starts.push(byte_idx);
        }
    }
    starts
}

/// Correspondência *camelCase* (ex.: `NPE` -> `NullPointerException`, `aLE` -> `arrayListElement`).
fn match_camel_case_humps(query: &str, candidate: &str) -> Option<usize> {
    let q_chars: Vec<char> = query.chars().collect();
    let c_chars: Vec<char> = candidate.chars().collect();
    if q_chars.is_empty() || q_chars.len() > c_chars.len() {
        return None;
    }

    let hump_starts: Vec<usize> = {
        let byte_starts = subword_start_indices(candidate);
        c_chars
            .iter()
            .enumerate()
            .filter_map(|(char_i, _)| {
                let byte_i = candidate
                    .char_indices()
                    .nth(char_i)
                    .map_or(usize::MAX, |(b, _)| b);
                byte_starts.contains(&byte_i).then_some(char_i)
            })
            .collect()
    };

    if hump_starts.len() < 2 {
        return None;
    }

    fn dfs(
        qi: usize,
        ci: usize,
        first_match: Option<usize>,
        humps_used: usize,
        q_chars: &[char],
        c_chars: &[char],
        hump_starts: &[usize],
    ) -> Option<usize> {
        if qi == q_chars.len() {
            return (humps_used >= 2).then_some(first_match.unwrap_or(0));
        }
        let qch = q_chars[qi];
        let q_upper = qch.is_uppercase();
        let q_lower = qch.to_ascii_lowercase();

        for idx in ci..c_chars.len() {
            let cch = c_chars[idx];
            if cch.to_ascii_lowercase() != q_lower {
                continue;
            }
            let is_hump = hump_starts.binary_search(&idx).is_ok();
            let is_contiguous = qi > 0 && idx == ci;
            if qi == 0 && !is_hump {
                continue;
            }
            if q_upper && !is_hump && !cch.is_uppercase() {
                continue;
            }
            if !is_hump && !is_contiguous {
                continue;
            }
            let next_humps = humps_used + usize::from(is_hump);
            if let Some(res) = dfs(
                qi + 1,
                idx + 1,
                first_match.or(Some(idx)),
                next_humps,
                q_chars,
                c_chars,
                hump_starts,
            ) {
                return Some(res);
            }
        }
        None
    }

    dfs(0, 0, None, 0, &q_chars, &c_chars, &hump_starts)
}

/// Correspondência *subword*: casa o início de qualquer subpalavra interna (ex.: `Pointer` em `NullPointerException`).
fn match_subword_segment(query_lower: &str, candidate: &str) -> Option<usize> {
    let starts = subword_start_indices(candidate);
    for (order, &byte_start) in starts.iter().enumerate() {
        if byte_start == 0 {
            continue;
        }
        let tail_lower = candidate[byte_start..].to_ascii_lowercase();
        if tail_lower.starts_with(query_lower) {
            return Some(order);
        }
    }
    None
}

/// Filtra e ordena propostas aplicando todas as preferências de Assistente.
pub(in crate::app) fn filter_and_sort_proposals(
    proposals: &[AssistProposal],
    query: &str,
    prefs: &IdePreferences,
) -> Vec<AssistProposal> {
    let mut scored: Vec<(AssistProposal, MatchScore)> = proposals
        .iter()
        .filter(|prop| {
            if prefs.assist_hide_deprecated && prop.deprecated {
                return false;
            }
            if prefs.assist_hide_not_visible && prop.not_visible {
                return false;
            }
            true
        })
        .filter_map(|prop| {
            let candidate = if prop.filter_text.is_empty() {
                &prop.label
            } else {
                &prop.filter_text
            };
            let score = match_candidate(
                query,
                candidate,
                prefs.assist_match_camel_case,
                prefs.assist_match_subword,
            )?;
            Some((prop.clone(), score))
        })
        .collect();

    match prefs.assist_sort_order {
        AssistSortOrder::Alphabetical => {
            scored.sort_by(|(a, _), (b, _)| {
                a.label
                    .to_ascii_lowercase()
                    .cmp(&b.label.to_ascii_lowercase())
                    .then_with(|| a.label.cmp(&b.label))
                    .then_with(|| a.source_rank.cmp(&b.source_rank))
            });
        }
        AssistSortOrder::Relevance => {
            scored.sort_by(|(a, sa), (b, sb)| {
                b.preselect
                    .cmp(&a.preselect)
                    .then_with(|| sa.tier.cmp(&sb.tier))
                    .then_with(|| template_priority(a, query).cmp(&template_priority(b, query)))
                    .then_with(|| a.sort_text.cmp(&b.sort_text))
                    .then_with(|| sa.span_penalty.cmp(&sb.span_penalty))
                    .then_with(|| a.source_rank.cmp(&b.source_rank))
                    .then_with(|| {
                        a.label
                            .to_ascii_lowercase()
                            .cmp(&b.label.to_ascii_lowercase())
                    })
            });
        }
    }

    scored.into_iter().map(|(prop, _)| prop).collect()
}

fn template_priority(prop: &AssistProposal, query: &str) -> u8 {
    let is_template = matches!(
        prop.kind,
        ProposalKind::PrefixTemplate | ProposalKind::PostfixTemplate
    );
    if !is_template {
        return 1;
    }
    if !query.is_empty() && prop.filter_text.eq_ignore_ascii_case(query) {
        0
    } else {
        2
    }
}

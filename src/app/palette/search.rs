use super::types::{
    MAX_CLASSES_PER_SEARCH, MAX_FILES_PER_SEARCH, MAX_METHODS_PER_SEARCH, MAX_VARIABLES_PER_SEARCH,
    PaletteIndex, PaletteResultItem, PaletteSection, PaletteSymbolKind,
};
use crate::{icons::Icon, theme::SECONDARY};
use eframe::egui::{self, Color32, FontId};
use std::collections::HashSet;
use std::path::Path;

pub(super) fn build_palette_results(
    index: &PaletteIndex,
    raw_query: &str,
) -> Vec<PaletteResultItem> {
    let query = raw_query.trim();
    let has_query = !query.is_empty();

    // 1. ARQUIVOS (com nome parecido na mesma ordem das letras)
    let mut scored_files: Vec<(i32, usize, PaletteResultItem)> = Vec::new();
    let mut matched_file_stems: HashSet<String> = HashSet::new();

    for (file_idx, file) in index.files.iter().enumerate() {
        let match_res = if !has_query {
            Some((0, Vec::new()))
        } else if let Some((score, positions)) = subsequence_match(query, &file.file_name) {
            Some((score + 5_000, positions))
        } else if let Some((score, _)) = subsequence_match(query, &file.display_path) {
            Some((score, Vec::new()))
        } else {
            None
        };

        let Some((mut score, match_positions)) = match_res else {
            continue;
        };

        if file.is_open {
            score += 400;
        }
        let lower_path = file.display_path.to_ascii_lowercase();
        if lower_path.contains("src\\") || lower_path.contains("src/") {
            score += 250;
        } else if lower_path.starts_with("bin\\")
            || lower_path.starts_with("bin/")
            || lower_path.contains("\\bin\\")
            || lower_path.contains("/bin/")
            || lower_path.starts_with("build\\")
            || lower_path.starts_with("out\\")
        {
            score -= 220;
        }

        if let Some(stem) = Path::new(&file.file_name)
            .file_stem()
            .and_then(|s| s.to_str())
        {
            matched_file_stems.insert(stem.to_ascii_lowercase());
        }

        let badge = if file.is_sample && file.is_open {
            Some("exemplo · aberto".to_owned())
        } else if file.is_sample {
            Some("exemplo".to_owned())
        } else if file.is_open {
            Some("aberto".to_owned())
        } else {
            None
        };

        scored_files.push((
            score,
            file_idx,
            PaletteResultItem {
                section: PaletteSection::Files,
                title: file.file_name.clone(),
                subtitle: file.display_path.clone(),
                badge,
                kind_label: language_display_name(file.language),
                icon: file.icon.0,
                icon_color: file.icon.1,
                file_index: file_idx,
                line: None,
                match_positions,
            },
        ));
    }

    scored_files.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.2.subtitle.len().cmp(&b.2.subtitle.len()))
            .then_with(|| a.2.title.to_lowercase().cmp(&b.2.title.to_lowercase()))
            .then_with(|| a.1.cmp(&b.1))
    });
    scored_files.truncate(MAX_FILES_PER_SEARCH);

    let mut out: Vec<PaletteResultItem> = scored_files.into_iter().map(|x| x.2).collect();
    if !has_query {
        return out;
    }

    // 2. CLASSES / 3. MÉTODOS / 4. VARIÁVEIS
    let mut scored_classes: Vec<(i32, usize, PaletteResultItem)> = Vec::new();
    let mut scored_methods: Vec<(i32, usize, PaletteResultItem)> = Vec::new();
    let mut scored_vars: Vec<(i32, usize, PaletteResultItem)> = Vec::new();

    for (sym_idx, sym) in index.symbols.iter().enumerate() {
        let Some((score, match_positions)) = subsequence_match(query, &sym.name) else {
            continue;
        };
        let Some(file) = index.files.get(sym.file_index) else {
            continue;
        };

        match sym.kind {
            PaletteSymbolKind::Class(ck) => {
                // Evita duplicar exatamente a classe principal quando o arquivo de mesmo nome já está em Arquivos
                if matched_file_stems.contains(&sym.name.to_ascii_lowercase())
                    && file
                        .file_name
                        .split('.')
                        .next()
                        .is_some_and(|stem| stem.eq_ignore_ascii_case(&sym.name))
                {
                    continue;
                }
                let (icon, icon_color) = ck.icon();
                scored_classes.push((
                    score,
                    sym_idx,
                    PaletteResultItem {
                        section: PaletteSection::Classes,
                        title: sym.display_title.clone(),
                        subtitle: format!("{}:{}", file.display_path, sym.line),
                        badge: if sym.detail.is_empty() {
                            None
                        } else {
                            Some(sym.detail.clone())
                        },
                        kind_label: ck.label(),
                        icon,
                        icon_color,
                        file_index: sym.file_index,
                        line: Some(sym.line),
                        match_positions,
                    },
                ));
            }
            PaletteSymbolKind::Method => {
                scored_methods.push((
                    score,
                    sym_idx,
                    PaletteResultItem {
                        section: PaletteSection::Methods,
                        title: sym.display_title.clone(),
                        subtitle: format!("{}:{}", file.display_path, sym.line),
                        badge: if sym.detail.is_empty() {
                            None
                        } else {
                            Some(sym.detail.clone())
                        },
                        kind_label: "Método",
                        icon: Icon::SymbolMethod,
                        icon_color: SECONDARY,
                        file_index: sym.file_index,
                        line: Some(sym.line),
                        match_positions,
                    },
                ));
            }
            PaletteSymbolKind::Variable => {
                scored_vars.push((
                    score,
                    sym_idx,
                    PaletteResultItem {
                        section: PaletteSection::Variables,
                        title: sym.display_title.clone(),
                        subtitle: format!("{}:{}", file.display_path, sym.line),
                        badge: if sym.detail.is_empty() {
                            None
                        } else {
                            Some(sym.detail.clone())
                        },
                        kind_label: "Variável",
                        icon: Icon::SymbolVariable,
                        icon_color: SECONDARY,
                        file_index: sym.file_index,
                        line: Some(sym.line),
                        match_positions,
                    },
                ));
            }
        }
    }

    let sort_symbols = |list: &mut Vec<(i32, usize, PaletteResultItem)>, cap: usize| {
        list.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.2.title.len().cmp(&b.2.title.len()))
                .then_with(|| a.2.title.to_lowercase().cmp(&b.2.title.to_lowercase()))
                .then_with(|| a.1.cmp(&b.1))
        });
        list.truncate(cap);
    };

    sort_symbols(&mut scored_classes, MAX_CLASSES_PER_SEARCH);
    sort_symbols(&mut scored_methods, MAX_METHODS_PER_SEARCH);
    sort_symbols(&mut scored_vars, MAX_VARIABLES_PER_SEARCH);

    out.extend(scored_classes.into_iter().map(|x| x.2));
    out.extend(scored_methods.into_iter().map(|x| x.2));
    out.extend(scored_vars.into_iter().map(|x| x.2));
    out
}

fn language_display_name(lang: &str) -> &'static str {
    match lang {
        "java" => "Java",
        "xml" => "XML",
        "json" => "JSON",
        "rs" => "Rust",
        "md" => "Markdown",
        "toml" => "TOML",
        "yaml" => "YAML",
        "html" => "HTML",
        "css" => "CSS",
        "js" => "JavaScript",
        "ts" => "TypeScript",
        "py" => "Python",
        "c" | "h" => "C",
        "cpp" => "C++",
        "sh" => "Shell",
        _ => "Arquivo",
    }
}

/// Faz matching por subsequência (mesmas letras na mesma ordem, case-insensitive)
/// e retorna `(pontuação, índices_de_caracteres_combinados)`.
pub(in crate::app) fn subsequence_match(query: &str, candidate: &str) -> Option<(i32, Vec<usize>)> {
    let q_chars: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect();
    if q_chars.is_empty() {
        return Some((0, Vec::new()));
    }
    let cand_orig: Vec<char> = candidate.chars().collect();
    let cand_lower: Vec<char> = cand_orig
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();

    if cand_lower.len() < q_chars.len() {
        return None;
    }

    let q_str: String = q_chars.iter().collect();
    let cand_str: String = cand_lower.iter().collect();
    let stem_lower = Path::new(candidate)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    let mut best: Option<(i32, Vec<usize>)> = None;

    for start in 0..cand_lower.len() {
        if cand_lower[start] != q_chars[0] {
            continue;
        }
        let mut positions = Vec::with_capacity(q_chars.len());
        positions.push(start);
        let mut qi = 1usize;
        let mut ci = start + 1;
        while qi < q_chars.len() && ci < cand_lower.len() {
            if cand_lower[ci] == q_chars[qi] {
                positions.push(ci);
                qi += 1;
            }
            ci += 1;
        }
        if qi != q_chars.len() {
            break;
        }

        let mut score = 100i32;
        if cand_str == q_str {
            score += 10_000;
        } else if !stem_lower.is_empty() && stem_lower == q_str {
            score += 8_000;
        } else if cand_str.starts_with(&q_str) {
            score += 4_000;
        } else if cand_str.contains(&q_str) {
            score += 2_000;
        }

        score -= (start as i32) * 2;
        score -= cand_orig.len() as i32;

        for (k, &pos) in positions.iter().enumerate() {
            if is_word_boundary(&cand_orig, pos) {
                score += 45;
            }
            if k > 0 {
                let prev = positions[k - 1];
                if pos == prev + 1 {
                    score += 30;
                } else {
                    score -= ((pos - prev - 1) as i32) * 3;
                }
            }
        }

        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, positions));
        }
    }

    best
}

fn is_word_boundary(chars: &[char], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = chars[idx - 1];
    let curr = chars[idx];
    matches!(prev, '_' | '-' | '.' | '/' | '\\' | ' ')
        || (prev.is_lowercase() && curr.is_uppercase())
}

pub(super) fn build_highlighted_job(
    text: &str,
    match_positions: &[usize],
    font_id: FontId,
    normal_color: Color32,
    highlight_color: Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut current = String::new();
    let mut current_hl = false;

    for (idx, ch) in text.chars().enumerate() {
        let is_hl = match_positions.contains(&idx);
        if idx > 0 && is_hl != current_hl && !current.is_empty() {
            job.append(
                &current,
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    color: if current_hl {
                        highlight_color
                    } else {
                        normal_color
                    },
                    ..Default::default()
                },
            );
            current.clear();
        }
        current_hl = is_hl;
        current.push(ch);
    }
    if !current.is_empty() {
        job.append(
            &current,
            0.0,
            egui::TextFormat {
                font_id,
                color: if current_hl {
                    highlight_color
                } else {
                    normal_color
                },
                ..Default::default()
            },
        );
    }
    job
}

pub(super) fn truncate_left_for_width(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars || max_chars <= 3 {
        return text.to_owned();
    }
    let skip = count - (max_chars - 1);
    let tail: String = text.chars().skip(skip).collect();
    format!("…{tail}")
}

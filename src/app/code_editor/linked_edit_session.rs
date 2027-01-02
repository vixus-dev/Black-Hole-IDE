//! Modelo de dados e matemática UTF-8 de offsets da sessão de Edição Vinculada.

use super::{
    buffer::floor_char_boundary,
    cursor::CursorSelection,
    history::{AppliedDelta, TextDelta},
};
use crate::documents::Document;
use crate::templates::TemplateExpansion;
use std::ops::Range;

/// Grupo de tabstops espelhados dentro de uma sessão Linked Edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkedEditGroup {
    pub(crate) id: String,
    pub(crate) suggestions: Vec<String>,
    pub(crate) occurrences: Vec<Range<usize>>,
}

/// Estado completo de uma sessão Linked Edit ativa para uma visualização `(pane_id, doc_id)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkedEditSession {
    pub(crate) groups: Vec<LinkedEditGroup>,
    pub(crate) active_group_idx: usize,
    pub(crate) primary_occ_idx: usize,
    pub(crate) exit_offset: usize,
    pub(crate) dropdown_open: bool,
    pub(crate) dropdown_selected: usize,
    pub(crate) dropdown_user_navigated: bool,
    pub(crate) filter_query: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LinkedActionOutcome {
    pub(crate) handled: bool,
    pub(crate) text_changed: bool,
    pub(crate) cursor_moved: bool,
}

pub(super) struct LinkedMirrorOutcome {
    pub(super) deltas: Vec<TextDelta>,
    pub(super) applied_deltas: Vec<AppliedDelta>,
    pub(super) min_edit_start: usize,
}

impl LinkedEditSession {
    pub(crate) fn from_expansion(
        base_offset: usize,
        expansion: &TemplateExpansion,
    ) -> Option<Self> {
        let mut groups = Vec::new();
        for group in &expansion.tabstops {
            let occurrences: Vec<Range<usize>> = group
                .occurrences
                .iter()
                .map(|occ| (base_offset + occ.byte_range.start)..(base_offset + occ.byte_range.end))
                .collect();
            if !occurrences.is_empty() {
                groups.push(LinkedEditGroup {
                    id: group.id.clone(),
                    suggestions: group.suggestions.clone(),
                    occurrences,
                });
            }
        }
        if groups.is_empty() {
            return None;
        }
        let mut session = Self {
            groups,
            active_group_idx: 0,
            primary_occ_idx: 0,
            exit_offset: base_offset + expansion.cursor_offset,
            dropdown_open: false,
            dropdown_selected: 0,
            dropdown_user_navigated: false,
            filter_query: String::new(),
        };
        session.enter_group(0, 0);
        Some(session)
    }

    pub(crate) fn enter_group(&mut self, group_idx: usize, occ_idx: usize) {
        if self.groups.is_empty() {
            return;
        }
        self.active_group_idx = group_idx.min(self.groups.len() - 1);
        let occ_len = self.groups[self.active_group_idx].occurrences.len();
        self.primary_occ_idx = occ_idx.min(occ_len.saturating_sub(1));
        self.filter_query.clear();
        self.dropdown_open = !self.groups[self.active_group_idx].suggestions.is_empty();
        self.dropdown_selected = 0;
        self.dropdown_user_navigated = false;
    }

    pub(crate) fn active_group(&self) -> Option<&LinkedEditGroup> {
        self.groups.get(self.active_group_idx)
    }

    pub(crate) fn active_occurrence(&self) -> Option<Range<usize>> {
        self.active_group()?
            .occurrences
            .get(self.primary_occ_idx)
            .cloned()
    }

    pub(crate) fn active_selection(&self) -> Option<CursorSelection> {
        let occ = self.active_occurrence()?;
        Some(CursorSelection::new(occ.start, occ.end))
    }

    pub(crate) fn filtered_suggestions(&self) -> Vec<&str> {
        let Some(group) = self.active_group() else {
            return Vec::new();
        };
        if self.filter_query.is_empty() {
            return group.suggestions.iter().map(String::as_str).collect();
        }
        let needle = self.filter_query.to_ascii_lowercase();
        let mut prefix_hits = Vec::new();
        let mut contains_hits = Vec::new();
        for suggestion in &group.suggestions {
            let lower = suggestion.to_ascii_lowercase();
            if lower.starts_with(&needle) {
                prefix_hits.push(suggestion.as_str());
            } else if lower.contains(&needle) {
                contains_hits.push(suggestion.as_str());
            }
        }
        prefix_hits.extend(contains_hits);
        prefix_hits
    }

    pub(crate) fn has_visible_dropdown(&self) -> bool {
        self.dropdown_open && !self.filtered_suggestions().is_empty()
    }

    pub(crate) fn selected_suggestion(&self) -> Option<String> {
        let items = self.filtered_suggestions();
        items.get(self.dropdown_selected).map(|s| (*s).to_owned())
    }

    pub(crate) fn move_dropdown(&mut self, delta: isize) -> bool {
        let len = self.filtered_suggestions().len();
        if !self.dropdown_open || len == 0 {
            return false;
        }
        let cur = self.dropdown_selected.min(len - 1) as isize;
        let next = (cur + delta).rem_euclid(len as isize) as usize;
        self.dropdown_selected = next;
        self.dropdown_user_navigated = true;
        true
    }

    pub(crate) fn find_occurrence_for_selection(
        &self,
        sel: CursorSelection,
    ) -> Option<(usize, usize)> {
        let s = sel.start();
        let e = sel.end();
        if let Some(group) = self.groups.get(self.active_group_idx)
            && let Some(occ) = group.occurrences.get(self.primary_occ_idx)
            && s >= occ.start
            && e <= occ.end
        {
            return Some((self.active_group_idx, self.primary_occ_idx));
        }
        for (g_idx, group) in self.groups.iter().enumerate() {
            for (o_idx, occ) in group.occurrences.iter().enumerate() {
                if s >= occ.start && e <= occ.end {
                    return Some((g_idx, o_idx));
                }
            }
        }
        None
    }

    pub(crate) fn update_filter_from_active_text(&mut self, active_text: &str) {
        self.filter_query = active_text.to_owned();
        let count = self.filtered_suggestions().len();
        if count == 0 {
            self.dropdown_open = false;
            self.dropdown_selected = 0;
            self.dropdown_user_navigated = false;
        } else {
            self.dropdown_open = true;
            self.dropdown_selected = self.dropdown_selected.min(count - 1);
            self.dropdown_user_navigated = false;
        }
    }

    pub(super) fn apply_local_edit(
        &mut self,
        doc: &mut Document,
        rel_range: Range<usize>,
        replacement: &str,
    ) -> LinkedMirrorOutcome {
        let active_g = self.active_group_idx;
        let occurrences: Vec<(usize, Range<usize>)> = self.groups[active_g]
            .occurrences
            .iter()
            .cloned()
            .enumerate()
            .collect();

        let mut edits: Vec<(usize, Range<usize>)> = occurrences
            .into_iter()
            .map(|(o_idx, occ)| {
                let occ_len = occ.end.saturating_sub(occ.start);
                let local_start = rel_range.start.min(occ_len);
                let local_end = rel_range.end.min(occ_len).max(local_start);
                let abs_start = floor_char_boundary(&doc.text, occ.start + local_start);
                let abs_end = floor_char_boundary(&doc.text, occ.start + local_end).max(abs_start);
                (o_idx, abs_start..abs_end)
            })
            .collect();

        edits.sort_by(|a, b| b.1.start.cmp(&a.1.start).then_with(|| b.0.cmp(&a.0)));

        let mut deltas = Vec::with_capacity(edits.len());
        let mut applied_deltas = Vec::with_capacity(edits.len());
        let mut min_edit_start = usize::MAX;

        for (target_o, abs_range) in edits {
            let edit_start = abs_range.start;
            let old_len = abs_range.end - abs_range.start;
            let new_len = replacement.len();
            let deleted_text = doc.text[abs_range.clone()].to_owned();
            doc.replace_text_range(abs_range, replacement);

            deltas.push(TextDelta {
                start: edit_start,
                deleted_text,
                inserted_text: replacement.to_owned(),
            });
            applied_deltas.push(AppliedDelta {
                start: edit_start,
                old_len,
                new_len,
            });
            min_edit_start = min_edit_start.min(edit_start);
            self.adjust_offsets_after_edit(active_g, target_o, old_len, new_len);
        }

        LinkedMirrorOutcome {
            deltas,
            applied_deltas,
            min_edit_start: if min_edit_start == usize::MAX {
                0
            } else {
                min_edit_start
            },
        }
    }

    fn adjust_offsets_after_edit(
        &mut self,
        active_g: usize,
        target_o: usize,
        old_len: usize,
        new_len: usize,
    ) {
        let delta = new_len as isize - old_len as isize;
        let target_occ = self.groups[active_g].occurrences[target_o].clone();

        if self.exit_offset >= target_occ.end {
            self.exit_offset = (self.exit_offset as isize + delta).max(0) as usize;
        }

        for (g_idx, group) in self.groups.iter_mut().enumerate() {
            for (o_idx, occ) in group.occurrences.iter_mut().enumerate() {
                if (g_idx, o_idx) == (active_g, target_o) {
                    occ.end = (occ.end as isize + delta).max(occ.start as isize) as usize;
                } else if occ.start > target_occ.start
                    || (occ.start == target_occ.start && occ.start >= target_occ.end)
                {
                    occ.start = (occ.start as isize + delta).max(0) as usize;
                    occ.end = (occ.end as isize + delta).max(occ.start as isize) as usize;
                }
            }
        }
    }
}

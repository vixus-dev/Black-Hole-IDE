//! Orquestração da Edição Vinculada (*Linked Edit*) e expansão de templates no `CodeEditorEngine`.

pub(crate) use super::linked_edit_session::{LinkedActionOutcome, LinkedEditSession};
use super::{
    CodeEditorEngine,
    buffer::{floor_char_boundary, next_char_boundary, prev_char_boundary},
    cursor::{CursorSelection, EditorViewKey, word_left_boundary, word_right_boundary},
    history::{AppliedDelta, EditEntry, TextDelta},
};
use crate::documents::Document;
use crate::templates::{
    TemplateExpandContext, TemplateExpansion, TemplateMode, expand_template, extract_prefix_trigger,
};
use std::ops::Range;
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) enum LinkedKeyAction {
    DropdownUp,
    DropdownDown,
    Escape,
    Enter,
    Tab,
    ShiftTab,
}

#[derive(Clone, Copy)]
pub(super) enum LinkedDeleteKind {
    CharBack,
    CharForward,
    WordBack,
    WordForward,
}

impl CodeEditorEngine {
    pub(crate) fn has_linked_edit(&self, key: EditorViewKey) -> bool {
        self.linked_sessions.contains_key(&key)
    }

    pub(crate) fn linked_edit(&self, key: EditorViewKey) -> Option<&LinkedEditSession> {
        self.linked_sessions.get(&key)
    }

    pub(crate) fn linked_edit_has_open_dropdown(&self, key: EditorViewKey) -> bool {
        self.linked_sessions
            .get(&key)
            .is_some_and(LinkedEditSession::has_visible_dropdown)
    }

    /// Tenta expandir um template Prefix exato ao pressionar `Tab` (fora de Linked Edit).
    pub(crate) fn try_expand_prefix_with_tab(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        expand_prefix_with_tab: bool,
        now: Instant,
    ) -> bool {
        if !expand_prefix_with_tab
            || self.has_linked_edit(key)
            || !doc.is_text()
            || doc.language() != "java"
        {
            return false;
        }
        let sel = self.view_mut(key, doc).selection;
        if !sel.is_empty() {
            return false;
        }
        let Some(trigger) = extract_prefix_trigger(&doc.text, sel.head) else {
            return false;
        };
        let Some(template) = self
            .template_catalog
            .matching_prefix(&trigger.prefix)
            .into_iter()
            .find(|tpl| {
                tpl.enabled && tpl.mode == TemplateMode::Prefix && tpl.shortcut == trigger.prefix
            })
        else {
            return false;
        };
        let Ok(expansion) = expand_template(
            &template,
            TemplateExpandContext {
                source: &doc.text,
                cursor_byte: trigger.replace_range.start,
                base_indent: &trigger.base_indent,
                postfix_expr: None,
                line_ending: None,
            },
        ) else {
            return false;
        };
        self.apply_template_expansion(key, doc, trigger.replace_range, expansion, now)
    }

    /// Aplica qualquer [`TemplateExpansion`] substituindo `replace_range` e iniciando Linked Edit
    /// quando houver tabstops.
    pub(crate) fn apply_template_expansion(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        replace_range: Range<usize>,
        expansion: TemplateExpansion,
        now: Instant,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        self.end_linked_edit_preserving_cursor(key, doc.id, None);
        self.ensure_doc_index(doc);
        let base_offset = floor_char_boundary(&doc.text, replace_range.start);
        let end_offset = floor_char_boundary(&doc.text, replace_range.end).max(base_offset);
        let clamped_range = base_offset..end_offset;

        let cursor_before = self.view_mut(key, doc).selection;
        let old_len = clamped_range.end - clamped_range.start;
        let new_len = expansion.text.len();
        let deleted_text = doc.text[clamped_range.clone()].to_owned();
        let new_revision = doc.replace_text_range(clamped_range, &expansion.text);

        if let Some(index) = self.line_indices.get_mut(&doc.id) {
            index.apply_edit(&doc.text, new_revision, base_offset, old_len, new_len);
        }

        let session = LinkedEditSession::from_expansion(base_offset, &expansion);
        let exit_offset = (base_offset + expansion.cursor_offset).min(doc.text.len());
        let cursor_after = session
            .as_ref()
            .and_then(LinkedEditSession::active_selection)
            .unwrap_or_else(|| CursorSelection::collapsed(exit_offset));
        let grouped_session = session.is_some();

        let mut entry = EditEntry::single(
            base_offset,
            deleted_text,
            expansion.text,
            cursor_before,
            cursor_after,
            now,
            false,
        );
        entry.grouped_session = grouped_session;
        self.histories.entry(doc.id).or_default().record(entry);

        let view = self.views.entry(key).or_default();
        view.selection = cursor_after;
        view.selection.clamp(&doc.text);
        view.preferred_col = None;

        self.last_edit = Some((doc.id, base_offset));
        self.sync_sibling_panes(key, doc, base_offset, old_len, new_len);

        if let Some(session) = session {
            self.linked_sessions.insert(key, session);
        }
        true
    }

    /// Aplica uma expansão do Code Assistant junto com edições extras (ex.: auto-import)
    /// em uma única entrada atômica de histórico (`Undo`/`Redo`), iniciando Linked Edit
    /// quando houver tabstops.
    pub(crate) fn apply_assist_edits(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        main_range: Range<usize>,
        expansion: TemplateExpansion,
        extra_edits: Vec<(Range<usize>, String)>,
        now: Instant,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        if extra_edits.is_empty() {
            return self.apply_template_expansion(key, doc, main_range, expansion, now);
        }

        self.end_linked_edit_preserving_cursor(key, doc.id, None);
        self.ensure_doc_index(doc);
        let main_start = floor_char_boundary(&doc.text, main_range.start);
        let main_end = floor_char_boundary(&doc.text, main_range.end).max(main_start);
        let cursor_before = self.view_mut(key, doc).selection;

        let mut all_edits: Vec<(Range<usize>, String, bool)> =
            Vec::with_capacity(extra_edits.len() + 1);
        let mut main_shift = 0isize;
        for (raw_range, text) in extra_edits {
            let s = floor_char_boundary(&doc.text, raw_range.start);
            let e = floor_char_boundary(&doc.text, raw_range.end).max(s);
            if e > main_start && s < main_end {
                continue;
            }
            if e <= main_start {
                main_shift += text.len() as isize - (e - s) as isize;
            }
            all_edits.push((s..e, text, false));
        }
        all_edits.push((main_start..main_end, expansion.text.clone(), true));
        all_edits.sort_by(|a, b| {
            b.0.start
                .cmp(&a.0.start)
                .then_with(|| b.0.end.cmp(&a.0.end))
        });

        let mut deltas = Vec::with_capacity(all_edits.len());
        let mut applied_deltas = Vec::with_capacity(all_edits.len());
        let mut min_edit_start = usize::MAX;
        let mut new_revision = doc.revision;

        for (range, new_text, _) in all_edits {
            let edit_start = range.start;
            let old_len = range.end - range.start;
            let new_len = new_text.len();
            let deleted_text = doc.text[range.clone()].to_owned();
            new_revision = doc.replace_text_range(range, &new_text);

            deltas.push(TextDelta {
                start: edit_start,
                deleted_text,
                inserted_text: new_text,
            });
            applied_deltas.push(AppliedDelta {
                start: edit_start,
                old_len,
                new_len,
            });
            min_edit_start = min_edit_start.min(edit_start);
        }

        if let Some(index) = self.line_indices.get_mut(&doc.id) {
            index.sync(&doc.text, new_revision);
        }

        let final_main_base = (main_start as isize + main_shift).max(0) as usize;
        let session = LinkedEditSession::from_expansion(final_main_base, &expansion);
        let exit_offset = (final_main_base + expansion.cursor_offset).min(doc.text.len());
        let cursor_after = session
            .as_ref()
            .and_then(LinkedEditSession::active_selection)
            .unwrap_or_else(|| CursorSelection::collapsed(exit_offset));
        let grouped_session = session.is_some();

        self.histories.entry(doc.id).or_default().record(EditEntry {
            deltas,
            cursor_before,
            cursor_after,
            timestamp: now,
            coalesceable: false,
            grouped_session,
        });

        let view = self.views.entry(key).or_default();
        view.selection = cursor_after;
        view.selection.clamp(&doc.text);
        view.preferred_col = None;

        self.last_edit = Some((
            doc.id,
            if min_edit_start == usize::MAX {
                final_main_base
            } else {
                min_edit_start
            },
        ));
        self.sync_sibling_panes_deltas(key, doc, &applied_deltas);

        if let Some(session) = session {
            self.linked_sessions.insert(key, session);
        }
        true
    }

    pub(crate) fn linked_edit_dropdown_move(&mut self, key: EditorViewKey, delta: isize) -> bool {
        self.linked_sessions
            .get_mut(&key)
            .is_some_and(|session| session.move_dropdown(delta))
    }

    pub(crate) fn linked_edit_apply_suggestion(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        suggestion: &str,
        now: Instant,
    ) -> bool {
        let Some(occ) = self
            .linked_sessions
            .get(&key)
            .and_then(LinkedEditSession::active_occurrence)
        else {
            return false;
        };
        let occ_len = occ.end.saturating_sub(occ.start);
        let applied =
            self.apply_linked_mirror_edit(key, doc, 0..occ_len, suggestion, suggestion.len(), now);
        if applied && let Some(session) = self.linked_sessions.get_mut(&key) {
            session.dropdown_open = false;
            session.dropdown_user_navigated = false;
            if let Some(updated_occ) = session.active_occurrence() {
                let end_sel = CursorSelection::collapsed(updated_occ.end);
                let view = self.views.entry(key).or_default();
                view.selection = end_sel;
                view.selection.clamp(&doc.text);
                view.preferred_col = None;
            }
        }
        applied
    }

    pub(crate) fn linked_edit_next_group(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> LinkedActionOutcome {
        let Some(session) = self.linked_sessions.get(&key) else {
            return LinkedActionOutcome::default();
        };
        let suggestion_to_apply = if session.dropdown_open && session.dropdown_user_navigated {
            session.selected_suggestion()
        } else {
            None
        };
        let mut text_changed = false;
        if let Some(suggestion) = suggestion_to_apply {
            text_changed = self.linked_edit_apply_suggestion(key, doc, &suggestion, now);
        }

        let Some(session) = self.linked_sessions.get_mut(&key) else {
            return LinkedActionOutcome {
                handled: true,
                text_changed,
                cursor_moved: true,
            };
        };
        if session.active_group_idx + 1 < session.groups.len() {
            let next_idx = session.active_group_idx + 1;
            session.enter_group(next_idx, 0);
            if let Some(sel) = session.active_selection() {
                let view = self.views.entry(key).or_default();
                view.selection = sel;
                view.selection.clamp(&doc.text);
                view.preferred_col = None;
            }
        } else {
            let exit_offset = session.exit_offset;
            self.finish_linked_edit_at_exit(key, doc, exit_offset);
        }
        LinkedActionOutcome {
            handled: true,
            text_changed,
            cursor_moved: true,
        }
    }

    pub(crate) fn linked_edit_prev_group(&mut self, key: EditorViewKey, doc: &Document) -> bool {
        let Some(session) = self.linked_sessions.get_mut(&key) else {
            return false;
        };
        let prev_idx = session.active_group_idx.saturating_sub(1);
        session.enter_group(prev_idx, 0);
        if let Some(sel) = session.active_selection() {
            let view = self.views.entry(key).or_default();
            view.selection = sel;
            view.selection.clamp(&doc.text);
            view.preferred_col = None;
        }
        true
    }

    pub(crate) fn linked_edit_confirm_enter(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> LinkedActionOutcome {
        let Some(session) = self.linked_sessions.get(&key) else {
            return LinkedActionOutcome::default();
        };
        if session.dropdown_open
            && session.dropdown_user_navigated
            && let Some(suggestion) = session.selected_suggestion()
        {
            let _ = self.linked_edit_apply_suggestion(key, doc, &suggestion, now);
            let mut out = self.linked_edit_next_group(key, doc, now);
            out.text_changed = true;
            return out;
        }
        let exit_offset = session.exit_offset;
        self.finish_linked_edit_at_exit(key, doc, exit_offset);
        LinkedActionOutcome {
            handled: true,
            text_changed: false,
            cursor_moved: true,
        }
    }

    pub(super) fn handle_linked_key_action(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        action: LinkedKeyAction,
        now: Instant,
    ) -> LinkedActionOutcome {
        if !self.has_linked_edit(key) {
            return LinkedActionOutcome::default();
        }
        match action {
            LinkedKeyAction::DropdownUp => {
                if self.linked_edit_has_open_dropdown(key) {
                    let _ = self.linked_edit_dropdown_move(key, -1);
                    return LinkedActionOutcome {
                        handled: true,
                        text_changed: false,
                        cursor_moved: false,
                    };
                }
                LinkedActionOutcome::default()
            }
            LinkedKeyAction::DropdownDown => {
                if self.linked_edit_has_open_dropdown(key) {
                    let _ = self.linked_edit_dropdown_move(key, 1);
                    return LinkedActionOutcome {
                        handled: true,
                        text_changed: false,
                        cursor_moved: false,
                    };
                }
                LinkedActionOutcome::default()
            }
            LinkedKeyAction::Escape => LinkedActionOutcome {
                handled: self.linked_edit_cancel(key, doc),
                text_changed: false,
                cursor_moved: true,
            },
            LinkedKeyAction::Enter => self.linked_edit_confirm_enter(key, doc, now),
            LinkedKeyAction::Tab => self.linked_edit_next_group(key, doc, now),
            LinkedKeyAction::ShiftTab => LinkedActionOutcome {
                handled: self.linked_edit_prev_group(key, doc),
                text_changed: false,
                cursor_moved: true,
            },
        }
    }

    pub(crate) fn linked_edit_cancel(&mut self, key: EditorViewKey, doc: &Document) -> bool {
        let Some(session) = self.linked_sessions.get(&key) else {
            return false;
        };
        let exit_offset = session.exit_offset;
        self.finish_linked_edit_at_exit(key, doc, exit_offset);
        true
    }

    pub(super) fn linked_edit_on_cursor_moved(&mut self, key: EditorViewKey, doc: &Document) {
        let Some(sel) = self.views.get(&key).map(|v| v.selection) else {
            return;
        };
        let Some(session) = self.linked_sessions.get_mut(&key) else {
            return;
        };
        if let Some((g_idx, o_idx)) = session.find_occurrence_for_selection(sel) {
            if g_idx != session.active_group_idx {
                session.enter_group(g_idx, o_idx);
            } else {
                session.primary_occ_idx = o_idx;
            }
        } else {
            self.end_linked_edit_preserving_cursor(key, doc.id, Some(sel));
        }
    }

    pub(super) fn linked_edit_replace_selection(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        replacement: &str,
        now: Instant,
    ) -> bool {
        let Some((occ, sel)) = self.active_occ_and_selection(key, doc) else {
            self.end_linked_edit_preserving_cursor(key, doc.id, None);
            return false;
        };
        let rel_start = sel.start() - occ.start;
        let rel_end = sel.end() - occ.start;
        if rel_start == rel_end && replacement.is_empty() {
            return false;
        }
        let new_rel_cursor = rel_start + replacement.len();
        self.apply_linked_mirror_edit(
            key,
            doc,
            rel_start..rel_end,
            replacement,
            new_rel_cursor,
            now,
        )
    }

    pub(super) fn linked_edit_delete_kind(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        kind: LinkedDeleteKind,
        now: Instant,
    ) -> bool {
        let Some((occ, sel)) = self.active_occ_and_selection(key, doc) else {
            return false;
        };
        let rel_range = if !sel.is_empty() {
            (sel.start() - occ.start)..(sel.end() - occ.start)
        } else {
            match kind {
                LinkedDeleteKind::CharBack => {
                    if sel.head <= occ.start {
                        return false;
                    }
                    let prev = prev_char_boundary(&doc.text, sel.head).max(occ.start);
                    if prev >= sel.head {
                        return false;
                    }
                    (prev - occ.start)..(sel.head - occ.start)
                }
                LinkedDeleteKind::CharForward => {
                    if sel.head >= occ.end {
                        return false;
                    }
                    let next = next_char_boundary(&doc.text, sel.head).min(occ.end);
                    if next <= sel.head {
                        return false;
                    }
                    (sel.head - occ.start)..(next - occ.start)
                }
                LinkedDeleteKind::WordBack => {
                    if sel.head <= occ.start {
                        return false;
                    }
                    let start = word_left_boundary(&doc.text, sel.head).max(occ.start);
                    if start >= sel.head {
                        return false;
                    }
                    (start - occ.start)..(sel.head - occ.start)
                }
                LinkedDeleteKind::WordForward => {
                    if sel.head >= occ.end {
                        return false;
                    }
                    let end = word_right_boundary(&doc.text, sel.head).min(occ.end);
                    if end <= sel.head {
                        return false;
                    }
                    (sel.head - occ.start)..(end - occ.start)
                }
            }
        };
        let new_rel_cursor = rel_range.start;
        self.apply_linked_mirror_edit(key, doc, rel_range, "", new_rel_cursor, now)
    }

    pub(super) fn end_linked_edit_preserving_cursor(
        &mut self,
        key: EditorViewKey,
        doc_id: u64,
        final_cursor: Option<CursorSelection>,
    ) {
        if self.linked_sessions.remove(&key).is_some()
            && let Some(history) = self.histories.get_mut(&doc_id)
        {
            history.finalize_grouped(final_cursor);
        }
    }

    fn finish_linked_edit_at_exit(
        &mut self,
        key: EditorViewKey,
        doc: &Document,
        exit_offset: usize,
    ) {
        self.linked_sessions.remove(&key);
        let mut cursor = CursorSelection::collapsed(exit_offset);
        cursor.clamp(&doc.text);
        let view = self.views.entry(key).or_default();
        view.selection = cursor;
        view.preferred_col = None;
        if let Some(history) = self.histories.get_mut(&doc.id) {
            history.finalize_grouped(Some(cursor));
        }
    }

    fn active_occ_and_selection(
        &mut self,
        key: EditorViewKey,
        doc: &Document,
    ) -> Option<(Range<usize>, CursorSelection)> {
        let sel = self.view_mut(key, doc).selection;
        let session = self.linked_sessions.get(&key)?;
        let occ = session.active_occurrence()?;
        if sel.start() < occ.start || sel.end() > occ.end {
            return None;
        }
        Some((occ, sel))
    }

    fn apply_linked_mirror_edit(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        rel_range: Range<usize>,
        replacement: &str,
        new_rel_cursor: usize,
        now: Instant,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        self.ensure_doc_index(doc);
        let Some(session) = self.linked_sessions.get_mut(&key) else {
            return false;
        };
        let outcome = session.apply_local_edit(doc, rel_range, replacement);

        if let Some(updated_occ) = session.active_occurrence() {
            let active_slice = &doc.text[updated_occ.clone()];
            session.update_filter_from_active_text(active_slice);
            let target_cursor = floor_char_boundary(
                &doc.text,
                (updated_occ.start + new_rel_cursor).min(updated_occ.end),
            );
            let cursor_after = CursorSelection::collapsed(target_cursor);
            let view = self.views.entry(key).or_default();
            view.selection = cursor_after;
            view.selection.clamp(&doc.text);
            view.preferred_col = None;

            if let Some(index) = self.line_indices.get_mut(&doc.id) {
                index.sync(&doc.text, doc.revision);
            }
            self.histories.entry(doc.id).or_default().append_to_grouped(
                outcome.deltas,
                cursor_after,
                now,
            );
            self.last_edit = Some((doc.id, outcome.min_edit_start));
            self.sync_sibling_panes_deltas(key, doc, &outcome.applied_deltas);
            return true;
        }
        false
    }
}

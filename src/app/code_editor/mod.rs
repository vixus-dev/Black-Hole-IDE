//! Motor de texto puro (sem dependência de `egui`/`eframe`) para o editor virtualizado.

#![allow(dead_code)]

pub(crate) mod buffer;
pub(crate) mod cursor;
pub(crate) mod diagnostics_ui;
pub(crate) mod highlight;
pub(crate) mod highlight_worker;
pub(crate) mod history;
pub(crate) mod input;
pub(crate) mod linked_edit;
mod linked_edit_session;
pub(crate) mod linked_edit_ui;
pub(crate) mod metrics;
pub(crate) mod render;

use crate::documents::Document;
use crate::templates::TemplateCatalog;
use buffer::{LineCol, LineIndex, next_char_boundary, prev_char_boundary};
use cursor::{
    CursorSelection, EditorViewKey, NavMove, PaneEditorViewState, ScrollState, apply_navigation,
    build_indent_replacement, build_unindent_replacement, word_left_boundary, word_range_at,
    word_right_boundary,
};
use history::{AppliedDelta, DocumentHistory, EditEntry, UndoRedoOutcome};
use linked_edit::{LinkedDeleteKind, LinkedEditSession};
use std::collections::HashMap;
use std::ops::Range;
use std::time::Instant;

const DEFAULT_INDENT_WIDTH: usize = 4;

/// Coordena índices de linhas, estados de cursor/scroll por `(pane_id, doc_id)`,
/// pilha `Undo`/`Redo` por documento e sincronização segura entre múltiplos splits.
#[derive(Debug)]
pub(crate) struct CodeEditorEngine {
    line_indices: HashMap<u64, LineIndex>,
    histories: HashMap<u64, DocumentHistory>,
    views: HashMap<EditorViewKey, PaneEditorViewState>,
    linked_sessions: HashMap<EditorViewKey, LinkedEditSession>,
    template_catalog: TemplateCatalog,
    indent_width: usize,
    last_edit: Option<(u64, usize)>,
}

impl Default for CodeEditorEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl CodeEditorEngine {
    pub(crate) fn new() -> Self {
        Self {
            line_indices: HashMap::new(),
            histories: HashMap::new(),
            views: HashMap::new(),
            linked_sessions: HashMap::new(),
            template_catalog: TemplateCatalog::from_defaults(),
            indent_width: DEFAULT_INDENT_WIDTH,
            last_edit: None,
        }
    }

    pub(crate) fn template_catalog(&self) -> &TemplateCatalog {
        &self.template_catalog
    }

    pub(crate) fn set_template_catalog(&mut self, catalog: TemplateCatalog) {
        self.template_catalog = catalog;
    }

    /// Garante sincronização inclusive quando `doc.text` foi alterado externamente sem incrementar `revision`.
    pub(crate) fn sync_external_edits(&mut self, doc: &mut Document) -> &LineIndex {
        if let Some(existing) = self.line_indices.get(&doc.id)
            && existing.revision() == doc.revision
            && existing.text_len() != doc.text.len()
        {
            doc.bump_revision();
        }
        self.ensure_doc_index(doc)
    }

    pub(crate) fn ensure_doc_index(&mut self, doc: &Document) -> &LineIndex {
        let entry = self
            .line_indices
            .entry(doc.id)
            .or_insert_with(|| LineIndex::build(&doc.text, doc.revision));
        entry.sync(&doc.text, doc.revision);
        entry
    }

    pub(crate) fn view(&self, key: EditorViewKey) -> Option<&PaneEditorViewState> {
        self.views.get(&key)
    }

    pub(crate) fn view_mut(
        &mut self,
        key: EditorViewKey,
        doc: &Document,
    ) -> &mut PaneEditorViewState {
        let view = self.views.entry(key).or_default();
        view.selection.clamp(&doc.text);
        view
    }

    pub(crate) fn set_scroll(&mut self, key: EditorViewKey, doc: &Document, scroll: ScrollState) {
        self.view_mut(key, doc).scroll = scroll;
    }

    pub(crate) fn set_cursor(
        &mut self,
        key: EditorViewKey,
        doc: &Document,
        selection: CursorSelection,
    ) {
        self.histories.entry(doc.id).or_default().break_coalescing();
        let view = self.view_mut(key, doc);
        view.selection = selection;
        view.selection.clamp(&doc.text);
        view.preferred_col = None;
        self.linked_edit_on_cursor_moved(key, doc);
    }

    pub(crate) fn cursor_line_col(&mut self, key: EditorViewKey, doc: &Document) -> LineCol {
        let head = self.view_mut(key, doc).selection.head;
        let index = self.ensure_doc_index(doc);
        index.byte_to_line_col(&doc.text, head)
    }

    pub(crate) fn navigate(&mut self, key: EditorViewKey, doc: &Document, mov: NavMove) {
        self.histories.entry(doc.id).or_default().break_coalescing();
        self.ensure_doc_index(doc);
        let index = self.line_indices.get(&doc.id).expect("line index synced");
        let view = self.views.entry(key).or_default();
        apply_navigation(view, &doc.text, index, mov);
        self.linked_edit_on_cursor_moved(key, doc);
    }

    pub(crate) fn select_all(&mut self, key: EditorViewKey, doc: &Document) {
        self.histories.entry(doc.id).or_default().break_coalescing();
        let view = self.view_mut(key, doc);
        view.selection = CursorSelection::new(0, doc.text.len());
        view.preferred_col = None;
        self.linked_edit_on_cursor_moved(key, doc);
    }

    pub(crate) fn select_word_at(
        &mut self,
        key: EditorViewKey,
        doc: &Document,
        byte_offset: usize,
    ) {
        self.histories.entry(doc.id).or_default().break_coalescing();
        let range = word_range_at(&doc.text, byte_offset);
        let view = self.view_mut(key, doc);
        view.selection = CursorSelection::new(range.start, range.end);
        view.preferred_col = None;
        self.linked_edit_on_cursor_moved(key, doc);
    }

    pub(crate) fn select_line_at(
        &mut self,
        key: EditorViewKey,
        doc: &Document,
        byte_offset: usize,
    ) {
        self.histories.entry(doc.id).or_default().break_coalescing();
        let range = {
            let index = self.ensure_doc_index(doc);
            let line = index.byte_to_line_col(&doc.text, byte_offset).line;
            index.line_full_range(&doc.text, line).unwrap_or(0..0)
        };
        let view = self.view_mut(key, doc);
        view.selection = CursorSelection::new(range.start, range.end);
        view.preferred_col = None;
        self.linked_edit_on_cursor_moved(key, doc);
    }

    pub(crate) fn selected_text<'a>(
        &self,
        key: EditorViewKey,
        doc: &'a Document,
    ) -> Option<&'a str> {
        let mut selection = self.views.get(&key)?.selection;
        selection.clamp(&doc.text);
        (!selection.is_empty()).then(|| &doc.text[selection.range()])
    }

    pub(crate) fn insert_text(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        text: &str,
        now: Instant,
    ) -> bool {
        self.replace_selection(key, doc, text, !text.contains('\n'), now)
    }

    pub(crate) fn replace_selection(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        replacement: &str,
        coalesceable: bool,
        now: Instant,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        if self.has_linked_edit(key) {
            return self.linked_edit_replace_selection(key, doc, replacement, now);
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let range = cursor_before.range();
        if range.is_empty() && replacement.is_empty() {
            return false;
        }
        let cursor_after = CursorSelection::collapsed(range.start + replacement.len());
        self.apply_tracked_edit(
            key,
            doc,
            range,
            replacement,
            cursor_before,
            cursor_after,
            coalesceable,
            now,
        );
        true
    }

    pub(crate) fn insert_newline(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> bool {
        let newline = if doc.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        self.replace_selection(key, doc, newline, false, now)
    }

    pub(crate) fn backspace(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> bool {
        self.delete_with_kind(key, doc, LinkedDeleteKind::CharBack, now)
    }

    pub(crate) fn delete(&mut self, key: EditorViewKey, doc: &mut Document, now: Instant) -> bool {
        self.delete_with_kind(key, doc, LinkedDeleteKind::CharForward, now)
    }

    pub(crate) fn delete_word_backward(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> bool {
        self.delete_with_kind(key, doc, LinkedDeleteKind::WordBack, now)
    }

    pub(crate) fn delete_word_forward(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> bool {
        self.delete_with_kind(key, doc, LinkedDeleteKind::WordForward, now)
    }

    fn delete_with_kind(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        kind: LinkedDeleteKind,
        now: Instant,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        if self.has_linked_edit(key) {
            return self.linked_edit_delete_kind(key, doc, kind, now);
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let range = if !cursor_before.is_empty() {
            cursor_before.range()
        } else {
            let head = cursor_before.head;
            match kind {
                LinkedDeleteKind::CharBack => {
                    if head == 0 {
                        return false;
                    }
                    let mut prev = prev_char_boundary(&doc.text, head);
                    if doc.text.as_bytes()[prev..head] == *b"\n"
                        && prev > 0
                        && doc.text.as_bytes()[prev - 1] == b'\r'
                    {
                        prev -= 1;
                    }
                    prev..head
                }
                LinkedDeleteKind::CharForward => {
                    if head >= doc.text.len() {
                        return false;
                    }
                    let mut next = next_char_boundary(&doc.text, head);
                    if doc.text.as_bytes()[head..next] == *b"\r"
                        && next < doc.text.len()
                        && doc.text.as_bytes()[next] == b'\n'
                    {
                        next += 1;
                    }
                    head..next
                }
                LinkedDeleteKind::WordBack => {
                    let start = word_left_boundary(&doc.text, head);
                    if start == head {
                        return false;
                    }
                    start..head
                }
                LinkedDeleteKind::WordForward => {
                    let end = word_right_boundary(&doc.text, head);
                    if end == head {
                        return false;
                    }
                    head..end
                }
            }
        };
        let cursor_after = CursorSelection::collapsed(range.start);
        self.apply_tracked_edit(key, doc, range, "", cursor_before, cursor_after, false, now);
        true
    }

    pub(crate) fn indent(&mut self, key: EditorViewKey, doc: &mut Document, now: Instant) -> bool {
        if !doc.is_text() {
            return false;
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let indent_str = " ".repeat(self.indent_width);

        if cursor_before.is_empty() {
            return self.replace_selection(key, doc, &indent_str, false, now);
        }

        let (start_line, end_line, block_start, block_end) =
            self.selected_line_block(doc, cursor_before);

        if start_line == end_line && !doc.text[cursor_before.range()].contains('\n') {
            return self.replace_selection(key, doc, &indent_str, false, now);
        }

        let (replacement, cursor_after) = build_indent_replacement(
            &doc.text[block_start..block_end],
            self.indent_width,
            end_line - start_line + 1,
            block_start,
            cursor_before,
        );
        self.apply_tracked_edit(
            key,
            doc,
            block_start..block_end,
            &replacement,
            cursor_before,
            cursor_after,
            false,
            now,
        );
        true
    }

    pub(crate) fn unindent(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let (_, _, block_start, block_end) = self.selected_line_block(doc, cursor_before);

        let Some((replacement, cursor_after)) = build_unindent_replacement(
            &doc.text[block_start..block_end],
            self.indent_width,
            block_start,
            cursor_before,
        ) else {
            return false;
        };
        self.apply_tracked_edit(
            key,
            doc,
            block_start..block_end,
            &replacement,
            cursor_before,
            cursor_after,
            false,
            now,
        );
        true
    }

    pub(crate) fn undo(&mut self, key: EditorViewKey, doc: &mut Document) -> bool {
        self.end_linked_edit_preserving_cursor(key, doc.id, None);
        self.apply_history_op(key, doc, DocumentHistory::undo)
    }

    pub(crate) fn redo(&mut self, key: EditorViewKey, doc: &mut Document) -> bool {
        self.end_linked_edit_preserving_cursor(key, doc.id, None);
        self.apply_history_op(key, doc, DocumentHistory::redo)
    }

    fn apply_history_op(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        op: fn(&mut DocumentHistory, &mut Document) -> Option<UndoRedoOutcome>,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        self.ensure_doc_index(doc);
        let Some(outcome) = self
            .histories
            .get_mut(&doc.id)
            .and_then(|history| op(history, doc))
        else {
            return false;
        };
        self.finish_undo_redo(key, doc, outcome);
        true
    }

    pub(crate) fn history(&self, doc_id: u64) -> Option<&DocumentHistory> {
        self.histories.get(&doc_id)
    }

    pub(crate) fn evict_doc(&mut self, doc_id: u64) {
        self.line_indices.remove(&doc_id);
        self.histories.remove(&doc_id);
        self.views.retain(|key, _| key.doc_id != doc_id);
        self.linked_sessions.retain(|key, _| key.doc_id != doc_id);
        if self.last_edit.is_some_and(|(id, _)| id == doc_id) {
            self.last_edit = None;
        }
    }

    pub(crate) fn evict_pane(&mut self, pane_id: u64) {
        self.views.retain(|key, _| key.pane_id != pane_id);
        self.linked_sessions.retain(|key, _| key.pane_id != pane_id);
    }

    pub(crate) fn evict_view(&mut self, key: EditorViewKey) {
        self.views.remove(&key);
        self.linked_sessions.remove(&key);
    }

    pub(crate) fn clear(&mut self) {
        self.line_indices.clear();
        self.histories.clear();
        self.views.clear();
        self.linked_sessions.clear();
        self.last_edit = None;
    }

    pub(crate) fn take_last_edit_line(&mut self, doc: &Document) -> Option<usize> {
        let (doc_id, byte_offset) = self.last_edit.take()?;
        if doc_id != doc.id {
            return None;
        }
        Some(self.ensure_doc_index(doc).line_at_byte(byte_offset))
    }

    fn selected_line_block(
        &mut self,
        doc: &Document,
        selection: CursorSelection,
    ) -> (usize, usize, usize, usize) {
        let index = self.ensure_doc_index(doc);
        let sel_range = selection.range();
        let start_line = index.byte_to_line_col(&doc.text, sel_range.start).line;
        let mut end_line = index.byte_to_line_col(&doc.text, sel_range.end).line;
        let end_line_start = index.line_range(&doc.text, end_line).map_or(0, |r| r.start);
        if end_line > start_line && sel_range.end == end_line_start {
            end_line -= 1;
        }
        let block_start = index
            .line_range(&doc.text, start_line)
            .map_or(0, |r| r.start);
        let block_end = index
            .line_range(&doc.text, end_line)
            .map_or(doc.text.len(), |r| r.end);
        (start_line, end_line, block_start, block_end)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_tracked_edit(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        range: Range<usize>,
        replacement: &str,
        cursor_before: CursorSelection,
        cursor_after: CursorSelection,
        coalesceable: bool,
        now: Instant,
    ) {
        self.ensure_doc_index(doc);
        let edit_start = range.start;
        let old_len = range.end - range.start;
        let new_len = replacement.len();
        let deleted_text = doc.text[range.clone()].to_owned();
        let new_revision = doc.replace_text_range(range, replacement);

        if let Some(index) = self.line_indices.get_mut(&doc.id) {
            index.apply_edit(&doc.text, new_revision, edit_start, old_len, new_len);
        }

        self.histories
            .entry(doc.id)
            .or_default()
            .record(EditEntry::single(
                edit_start,
                deleted_text,
                replacement.to_owned(),
                cursor_before,
                cursor_after,
                now,
                coalesceable,
            ));

        let active_view = self.views.entry(key).or_default();
        active_view.selection = cursor_after;
        active_view.selection.clamp(&doc.text);
        active_view.preferred_col = None;

        self.last_edit = Some((doc.id, edit_start));
        self.sync_sibling_panes(key, doc, edit_start, old_len, new_len);
    }

    fn finish_undo_redo(&mut self, key: EditorViewKey, doc: &Document, outcome: UndoRedoOutcome) {
        if let Some(index) = self.line_indices.get_mut(&doc.id) {
            if outcome.deltas.len() == 1 {
                let d = outcome.deltas[0];
                index.apply_edit(
                    &doc.text,
                    outcome.new_revision,
                    d.start,
                    d.old_len,
                    d.new_len,
                );
            } else {
                index.sync(&doc.text, outcome.new_revision);
            }
        }
        let active_view = self.views.entry(key).or_default();
        active_view.selection = outcome.restored_cursor;
        active_view.selection.clamp(&doc.text);
        active_view.preferred_col = None;

        self.last_edit = Some((doc.id, outcome.min_edit_start));
        self.sync_sibling_panes_deltas(key, doc, &outcome.deltas);
    }

    fn sync_sibling_panes(
        &mut self,
        editing_key: EditorViewKey,
        doc: &Document,
        edit_start: usize,
        old_len: usize,
        new_len: usize,
    ) {
        self.linked_sessions
            .retain(|k, _| !(k.doc_id == editing_key.doc_id && *k != editing_key));
        for (other_key, view) in &mut self.views {
            if other_key.doc_id == editing_key.doc_id && *other_key != editing_key {
                view.selection = cursor::adjust_selection_for_edit(
                    view.selection,
                    edit_start,
                    old_len,
                    new_len,
                    &doc.text,
                );
                view.preferred_col = None;
            }
        }
    }

    fn sync_sibling_panes_deltas(
        &mut self,
        editing_key: EditorViewKey,
        doc: &Document,
        deltas: &[AppliedDelta],
    ) {
        for delta in deltas {
            self.sync_sibling_panes(editing_key, doc, delta.start, delta.old_len, delta.new_len);
        }
    }
}

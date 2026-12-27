//! Motor de texto puro (sem dependência de `egui`/`eframe`) para o editor virtualizado.

#![allow(dead_code)]

pub(crate) mod buffer;
pub(crate) mod cursor;
pub(crate) mod highlight;
pub(crate) mod highlight_worker;
pub(crate) mod history;

use buffer::{LineCol, LineIndex, next_char_boundary, prev_char_boundary};
use cursor::{
    CursorSelection, EditorViewKey, NavMove, PaneEditorViewState, ScrollState,
    adjust_selection_for_edit, apply_navigation, word_left_boundary, word_range_at,
    word_right_boundary,
};
use history::{DocumentHistory, EditEntry, UndoRedoOutcome};
use crate::documents::Document;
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
    indent_width: usize,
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
            indent_width: DEFAULT_INDENT_WIDTH,
        }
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

    pub(crate) fn view_mut(&mut self, key: EditorViewKey, doc: &Document) -> &mut PaneEditorViewState {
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
        self.histories
            .entry(doc.id)
            .or_default()
            .break_coalescing();
        let view = self.view_mut(key, doc);
        view.selection = selection;
        view.selection.clamp(&doc.text);
        view.preferred_col = None;
    }

    pub(crate) fn cursor_line_col(&mut self, key: EditorViewKey, doc: &Document) -> LineCol {
        let head = self.view_mut(key, doc).selection.head;
        let index = self.ensure_doc_index(doc);
        index.byte_to_line_col(&doc.text, head)
    }

    pub(crate) fn navigate(&mut self, key: EditorViewKey, doc: &Document, mov: NavMove) {
        self.histories
            .entry(doc.id)
            .or_default()
            .break_coalescing();
        self.ensure_doc_index(doc);
        let index = self.line_indices.get(&doc.id).expect("line index synced");
        let view = self.views.entry(key).or_default();
        apply_navigation(view, &doc.text, index, mov);
    }

    pub(crate) fn select_all(&mut self, key: EditorViewKey, doc: &Document) {
        self.histories
            .entry(doc.id)
            .or_default()
            .break_coalescing();
        let view = self.view_mut(key, doc);
        view.selection = CursorSelection::new(0, doc.text.len());
        view.preferred_col = None;
    }

    pub(crate) fn select_word_at(
        &mut self,
        key: EditorViewKey,
        doc: &Document,
        byte_offset: usize,
    ) {
        self.histories
            .entry(doc.id)
            .or_default()
            .break_coalescing();
        let range = word_range_at(&doc.text, byte_offset);
        let view = self.view_mut(key, doc);
        view.selection = CursorSelection::new(range.start, range.end);
        view.preferred_col = None;
    }

    pub(crate) fn select_line_at(
        &mut self,
        key: EditorViewKey,
        doc: &Document,
        byte_offset: usize,
    ) {
        self.histories
            .entry(doc.id)
            .or_default()
            .break_coalescing();
        let range = {
            let index = self.ensure_doc_index(doc);
            let line = index.byte_to_line_col(&doc.text, byte_offset).line;
            index.line_full_range(&doc.text, line).unwrap_or(0..0)
        };
        let view = self.view_mut(key, doc);
        view.selection = CursorSelection::new(range.start, range.end);
        view.preferred_col = None;
    }

    pub(crate) fn selected_text<'a>(&self, key: EditorViewKey, doc: &'a Document) -> Option<&'a str> {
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

    pub(crate) fn backspace(&mut self, key: EditorViewKey, doc: &mut Document, now: Instant) -> bool {
        if !doc.is_text() {
            return false;
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let range = if !cursor_before.is_empty() {
            cursor_before.range()
        } else if cursor_before.head == 0 {
            return false;
        } else {
            let mut prev = prev_char_boundary(&doc.text, cursor_before.head);
            if doc.text.as_bytes()[prev..cursor_before.head] == [b'\n']
                && prev > 0
                && doc.text.as_bytes()[prev - 1] == b'\r'
            {
                prev -= 1;
            }
            prev..cursor_before.head
        };
        let cursor_after = CursorSelection::collapsed(range.start);
        self.apply_tracked_edit(key, doc, range, "", cursor_before, cursor_after, false, now);
        true
    }

    pub(crate) fn delete(&mut self, key: EditorViewKey, doc: &mut Document, now: Instant) -> bool {
        if !doc.is_text() {
            return false;
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let range = if !cursor_before.is_empty() {
            cursor_before.range()
        } else if cursor_before.head >= doc.text.len() {
            return false;
        } else {
            let mut next = next_char_boundary(&doc.text, cursor_before.head);
            if doc.text.as_bytes()[cursor_before.head..next] == [b'\r']
                && next < doc.text.len()
                && doc.text.as_bytes()[next] == b'\n'
            {
                next += 1;
            }
            cursor_before.head..next
        };
        let cursor_after = CursorSelection::collapsed(range.start);
        self.apply_tracked_edit(key, doc, range, "", cursor_before, cursor_after, false, now);
        true
    }

    pub(crate) fn delete_word_backward(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let range = if !cursor_before.is_empty() {
            cursor_before.range()
        } else {
            let start = word_left_boundary(&doc.text, cursor_before.head);
            if start == cursor_before.head {
                return false;
            }
            start..cursor_before.head
        };
        let cursor_after = CursorSelection::collapsed(range.start);
        self.apply_tracked_edit(key, doc, range, "", cursor_before, cursor_after, false, now);
        true
    }

    pub(crate) fn delete_word_forward(
        &mut self,
        key: EditorViewKey,
        doc: &mut Document,
        now: Instant,
    ) -> bool {
        if !doc.is_text() {
            return false;
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let range = if !cursor_before.is_empty() {
            cursor_before.range()
        } else {
            let end = word_right_boundary(&doc.text, cursor_before.head);
            if end == cursor_before.head {
                return false;
            }
            cursor_before.head..end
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

        let original_block = &doc.text[block_start..block_end];
        let mut replacement = String::with_capacity(original_block.len() + (end_line - start_line + 1) * self.indent_width);
        let mut first_line_added = 0usize;
        let mut total_added = 0usize;
        for (idx, segment) in original_block.split('\n').enumerate() {
            if idx > 0 {
                replacement.push('\n');
            }
            replacement.push_str(&indent_str);
            replacement.push_str(segment);
            if idx == 0 {
                first_line_added = self.indent_width;
            }
            total_added += self.indent_width;
        }
        let cursor_after = adjust_block_selection(
            cursor_before,
            block_start,
            first_line_added as isize,
            total_added as isize,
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

    pub(crate) fn unindent(&mut self, key: EditorViewKey, doc: &mut Document, now: Instant) -> bool {
        if !doc.is_text() {
            return false;
        }
        let cursor_before = self.view_mut(key, doc).selection;
        let (_, _, block_start, block_end) = self.selected_line_block(doc, cursor_before);

        let original_block = &doc.text[block_start..block_end];
        let mut replacement = String::with_capacity(original_block.len());
        let mut first_removed = 0usize;
        let mut total_removed = 0usize;

        for (idx, segment) in original_block.split('\n').enumerate() {
            if idx > 0 {
                replacement.push('\n');
            }
            let removed = leading_indent_bytes(segment, self.indent_width);
            if idx == 0 {
                first_removed = removed;
            }
            total_removed += removed;
            replacement.push_str(&segment[removed..]);
        }

        if total_removed == 0 {
            return false;
        }

        let cursor_after = adjust_block_selection(
            cursor_before,
            block_start,
            -(first_removed as isize),
            -(total_removed as isize),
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

    pub(crate) fn undo(&mut self, key: EditorViewKey, doc: &mut Document) -> bool {
        if !doc.is_text() {
            return false;
        }
        self.ensure_doc_index(doc);
        let outcome = {
            let Some(history) = self.histories.get_mut(&doc.id) else {
                return false;
            };
            let Some(outcome) = history.undo(doc) else {
                return false;
            };
            outcome
        };
        self.finish_undo_redo(key, doc, outcome);
        true
    }

    pub(crate) fn redo(&mut self, key: EditorViewKey, doc: &mut Document) -> bool {
        if !doc.is_text() {
            return false;
        }
        self.ensure_doc_index(doc);
        let outcome = {
            let Some(history) = self.histories.get_mut(&doc.id) else {
                return false;
            };
            let Some(outcome) = history.redo(doc) else {
                return false;
            };
            outcome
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
    }

    pub(crate) fn evict_pane(&mut self, pane_id: u64) {
        self.views.retain(|key, _| key.pane_id != pane_id);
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
        let block_start = index.line_range(&doc.text, start_line).map_or(0, |r| r.start);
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

        self.histories.entry(doc.id).or_default().record(EditEntry {
            start: edit_start,
            deleted_text,
            inserted_text: replacement.to_owned(),
            cursor_before,
            cursor_after,
            timestamp: now,
            coalesceable,
        });

        let active_view = self.views.entry(key).or_default();
        active_view.selection = cursor_after;
        active_view.selection.clamp(&doc.text);
        active_view.preferred_col = None;

        self.sync_sibling_panes(key, doc, edit_start, old_len, new_len);
    }

    fn finish_undo_redo(&mut self, key: EditorViewKey, doc: &Document, outcome: UndoRedoOutcome) {
        if let Some(index) = self.line_indices.get_mut(&doc.id) {
            index.apply_edit(
                &doc.text,
                outcome.new_revision,
                outcome.edit_start,
                outcome.old_len,
                outcome.new_len,
            );
        }
        let active_view = self.views.entry(key).or_default();
        active_view.selection = outcome.restored_cursor;
        active_view.selection.clamp(&doc.text);
        active_view.preferred_col = None;

        self.sync_sibling_panes(
            key,
            doc,
            outcome.edit_start,
            outcome.old_len,
            outcome.new_len,
        );
    }

    fn sync_sibling_panes(
        &mut self,
        editing_key: EditorViewKey,
        doc: &Document,
        edit_start: usize,
        old_len: usize,
        new_len: usize,
    ) {
        for (other_key, view) in &mut self.views {
            if other_key.doc_id == editing_key.doc_id && *other_key != editing_key {
                view.selection = adjust_selection_for_edit(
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
}

fn leading_indent_bytes(line: &str, max_spaces: usize) -> usize {
    let bytes = line.as_bytes();
    if bytes.first() == Some(&b'\t') {
        return 1;
    }
    bytes
        .iter()
        .take(max_spaces)
        .take_while(|&&b| b == b' ')
        .count()
}

fn adjust_block_selection(
    before: CursorSelection,
    block_start: usize,
    first_line_delta: isize,
    total_delta: isize,
) -> CursorSelection {
    let shift = |offset: usize| -> usize {
        if before.is_empty() {
            (offset as isize + first_line_delta).max(block_start as isize) as usize
        } else if offset == before.start() {
            if offset > block_start {
                (offset as isize + first_line_delta).max(block_start as isize) as usize
            } else {
                block_start
            }
        } else {
            (offset as isize + total_delta).max(block_start as isize) as usize
        }
    };
    CursorSelection::new(shift(before.anchor), shift(before.head))
}

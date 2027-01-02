//! Cursor, seleção, estado de visualização por painel `(pane_id, doc_id)` e navegação.

use super::buffer::{
    LineCol, LineIndex, floor_char_boundary, next_char_boundary, prev_char_boundary,
};
use std::ops::Range;

/// Identificador único da visualização de um documento em um painel específico.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EditorViewKey {
    pub(crate) pane_id: u64,
    pub(crate) doc_id: u64,
}

impl EditorViewKey {
    pub(crate) const fn new(pane_id: u64, doc_id: u64) -> Self {
        Self { pane_id, doc_id }
    }
}

/// Seleção orientada em byte offsets UTF-8 (`anchor` fixo na origem, `head` móvel).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CursorSelection {
    pub(crate) anchor: usize,
    pub(crate) head: usize,
}

impl CursorSelection {
    pub(crate) const fn collapsed(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    pub(crate) const fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    pub(crate) fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    pub(crate) fn start(self) -> usize {
        self.anchor.min(self.head)
    }

    pub(crate) fn end(self) -> usize {
        self.anchor.max(self.head)
    }

    pub(crate) fn range(self) -> Range<usize> {
        self.start()..self.end()
    }

    /// Garante que `anchor` e `head` estejam dentro de `text` e em fronteiras UTF-8 válidas.
    pub(crate) fn clamp(&mut self, text: &str) {
        self.anchor = floor_char_boundary(text, self.anchor);
        self.head = floor_char_boundary(text, self.head);
    }
}

/// Posição lógica de scroll persistida ao alternar abas ou painéis.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScrollState {
    pub(crate) first_visible_line: usize,
    pub(crate) offset_x: f32,
    pub(crate) offset_y: f32,
}

/// Estado persistido do editor para um par `(pane_id, doc_id)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PaneEditorViewState {
    pub(crate) selection: CursorSelection,
    pub(crate) preferred_col: Option<usize>,
    pub(crate) scroll: ScrollState,
}

impl PaneEditorViewState {
    pub(crate) fn move_head(&mut self, new_head: usize, extend: bool) {
        self.selection.head = new_head;
        if !extend {
            self.selection.anchor = new_head;
        }
    }
}

/// Comandos de navegação do cursor e seleção.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavMove {
    Left { extend: bool },
    Right { extend: bool },
    Up { extend: bool },
    Down { extend: bool },
    WordLeft { extend: bool },
    WordRight { extend: bool },
    Home { extend: bool, smart: bool },
    End { extend: bool },
    PageUp { extend: bool, viewport_lines: usize },
    PageDown { extend: bool, viewport_lines: usize },
    DocStart { extend: bool },
    DocEnd { extend: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharClass {
    HorizontalSpace,
    Newline,
    Word,
    Punctuation,
}

fn classify_char(ch: char) -> CharClass {
    if ch == '\n' || ch == '\r' {
        CharClass::Newline
    } else if ch.is_whitespace() {
        CharClass::HorizontalSpace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punctuation
    }
}

/// Move uma fronteira para a esquerda por palavra (`Ctrl+Left` / `Ctrl+Backspace`).
pub(crate) fn word_left_boundary(text: &str, byte_offset: usize) -> usize {
    let mut pos = floor_char_boundary(text, byte_offset);
    if pos == 0 {
        return 0;
    }

    let prev = prev_char_boundary(text, pos);
    let ch = text[prev..pos].chars().next().unwrap();
    if classify_char(ch) == CharClass::Newline {
        pos = prev;
        if ch == '\n' && pos > 0 && text.as_bytes()[pos - 1] == b'\r' {
            pos -= 1;
        }
        return pos;
    }

    while pos > 0 {
        let p = prev_char_boundary(text, pos);
        let c = text[p..pos].chars().next().unwrap();
        if classify_char(c) == CharClass::HorizontalSpace {
            pos = p;
        } else {
            break;
        }
    }

    if pos == 0 {
        return 0;
    }

    let p = prev_char_boundary(text, pos);
    let target = classify_char(text[p..pos].chars().next().unwrap());
    if target == CharClass::Newline {
        return pos;
    }

    while pos > 0 {
        let step = prev_char_boundary(text, pos);
        let c = text[step..pos].chars().next().unwrap();
        if classify_char(c) == target {
            pos = step;
        } else {
            break;
        }
    }
    pos
}

/// Move uma fronteira para a direita por palavra (`Ctrl+Right` / `Ctrl+Delete`).
pub(crate) fn word_right_boundary(text: &str, byte_offset: usize) -> usize {
    let mut pos = floor_char_boundary(text, byte_offset);
    if pos >= text.len() {
        return text.len();
    }

    let first = text[pos..].chars().next().unwrap();
    if classify_char(first) == CharClass::Newline {
        if first == '\r' && text[pos..].starts_with("\r\n") {
            return pos + 2;
        }
        return pos + first.len_utf8();
    }

    while pos < text.len() {
        let c = text[pos..].chars().next().unwrap();
        if classify_char(c) == CharClass::HorizontalSpace {
            pos += c.len_utf8();
        } else {
            break;
        }
    }

    if pos >= text.len() {
        return text.len();
    }

    let target = classify_char(text[pos..].chars().next().unwrap());
    if target == CharClass::Newline {
        return pos;
    }

    while pos < text.len() {
        let c = text[pos..].chars().next().unwrap();
        if classify_char(c) == target {
            pos += c.len_utf8();
        } else {
            break;
        }
    }
    pos
}

/// Seleciona a palavra ou token contíguo sob `byte_offset` (duplo clique).
pub(crate) fn word_range_at(text: &str, byte_offset: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let mut pos = floor_char_boundary(text, byte_offset);
    if pos == text.len()
        || text[pos..]
            .chars()
            .next()
            .is_some_and(|ch| classify_char(ch) == CharClass::Newline)
    {
        if pos == 0 {
            return 0..0;
        }
        let prev = prev_char_boundary(text, pos);
        let prev_ch = text[prev..pos].chars().next().unwrap();
        if classify_char(prev_ch) == CharClass::Newline {
            return pos..pos;
        }
        pos = prev;
    }

    let target = classify_char(text[pos..].chars().next().unwrap());
    let mut start = pos;
    while start > 0 {
        let prev = prev_char_boundary(text, start);
        let ch = text[prev..start].chars().next().unwrap();
        if classify_char(ch) == target {
            start = prev;
        } else {
            break;
        }
    }

    let mut end = next_char_boundary(text, pos);
    while end < text.len() {
        let ch = text[end..].chars().next().unwrap();
        if classify_char(ch) == target {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    start..end
}

fn step_char_left(text: &str, index: &LineIndex, byte_offset: usize) -> usize {
    let pos = floor_char_boundary(text, byte_offset);
    if pos == 0 {
        return 0;
    }
    let line = index.line_at_byte(pos);
    let line_start = index.line_range(text, line).map_or(0, |r| r.start);
    if pos == line_start && line > 0 {
        return index.line_range(text, line - 1).map_or(0, |r| r.end);
    }
    prev_char_boundary(text, pos)
}

fn step_char_right(text: &str, index: &LineIndex, byte_offset: usize) -> usize {
    let pos = floor_char_boundary(text, byte_offset);
    if pos >= text.len() {
        return text.len();
    }
    let line = index.line_at_byte(pos);
    let line_end = index.line_range(text, line).map_or(text.len(), |r| r.end);
    if pos >= line_end {
        if line + 1 < index.line_count() {
            return index
                .line_range(text, line + 1)
                .map_or(text.len(), |r| r.start);
        }
        return line_end;
    }
    next_char_boundary(text, pos)
}

fn move_vertical(
    view: &mut PaneEditorViewState,
    text: &str,
    index: &LineIndex,
    line_delta: isize,
    extend: bool,
) {
    let current = index.byte_to_line_col(text, view.selection.head);
    let target_col = view.preferred_col.unwrap_or(current.col);
    view.preferred_col = Some(target_col);

    let max_line = index.line_count().saturating_sub(1);
    let target_line = (current.line as isize + line_delta).clamp(0, max_line as isize) as usize;
    let new_head = index.line_col_to_byte(text, LineCol::new(target_line, target_col));
    view.move_head(new_head, extend);
}

/// Aplica um comando de navegação sobre `view` mantendo `preferred_col` e fronteiras UTF-8.
pub(crate) fn apply_navigation(
    view: &mut PaneEditorViewState,
    text: &str,
    index: &LineIndex,
    mov: NavMove,
) {
    view.selection.clamp(text);
    match mov {
        NavMove::Left { extend } => {
            view.preferred_col = None;
            if !extend && !view.selection.is_empty() {
                view.move_head(view.selection.start(), false);
            } else {
                let next = step_char_left(text, index, view.selection.head);
                view.move_head(next, extend);
            }
        }
        NavMove::Right { extend } => {
            view.preferred_col = None;
            if !extend && !view.selection.is_empty() {
                view.move_head(view.selection.end(), false);
            } else {
                let next = step_char_right(text, index, view.selection.head);
                view.move_head(next, extend);
            }
        }
        NavMove::Up { extend } => move_vertical(view, text, index, -1, extend),
        NavMove::Down { extend } => move_vertical(view, text, index, 1, extend),
        NavMove::PageUp {
            extend,
            viewport_lines,
        } => {
            let step = viewport_lines.max(1) as isize;
            move_vertical(view, text, index, -step, extend);
        }
        NavMove::PageDown {
            extend,
            viewport_lines,
        } => {
            let step = viewport_lines.max(1) as isize;
            move_vertical(view, text, index, step, extend);
        }
        NavMove::WordLeft { extend } => {
            view.preferred_col = None;
            let next = word_left_boundary(text, view.selection.head);
            view.move_head(next, extend);
        }
        NavMove::WordRight { extend } => {
            view.preferred_col = None;
            let next = word_right_boundary(text, view.selection.head);
            view.move_head(next, extend);
        }
        NavMove::Home { extend, smart } => {
            view.preferred_col = None;
            let pos = index.byte_to_line_col(text, view.selection.head);
            let range = index.line_range(text, pos.line).unwrap_or(0..0);
            let target = if smart {
                let line_slice = &text[range.clone()];
                let indent_bytes = line_slice
                    .find(|ch: char| !ch.is_whitespace())
                    .unwrap_or(line_slice.len());
                let first_non_ws = range.start + indent_bytes;
                if view.selection.head != first_non_ws {
                    first_non_ws
                } else {
                    range.start
                }
            } else {
                range.start
            };
            view.move_head(target, extend);
        }
        NavMove::End { extend } => {
            view.preferred_col = None;
            let pos = index.byte_to_line_col(text, view.selection.head);
            let end = index
                .line_range(text, pos.line)
                .map_or(text.len(), |r| r.end);
            view.move_head(end, extend);
        }
        NavMove::DocStart { extend } => {
            view.preferred_col = None;
            view.move_head(0, extend);
        }
        NavMove::DocEnd { extend } => {
            view.preferred_col = None;
            view.move_head(text.len(), extend);
        }
    }
}

fn adjust_offset_for_edit(
    pos: usize,
    edit_start: usize,
    old_len: usize,
    new_len: usize,
    new_text: &str,
) -> usize {
    let old_end = edit_start + old_len;
    let adjusted = if pos <= edit_start {
        pos
    } else if pos >= old_end {
        let delta = new_len as isize - old_len as isize;
        (pos as isize + delta).max(0) as usize
    } else {
        pos.min(edit_start + new_len)
    };
    floor_char_boundary(new_text, adjusted)
}

/// Ajusta e clampa com segurança seleção/cursor de painéis irmãos após edição em outro split.
pub(crate) fn adjust_selection_for_edit(
    selection: CursorSelection,
    edit_start: usize,
    old_len: usize,
    new_len: usize,
    new_text: &str,
) -> CursorSelection {
    CursorSelection {
        anchor: adjust_offset_for_edit(selection.anchor, edit_start, old_len, new_len, new_text),
        head: adjust_offset_for_edit(selection.head, edit_start, old_len, new_len, new_text),
    }
}

pub(super) fn leading_indent_bytes(line: &str, max_spaces: usize) -> usize {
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

pub(super) fn adjust_block_selection(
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

pub(super) fn build_indent_replacement(
    original_block: &str,
    indent_width: usize,
    line_count: usize,
    block_start: usize,
    cursor_before: CursorSelection,
) -> (String, CursorSelection) {
    let indent_str = " ".repeat(indent_width);
    let mut replacement = String::with_capacity(original_block.len() + line_count * indent_width);
    let mut first_line_added = 0usize;
    let mut total_added = 0usize;
    for (idx, segment) in original_block.split('\n').enumerate() {
        if idx > 0 {
            replacement.push('\n');
        }
        replacement.push_str(&indent_str);
        replacement.push_str(segment);
        if idx == 0 {
            first_line_added = indent_width;
        }
        total_added += indent_width;
    }
    let cursor_after = adjust_block_selection(
        cursor_before,
        block_start,
        first_line_added as isize,
        total_added as isize,
    );
    (replacement, cursor_after)
}

pub(super) fn build_unindent_replacement(
    original_block: &str,
    indent_width: usize,
    block_start: usize,
    cursor_before: CursorSelection,
) -> Option<(String, CursorSelection)> {
    let mut replacement = String::with_capacity(original_block.len());
    let mut first_removed = 0usize;
    let mut total_removed = 0usize;
    for (idx, segment) in original_block.split('\n').enumerate() {
        if idx > 0 {
            replacement.push('\n');
        }
        let removed = leading_indent_bytes(segment, indent_width);
        if idx == 0 {
            first_removed = removed;
        }
        total_removed += removed;
        replacement.push_str(&segment[removed..]);
    }
    if total_removed == 0 {
        return None;
    }
    let cursor_after = adjust_block_selection(
        cursor_before,
        block_start,
        -(first_removed as isize),
        -(total_removed as isize),
    );
    Some((replacement, cursor_after))
}

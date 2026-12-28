//! Índice incremental de linhas e conversões UTF-8 seguras sobre `Document.text`.

use std::ops::Range;

/// Posição lógica 0-based em linha e coluna de caracteres Unicode (`char`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LineCol {
    pub(crate) line: usize,
    pub(crate) col: usize,
}

impl LineCol {
    pub(crate) const fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }

    /// Converte para coordenadas 1-based (`Ln`, `Col`) exibidas na barra de status.
    pub(crate) const fn to_one_based(self) -> (usize, usize) {
        (self.line + 1, self.col + 1)
    }

    /// Converte coordenadas 1-based (como de diagnósticos/saltos) para 0-based.
    pub(crate) const fn from_one_based(line: usize, col: usize) -> Self {
        Self {
            line: line.saturating_sub(1),
            col: col.saturating_sub(1),
        }
    }
}

/// Ajusta `idx` para baixo até a fronteira UTF-8 válida mais próxima dentro de `text`.
pub(crate) fn floor_char_boundary(text: &str, idx: usize) -> usize {
    let mut pos = idx.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

/// Ajusta `idx` para cima até a fronteira UTF-8 válida mais próxima dentro de `text`.
pub(crate) fn ceil_char_boundary(text: &str, idx: usize) -> usize {
    let mut pos = idx.min(text.len());
    while pos < text.len() && !text.is_char_boundary(pos) {
        pos += 1;
    }
    pos
}

/// Retorna o byte offset do caractere imediatamente anterior a `idx`.
pub(crate) fn prev_char_boundary(text: &str, idx: usize) -> usize {
    let pos = floor_char_boundary(text, idx);
    if pos == 0 {
        return 0;
    }
    let mut prev = pos - 1;
    while prev > 0 && !text.is_char_boundary(prev) {
        prev -= 1;
    }
    prev
}

/// Retorna o byte offset imediatamente após o caractere em `idx`.
pub(crate) fn next_char_boundary(text: &str, idx: usize) -> usize {
    let pos = floor_char_boundary(text, idx);
    if pos >= text.len() {
        return text.len();
    }
    pos + text[pos..]
        .chars()
        .next()
        .map_or(0, char::len_utf8)
}

fn fast_char_count(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.chars().count()
    }
}

fn scan_segment(
    text: &str,
    range_start: usize,
    range_end: usize,
    include_trailing_empty: bool,
) -> (Vec<usize>, Vec<usize>, usize) {
    let bytes = text.as_bytes();
    let mut starts = vec![range_start];
    let mut char_lens = Vec::new();
    let mut cur_start = range_start;
    let mut seg_max = 0usize;

    for (rel_idx, &byte) in bytes[range_start..range_end].iter().enumerate() {
        if byte == b'\n' {
            let nl_idx = range_start + rel_idx;
            let content_end = if nl_idx > cur_start && bytes[nl_idx - 1] == b'\r' {
                nl_idx - 1
            } else {
                nl_idx
            };
            let len = fast_char_count(&text[cur_start..content_end]);
            seg_max = seg_max.max(len);
            char_lens.push(len);
            cur_start = nl_idx + 1;
            if cur_start < range_end || include_trailing_empty {
                starts.push(cur_start);
            }
        }
    }

    if include_trailing_empty && starts.len() > char_lens.len() {
        let content_end = if range_end > cur_start && bytes[range_end - 1] == b'\r' {
            range_end - 1
        } else {
            range_end
        };
        let len = fast_char_count(&text[cur_start..content_end]);
        seg_max = seg_max.max(len);
        char_lens.push(len);
    }

    (starts, char_lens, seg_max)
}

/// Índice de linhas em $O(1)$ por linha com atualização incremental pós-edição.
#[derive(Clone, Debug)]
pub(crate) struct LineIndex {
    line_starts: Vec<usize>,
    line_char_lens: Vec<usize>,
    max_line_chars: usize,
    text_len: usize,
    revision: u64,
}

impl LineIndex {
    /// Constrói o índice completo a partir de `text` e da `revision` atual do documento.
    pub(crate) fn build(text: &str, revision: u64) -> Self {
        let (line_starts, line_char_lens, max_line_chars) =
            scan_segment(text, 0, text.len(), true);
        Self {
            line_starts,
            line_char_lens,
            max_line_chars,
            text_len: text.len(),
            revision,
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn text_len(&self) -> usize {
        self.text_len
    }

    /// Garante que o índice reflita `revision`, reconstruindo apenas quando desatualizado.
    pub(crate) fn sync(&mut self, text: &str, revision: u64) {
        if self.revision != revision || self.text_len != text.len() {
            *self = Self::build(text, revision);
        }
    }

    /// Atualiza o índice incrementalmente após substituir `edit_start..(edit_start + old_len)`
    /// por `new_len` bytes em `new_text`.
    pub(crate) fn apply_edit(
        &mut self,
        new_text: &str,
        new_revision: u64,
        edit_start: usize,
        old_len: usize,
        new_len: usize,
    ) {
        let delta = new_len as isize - old_len as isize;
        let old_end = edit_start + old_len;
        let start_line = self.line_at_byte(edit_start);
        let old_end_line = self.line_at_byte(old_end);
        let is_eof_tail = old_end_line + 1 >= self.line_starts.len();

        let scan_start = self.line_starts[start_line];
        let scan_end = if is_eof_tail {
            new_text.len()
        } else {
            (self.line_starts[old_end_line + 1] as isize + delta) as usize
        };

        let (new_starts, new_lens, seg_max) =
            scan_segment(new_text, scan_start, scan_end, is_eof_tail);
        let removed_had_max = self.line_char_lens[start_line..=old_end_line]
            .iter()
            .any(|&len| len == self.max_line_chars);

        for start in &mut self.line_starts[(old_end_line + 1)..] {
            *start = (*start as isize + delta) as usize;
        }
        self.line_starts
            .splice(start_line..=old_end_line, new_starts);
        self.line_char_lens
            .splice(start_line..=old_end_line, new_lens);

        if removed_had_max && seg_max < self.max_line_chars {
            self.max_line_chars = self.line_char_lens.iter().copied().max().unwrap_or(0);
        } else {
            self.max_line_chars = self.max_line_chars.max(seg_max);
        }
        self.text_len = new_text.len();
        self.revision = new_revision;
    }

    pub(crate) fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    pub(crate) fn max_line_chars(&self) -> usize {
        self.max_line_chars
    }

    /// Quantidade de `char` Unicode na `line` (sem contar `\r` ou `\n`).
    pub(crate) fn line_char_len(&self, line: usize) -> usize {
        self.line_char_lens.get(line).copied().unwrap_or(0)
    }

    /// Retorna o índice da linha 0-based contendo `byte_offset`.
    pub(crate) fn line_at_byte(&self, byte_offset: usize) -> usize {
        let idx = self.line_starts.partition_point(|&start| start <= byte_offset);
        idx.saturating_sub(1)
    }

    /// Intervalo de bytes da `line` excluindo terminador `\r\n` ou `\n`.
    pub(crate) fn line_range(&self, text: &str, line: usize) -> Option<Range<usize>> {
        let start = *self.line_starts.get(line)?;
        let raw_end = self
            .line_starts
            .get(line + 1)
            .map(|&next| next.saturating_sub(1))
            .unwrap_or(text.len());
        let bytes = text.as_bytes();
        let end = if raw_end > start && bytes[raw_end - 1] == b'\r' {
            raw_end - 1
        } else {
            raw_end
        };
        Some(start..end)
    }

    /// Intervalo completo de bytes da `line`, incluindo seu terminador `\r\n` / `\n` quando houver.
    pub(crate) fn line_full_range(&self, text: &str, line: usize) -> Option<Range<usize>> {
        let start = *self.line_starts.get(line)?;
        let end = self
            .line_starts
            .get(line + 1)
            .copied()
            .unwrap_or(text.len());
        Some(start..end)
    }

    /// Fatia de texto da `line` sem `\r` nem `\n`.
    pub(crate) fn line_str<'a>(&self, text: &'a str, line: usize) -> &'a str {
        self.line_range(text, line)
            .map_or("", |range| &text[range])
    }

    /// Converte um byte offset (clampado com segurança para fronteira UTF-8) em `LineCol`.
    pub(crate) fn byte_to_line_col(&self, text: &str, byte_offset: usize) -> LineCol {
        let safe_offset = floor_char_boundary(text, byte_offset);
        let line = self.line_at_byte(safe_offset);
        let range = self.line_range(text, line).unwrap_or(0..0);
        let clamped = safe_offset.clamp(range.start, range.end);
        let col = fast_char_count(&text[range.start..clamped]);
        LineCol::new(line, col)
    }

    /// Converte `LineCol` em byte offset válido, fazendo clamp em linha e coluna fora de faixa.
    pub(crate) fn line_col_to_byte(&self, text: &str, pos: LineCol) -> usize {
        let last_line = self.line_count().saturating_sub(1);
        let line = pos.line.min(last_line);
        let range = self.line_range(text, line).unwrap_or(0..0);
        let slice = &text[range.clone()];
        if slice.is_ascii() {
            return range.start + pos.col.min(slice.len());
        }
        slice
            .char_indices()
            .nth(pos.col)
            .map_or(range.end, |(rel, _)| range.start + rel)
    }

    /// Converte byte offset em índice global de `char` Unicode em `text`.
    pub(crate) fn byte_to_char_idx(&self, text: &str, byte_offset: usize) -> usize {
        let safe_offset = floor_char_boundary(text, byte_offset);
        let target_line = self.line_at_byte(safe_offset);
        let mut chars = 0usize;
        for line in 0..target_line {
            let content_range = self.line_range(text, line).unwrap_or(0..0);
            let full_range = self.line_full_range(text, line).unwrap_or(0..0);
            let eol_chars = full_range.end.saturating_sub(content_range.end);
            chars += self.line_char_lens[line] + eol_chars;
        }
        let line_start = self.line_starts[target_line];
        chars + fast_char_count(&text[line_start..safe_offset])
    }

    /// Converte índice global de `char` Unicode em byte offset válido de `text`.
    pub(crate) fn char_idx_to_byte(&self, text: &str, char_idx: usize) -> usize {
        let mut remaining = char_idx;
        for line in 0..self.line_count() {
            let content_range = self.line_range(text, line).unwrap_or(0..0);
            let full_range = self.line_full_range(text, line).unwrap_or(0..0);
            let content_chars = self.line_char_lens[line];
            if remaining <= content_chars {
                return self.line_col_to_byte(text, LineCol::new(line, remaining));
            }
            let eol_chars = full_range.end.saturating_sub(content_range.end);
            let total_line_chars = content_chars + eol_chars;
            if remaining < total_line_chars {
                // Cai dentro de um CRLF (\r|\n): avança para depois de `\r` (mantendo fronteira válida).
                return content_range.end + (remaining - content_chars);
            }
            remaining -= total_line_chars;
        }
        text.len()
    }

    /// Converte `LineCol` em índice global de `char` Unicode.
    pub(crate) fn line_col_to_char_idx(&self, text: &str, pos: LineCol) -> usize {
        let byte = self.line_col_to_byte(text, pos);
        self.byte_to_char_idx(text, byte)
    }

    /// Converte índice global de `char` Unicode em `LineCol`.
    pub(crate) fn char_idx_to_line_col(&self, text: &str, char_idx: usize) -> LineCol {
        let byte = self.char_idx_to_byte(text, char_idx);
        self.byte_to_line_col(text, byte)
    }
}

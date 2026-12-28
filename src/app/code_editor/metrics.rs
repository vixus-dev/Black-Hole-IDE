//! Métricas cacheadas por documento e painel (`line_count` e posição `Ln`/`Col` do cursor).

use std::collections::{HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};

/// Compact 128-bit + length fingerprint used to invalidate UI text caches without cloning buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::app) struct TextFingerprint {
    pub(in crate::app) len: usize,
    pub(in crate::app) hash_a: u64,
    pub(in crate::app) hash_b: u64,
}

impl TextFingerprint {
    pub(in crate::app) fn of(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut sip = DefaultHasher::new();
        bytes.len().hash(&mut sip);
        bytes.hash(&mut sip);
        let hash_a = sip.finish();

        let mut fnv: u64 = 0xcbf29ce484222325 ^ (bytes.len() as u64);
        for &byte in bytes {
            fnv ^= u64::from(byte);
            fnv = fnv.wrapping_mul(0x00000100000001b3);
        }

        Self {
            len: bytes.len(),
            hash_a,
            hash_b: fnv,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedLineCount {
    revision: u64,
    fingerprint: TextFingerprint,
    line_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedCursorPos {
    doc_id: u64,
    revision: u64,
    fingerprint: TextFingerprint,
    char_index: usize,
    line: usize,
    col: usize,
}

const ZERO_FP: TextFingerprint = TextFingerprint {
    len: 0,
    hash_a: 0,
    hash_b: 0,
};

/// Per-document line-count and per-pane cursor Ln/Col caches for the text editor.
#[derive(Clone, Debug, Default)]
pub(in crate::app) struct EditorMetricsCache {
    line_counts: HashMap<u64, CachedLineCount>,
    cursor_positions: HashMap<u64, CachedCursorPos>,
    #[cfg(test)]
    cursor_recompute_count: u64,
    #[cfg(test)]
    line_count_recompute_count: u64,
    #[cfg(test)]
    last_gutter_painted_rows: usize,
}

impl EditorMetricsCache {
    #[allow(dead_code)]
    pub(in crate::app) fn line_count(
        &mut self,
        doc_id: u64,
        text: &str,
        fingerprint: TextFingerprint,
    ) -> usize {
        if let Some(entry) = self.line_counts.get(&doc_id)
            && entry.fingerprint == fingerprint
        {
            return entry.line_count;
        }
        let line_count = text.as_bytes().iter().filter(|&&b| b == b'\n').count() + 1;
        self.line_counts.insert(
            doc_id,
            CachedLineCount {
                revision: 0,
                fingerprint,
                line_count,
            },
        );
        #[cfg(test)]
        {
            self.line_count_recompute_count += 1;
        }
        line_count
    }

    pub(in crate::app) fn sync_revision_line_count(
        &mut self,
        doc_id: u64,
        revision: u64,
        line_count: usize,
    ) {
        if let Some(entry) = self.line_counts.get(&doc_id)
            && entry.revision == revision
            && entry.line_count == line_count
        {
            return;
        }
        self.line_counts.insert(
            doc_id,
            CachedLineCount {
                revision,
                fingerprint: ZERO_FP,
                line_count,
            },
        );
        #[cfg(test)]
        {
            self.line_count_recompute_count += 1;
        }
    }

    #[allow(dead_code)]
    pub(in crate::app) fn cursor_line_col(
        &mut self,
        pane_id: u64,
        doc_id: u64,
        text: &str,
        fingerprint: TextFingerprint,
        char_index: usize,
    ) -> (usize, usize) {
        if let Some(entry) = self.cursor_positions.get(&pane_id)
            && entry.doc_id == doc_id
            && entry.fingerprint == fingerprint
            && entry.char_index == char_index
        {
            return (entry.line, entry.col);
        }
        let mut line = 1usize;
        let mut col = 1usize;
        for ch in text.chars().take(char_index) {
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        self.cursor_positions.insert(
            pane_id,
            CachedCursorPos {
                doc_id,
                revision: 0,
                fingerprint,
                char_index,
                line,
                col,
            },
        );
        #[cfg(test)]
        {
            self.cursor_recompute_count += 1;
        }
        (line, col)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn sync_cursor_pos(
        &mut self,
        pane_id: u64,
        doc_id: u64,
        revision: u64,
        byte_offset: usize,
        line: usize,
        col: usize,
        record_only: bool,
    ) {
        if let Some(entry) = self.cursor_positions.get(&pane_id)
            && entry.doc_id == doc_id
            && entry.revision == revision
            && entry.char_index == byte_offset
            && entry.line == line
            && entry.col == col
        {
            return;
        }
        self.cursor_positions.insert(
            pane_id,
            CachedCursorPos {
                doc_id,
                revision,
                fingerprint: ZERO_FP,
                char_index: byte_offset,
                line,
                col,
            },
        );
        #[cfg(test)]
        if !record_only {
            self.cursor_recompute_count += 1;
        }
        #[cfg(not(test))]
        let _ = record_only;
    }

    #[allow(dead_code)]
    pub(in crate::app) fn record_cursor_pos(
        &mut self,
        pane_id: u64,
        doc_id: u64,
        fingerprint: TextFingerprint,
        char_index: usize,
        line: usize,
        col: usize,
    ) {
        self.cursor_positions.insert(
            pane_id,
            CachedCursorPos {
                doc_id,
                revision: 0,
                fingerprint,
                char_index,
                line,
                col,
            },
        );
    }

    #[cfg(test)]
    pub(in crate::app) fn set_last_gutter_painted_rows(&mut self, count: usize) {
        self.last_gutter_painted_rows = count;
    }

    pub(in crate::app) fn evict_doc(&mut self, doc_id: u64) {
        self.line_counts.remove(&doc_id);
        self.cursor_positions
            .retain(|_, entry| entry.doc_id != doc_id);
    }

    pub(in crate::app) fn evict_pane(&mut self, pane_id: u64) {
        self.cursor_positions.remove(&pane_id);
    }

    pub(in crate::app) fn clear(&mut self) {
        self.line_counts.clear();
        self.cursor_positions.clear();
        #[cfg(test)]
        {
            self.last_gutter_painted_rows = 0;
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn cursor_recompute_count(&self) -> u64 {
        self.cursor_recompute_count
    }

    #[cfg(test)]
    pub(in crate::app) fn line_count_recompute_count(&self) -> u64 {
        self.line_count_recompute_count
    }

    #[cfg(test)]
    pub(in crate::app) fn last_gutter_painted_rows(&self) -> usize {
        self.last_gutter_painted_rows
    }

    #[cfg(test)]
    pub(in crate::app) fn has_doc(&self, doc_id: u64) -> bool {
        self.line_counts.contains_key(&doc_id)
            || self
                .cursor_positions
                .values()
                .any(|entry| entry.doc_id == doc_id)
    }
}

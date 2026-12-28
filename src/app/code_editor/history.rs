//! Pilha `Undo`/`Redo` por documento com coalescência temporal determinística.

use super::cursor::CursorSelection;
use crate::documents::Document;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub(crate) const DEFAULT_COALESCE_WINDOW: Duration = Duration::from_millis(800);
const MAX_HISTORY_ENTRIES: usize = 1024;

/// Registro reversível de uma edição no buffer do documento.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EditEntry {
    pub(crate) start: usize,
    pub(crate) deleted_text: String,
    pub(crate) inserted_text: String,
    pub(crate) cursor_before: CursorSelection,
    pub(crate) cursor_after: CursorSelection,
    pub(crate) timestamp: Instant,
    pub(crate) coalesceable: bool,
}

/// Resultado de uma operação `undo` ou `redo` para sincronizar índice e múltiplos splits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UndoRedoOutcome {
    pub(crate) edit_start: usize,
    pub(crate) old_len: usize,
    pub(crate) new_len: usize,
    pub(crate) restored_cursor: CursorSelection,
    pub(crate) new_revision: u64,
}

/// Histórico `Undo`/`Redo` associado a um `doc_id`.
#[derive(Clone, Debug)]
pub(crate) struct DocumentHistory {
    undo_stack: VecDeque<EditEntry>,
    redo_stack: Vec<EditEntry>,
    coalesce_window: Duration,
}

impl Default for DocumentHistory {
    fn default() -> Self {
        Self::new(DEFAULT_COALESCE_WINDOW)
    }
}

impl DocumentHistory {
    pub(crate) fn new(coalesce_window: Duration) -> Self {
        Self {
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            coalesce_window,
        }
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Impede que a próxima edição seja fundida ao topo atual da pilha de undo.
    pub(crate) fn break_coalescing(&mut self) {
        if let Some(last) = self.undo_stack.back_mut() {
            last.coalesceable = false;
        }
    }

    /// Registra uma edição concluída, fundindo digitação contínua quando elegível.
    pub(crate) fn record(&mut self, entry: EditEntry) {
        self.redo_stack.clear();

        if let Some(last) = self.undo_stack.back_mut()
            && can_coalesce(last, &entry, self.coalesce_window)
        {
            last.inserted_text.push_str(&entry.inserted_text);
            last.cursor_after = entry.cursor_after;
            last.timestamp = entry.timestamp;
            return;
        }

        if self.undo_stack.len() >= MAX_HISTORY_ENTRIES {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(entry);
    }

    /// Desfaz a última edição no `doc`, movendo o registro para a pilha de redo.
    pub(crate) fn undo(&mut self, doc: &mut Document) -> Option<UndoRedoOutcome> {
        let entry = self.undo_stack.pop_back()?;
        let edit_start = entry.start;
        let old_len = entry.inserted_text.len();
        let new_len = entry.deleted_text.len();
        let new_revision = doc.replace_text_range(
            edit_start..(edit_start + old_len),
            &entry.deleted_text,
        );
        let restored_cursor = entry.cursor_before;
        self.redo_stack.push(entry);
        Some(UndoRedoOutcome {
            edit_start,
            old_len,
            new_len,
            restored_cursor,
            new_revision,
        })
    }

    /// Reaplica a última edição desfeita no `doc`, movendo-a de volta à pilha de undo.
    pub(crate) fn redo(&mut self, doc: &mut Document) -> Option<UndoRedoOutcome> {
        let mut entry = self.redo_stack.pop()?;
        entry.coalesceable = false;
        let edit_start = entry.start;
        let old_len = entry.deleted_text.len();
        let new_len = entry.inserted_text.len();
        let new_revision = doc.replace_text_range(
            edit_start..(edit_start + old_len),
            &entry.inserted_text,
        );
        let restored_cursor = entry.cursor_after;
        if self.undo_stack.len() >= MAX_HISTORY_ENTRIES {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(entry);
        Some(UndoRedoOutcome {
            edit_start,
            old_len,
            new_len,
            restored_cursor,
            new_revision,
        })
    }
}

fn can_coalesce(last: &EditEntry, next: &EditEntry, window: Duration) -> bool {
    last.coalesceable
        && next.coalesceable
        && next.timestamp.saturating_duration_since(last.timestamp) <= window
        && last.deleted_text.is_empty()
        && next.deleted_text.is_empty()
        && next.start == last.start + last.inserted_text.len()
        && next.cursor_before == last.cursor_after
        && !last.inserted_text.contains('\n')
        && !next.inserted_text.contains('\n')
}

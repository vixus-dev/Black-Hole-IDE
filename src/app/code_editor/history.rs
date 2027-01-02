//! Pilha `Undo`/`Redo` por documento com coalescência temporal determinística
//! e agrupamento composto para sessões de Edição Vinculada (Linked Edit).

use super::cursor::CursorSelection;
use crate::documents::Document;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub(crate) const DEFAULT_COALESCE_WINDOW: Duration = Duration::from_millis(800);
const MAX_HISTORY_ENTRIES: usize = 1024;

/// Delta atômico em bytes UTF-8 sobre `Document.text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextDelta {
    pub(crate) start: usize,
    pub(crate) deleted_text: String,
    pub(crate) inserted_text: String,
}

/// Delta aplicado/revertido para sincronizar `LineIndex` e painéis irmãos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AppliedDelta {
    pub(crate) start: usize,
    pub(crate) old_len: usize,
    pub(crate) new_len: usize,
}

/// Registro reversível de uma edição (simples ou composta) no buffer do documento.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EditEntry {
    pub(crate) deltas: Vec<TextDelta>,
    pub(crate) cursor_before: CursorSelection,
    pub(crate) cursor_after: CursorSelection,
    pub(crate) timestamp: Instant,
    pub(crate) coalesceable: bool,
    pub(crate) grouped_session: bool,
}

impl EditEntry {
    pub(crate) fn single(
        start: usize,
        deleted_text: String,
        inserted_text: String,
        cursor_before: CursorSelection,
        cursor_after: CursorSelection,
        timestamp: Instant,
        coalesceable: bool,
    ) -> Self {
        Self {
            deltas: vec![TextDelta {
                start,
                deleted_text,
                inserted_text,
            }],
            cursor_before,
            cursor_after,
            timestamp,
            coalesceable,
            grouped_session: false,
        }
    }
}

/// Resultado de uma operação `undo` ou `redo` para sincronizar índice e múltiplos splits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UndoRedoOutcome {
    pub(crate) min_edit_start: usize,
    pub(crate) deltas: Vec<AppliedDelta>,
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
            last.deltas[0]
                .inserted_text
                .push_str(&entry.deltas[0].inserted_text);
            last.cursor_after = entry.cursor_after;
            last.timestamp = entry.timestamp;
            return;
        }

        if self.undo_stack.len() >= MAX_HISTORY_ENTRIES {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(entry);
    }

    /// Anexa deltas sequenciais à entrada composta da sessão Linked Edit ativa.
    pub(crate) fn append_to_grouped(
        &mut self,
        deltas: Vec<TextDelta>,
        cursor_after: CursorSelection,
        timestamp: Instant,
    ) {
        if deltas.is_empty() {
            return;
        }
        self.redo_stack.clear();
        if let Some(last) = self.undo_stack.back_mut()
            && last.grouped_session
        {
            last.deltas.extend(deltas);
            last.cursor_after = cursor_after;
            last.timestamp = timestamp;
            return;
        }
        if self.undo_stack.len() >= MAX_HISTORY_ENTRIES {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(EditEntry {
            deltas,
            cursor_before: cursor_after,
            cursor_after,
            timestamp,
            coalesceable: false,
            grouped_session: true,
        });
    }

    /// Fecha o agrupamento composto da sessão Linked Edit no topo da pilha.
    pub(crate) fn finalize_grouped(&mut self, final_cursor: Option<CursorSelection>) {
        if let Some(last) = self.undo_stack.back_mut()
            && last.grouped_session
        {
            last.grouped_session = false;
            last.coalesceable = false;
            if let Some(cursor) = final_cursor {
                last.cursor_after = cursor;
            }
        }
    }

    /// Desfaz a última edição (ou sessão composta) no `doc`, movendo-a para `redo_stack`.
    pub(crate) fn undo(&mut self, doc: &mut Document) -> Option<UndoRedoOutcome> {
        let mut entry = self.undo_stack.pop_back()?;
        entry.grouped_session = false;
        entry.coalesceable = false;

        let mut applied = Vec::with_capacity(entry.deltas.len());
        let mut min_edit_start = usize::MAX;
        let mut new_revision = doc.revision;

        for delta in entry.deltas.iter().rev() {
            let edit_start = delta.start;
            let old_len = delta.inserted_text.len();
            let new_len = delta.deleted_text.len();
            new_revision =
                doc.replace_text_range(edit_start..(edit_start + old_len), &delta.deleted_text);
            min_edit_start = min_edit_start.min(edit_start);
            applied.push(AppliedDelta {
                start: edit_start,
                old_len,
                new_len,
            });
        }

        let restored_cursor = entry.cursor_before;
        self.redo_stack.push(entry);
        Some(UndoRedoOutcome {
            min_edit_start: if min_edit_start == usize::MAX {
                0
            } else {
                min_edit_start
            },
            deltas: applied,
            restored_cursor,
            new_revision,
        })
    }

    /// Reaplica a última edição desfeita no `doc`, movendo-a de volta à pilha de undo.
    pub(crate) fn redo(&mut self, doc: &mut Document) -> Option<UndoRedoOutcome> {
        let mut entry = self.redo_stack.pop()?;
        entry.coalesceable = false;
        entry.grouped_session = false;

        let mut applied = Vec::with_capacity(entry.deltas.len());
        let mut min_edit_start = usize::MAX;
        let mut new_revision = doc.revision;

        for delta in &entry.deltas {
            let edit_start = delta.start;
            let old_len = delta.deleted_text.len();
            let new_len = delta.inserted_text.len();
            new_revision =
                doc.replace_text_range(edit_start..(edit_start + old_len), &delta.inserted_text);
            min_edit_start = min_edit_start.min(edit_start);
            applied.push(AppliedDelta {
                start: edit_start,
                old_len,
                new_len,
            });
        }

        let restored_cursor = entry.cursor_after;
        if self.undo_stack.len() >= MAX_HISTORY_ENTRIES {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(entry);
        Some(UndoRedoOutcome {
            min_edit_start: if min_edit_start == usize::MAX {
                0
            } else {
                min_edit_start
            },
            deltas: applied,
            restored_cursor,
            new_revision,
        })
    }
}

fn can_coalesce(last: &EditEntry, next: &EditEntry, window: Duration) -> bool {
    !last.grouped_session
        && !next.grouped_session
        && last.coalesceable
        && next.coalesceable
        && last.deltas.len() == 1
        && next.deltas.len() == 1
        && next.timestamp.saturating_duration_since(last.timestamp) <= window
        && last.deltas[0].deleted_text.is_empty()
        && next.deltas[0].deleted_text.is_empty()
        && next.deltas[0].start == last.deltas[0].start + last.deltas[0].inserted_text.len()
        && next.cursor_before == last.cursor_after
        && !last.deltas[0].inserted_text.contains('\n')
        && !next.deltas[0].inserted_text.contains('\n')
}

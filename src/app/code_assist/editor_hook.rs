use super::super::BlackHoleApp;
use super::super::code_editor::render::{VirtualEditorRenderParams, render_virtualized_editor};
use super::super::state::TextFingerprint;
use eframe::egui::{self, Rect};

impl BlackHoleApp {
    pub(in crate::app) fn render_text_editor_area(
        &mut self,
        ui: &mut egui::Ui,
        pane_id: u64,
        index: usize,
        pane_rect: Rect,
        font_size: f32,
        precomputed_fingerprint: Option<TextFingerprint>,
    ) -> Option<TextFingerprint> {
        let result = {
            let diagnostics = self
                .diagnostics
                .diagnostics_for_document(&self.editor.documents[index]);
            let editor = &mut self.editor;
            let doc = &mut editor.documents[index];
            render_virtualized_editor(
                ui,
                VirtualEditorRenderParams {
                    pane_id,
                    pane_rect,
                    font_size,
                    preferences: &self.ui.preferences,
                    precomputed_fingerprint,
                    pending_jump: &mut editor.pending_jump,
                    pending_jump_pane: &mut editor.pending_jump_pane,
                    focused_editor: &mut editor.layout.focused_editor,
                    doc,
                    engine: &mut editor.code_editor,
                    highlight_cache: &mut editor.highlight_cache,
                    metrics_cache: &mut editor.metrics_cache,
                    code_assist: &mut self.code_assist,
                    lsp: &self.lsp,
                    diagnostics,
                },
            )
        };

        if let Some(pane) = self.editor.layout.editor_pane_mut(pane_id) {
            pane.line = result.current_line;
            pane.column = result.current_col;
        }
        if pane_id == self.editor.layout.focused_editor {
            self.editor.line = result.current_line;
            self.editor.column = result.current_col;
        }
        result.fingerprint_after
    }
}

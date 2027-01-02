//! Renderização virtualizada $O(\text{linhas visíveis})$ do editor de código com gutter e IME.

use super::{
    CodeEditorEngine,
    buffer::LineCol,
    cursor::{CursorSelection, EditorViewKey, ScrollState},
    diagnostics_ui::{VisibleDiagnostics, paint_line_diagnostics, render_diagnostic_tooltip},
    highlight::CodeEditorHighlightCache,
    highlight_worker::plain_line_job,
    input::{
        CodeEditorWidgetState, EditorInputOutcome, ImePreeditState, PointerHitGeometry,
        handle_keyboard_and_ime, handle_pointer,
    },
    linked_edit_ui::{
        compute_dropdown_anchor_if_active, paint_line_linked_edit_if_active,
        render_linked_edit_dropdown,
    },
    metrics::{EditorMetricsCache, TextFingerprint},
};
use crate::{
    app::{
        code_assist::{CodeAssistState, compute_assist_anchor, render_code_assist_popup},
        lsp_bridge::LspBridge,
    },
    documents::Document,
    settings::IdePreferences,
    theme::{ACCENT, BORDER, EDITOR, MUTED, RAISED, TEXT},
};
use eframe::egui::{
    self, Align, Align2, FontId, Galley, Pos2, Rect, Sense, Stroke, Vec2, output::IMEOutput,
    text::CCursor,
};
use std::sync::Arc;

const TOP_PAD: f32 = 8.0;
const BOTTOM_PAD: f32 = 16.0;

pub(in crate::app) struct VirtualEditorRenderParams<'a> {
    pub(in crate::app) pane_id: u64,
    pub(in crate::app) pane_rect: Rect,
    pub(in crate::app) font_size: f32,
    pub(in crate::app) preferences: &'a IdePreferences,
    pub(in crate::app) precomputed_fingerprint: Option<TextFingerprint>,
    pub(in crate::app) pending_jump: &'a mut Option<(u64, usize, usize)>,
    pub(in crate::app) pending_jump_pane: &'a mut Option<u64>,
    pub(in crate::app) focused_editor: &'a mut u64,
    pub(in crate::app) doc: &'a mut Document,
    pub(in crate::app) engine: &'a mut CodeEditorEngine,
    pub(in crate::app) highlight_cache: &'a mut CodeEditorHighlightCache,
    pub(in crate::app) metrics_cache: &'a mut EditorMetricsCache,
    pub(in crate::app) code_assist: &'a mut CodeAssistState,
    pub(in crate::app) lsp: &'a LspBridge,
    pub(in crate::app) diagnostics: &'a [crate::lsp::Diagnostic],
}

pub(in crate::app) struct VirtualEditorRenderResult {
    pub(in crate::app) current_line: usize,
    pub(in crate::app) current_col: usize,
    pub(in crate::app) fingerprint_after: Option<TextFingerprint>,
}

pub(in crate::app) fn render_virtualized_editor(
    ui: &mut egui::Ui,
    params: VirtualEditorRenderParams<'_>,
) -> VirtualEditorRenderResult {
    let VirtualEditorRenderParams {
        pane_id,
        pane_rect,
        font_size,
        preferences,
        precomputed_fingerprint,
        pending_jump,
        pending_jump_pane,
        focused_editor,
        doc,
        engine,
        highlight_cache,
        metrics_cache,
        code_assist,
        lsp,
        diagnostics,
    } = params;

    let doc_id = doc.id;
    let view_key = EditorViewKey::new(pane_id, doc_id);
    let widget_id = ui.make_persistent_id(("code-editor", pane_id, doc_id));
    let scroll_salt = ("editor-scroll", pane_id, doc_id);
    let ppp = ui.ctx().pixels_per_point();

    engine.sync_external_edits(doc);
    let initial_revision = doc.revision;
    {
        let line_index = engine.ensure_doc_index(doc);
        highlight_cache.sync_document(doc, line_index, font_size, ppp);
    }

    let mut jump_target: Option<LineCol> = None;
    let jump_matches_pane = pending_jump_pane.is_none_or(|target_pane| target_pane == pane_id);
    if jump_matches_pane
        && let Some((target_id, jump_line, jump_col)) = *pending_jump
        && target_id == doc_id
    {
        let lc = LineCol::from_one_based(jump_line, jump_col);
        let byte_offset = engine.ensure_doc_index(doc).line_col_to_byte(&doc.text, lc);
        engine.set_cursor(view_key, doc, CursorSelection::collapsed(byte_offset));
        let resolved_lc = engine.cursor_line_col(view_key, doc);
        jump_target = Some(resolved_lc);
        *pending_jump = None;
        *pending_jump_pane = None;
    }

    let font = FontId::monospace(font_size);
    let row_height = ui.fonts_mut(|f| f.row_height(&font)).max(1.0);
    let mono_char_w = ui
        .fonts_mut(|f| f.glyph_width(&font, ' '))
        .max(font_size * 0.5);
    let narrow_pane = pane_rect.width() < 360.0;
    let gutter_w = if narrow_pane { 36.0 } else { 56.0 };
    let gutter_gap = if narrow_pane { 8.0 } else { 12.0 };

    let mut widget_state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<CodeEditorWidgetState>(widget_id))
        .unwrap_or_default();

    let font_bits = font_size.to_bits();
    if widget_state.max_width_revision != doc.revision
        || widget_state.max_width_font_bits != font_bits
    {
        widget_state.max_width_revision = doc.revision;
        widget_state.max_width_font_bits = font_bits;
        widget_state.max_observed_width = 0.0;
    }

    let (line_count_init, max_line_chars_init) = {
        let index = engine.ensure_doc_index(doc);
        (index.line_count().max(1), index.max_line_chars())
    };
    let estimated_text_w = ((max_line_chars_init + 4) as f32 * mono_char_w).max(200.0);
    let avail_size = ui.available_size();
    let code_width = estimated_text_w
        .max(widget_state.max_observed_width)
        .max((avail_size.x - gutter_w - gutter_gap).max(120.0));
    let total_width = (gutter_w + gutter_gap + code_width).max(avail_size.x);
    let total_height =
        (TOP_PAD + line_count_init as f32 * row_height + BOTTOM_PAD).max(avail_size.y);

    let mut scroll_area = egui::ScrollArea::both()
        .id_salt(scroll_salt)
        .auto_shrink([false, false]);
    if !widget_state.scroll_seeded {
        widget_state.scroll_seeded = true;
        if let Some(saved) = engine.view(view_key).map(|v| v.scroll)
            && (saved.offset_x > 0.0 || saved.offset_y > 0.0)
        {
            scroll_area = scroll_area.scroll_offset(Vec2::new(saved.offset_x, saved.offset_y));
        }
    }

    let mut painted_rows = 0usize;
    let mut input_outcome = EditorInputOutcome::default();
    let mut linked_edit_anchor: Option<(Rect, Rect)> = None;
    let mut assist_anchor: Option<(Rect, Rect)> = None;
    let mut diag_hover_pos: Option<Pos2> = None;
    let mut hovered_diagnostics: Vec<&crate::lsp::Diagnostic> = Vec::new();

    scroll_area.show_viewport(ui, |ui, viewport| {
        let (canvas_rect, _) =
            ui.allocate_exact_size(Vec2::new(total_width, total_height), Sense::hover());
        let mut response = ui.interact(canvas_rect, widget_id, Sense::click_and_drag());
        response.flags -= egui::response::Flags::FAKE_PRIMARY_CLICKED;

        if jump_target.is_some() {
            response.request_focus();
        }

        let viewport_screen_rect = ui.clip_rect();
        let gutter_left = canvas_rect.left() + viewport.min.x;
        let gutter_rect = Rect::from_min_max(
            Pos2::new(gutter_left, viewport_screen_rect.top()),
            Pos2::new(gutter_left + gutter_w, viewport_screen_rect.bottom()),
        );
        let code_viewport_rect = Rect::from_min_max(
            Pos2::new(gutter_rect.right(), viewport_screen_rect.top()),
            viewport_screen_rect.max,
        );
        let text_origin_x = canvas_rect.left() + gutter_w + gutter_gap;

        if response.hovered()
            && ui
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|p| p.x >= code_viewport_rect.left())
        {
            ui.set_cursor_icon(egui::CursorIcon::Text);
        }

        let pointer_out = handle_pointer(
            ui,
            &response,
            widget_id,
            view_key,
            doc,
            engine,
            highlight_cache,
            &mut widget_state,
            code_assist,
            lsp,
            font_size,
            PointerHitGeometry {
                canvas_top: canvas_rect.top(),
                top_pad: TOP_PAD,
                row_height,
                text_origin_x,
                code_viewport_rect,
            },
        );
        let viewport_lines = (viewport.height() / row_height).floor().max(1.0) as usize;
        let key_out = handle_keyboard_and_ime(
            ui,
            widget_id,
            view_key,
            doc,
            engine,
            highlight_cache,
            &mut widget_state,
            code_assist,
            lsp,
            preferences,
            font_size,
            viewport_lines,
        );
        if let Some(wait) = code_assist.poll_pending_trigger(
            view_key,
            doc,
            engine,
            lsp,
            preferences,
            ui.input(|i| i.time),
        ) {
            ui.ctx().request_repaint_after(wait);
        }
        if jump_target.is_some()
            || pointer_out.interacted
            || code_assist
                .popup
                .as_ref()
                .is_some_and(|p| p.view_key == view_key && p.just_opened)
        {
            ui.memory_mut(|mem| {
                mem.set_focus_lock_filter(
                    widget_id,
                    super::input::editor_event_filter(
                        engine.has_linked_edit(view_key) || code_assist.has_open_popup(view_key),
                    ),
                );
            });
        }

        input_outcome = EditorInputOutcome {
            text_changed: pointer_out.text_changed || key_out.text_changed,
            cursor_moved: pointer_out.cursor_moved || key_out.cursor_moved,
            interacted: pointer_out.interacted || key_out.interacted,
        };

        if input_outcome.interacted || jump_target.is_some() {
            widget_state.last_interaction_time = ui.input(|i| i.time);
        }
        if response.has_focus() || response.clicked() || response.is_pointer_button_down_on() {
            *focused_editor = pane_id;
        }

        let line_count = engine.ensure_doc_index(doc).line_count().max(1);
        let selection = engine.view_mut(view_key, doc).selection;
        let cursor_lc = engine.cursor_line_col(view_key, doc);

        let visible_top = (viewport.top() - TOP_PAD).max(0.0);
        let visible_bottom = (viewport.bottom() - TOP_PAD).max(0.0);
        let first_visible = (visible_top / row_height).floor().max(0.0) as usize;
        let first_visible = first_visible.min(line_count.saturating_sub(1));
        let last_visible = ((visible_bottom / row_height).ceil().max(0.0) as usize)
            .min(line_count.saturating_sub(1));

        let code_painter = ui.painter_at(code_viewport_rect);
        let has_focus = ui.memory(|mem| mem.has_focus(widget_id));
        let selection_fill = ui.style().visuals.selection.bg_fill;
        let mut cursor_screen_rect: Option<Rect> = None;
        let visible_diagnostics =
            VisibleDiagnostics::collect(diagnostics, first_visible..=last_visible, line_count);
        if !visible_diagnostics.is_empty() && response.hovered() {
            diag_hover_pos = ui
                .input(|i| i.pointer.hover_pos())
                .filter(|pos| code_viewport_rect.contains(*pos));
        }

        for line_idx in first_visible..=last_visible {
            let y = canvas_rect.top() + TOP_PAD + line_idx as f32 * row_height;
            if line_idx == cursor_lc.line {
                let line_bg = Rect::from_min_max(
                    Pos2::new(code_viewport_rect.left(), y),
                    Pos2::new(code_viewport_rect.right(), y + row_height),
                );
                code_painter.rect_filled(line_bg, 0.0, RAISED.gamma_multiply(0.42));
            }

            let preedit_here = if has_focus && line_idx == cursor_lc.line {
                widget_state.ime_preedit.as_ref()
            } else {
                None
            };

            let galley = line_display_galley(
                ui,
                doc,
                engine,
                highlight_cache,
                line_idx,
                font_size,
                cursor_lc.col,
                preedit_here,
            );
            widget_state.max_observed_width = widget_state.max_observed_width.max(galley.size().x);

            if !selection.is_empty() && preedit_here.is_none() {
                paint_line_selection(
                    &code_painter,
                    doc,
                    engine,
                    line_idx,
                    selection,
                    &galley,
                    text_origin_x,
                    y,
                    row_height,
                    selection_fill,
                );
            }

            paint_line_linked_edit_if_active(
                &code_painter,
                view_key,
                doc,
                engine,
                line_idx,
                &galley,
                text_origin_x,
                y,
                row_height,
            );

            code_painter.galley(Pos2::new(text_origin_x, y), Arc::clone(&galley), TEXT);

            if !visible_diagnostics.is_empty() {
                let line_index = engine.ensure_doc_index(doc);
                paint_line_diagnostics(
                    &code_painter,
                    &visible_diagnostics,
                    doc,
                    line_index,
                    line_idx,
                    &galley,
                    text_origin_x,
                    y,
                    row_height,
                    mono_char_w,
                    code_viewport_rect,
                    cursor_lc.col,
                    preedit_here,
                    diag_hover_pos,
                    &mut hovered_diagnostics,
                );
            }

            if has_focus && line_idx == cursor_lc.line {
                cursor_screen_rect = Some(paint_active_cursor_and_preedit(
                    ui,
                    &code_painter,
                    &galley,
                    text_origin_x,
                    y,
                    row_height,
                    cursor_lc.col,
                    preedit_here,
                    widget_state.last_interaction_time,
                ));
            }
        }

        // Sticky gutter over horizontally scrolled text.
        let gutter_clip = gutter_rect.intersect(viewport_screen_rect);
        let gutter_painter = ui.painter_at(gutter_clip);
        gutter_painter.rect_filled(gutter_clip, 0.0, EDITOR);
        gutter_painter.vline(
            gutter_rect.right() - 4.0,
            gutter_clip.y_range(),
            Stroke::new(1.0, BORDER),
        );
        let gutter_text_x = gutter_rect.right() - if narrow_pane { 8.0 } else { 14.0 };
        for line_idx in first_visible..=last_visible {
            let y = canvas_rect.top() + TOP_PAD + line_idx as f32 * row_height;
            gutter_painter.text(
                Pos2::new(gutter_text_x, y + row_height * 0.5),
                Align2::RIGHT_CENTER,
                (line_idx + 1).to_string(),
                font.clone(),
                if line_idx == cursor_lc.line {
                    ACCENT
                } else {
                    MUTED.gamma_multiply(0.8)
                },
            );
            painted_rows += 1;
        }

        if has_focus
            && ui.memory(|mem| mem.owns_ime_events(widget_id))
            && let Some(cursor_rect) = cursor_screen_rect
        {
            let to_global = ui
                .ctx()
                .layer_transform_to_global(ui.layer_id())
                .unwrap_or_default();
            ui.output_mut(|o| {
                o.ime = Some(IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect: to_global * code_viewport_rect,
                    cursor_rect: to_global * cursor_rect,
                    should_interrupt_composition: false,
                });
            });
        }

        if let Some(target_lc) = jump_target {
            let target_y = canvas_rect.top() + TOP_PAD + target_lc.line as f32 * row_height;
            let target_x_local = gutter_w + gutter_gap + target_lc.col as f32 * mono_char_w;
            let scroll_x = if target_x_local >= viewport.left() + gutter_w + gutter_gap
                && target_x_local + 24.0 <= viewport.right()
            {
                canvas_rect.left() + viewport.center().x
            } else {
                canvas_rect.left() + target_x_local
            };
            ui.scroll_to_rect(
                Rect::from_min_size(Pos2::new(scroll_x, target_y), Vec2::new(10.0, row_height)),
                Some(Align::Center),
            );
        } else if key_out.cursor_moved || key_out.text_changed {
            let cur_rect = cursor_screen_rect.unwrap_or_else(|| {
                let target_y = canvas_rect.top() + TOP_PAD + cursor_lc.line as f32 * row_height;
                let target_x = text_origin_x + cursor_lc.col as f32 * mono_char_w;
                Rect::from_min_size(Pos2::new(target_x, target_y), Vec2::new(2.0, row_height))
            });
            ui.scroll_to_rect(cur_rect.expand2(Vec2::new(16.0, 4.0)), None);
        }

        linked_edit_anchor = compute_dropdown_anchor_if_active(
            ui,
            has_focus,
            widget_state.linked_edit_popup_rect,
            view_key,
            doc,
            engine,
            highlight_cache,
            font_size,
            canvas_rect.top(),
            TOP_PAD,
            row_height,
            text_origin_x,
            code_viewport_rect,
        );

        assist_anchor = compute_assist_anchor(
            ui,
            has_focus,
            code_assist,
            view_key,
            doc,
            engine,
            highlight_cache,
            font_size,
            canvas_rect.top(),
            TOP_PAD,
            row_height,
            text_origin_x,
            code_viewport_rect,
        );

        engine.set_scroll(
            view_key,
            doc,
            ScrollState {
                first_visible_line: first_visible,
                offset_x: viewport.min.x,
                offset_y: viewport.min.y,
            },
        );
    });

    render_linked_edit_dropdown(
        ui,
        widget_id,
        view_key,
        doc,
        engine,
        highlight_cache,
        &mut widget_state,
        font_size,
        linked_edit_anchor,
    );

    if render_code_assist_popup(
        ui,
        widget_id,
        view_key,
        doc,
        engine,
        highlight_cache,
        code_assist,
        lsp,
        preferences,
        font_size,
        assist_anchor,
    ) {
        input_outcome.text_changed = true;
    }

    let covered_by_popup = diag_hover_pos.is_some_and(|pos| {
        code_assist.popup.as_ref().is_some_and(|p| {
            p.view_key == view_key
                && (p.popup_rect.is_some_and(|r| r.contains(pos))
                    || p.docs_rect.is_some_and(|r| r.contains(pos)))
        }) || widget_state
            .linked_edit_popup_rect
            .is_some_and(|r| r.contains(pos))
    });
    render_diagnostic_tooltip(
        ui,
        view_key,
        diag_hover_pos,
        &mut hovered_diagnostics,
        covered_by_popup,
    );

    ui.ctx()
        .data_mut(|d| d.insert_temp(widget_id, widget_state));

    let (line_count, final_head, final_lc) = {
        let lc = engine.cursor_line_col(view_key, doc);
        let head = engine.view_mut(view_key, doc).selection.head;
        let count = engine.ensure_doc_index(doc).line_count().max(1);
        (count, head, lc)
    };
    let (one_line, one_col) = final_lc.to_one_based();

    #[cfg(test)]
    metrics_cache.set_last_gutter_painted_rows(painted_rows);
    #[cfg(not(test))]
    let _ = painted_rows;

    metrics_cache.sync_revision_line_count(doc_id, doc.revision, line_count);
    metrics_cache.sync_cursor_pos(
        pane_id,
        doc_id,
        doc.revision,
        final_head,
        one_line,
        one_col,
        jump_target.is_some(),
    );

    let fingerprint_after = if precomputed_fingerprint.is_some() {
        if doc.revision != initial_revision || input_outcome.text_changed {
            Some(TextFingerprint::of(&doc.text))
        } else {
            precomputed_fingerprint
        }
    } else {
        None
    };

    VirtualEditorRenderResult {
        current_line: one_line,
        current_col: one_col,
        fingerprint_after,
    }
}

#[allow(clippy::too_many_arguments)]
fn line_display_galley(
    ui: &egui::Ui,
    doc: &Document,
    engine: &mut CodeEditorEngine,
    highlight_cache: &mut CodeEditorHighlightCache,
    line_idx: usize,
    font_size: f32,
    cursor_col: usize,
    preedit: Option<&ImePreeditState>,
) -> Arc<Galley> {
    let Some(preedit) = preedit else {
        let line_index = engine.ensure_doc_index(doc);
        return highlight_cache.line_galley(ui, doc, line_index, line_idx, font_size);
    };

    let line_str = engine.ensure_doc_index(doc).line_str(&doc.text, line_idx);
    let split_byte = line_str
        .char_indices()
        .nth(cursor_col)
        .map_or(line_str.len(), |(idx, _)| idx);
    let mut composed = String::with_capacity(line_str.len() + preedit.text.len());
    composed.push_str(&line_str[..split_byte]);
    composed.push_str(&preedit.text);
    composed.push_str(&line_str[split_byte..]);
    let job = plain_line_job(&composed, font_size);
    ui.fonts_mut(|f| f.layout_job(job))
}

#[allow(clippy::too_many_arguments)]
fn paint_line_selection(
    painter: &egui::Painter,
    doc: &Document,
    engine: &mut CodeEditorEngine,
    line_idx: usize,
    selection: CursorSelection,
    galley: &Galley,
    text_origin_x: f32,
    y: f32,
    row_height: f32,
    fill: egui::Color32,
) {
    let index = engine.ensure_doc_index(doc);
    let Some(line_range) = index.line_range(&doc.text, line_idx) else {
        return;
    };
    let Some(full_range) = index.line_full_range(&doc.text, line_idx) else {
        return;
    };
    let sel_start = selection.start();
    let sel_end = selection.end();
    if sel_end <= line_range.start && sel_start < line_range.start {
        return;
    }
    if sel_start >= full_range.end {
        return;
    }
    if sel_end <= line_range.start && !(sel_start == line_range.start && sel_end > line_range.start)
    {
        return;
    }

    let line_str = &doc.text[line_range.clone()];
    let rel_start = sel_start
        .saturating_sub(line_range.start)
        .min(line_str.len());
    let rel_end = sel_end.saturating_sub(line_range.start).min(line_str.len());
    let start_col = line_str[..rel_start].chars().count();
    let end_col = start_col + line_str[rel_start..rel_end].chars().count();

    let x0 = text_origin_x + galley.pos_from_cursor(CCursor::new(start_col)).min.x;
    let mut x1 = text_origin_x + galley.pos_from_cursor(CCursor::new(end_col)).min.x;
    if sel_end > line_range.end {
        x1 = x1.max(text_origin_x + galley.size().x) + row_height * 0.4;
    }
    if x1 > x0 {
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y + row_height)),
            0.0,
            fill,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_active_cursor_and_preedit(
    ui: &egui::Ui,
    painter: &egui::Painter,
    galley: &Galley,
    text_origin_x: f32,
    y: f32,
    row_height: f32,
    cursor_col: usize,
    preedit: Option<&ImePreeditState>,
    last_interaction_time: f64,
) -> Rect {
    let mut cursor_display_col = cursor_col;
    if let Some(preedit) = preedit {
        let preedit_chars = preedit.text.chars().count();
        let pre_start_x = text_origin_x + galley.pos_from_cursor(CCursor::new(cursor_col)).min.x;
        let pre_end_x = text_origin_x
            + galley
                .pos_from_cursor(CCursor::new(cursor_col + preedit_chars))
                .min
                .x;
        let underline_y = y + row_height - 1.5;
        let inactive_stroke = ui.visuals().ime_composition.inactive_underline_stroke;
        let active_stroke = ui.visuals().ime_composition.active_underline_stroke;
        painter.line_segment(
            [
                Pos2::new(pre_start_x, underline_y),
                Pos2::new(pre_end_x, underline_y),
            ],
            inactive_stroke,
        );
        if let Some(active) = &preedit.active_range_chars {
            let a0 = cursor_col + active.start.min(preedit_chars);
            let a1 = cursor_col + active.end.min(preedit_chars);
            let ax0 = text_origin_x + galley.pos_from_cursor(CCursor::new(a0)).min.x;
            let ax1 = text_origin_x + galley.pos_from_cursor(CCursor::new(a1)).min.x;
            if a1 > a0 {
                painter.line_segment(
                    [Pos2::new(ax0, underline_y), Pos2::new(ax1, underline_y)],
                    active_stroke,
                );
            }
            cursor_display_col = a1;
        } else {
            cursor_display_col = cursor_col + preedit_chars;
        }
    }

    let cursor_x = text_origin_x
        + galley
            .pos_from_cursor(CCursor::new(cursor_display_col))
            .min
            .x;
    let cursor_rect = Rect::from_min_size(Pos2::new(cursor_x, y), Vec2::new(2.0, row_height));

    if ui.input(|i| i.focused) {
        let visuals = ui.visuals();
        let should_draw = if visuals.text_cursor.blink {
            let elapsed = (ui.input(|i| i.time) - last_interaction_time).max(0.0);
            let total = (visuals.text_cursor.on_duration + visuals.text_cursor.off_duration) as f64;
            if total > 0.0 {
                let phase = (elapsed % total) as f32;
                let wake_in = if phase < visuals.text_cursor.on_duration {
                    visuals.text_cursor.on_duration - phase
                } else {
                    total as f32 - phase
                };
                ui.ctx().request_repaint_after_secs(wake_in);
                phase < visuals.text_cursor.on_duration
            } else {
                true
            }
        } else {
            true
        };
        if should_draw {
            let stroke = visuals.text_cursor.stroke;
            painter.line_segment(
                [cursor_rect.center_top(), cursor_rect.center_bottom()],
                Stroke::new(stroke.width.max(1.5), stroke.color),
            );
        }
    }

    cursor_rect
}

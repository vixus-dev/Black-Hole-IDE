//! Renderização visual da Edição Vinculada (*Linked Edit*) no editor virtualizado
//! e dropdown flutuante contextual para placeholders com sugestões de escopo.

use super::{
    CodeEditorEngine, cursor::EditorViewKey, highlight::CodeEditorHighlightCache,
    input::CodeEditorWidgetState, linked_edit::LinkedEditSession,
};
use crate::{
    documents::Document,
    theme::{
        self, ACCENT, GLASS_POPUP_HIGHLIGHT, GLASS_POPUP_HOVER, GLASS_POPUP_SEPARATOR, MUTED,
        SECONDARY, TEXT,
    },
};
use eframe::egui::{
    self, Align2, CornerRadius, FontId, Galley, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
    text::CCursor,
};
use std::ops::Range;
use std::time::Instant;

/// Pinta caixas e marcador `${cursor}` na linha se houver sessão Linked Edit ativa.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_line_linked_edit_if_active(
    painter: &egui::Painter,
    view_key: EditorViewKey,
    doc: &Document,
    engine: &mut CodeEditorEngine,
    line_idx: usize,
    galley: &Galley,
    text_origin_x: f32,
    y: f32,
    row_height: f32,
) {
    if !engine.has_linked_edit(view_key) {
        return;
    }
    let line_range = engine.ensure_doc_index(doc).line_range(&doc.text, line_idx);
    if let (Some(line_range), Some(session)) = (line_range, engine.linked_edit(view_key)) {
        paint_line_linked_edit(
            painter,
            doc,
            line_range,
            galley,
            text_origin_x,
            y,
            row_height,
            session,
        );
    }
}

/// Pinta caixas dos tabstops visíveis na linha e o marcador discreto de `${cursor}`.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_line_linked_edit(
    painter: &egui::Painter,
    doc: &Document,
    line_range: Range<usize>,
    galley: &Galley,
    text_origin_x: f32,
    y: f32,
    row_height: f32,
    session: &LinkedEditSession,
) {
    paint_exit_cursor_marker(
        painter,
        doc,
        &line_range,
        galley,
        text_origin_x,
        y,
        row_height,
        session.exit_offset,
    );

    let line_str = &doc.text[line_range.clone()];
    for (g_idx, group) in session.groups.iter().enumerate() {
        for (o_idx, occ) in group.occurrences.iter().enumerate() {
            if occ.end < line_range.start || occ.start > line_range.end {
                continue;
            }
            if occ.start < occ.end
                && ((occ.start < line_range.start && occ.end == line_range.start)
                    || (occ.start == line_range.end && occ.end > line_range.end))
            {
                continue;
            }

            let is_empty_occ = occ.start == occ.end;
            let seg_start = occ.start.max(line_range.start);
            let seg_end = occ.end.min(line_range.end);
            let rel_start = seg_start
                .saturating_sub(line_range.start)
                .min(line_str.len());
            let rel_end = seg_end.saturating_sub(line_range.start).min(line_str.len());
            let start_col = line_str[..rel_start].chars().count();
            let end_col = start_col + line_str[rel_start..rel_end].chars().count();

            let x0 = text_origin_x + galley.pos_from_cursor(CCursor::new(start_col)).min.x;
            let x1 = if is_empty_occ {
                x0 + 6.0
            } else {
                let raw_x1 = text_origin_x + galley.pos_from_cursor(CCursor::new(end_col)).min.x;
                raw_x1.max(x0 + 4.0)
            };

            let rect = Rect::from_min_max(
                Pos2::new(x0 - 1.0, y + 1.0),
                Pos2::new(x1 + 1.0, y + row_height - 1.0),
            );
            let (fill, stroke) = if g_idx == session.active_group_idx {
                if o_idx == session.primary_occ_idx {
                    (ACCENT.gamma_multiply(0.16), Stroke::new(1.5, ACCENT))
                } else {
                    (
                        ACCENT.gamma_multiply(0.08),
                        Stroke::new(1.0, ACCENT.gamma_multiply(0.72)),
                    )
                }
            } else {
                (
                    MUTED.gamma_multiply(0.05),
                    Stroke::new(1.0, MUTED.gamma_multiply(0.45)),
                )
            };

            painter.rect(
                rect,
                CornerRadius::same(3),
                fill,
                stroke,
                StrokeKind::Inside,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_exit_cursor_marker(
    painter: &egui::Painter,
    doc: &Document,
    line_range: &Range<usize>,
    galley: &Galley,
    text_origin_x: f32,
    y: f32,
    row_height: f32,
    exit_offset: usize,
) {
    if exit_offset < line_range.start || exit_offset > line_range.end {
        return;
    }
    let rel = (exit_offset - line_range.start).min(line_range.len());
    let col = doc.text[line_range.start..line_range.start + rel]
        .chars()
        .count();
    let x = text_origin_x + galley.pos_from_cursor(CCursor::new(col)).min.x;
    let color = ACCENT.gamma_multiply(0.55);
    let top = y + 2.0;
    let bottom = y + row_height - 2.0;
    painter.line_segment(
        [Pos2::new(x, top), Pos2::new(x, bottom)],
        Stroke::new(1.2, color),
    );
    painter.line_segment(
        [Pos2::new(x - 2.5, top), Pos2::new(x + 2.5, top)],
        Stroke::new(1.2, color),
    );
    painter.line_segment(
        [Pos2::new(x - 2.5, bottom), Pos2::new(x + 2.5, bottom)],
        Stroke::new(1.2, color),
    );
}

/// Calcula o retângulo-âncora da ocorrência ativa no viewport para posicionar o dropdown.
#[allow(clippy::too_many_arguments)]
pub(super) fn compute_dropdown_anchor_if_active(
    ui: &egui::Ui,
    has_focus: bool,
    linked_edit_popup_rect: Option<Rect>,
    view_key: EditorViewKey,
    doc: &Document,
    engine: &mut CodeEditorEngine,
    highlight_cache: &mut CodeEditorHighlightCache,
    font_size: f32,
    canvas_top: f32,
    top_pad: f32,
    row_height: f32,
    text_origin_x: f32,
    code_viewport_rect: Rect,
) -> Option<(Rect, Rect)> {
    let popup_interacting = linked_edit_popup_rect.is_some_and(|rect| {
        ui.input(|i| {
            i.pointer
                .interact_pos()
                .or_else(|| i.pointer.hover_pos())
                .is_some_and(|pos| rect.contains(pos))
        })
    });
    if !has_focus && !popup_interacting {
        return None;
    }
    let session = engine.linked_edit(view_key)?;
    if !session.has_visible_dropdown() {
        return None;
    }
    let occ = session.active_occurrence()?;
    let occ_lc = engine
        .ensure_doc_index(doc)
        .byte_to_line_col(&doc.text, occ.start);
    let occ_y = canvas_top + top_pad + occ_lc.line as f32 * row_height;
    if occ_y + row_height < code_viewport_rect.top() || occ_y > code_viewport_rect.bottom() {
        return None;
    }
    let line_index = engine.ensure_doc_index(doc);
    let galley = highlight_cache.line_galley(ui, doc, line_index, occ_lc.line, font_size);
    let occ_x = (text_origin_x + galley.pos_from_cursor(CCursor::new(occ_lc.col)).min.x)
        .clamp(code_viewport_rect.left(), code_viewport_rect.right());
    let anchor = Rect::from_min_size(Pos2::new(occ_x, occ_y), Vec2::new(64.0, row_height));
    Some((anchor, code_viewport_rect))
}

/// Renderiza o popup glassmorphism flutuante com sugestões do escopo ordenadas por recência.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_linked_edit_dropdown(
    ui: &egui::Ui,
    widget_id: egui::Id,
    view_key: EditorViewKey,
    doc: &mut Document,
    engine: &mut CodeEditorEngine,
    highlight_cache: &mut CodeEditorHighlightCache,
    widget_state: &mut CodeEditorWidgetState,
    font_size: f32,
    anchor: Option<(Rect, Rect)>,
) {
    let Some((anchor_rect, _viewport_rect)) = anchor else {
        widget_state.linked_edit_popup_rect = None;
        return;
    };
    let Some((suggestions, selected_idx)) = engine.linked_edit(view_key).and_then(|s| {
        if !s.has_visible_dropdown() {
            return None;
        }
        let items: Vec<String> = s
            .filtered_suggestions()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if items.is_empty() {
            None
        } else {
            let selected = s.dropdown_selected.min(items.len() - 1);
            Some((items, selected))
        }
    }) else {
        widget_state.linked_edit_popup_rect = None;
        return;
    };

    let row_h = 24.0_f32;
    let header_h = 20.0_f32;
    let max_visible_rows = suggestions.len().min(6);
    let est_height = header_h + max_visible_rows as f32 * row_h + 14.0;
    let max_chars = suggestions
        .iter()
        .map(|s| s.chars().count())
        .max()
        .unwrap_or(10);
    let popup_w = (max_chars as f32 * 8.5 + 42.0).clamp(180.0, 320.0);

    let screen_rect = ui.ctx().content_rect();
    let x = anchor_rect.left().clamp(
        screen_rect.left() + 6.0,
        (screen_rect.right() - popup_w - 6.0).max(6.0),
    );
    let y = if anchor_rect.bottom() + 4.0 + est_height <= screen_rect.bottom() - 6.0 {
        anchor_rect.bottom() + 4.0
    } else {
        (anchor_rect.top() - est_height - 4.0).max(screen_rect.top() + 6.0)
    };

    let mut clicked_suggestion: Option<String> = None;
    let area_id =
        ui.make_persistent_id(("linked-edit-dropdown", view_key.pane_id, view_key.doc_id));
    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .interactable(true)
        .fixed_pos(Pos2::new(x, y))
        .show(ui.ctx(), |ui| {
            theme::context_menu_frame().show(ui, |ui| {
                ui.set_min_width(popup_w);
                ui.set_max_width(popup_w);

                let (hdr_rect, _) =
                    ui.allocate_exact_size(Vec2::new(popup_w, header_h), Sense::hover());
                ui.painter().text(
                    Pos2::new(hdr_rect.left() + 8.0, hdr_rect.center().y),
                    Align2::LEFT_CENTER,
                    "Sugestões do escopo",
                    FontId::proportional(11.0),
                    MUTED,
                );
                ui.painter().hline(
                    hdr_rect.x_range(),
                    hdr_rect.bottom(),
                    Stroke::new(1.0, GLASS_POPUP_SEPARATOR),
                );

                egui::ScrollArea::vertical()
                    .id_salt(("linked-edit-scroll", view_key.pane_id, view_key.doc_id))
                    .max_height(max_visible_rows as f32 * row_h + 4.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (idx, item) in suggestions.iter().enumerate() {
                            let (row_rect, resp) =
                                ui.allocate_exact_size(Vec2::new(popup_w, row_h), Sense::click());
                            let is_selected = idx == selected_idx;
                            if is_selected {
                                ui.painter().rect_filled(
                                    row_rect,
                                    CornerRadius::same(5),
                                    GLASS_POPUP_HIGHLIGHT,
                                );
                                ui.painter().rect_filled(
                                    Rect::from_min_max(
                                        Pos2::new(row_rect.left() + 2.0, row_rect.top() + 4.0),
                                        Pos2::new(row_rect.left() + 4.5, row_rect.bottom() - 4.0),
                                    ),
                                    CornerRadius::same(1),
                                    ACCENT,
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    row_rect,
                                    CornerRadius::same(5),
                                    GLASS_POPUP_HOVER,
                                );
                            }

                            let text_color = if is_selected || resp.hovered() {
                                TEXT
                            } else {
                                SECONDARY
                            };
                            ui.painter().text(
                                Pos2::new(row_rect.left() + 12.0, row_rect.center().y),
                                Align2::LEFT_CENTER,
                                item,
                                FontId::monospace(13.0),
                                text_color,
                            );
                            if resp.is_pointer_button_down_on() {
                                ui.memory_mut(|mem| {
                                    mem.request_focus(widget_id);
                                    mem.set_focus_lock_filter(
                                        widget_id,
                                        super::input::editor_event_filter(true),
                                    );
                                });
                            }
                            if resp.clicked() {
                                clicked_suggestion = Some(item.clone());
                            }
                        }
                    });
            });
        });

    widget_state.linked_edit_popup_rect = Some(area_resp.response.rect);

    if let Some(suggestion) = clicked_suggestion
        && engine.linked_edit_apply_suggestion(view_key, doc, &suggestion, Instant::now())
    {
        if let Some(edited_line) = engine.take_last_edit_line(doc) {
            let ppp = ui.ctx().pixels_per_point();
            let line_index = engine.ensure_doc_index(doc);
            highlight_cache.invalidate_from_line(doc, line_index, edited_line, font_size, ppp);
        }
        widget_state.linked_edit_popup_rect = None;
        let has_linked = engine.has_linked_edit(view_key);
        ui.memory_mut(|mem| {
            mem.request_focus(widget_id);
            mem.set_focus_lock_filter(widget_id, super::input::editor_event_filter(has_linked));
        });
        ui.ctx().request_repaint();
    }
}

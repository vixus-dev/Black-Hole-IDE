use super::model::{AssistProposal, ProposalKind};
use super::state::CodeAssistState;
use crate::app::code_editor::{
    CodeEditorEngine, cursor::EditorViewKey, highlight::CodeEditorHighlightCache,
    input::editor_event_filter,
};
use crate::app::lsp_bridge::LspBridge;
use crate::documents::Document;
use crate::icons;
use crate::settings::IdePreferences;
use crate::theme::{
    self, ACCENT, BORDER, GLASS_POPUP_HIGHLIGHT, GLASS_POPUP_HOVER, GLASS_POPUP_SEPARATOR, MUTED,
    SECONDARY, SUCCESS, TEXT, WARNING,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Galley, Pos2, Rect, Sense, Stroke, Vec2,
    text::CCursor,
};
use std::time::Instant;

const POPUP_WIDTH: f32 = 380.0;
const DOCS_WIDTH: f32 = 310.0;
const ROW_HEIGHT: f32 = 26.0;
const HEADER_HEIGHT: f32 = 24.0;
const FOOTER_HEIGHT: f32 = 22.0;
const MAX_VISIBLE_ROWS: usize = 8;

/// Calcula a âncora do popup do Code Assistant no viewport do editor.
#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn compute_assist_anchor(
    ui: &egui::Ui,
    has_focus: bool,
    code_assist: &CodeAssistState,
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
    let popup = code_assist.popup.as_ref()?;
    if popup.view_key != view_key {
        return None;
    }
    let pointer_inside = ui.input(|i| {
        i.pointer
            .interact_pos()
            .or_else(|| i.pointer.hover_pos())
            .is_some_and(|pos| {
                popup.popup_rect.is_some_and(|r| r.contains(pos))
                    || popup.docs_rect.is_some_and(|r| r.contains(pos))
            })
    });
    if !has_focus && !pointer_inside {
        return None;
    }
    let lc = engine
        .ensure_doc_index(doc)
        .byte_to_line_col(&doc.text, popup.anchor_offset.min(doc.text.len()));
    let y = canvas_top + top_pad + lc.line as f32 * row_height;
    let line_index = engine.ensure_doc_index(doc);
    let galley = highlight_cache.line_galley(ui, doc, line_index, lc.line, font_size);
    let x = (text_origin_x + galley.pos_from_cursor(CCursor::new(lc.col)).min.x)
        .clamp(code_viewport_rect.left(), code_viewport_rect.right());
    let anchor = Rect::from_min_size(Pos2::new(x, y), Vec2::new(12.0, row_height));
    Some((anchor, code_viewport_rect))
}

/// Renderiza o popup flutuante glassmorphism do Code Assistant e o painel lateral de Javadoc.
#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn render_code_assist_popup(
    ui: &egui::Ui,
    widget_id: egui::Id,
    view_key: EditorViewKey,
    doc: &mut Document,
    engine: &mut CodeEditorEngine,
    highlight_cache: &mut CodeEditorHighlightCache,
    code_assist: &mut CodeAssistState,
    lsp: &LspBridge,
    prefs: &IdePreferences,
    font_size: f32,
    anchor: Option<(Rect, Rect)>,
) -> bool {
    let Some((anchor_rect, _viewport_rect)) = anchor else {
        if let Some(p) = code_assist.popup.as_mut()
            && p.view_key == view_key
        {
            p.popup_rect = None;
            p.docs_rect = None;
        }
        return false;
    };

    if !code_assist.has_open_popup(view_key) {
        return false;
    }

    let ctrl_held = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
    let screen_rect = ui.ctx().content_rect();

    let (items_len, visible_rows, lsp_loading, selected_index) = {
        let popup = code_assist.popup.as_ref().expect("open popup");
        let len = popup.filtered.len();
        (
            len,
            len.clamp(1, MAX_VISIBLE_ROWS),
            popup.lsp_loading,
            popup.selected_index,
        )
    };

    let body_h = visible_rows as f32 * ROW_HEIGHT + 6.0;
    let total_h = HEADER_HEIGHT + body_h + FOOTER_HEIGHT + 12.0;

    let x = anchor_rect.left().clamp(
        screen_rect.left() + 6.0,
        (screen_rect.right() - POPUP_WIDTH - 6.0).max(6.0),
    );
    let y = if anchor_rect.bottom() + 4.0 + total_h <= screen_rect.bottom() - 6.0 {
        anchor_rect.bottom() + 4.0
    } else {
        (anchor_rect.top() - total_h - 4.0).max(screen_rect.top() + 6.0)
    };

    let mut clicked_idx: Option<usize> = None;
    let mut double_clicked_idx: Option<usize> = None;

    let area_id = ui.make_persistent_id(("code-assist-popup", view_key.pane_id, view_key.doc_id));
    let popup_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .interactable(true)
        .fixed_pos(Pos2::new(x, y))
        .show(ui.ctx(), |ui| {
            theme::context_menu_frame().show(ui, |ui| {
                ui.set_min_width(POPUP_WIDTH);
                ui.set_max_width(POPUP_WIDTH);

                let (hdr_rect, _) =
                    ui.allocate_exact_size(Vec2::new(POPUP_WIDTH, HEADER_HEIGHT), Sense::hover());
                ui.painter().text(
                    Pos2::new(hdr_rect.left() + 10.0, hdr_rect.center().y),
                    Align2::LEFT_CENTER,
                    if lsp_loading {
                        "Code Assistant · buscando no JDT LS..."
                    } else {
                        "Code Assistant"
                    },
                    FontId::proportional(11.0),
                    MUTED,
                );
                let effective_mode = if ctrl_held {
                    prefs.assist_insert_mode.flipped()
                } else {
                    prefs.assist_insert_mode
                };
                let mode_text = match effective_mode {
                    crate::settings::AssistInsertMode::Insert => "Inserir (Ctrl: Sobrescrever)",
                    crate::settings::AssistInsertMode::Overwrite => "Sobrescrever (Ctrl: Inserir)",
                };
                ui.painter().text(
                    Pos2::new(hdr_rect.right() - 10.0, hdr_rect.center().y),
                    Align2::RIGHT_CENTER,
                    mode_text,
                    FontId::proportional(10.5),
                    ACCENT.gamma_multiply(0.9),
                );
                ui.painter().hline(
                    hdr_rect.x_range(),
                    hdr_rect.bottom(),
                    Stroke::new(1.0, GLASS_POPUP_SEPARATOR),
                );

                let items: Vec<AssistProposal> = code_assist
                    .popup
                    .as_ref()
                    .map(|p| p.filtered.clone())
                    .unwrap_or_default();

                egui::ScrollArea::vertical()
                    .id_salt(("code-assist-scroll", view_key.pane_id, view_key.doc_id))
                    .max_height(body_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if items.is_empty() {
                            let (empty_rect, _) = ui.allocate_exact_size(
                                Vec2::new(POPUP_WIDTH, ROW_HEIGHT),
                                Sense::hover(),
                            );
                            ui.painter().text(
                                Pos2::new(empty_rect.left() + 12.0, empty_rect.center().y),
                                Align2::LEFT_CENTER,
                                "Nenhuma proposta disponível",
                                FontId::proportional(12.0),
                                MUTED,
                            );
                        } else {
                            for (idx, item) in items.iter().enumerate() {
                                let (row_rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(POPUP_WIDTH, ROW_HEIGHT),
                                    Sense::click(),
                                );
                                let is_selected = idx == selected_index;
                                if is_selected {
                                    ui.painter().rect_filled(
                                        row_rect,
                                        CornerRadius::same(5),
                                        GLASS_POPUP_HIGHLIGHT,
                                    );
                                    ui.painter().rect_filled(
                                        Rect::from_min_max(
                                            Pos2::new(row_rect.left() + 2.0, row_rect.top() + 4.0),
                                            Pos2::new(
                                                row_rect.left() + 4.5,
                                                row_rect.bottom() - 4.0,
                                            ),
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

                                paint_proposal_row(ui, row_rect, item, is_selected, resp.hovered());

                                if resp.is_pointer_button_down_on() {
                                    ui.memory_mut(|mem| {
                                        mem.request_focus(widget_id);
                                        mem.set_focus_lock_filter(
                                            widget_id,
                                            editor_event_filter(true),
                                        );
                                    });
                                }
                                if resp.double_clicked() {
                                    double_clicked_idx = Some(idx);
                                } else if resp.clicked() {
                                    clicked_idx = Some(idx);
                                }
                            }
                        }
                    });

                ui.painter().hline(
                    hdr_rect.x_range(),
                    ui.cursor().top(),
                    Stroke::new(1.0, GLASS_POPUP_SEPARATOR),
                );
                let (ftr_rect, _) =
                    ui.allocate_exact_size(Vec2::new(POPUP_WIDTH, FOOTER_HEIGHT), Sense::hover());
                let confirm_hint = match prefs.assist_confirm_key {
                    crate::settings::AssistConfirmKey::Tab => "Tab confirmar",
                    crate::settings::AssistConfirmKey::Enter => "Enter confirmar",
                    crate::settings::AssistConfirmKey::TabOrEnter => "Tab/Enter confirmar",
                };
                ui.painter().text(
                    Pos2::new(ftr_rect.left() + 10.0, ftr_rect.center().y),
                    Align2::LEFT_CENTER,
                    format!("{items_len} proposta(s) · {confirm_hint} · Esc fechar"),
                    FontId::proportional(10.5),
                    MUTED,
                );
            });
        });

    let popup_rect = popup_resp.response.rect;
    let docs_rect = render_docs_side_panel(
        ui,
        view_key,
        popup_rect,
        screen_rect,
        code_assist
            .popup
            .as_ref()
            .and_then(|p| p.selected_proposal()),
    );

    if let Some(popup) = code_assist.popup.as_mut() {
        popup.popup_rect = Some(popup_rect);
        popup.docs_rect = docs_rect;
        popup.just_opened = false;
    }

    if let Some(idx) = double_clicked_idx {
        code_assist.select_index(idx, lsp);
        let accepted =
            code_assist.accept_selected(doc, engine, lsp, prefs, ctrl_held, Instant::now());
        if accepted && let Some(edited_line) = engine.take_last_edit_line(doc) {
            let ppp = ui.ctx().pixels_per_point();
            let line_index = engine.ensure_doc_index(doc);
            highlight_cache.invalidate_from_line(doc, line_index, edited_line, font_size, ppp);
        }
        let keep_filter = engine.has_linked_edit(view_key);
        ui.memory_mut(|mem| {
            mem.request_focus(widget_id);
            mem.set_focus_lock_filter(widget_id, editor_event_filter(keep_filter));
        });
        ui.ctx().request_repaint();
        return accepted;
    }

    if let Some(idx) = clicked_idx {
        code_assist.select_index(idx, lsp);
        ui.memory_mut(|mem| {
            mem.request_focus(widget_id);
            mem.set_focus_lock_filter(widget_id, editor_event_filter(true));
        });
        ui.ctx().request_repaint();
    }

    false
}

fn paint_proposal_row(
    ui: &egui::Ui,
    row_rect: Rect,
    item: &AssistProposal,
    is_selected: bool,
    is_hovered: bool,
) {
    let icon_rect = Rect::from_center_size(
        Pos2::new(row_rect.left() + 18.0, row_rect.center().y),
        Vec2::splat(14.0),
    );
    let icon_color = proposal_kind_color(item.kind, item.deprecated);
    icons::draw(ui.painter(), icon_rect, item.kind.icon(), icon_color);

    let meta_text = match (&item.return_type, &item.origin_or_desc) {
        (Some(ret), Some(orig)) => format!("{ret} · {orig}"),
        (Some(ret), None) => ret.clone(),
        (None, Some(orig)) => orig.clone(),
        (None, None) => String::new(),
    };

    let right_x = row_rect.right() - 10.0;
    let left_x = icon_rect.right() + 8.0;
    let max_meta_w = (row_rect.width() * 0.42).max(60.0);

    let meta_w = if !meta_text.is_empty() {
        let meta_galley = ui
            .fonts_mut(|f| f.layout_no_wrap(meta_text.clone(), FontId::proportional(11.0), MUTED));
        let w = meta_galley.size().x.min(max_meta_w);
        let clipped_meta = truncate_galley_text(
            ui,
            &meta_text,
            FontId::proportional(11.0),
            MUTED,
            max_meta_w,
        );
        let pos = Pos2::new(
            right_x - clipped_meta.size().x,
            row_rect.center().y - clipped_meta.size().y * 0.5,
        );
        ui.painter().galley(pos, clipped_meta, MUTED);
        w + 10.0
    } else {
        0.0
    };

    let max_label_w = (right_x - meta_w - left_x).max(40.0);
    let label_color = if item.deprecated {
        MUTED
    } else if is_selected || is_hovered {
        TEXT
    } else {
        SECONDARY
    };
    let mut main_text = item.label.clone();
    if let Some(sig) = &item.signature_or_params
        && !main_text.contains('(')
    {
        main_text.push_str(sig);
    }
    let label_galley = truncate_galley_text(
        ui,
        &main_text,
        FontId::monospace(12.5),
        label_color,
        max_label_w,
    );
    let label_y = row_rect.center().y - label_galley.size().y * 0.5;
    let label_w = label_galley.size().x;
    ui.painter()
        .galley(Pos2::new(left_x, label_y), label_galley, label_color);

    if item.deprecated {
        let strike_y = row_rect.center().y;
        ui.painter().line_segment(
            [
                Pos2::new(left_x, strike_y),
                Pos2::new(left_x + label_w, strike_y),
            ],
            Stroke::new(1.0, MUTED),
        );
    }
}

fn render_docs_side_panel(
    ui: &egui::Ui,
    view_key: EditorViewKey,
    popup_rect: Rect,
    screen_rect: Rect,
    selected: Option<&AssistProposal>,
) -> Option<Rect> {
    let proposal = selected?;
    let docs_x = if popup_rect.right() + 6.0 + DOCS_WIDTH <= screen_rect.right() - 6.0 {
        popup_rect.right() + 6.0
    } else if popup_rect.left() - 6.0 - DOCS_WIDTH >= screen_rect.left() + 6.0 {
        popup_rect.left() - 6.0 - DOCS_WIDTH
    } else {
        return None;
    };
    let docs_y = popup_rect.top().clamp(
        screen_rect.top() + 6.0,
        (screen_rect.bottom() - 220.0).max(6.0),
    );

    let area_id = ui.make_persistent_id(("code-assist-docs", view_key.pane_id, view_key.doc_id));
    let docs_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .interactable(true)
        .fixed_pos(Pos2::new(docs_x, docs_y))
        .show(ui.ctx(), |ui| {
            theme::context_menu_frame().show(ui, |ui| {
                ui.set_min_width(DOCS_WIDTH);
                ui.set_max_width(DOCS_WIDTH);
                ui.set_max_height(popup_rect.height().max(180.0));

                ui.horizontal(|ui| {
                    icons::draw_inline(
                        ui,
                        proposal.kind.icon(),
                        14.0,
                        proposal_kind_color(proposal.kind, proposal.deprecated),
                    );
                    ui.label(
                        egui::RichText::new(proposal.kind.badge_label())
                            .size(11.0)
                            .color(MUTED),
                    );
                    if proposal.deprecated {
                        ui.label(
                            egui::RichText::new("· @Deprecated")
                                .size(11.0)
                                .color(WARNING),
                        );
                    }
                });
                ui.add_space(4.0);

                let sig = proposal
                    .full_signature
                    .as_deref()
                    .unwrap_or(&proposal.label);
                ui.label(
                    egui::RichText::new(sig)
                        .font(FontId::monospace(12.0))
                        .color(TEXT),
                );
                if let Some(orig) = &proposal.origin_or_desc {
                    ui.label(egui::RichText::new(orig).size(11.5).color(ACCENT));
                }
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);

                egui::ScrollArea::vertical()
                    .id_salt(("code-assist-docs-scroll", view_key.pane_id, view_key.doc_id))
                    .max_height((popup_rect.height() - 84.0).max(90.0))
                    .show(ui, |ui| {
                        let body = match (&proposal.documentation, proposal.resolved) {
                            (Some(doc), _) => doc.as_str(),
                            (None, false) => "Carregando Javadoc...",
                            (None, true) => "Sem documentação disponível.",
                        };
                        ui.label(egui::RichText::new(body).size(12.0).color(SECONDARY));
                    });
            });
        });

    Some(docs_resp.response.rect)
}

fn proposal_kind_color(kind: ProposalKind, deprecated: bool) -> Color32 {
    if deprecated {
        return MUTED;
    }
    match kind {
        ProposalKind::Method => ACCENT,
        ProposalKind::Field | ProposalKind::Constant => Color32::from_rgb(196, 167, 231),
        ProposalKind::LocalVariable | ProposalKind::Parameter => SUCCESS,
        ProposalKind::Class | ProposalKind::AbstractClass => Color32::from_rgb(137, 180, 250),
        ProposalKind::Interface => Color32::from_rgb(148, 226, 213),
        ProposalKind::Enum => WARNING,
        ProposalKind::Package => SECONDARY,
        ProposalKind::Keyword => Color32::from_rgb(203, 166, 247),
        ProposalKind::PrefixTemplate | ProposalKind::PostfixTemplate => {
            Color32::from_rgb(250, 179, 135)
        }
        ProposalKind::Other => TEXT,
    }
}

fn truncate_galley_text(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<Galley> {
    let full = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), color));
    if full.size().x <= max_width {
        return full;
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + "…";
        let g = ui.fonts_mut(|f| f.layout_no_wrap(candidate, font.clone(), color));
        if g.size().x <= max_width || chars.len() <= 2 {
            return g;
        }
    }
    ui.fonts_mut(|f| f.layout_no_wrap("…".to_owned(), font, color))
}

#[allow(dead_code)]
fn _keep_border_import() {
    let _ = BORDER;
}

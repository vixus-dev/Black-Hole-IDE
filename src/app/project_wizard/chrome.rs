use super::state::{ProjectWizardState, WizardStep};
use crate::app::workspace_ui::helpers::{ide_primary_button, ide_secondary_button};
use crate::icons::{self, Icon};
use crate::projects::{ProjectCreationMode, ProjectKind};
use crate::theme::{ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, TEXT};
use eframe::egui::{self, Align, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};

pub(super) struct FooterOutcome {
    pub(super) cancel: bool,
    pub(super) submit: bool,
    pub(super) next_step: Option<WizardStep>,
}

pub(super) fn update_window_drag_and_snap(
    ctx: &egui::Context,
    wizard: &mut ProjectWizardState,
    screen_rect: Rect,
    default_pos: Pos2,
    default_size: Vec2,
    win_id: egui::Id,
    header_id: egui::Id,
    max_header_id: egui::Id,
) {
    if wizard.maximized {
        if let Some(resp) = ctx.read_response(max_header_id)
            && resp.dragged()
        {
            let pointer_pos = ctx.input(|i| i.pointer.interact_pos());
            let delta = ctx.input(|i| i.pointer.delta());
            if pointer_pos.is_some_and(|p| p.y > screen_rect.top() + 34.0) || delta.y > 4.0 {
                wizard.maximized = false;
                wizard.snap_top_preview = false;
                if let Some(p) = pointer_pos {
                    let normal_w = ctx
                        .memory(|m| m.area_rect(win_id))
                        .map(|r| r.width())
                        .unwrap_or(default_size.x);
                    let new_x = (p.x - normal_w * 0.5).clamp(
                        screen_rect.left(),
                        (screen_rect.right() - normal_w).max(screen_rect.left()),
                    );
                    let new_y = (p.y - 14.0).max(screen_rect.top() + 2.0);
                    wizard.pending_pos = Some(Pos2::new(new_x, new_y));
                }
            }
        }
    } else if let Some(resp) = ctx.read_response(header_id) {
        if resp.dragged() {
            let delta = ctx.input(|i| i.pointer.delta());
            if delta != Vec2::ZERO {
                let cur = ctx
                    .memory(|m| m.area_rect(win_id))
                    .map(|r| r.min)
                    .unwrap_or(default_pos);
                wizard.pending_pos = Some(cur + delta);
            }
            let pointer_pos = ctx.input(|i| i.pointer.interact_pos());
            let current_top = ctx
                .memory(|m| m.area_rect(win_id))
                .map(|r| r.top())
                .unwrap_or(f32::INFINITY);
            wizard.snap_top_preview = pointer_pos.is_some_and(|p| {
                p.y <= screen_rect.top() + 14.0
                    || (current_top <= screen_rect.top() + 2.0
                        && p.y <= screen_rect.top() + 36.0)
            });
        } else {
            if wizard.snap_top_preview
                && (resp.drag_stopped() || !ctx.input(|i| i.pointer.primary_down()))
            {
                wizard.maximized = true;
                if let Some(cur) = ctx.memory(|m| m.area_rect(win_id)).map(|r| r.min) {
                    wizard.pending_pos =
                        Some(Pos2::new(cur.x, cur.y.max(screen_rect.top() + 24.0)));
                }
            }
            wizard.snap_top_preview = false;
        }
    }

    if !wizard.maximized && wizard.snap_top_preview {
        let preview_painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            win_id.with("snap-top-preview"),
        ));
        preview_painter.rect(
            screen_rect.shrink(3.0),
            CornerRadius::same(6),
            ACCENT.gamma_multiply(0.10),
            Stroke::new(1.5, ACCENT.gamma_multiply(0.75)),
            egui::StrokeKind::Inside,
        );
    }
}

pub(super) fn render_top_bar(
    ui: &mut egui::Ui,
    header_rect: Rect,
    header_id: egui::Id,
    max_header_id: egui::Id,
    maximized: bool,
    toggle_maximize: &mut bool,
    close_requested: &mut bool,
) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(header_rect), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let bar_rect = Rect::from_min_size(header_rect.min, Vec2::new(header_rect.width(), 24.0));
        let active_header_id = if maximized { max_header_id } else { header_id };
        let header_resp = ui
            .interact(bar_rect, active_header_id, Sense::click_and_drag())
            .on_hover_cursor(if maximized {
                egui::CursorIcon::Default
            } else {
                egui::CursorIcon::Grab
            });

        let close_rect = Rect::from_min_size(
            Pos2::new(bar_rect.right() - 24.0, bar_rect.center().y - 11.0),
            Vec2::new(24.0, 22.0),
        );
        let close_resp = ui
            .interact(
                close_rect,
                ui.scope_id().with("wizard-header-close"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Fechar");

        if close_resp.clicked() {
            *close_requested = true;
        } else if header_resp.double_clicked() && !close_resp.hovered() {
            *toggle_maximize = true;
        }

        ui.painter().text(
            Pos2::new(bar_rect.left() + 2.0, bar_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Novo projeto",
            FontId::proportional(13.0),
            SECONDARY,
        );

        let hovered = close_resp.hovered();
        let fill = if hovered {
            ERROR.gamma_multiply(0.18)
        } else {
            egui::Color32::TRANSPARENT
        };
        let stroke = if hovered {
            Stroke::new(1.0, ERROR.gamma_multiply(0.75))
        } else {
            Stroke::NONE
        };
        ui.painter().rect(
            close_rect,
            CornerRadius::same(4),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        icons::draw(
            ui.painter(),
            Rect::from_center_size(close_rect.center(), Vec2::splat(11.0)),
            Icon::Close,
            if hovered { TEXT } else { SECONDARY },
        );

        ui.painter().hline(
            header_rect.x_range(),
            header_rect.bottom() - 1.0,
            Stroke::new(1.0, BORDER),
        );
    });
}

/// Botão padronizado com ícone vetorial chevron (`ChevronDown` / `ChevronUp`) e altura fixa.
pub(super) fn draw_chevron_button(
    ui: &mut egui::Ui,
    label_txt: &str,
    expanded: bool,
    active: bool,
    width: f32,
    height: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();

    let fill = if active {
        ACCENT.gamma_multiply(0.14)
    } else if hovered {
        RAISED.gamma_multiply(1.18)
    } else {
        RAISED
    };
    let stroke = if active {
        Stroke::new(1.0, ACCENT)
    } else if hovered {
        Stroke::new(1.0, ACCENT.gamma_multiply(0.55))
    } else {
        Stroke::new(1.0, BORDER)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );

    let text_color = if active { ACCENT } else { TEXT };
    let galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(label_txt.to_owned(), FontId::proportional(12.0), text_color)
    });
    let icon_size = 11.0;
    let gap = 6.0;
    let content_w = galley.size().x + gap + icon_size;
    let start_x = rect.center().x - content_w * 0.5;
    ui.painter().galley(
        Pos2::new(start_x, rect.center().y - galley.size().y * 0.5),
        galley.clone(),
        text_color,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(start_x + galley.size().x + gap + icon_size * 0.5, rect.center().y),
        Vec2::splat(icon_size),
    );
    icons::draw(
        ui.painter(),
        icon_rect,
        if expanded {
            Icon::ChevronUp
        } else {
            Icon::ChevronDown
        },
        text_color,
    );

    resp
}

pub(super) fn render_subheader(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    rect: Rect,
) -> (Option<ProjectKind>, Option<Rect>) {
    let mut next_kind = None;
    let mut presets_btn_rect = None;

    const CONTROL_H: f32 = 28.0;
    const KIND_SWITCH_W: f32 = 132.0;
    const PRESETS_W: f32 = 88.0;
    const ADVANCED_W: f32 = 104.0;
    const RIGHT_GAP: f32 = 8.0;
    const RIGHT_W: f32 = PRESETS_W + RIGHT_GAP + ADVANCED_W;

    let ctrl_top = rect.center().y - CONTROL_H * 0.5;
    let left_rect = Rect::from_min_size(Pos2::new(rect.left(), ctrl_top), Vec2::new(KIND_SWITCH_W, CONTROL_H));
    let right_rect = Rect::from_min_size(
        Pos2::new((rect.right() - RIGHT_W).max(left_rect.right() + 8.0), ctrl_top),
        Vec2::new(RIGHT_W, CONTROL_H),
    );

    // 1. Seletor segmentado [ Java | Maven ] à esquerda (28px exatos)
    ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.spacing_mut().interact_size.y = 24.0;
        egui::Frame::new()
            .fill(EDITOR)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                    let seg_w = ((KIND_SWITCH_W - 6.0) * 0.5).floor();
                    for (kind, label_txt) in
                        [(ProjectKind::Java, "Java"), (ProjectKind::Maven, "Maven")]
                    {
                        let active = wizard.kind == kind;
                        let (seg_rect, seg_resp) =
                            ui.allocate_exact_size(Vec2::new(seg_w, 24.0), Sense::click());
                        let seg_resp = seg_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let fill = if active {
                            ACCENT
                        } else if seg_resp.hovered() {
                            RAISED
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        ui.painter()
                            .rect_filled(seg_rect, CornerRadius::same(4), fill);
                        ui.painter().text(
                            seg_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            label_txt,
                            FontId::proportional(12.0),
                            if active { CANVAS } else { SECONDARY },
                        );
                        if seg_resp.clicked() {
                            next_kind = Some(kind);
                        }
                    }
                });
            });
    });

    // 2. Stepper embutido no vão central quando Avançado está ativo (sem deslocar a janela)
    if wizard.mode == ProjectCreationMode::Advanced {
        let middle_left = left_rect.right() + 10.0;
        let middle_right = right_rect.left() - 10.0;
        let middle_w = (middle_right - middle_left).max(0.0);
        if middle_w >= 110.0 {
            let middle_rect = Rect::from_min_size(
                Pos2::new(middle_left, ctrl_top),
                Vec2::new(middle_w, CONTROL_H),
            );
            let compact = rect.width() < 760.0 || middle_w < 330.0;
            render_inline_stepper(ui, wizard, middle_rect, compact);
        }
    }

    // 3. Presets + toggle Avançado à direita (ambos 28px exatos)
    ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(RIGHT_GAP, 0.0);
            let presets_active =
                wizard.presets_popover_open || wizard.selected_preset_id.is_some();
            let presets_resp = draw_chevron_button(
                ui,
                "Presets",
                wizard.presets_popover_open,
                presets_active,
                PRESETS_W,
                CONTROL_H,
            );
            presets_btn_rect = Some(presets_resp.rect);
            if presets_resp.clicked() {
                wizard.presets_popover_open = !wizard.presets_popover_open;
                if wizard.presets_popover_open {
                    wizard.presets_popover_just_opened = true;
                } else {
                    wizard.preset_editor_mode = super::state::PresetEditorMode::None;
                }
            }

            let is_advanced = wizard.mode == ProjectCreationMode::Advanced;
            if draw_advanced_toggle(ui, is_advanced) {
                let next_mode = if is_advanced {
                    ProjectCreationMode::Simple
                } else {
                    ProjectCreationMode::Advanced
                };
                wizard.set_mode(next_mode);
            }
        });
    });

    (next_kind, presets_btn_rect)
}

fn draw_advanced_toggle(ui: &mut egui::Ui, is_advanced: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(104.0, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    let pill_fill = if is_advanced {
        ACCENT.gamma_multiply(0.14)
    } else {
        RAISED
    };
    let pill_stroke = if is_advanced { ACCENT } else { BORDER };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        pill_fill,
        Stroke::new(1.0, pill_stroke),
        egui::StrokeKind::Inside,
    );

    let track_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Vec2::new(28.0, 16.0),
    );
    ui.painter().rect(
        track_rect,
        CornerRadius::same(8),
        if is_advanced { ACCENT } else { EDITOR },
        Stroke::new(1.0, if is_advanced { ACCENT } else { BORDER }),
        egui::StrokeKind::Inside,
    );
    let knob_x = if is_advanced {
        track_rect.right() - 7.0
    } else {
        track_rect.left() + 7.0
    };
    ui.painter().circle_filled(
        Pos2::new(knob_x, track_rect.center().y),
        5.0,
        if is_advanced { CANVAS } else { SECONDARY },
    );

    ui.painter().text(
        Pos2::new(track_rect.right() + 7.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "Avançado",
        FontId::proportional(12.0),
        if is_advanced { TEXT } else { SECONDARY },
    );

    resp.clicked()
}

fn render_inline_stepper(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    rect: Rect,
    compact: bool,
) {
    let sep_w = 14.0;
    let gap = 4.0;
    let pill_specs: Vec<(WizardStep, String, String, f32)> = WizardStep::ALL
        .iter()
        .copied()
        .map(|step| {
            let num = step.number();
            let full_label = format!("{num}. {}", step.label(wizard.kind));
            if compact {
                (step, num.to_string(), full_label, 28.0)
            } else {
                let text_w = ui.fonts_mut(|f| {
                    f.layout_no_wrap(full_label.clone(), FontId::proportional(11.5), TEXT)
                        .size()
                        .x
                });
                let pill_w = (text_w + 20.0).max(74.0);
                (step, full_label.clone(), full_label, pill_w)
            }
        })
        .collect();

    let total_w: f32 = pill_specs.iter().map(|(_, _, _, w)| *w).sum::<f32>()
        + (pill_specs.len().saturating_sub(1) as f32) * (sep_w + gap * 2.0);
    let start_x = (rect.center().x - total_w * 0.5).max(rect.left());
    let content_rect = Rect::from_min_size(
        Pos2::new(start_x, rect.top()),
        Vec2::new(total_w.min(rect.width()), rect.height()),
    );

    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);
            for (idx, (step, display_txt, tooltip_txt, pill_w)) in pill_specs.into_iter().enumerate()
            {
                if idx > 0 {
                    let (chev_rect, _) =
                        ui.allocate_exact_size(Vec2::new(sep_w, rect.height()), Sense::hover());
                    icons::draw(
                        ui.painter(),
                        Rect::from_center_size(chev_rect.center(), Vec2::splat(10.0)),
                        Icon::ChevronRight,
                        MUTED,
                    );
                }

                let active = wizard.step == step;
                let completed = step.number() < wizard.step.number();
                let (pill_rect, mut resp) =
                    ui.allocate_exact_size(Vec2::new(pill_w, rect.height()), Sense::click());
                resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if compact {
                    resp = resp.on_hover_text(tooltip_txt);
                }

                let fill = if active {
                    ACCENT.gamma_multiply(0.14)
                } else if resp.hovered() {
                    RAISED
                } else {
                    EDITOR
                };
                let stroke = if active {
                    Stroke::new(1.0, ACCENT)
                } else if resp.hovered() {
                    Stroke::new(1.0, ACCENT.gamma_multiply(0.5))
                } else {
                    Stroke::new(1.0, BORDER)
                };
                let text_color = if active {
                    ACCENT
                } else if completed || resp.hovered() {
                    TEXT
                } else {
                    SECONDARY
                };
                ui.painter().rect(
                    pill_rect,
                    CornerRadius::same(6),
                    fill,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    pill_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    display_txt,
                    FontId::proportional(11.5),
                    text_color,
                );
                if resp.clicked() {
                    wizard.step = step;
                }
            }
        });
    });
}

pub(super) fn render_footer(
    ui: &mut egui::Ui,
    wizard: &ProjectWizardState,
    footer_rect: Rect,
    can_create: bool,
) -> FooterOutcome {
    let mut outcome = FooterOutcome {
        cancel: false,
        submit: false,
        next_step: None,
    };

    ui.painter().hline(
        footer_rect.x_range(),
        footer_rect.top() + 1.0,
        Stroke::new(1.0, BORDER),
    );
    let footer_inner = Rect::from_min_max(
        Pos2::new(footer_rect.left(), footer_rect.top() + 8.0),
        footer_rect.max,
    );

    ui.scope_builder(egui::UiBuilder::new().max_rect(footer_inner), |ui| {
        ui.horizontal_centered(|ui| {
            if ide_secondary_button(ui, "Cancelar", Vec2::new(96.0, 30.0))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                outcome.cancel = true;
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if wizard.mode == ProjectCreationMode::Simple {
                    if ide_primary_button(ui, "Criar projeto", can_create, Vec2::new(132.0, 30.0))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        outcome.submit = true;
                    }
                    return;
                }

                match wizard.step {
                    WizardStep::Start => {
                        if ide_primary_button(ui, "Continuar", true, Vec2::new(112.0, 30.0))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            outcome.next_step = Some(WizardStep::Organization);
                        }
                        if ui
                            .add_enabled(
                                can_create,
                                egui::Button::new(
                                    RichText::new("Finalizar")
                                        .size(12.0)
                                        .color(if can_create { TEXT } else { MUTED }),
                                )
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(96.0, 30.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            outcome.submit = true;
                        }
                    }
                    WizardStep::Organization => {
                        if ide_primary_button(ui, "Continuar", true, Vec2::new(112.0, 30.0))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            outcome.next_step = Some(WizardStep::Modules);
                        }
                        if ui
                            .add_enabled(
                                can_create,
                                egui::Button::new(
                                    RichText::new("Finalizar")
                                        .size(12.0)
                                        .color(if can_create { TEXT } else { MUTED }),
                                )
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(96.0, 30.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            outcome.submit = true;
                        }
                        if ide_secondary_button(ui, "Voltar", Vec2::new(88.0, 30.0))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            outcome.next_step = Some(WizardStep::Start);
                        }
                    }
                    WizardStep::Modules => {
                        if ide_primary_button(
                            ui,
                            "Criar projeto",
                            can_create,
                            Vec2::new(132.0, 30.0),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                        {
                            outcome.submit = true;
                        }
                        if ide_secondary_button(ui, "Voltar", Vec2::new(88.0, 30.0))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            outcome.next_step = Some(WizardStep::Organization);
                        }
                    }
                }
            });
        });
    });

    outcome
}

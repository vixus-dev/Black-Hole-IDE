use super::state::{ProjectWizardState, WizardStep};
use crate::app::workspace_ui::helpers::{ide_primary_button, ide_secondary_button};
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
        ui.painter().text(
            close_rect.center(),
            egui::Align2::CENTER_CENTER,
            "×",
            FontId::proportional(15.0),
            if hovered { TEXT } else { SECONDARY },
        );

        ui.painter().hline(
            header_rect.x_range(),
            header_rect.bottom() - 1.0,
            Stroke::new(1.0, BORDER),
        );
    });
}

pub(super) fn render_subheader(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    rect: Rect,
) -> (Option<ProjectKind>, Option<Rect>) {
    let mut next_kind = None;
    let mut presets_btn_rect = None;

    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.horizontal_centered(|ui| {
            // Seletor segmentado [ Java | Maven ] à esquerda
            egui::Frame::new()
                .fill(EDITOR)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (kind, label_txt) in
                        [(ProjectKind::Java, "Java"), (ProjectKind::Maven, "Maven")]
                    {
                        let active = wizard.kind == kind;
                        let btn = egui::Button::new(
                            RichText::new(label_txt)
                                .size(12.0)
                                .strong()
                                .color(if active { CANVAS } else { SECONDARY }),
                        )
                        .fill(if active {
                            ACCENT
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(4))
                        .min_size(Vec2::new(62.0, 24.0));
                        if ui
                            .add(btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            next_kind = Some(kind);
                        }
                    }
                });

            // À direita: Presets ▾ + toggle switch Avançado
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;

                let is_advanced = wizard.mode == ProjectCreationMode::Advanced;
                if draw_advanced_toggle(ui, is_advanced) {
                    let next_mode = if is_advanced {
                        ProjectCreationMode::Simple
                    } else {
                        ProjectCreationMode::Advanced
                    };
                    wizard.set_mode(next_mode);
                }

                let presets_label = if wizard.presets_popover_open {
                    "Presets ▴"
                } else {
                    "Presets ▾"
                };
                let presets_active =
                    wizard.presets_popover_open || wizard.selected_preset_id.is_some();
                let presets_resp = ui
                    .add(
                        egui::Button::new(
                            RichText::new(presets_label)
                                .size(12.0)
                                .color(if presets_active { ACCENT } else { TEXT }),
                        )
                        .fill(if presets_active {
                            ACCENT.gamma_multiply(0.12)
                        } else {
                            RAISED
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if presets_active { ACCENT } else { BORDER },
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(Vec2::new(90.0, 28.0)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                presets_btn_rect = Some(presets_resp.rect);
                if presets_resp.clicked() {
                    wizard.presets_popover_open = !wizard.presets_popover_open;
                    if wizard.presets_popover_open {
                        wizard.presets_popover_just_opened = true;
                    } else {
                        wizard.preset_editor_mode = super::state::PresetEditorMode::None;
                    }
                }
            });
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

pub(super) fn render_stepper(ui: &mut egui::Ui, wizard: &mut ProjectWizardState, rect: Rect) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (idx, step) in WizardStep::ALL.iter().copied().enumerate() {
                if idx > 0 {
                    ui.label(RichText::new("›").size(13.0).color(MUTED));
                }
                let active = wizard.step == step;
                let completed = step.number() < wizard.step.number();
                let badge_num = step.number();
                let label_txt = format!("{badge_num}. {}", step.label(wizard.kind));
                let text_color = if active {
                    ACCENT
                } else if completed {
                    TEXT
                } else {
                    SECONDARY
                };
                let fill = if active {
                    ACCENT.gamma_multiply(0.12)
                } else {
                    EDITOR
                };
                let stroke = if active {
                    Stroke::new(1.0, ACCENT)
                } else {
                    Stroke::new(1.0, BORDER)
                };
                let btn = egui::Button::new(
                    RichText::new(label_txt)
                        .size(12.0)
                        .strong()
                        .color(text_color),
                )
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(6))
                .min_size(Vec2::new(108.0, 28.0));
                if ui
                    .add(btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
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

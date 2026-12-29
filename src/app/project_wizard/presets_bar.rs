use super::common_step::text_edit_30;
use super::state::{PresetEditorMode, ProjectWizardState};
use crate::app::workspace_ui::helpers::{ide_primary_button, ide_secondary_button};
use crate::icons::{self, Icon};
use crate::projects::{ProjectKind, ProjectPreset};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT,
};
use eframe::egui::{self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};

pub(super) enum PresetsBarAction {
    Select(Option<String>),
    ConfirmSaveNew,
    ConfirmEditSelected,
    DuplicateSelected,
    DeleteSelected,
    ExportSelected,
    ImportFile,
}

pub(super) fn render_presets_popover(
    ctx: &egui::Context,
    wizard: &mut ProjectWizardState,
    anchor_rect: Rect,
    screen_rect: Rect,
) -> Vec<PresetsBarAction> {
    if !wizard.presets_popover_open {
        wizard.presets_popover_just_opened = false;
        return Vec::new();
    }

    let mut actions = Vec::new();
    let pop_w = 324.0_f32.min((screen_rect.width() - 24.0).max(240.0));
    let pop_x = (anchor_rect.right() - pop_w)
        .max(screen_rect.left() + 12.0)
        .min((screen_rect.right() - pop_w - 12.0).max(screen_rect.left() + 12.0));
    let pop_y = (anchor_rect.bottom() + 4.0)
        .min((screen_rect.bottom() - 220.0).max(screen_rect.top() + 12.0));

    let frame = egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 20,
            spread: 1,
            color: egui::Color32::from_black_alpha(150),
        });

    let area_resp = egui::Area::new(egui::Id::unique("project-wizard-presets-popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(pop_x, pop_y))
        .constrain_to(screen_rect)
        .show(ctx, |ui| {
            frame.show(ui, |ui| {
                let inner_w = (pop_w - 20.0).max(200.0);
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Presets salvos").size(12.0).strong().color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (close_rect, close_resp) =
                            ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::click());
                        let close_resp = close_resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Fechar");
                        if close_resp.hovered() {
                            ui.painter().rect_filled(
                                close_rect,
                                CornerRadius::same(4),
                                ERROR.gamma_multiply(0.16),
                            );
                        }
                        icons::draw(
                            ui.painter(),
                            Rect::from_center_size(close_rect.center(), Vec2::splat(10.0)),
                            Icon::Close,
                            if close_resp.hovered() { TEXT } else { MUTED },
                        );
                        if close_resp.clicked() {
                            wizard.presets_popover_open = false;
                            wizard.preset_editor_mode = PresetEditorMode::None;
                        }
                    });
                });

                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(4))
                    .show(ui, |ui| {
                        ui.set_width((inner_w - 8.0).max(180.0));
                        egui::ScrollArea::vertical()
                            .id_salt("project-wizard-presets-list")
                            .max_height(156.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let row_w = (inner_w - 16.0).max(160.0);
                                if draw_preset_choice_row(
                                    ui,
                                    "Personalizado (nenhum)",
                                    None,
                                    wizard.selected_preset_id.is_none(),
                                    row_w,
                                ) {
                                    actions.push(PresetsBarAction::Select(None));
                                }
                                for preset in &wizard.presets {
                                    let is_selected = wizard
                                        .selected_preset_id
                                        .as_deref()
                                        .is_some_and(|id| id.eq_ignore_ascii_case(&preset.id));
                                    let tag = match (preset.is_builtin, preset.kind) {
                                        (true, _) => Some("Nativo"),
                                        (false, ProjectKind::Java) => Some("Java"),
                                        (false, ProjectKind::Maven) => Some("Maven"),
                                    };
                                    if draw_preset_choice_row(
                                        ui,
                                        &preset.name,
                                        tag,
                                        is_selected,
                                        row_w,
                                    ) {
                                        actions.push(PresetsBarAction::Select(Some(
                                            preset.id.clone(),
                                        )));
                                    }
                                }
                            });
                    });

                ui.separator();

                if wizard.preset_editor_mode != PresetEditorMode::None {
                    let is_edit = wizard.preset_editor_mode == PresetEditorMode::EditSelected;
                    let prompt = if is_edit {
                        "Editar nome do preset:"
                    } else {
                        "Nome do novo preset:"
                    };
                    let confirm_label = if is_edit { "Atualizar" } else { "Salvar" };
                    let can_confirm = !wizard.preset_name_input.trim().is_empty();

                    ui.label(RichText::new(prompt).size(11.5).color(SECONDARY));
                    text_edit_30(
                        ui,
                        &mut wizard.preset_name_input,
                        "Ex.: Faculdade",
                        inner_w,
                    );
                    ui.horizontal(|ui| {
                        let btn_w = ((inner_w - 6.0) * 0.5).floor();
                        if ide_primary_button(
                            ui,
                            confirm_label,
                            can_confirm,
                            Vec2::new(btn_w, 28.0),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                        {
                            actions.push(if is_edit {
                                PresetsBarAction::ConfirmEditSelected
                            } else {
                                PresetsBarAction::ConfirmSaveNew
                            });
                        }
                        if ide_secondary_button(ui, "Cancelar", Vec2::new(btn_w, 28.0))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            wizard.preset_editor_mode = PresetEditorMode::None;
                        }
                    });
                } else {
                    if ide_secondary_button(ui, "Salvar preset atual…", Vec2::new(inner_w, 28.0))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        wizard.preset_editor_mode = PresetEditorMode::SaveNew;
                        if wizard.preset_name_input.trim().is_empty() {
                            wizard.preset_name_input = if wizard.project_name.trim().is_empty() {
                                "Meu Preset".to_owned()
                            } else {
                                wizard.project_name.trim().to_owned()
                            };
                        }
                        wizard.preset_status = None;
                    }

                    let selected_preset: Option<ProjectPreset> = wizard.selected_preset().cloned();
                    if let Some(preset) = selected_preset.as_ref() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if !preset.is_builtin
                                && ide_secondary_button(ui, "Editar", Vec2::new(56.0, 26.0))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                            {
                                wizard.preset_editor_mode = PresetEditorMode::EditSelected;
                                wizard.preset_name_input = preset.name.clone();
                                wizard.preset_status = None;
                            }
                            if ide_secondary_button(ui, "Duplicar", Vec2::new(68.0, 26.0))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                actions.push(PresetsBarAction::DuplicateSelected);
                            }
                            if !preset.is_builtin
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Excluir").size(11.5).color(ERROR),
                                        )
                                        .fill(CANVAS)
                                        .stroke(Stroke::new(1.0, ERROR.gamma_multiply(0.55)))
                                        .corner_radius(CornerRadius::same(6))
                                        .min_size(Vec2::new(58.0, 26.0)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                            {
                                actions.push(PresetsBarAction::DeleteSelected);
                            }
                            if ide_secondary_button(ui, "Exportar…", Vec2::new(76.0, 26.0))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                actions.push(PresetsBarAction::ExportSelected);
                            }
                        });
                    }

                    if ide_secondary_button(ui, "Importar…", Vec2::new(inner_w, 28.0))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        actions.push(PresetsBarAction::ImportFile);
                    }
                }

                if let Some((status_msg, is_err)) = &wizard.preset_status {
                    ui.add(
                        egui::Label::new(
                            RichText::new(status_msg).size(11.0).color(if *is_err {
                                ERROR
                            } else {
                                SUCCESS
                            }),
                        )
                        .wrap(),
                    );
                }
            });
        });

    let close_on_escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let clicked_outside = !wizard.presets_popover_just_opened
        && ctx.input(|i| i.pointer.primary_pressed())
        && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|pos| {
            !area_resp.response.rect.contains(pos) && !anchor_rect.contains(pos)
        });
    if close_on_escape || clicked_outside {
        wizard.presets_popover_open = false;
        wizard.preset_editor_mode = PresetEditorMode::None;
    }
    wizard.presets_popover_just_opened = false;

    actions
}

fn draw_preset_choice_row(
    ui: &mut egui::Ui,
    name: &str,
    tag: Option<&str>,
    selected: bool,
    width: f32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 26.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if selected {
        ACCENT.gamma_multiply(0.16)
    } else if resp.hovered() {
        RAISED
    } else {
        EDITOR
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(5), fill);

    let inner = rect.shrink2(Vec2::new(8.0, 2.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if selected {
                icons::draw_inline(ui, Icon::Check, 11.0, ACCENT);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(name)
                        .size(11.5)
                        .color(if selected { ACCENT } else { TEXT }),
                )
                .truncate(),
            );
            if let Some(tag_txt) = tag {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(tag_txt).size(10.5).color(MUTED));
                });
            }
        });
    });

    resp.clicked()
}

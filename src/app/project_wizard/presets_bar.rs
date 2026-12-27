use super::state::{PresetEditorMode, ProjectWizardState};
use crate::app::workspace_ui::helpers::{ide_primary_button, ide_secondary_button};
use crate::projects::ProjectPreset;
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, TEXT,
};
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke, TextEdit, Vec2};

pub(super) enum PresetsBarAction {
    Select(Option<String>),
    ConfirmSaveNew,
    ConfirmEditSelected,
    DuplicateSelected,
    DeleteSelected,
    ExportSelected,
    ImportFile,
}

pub(super) fn presets_bar_height(wizard: &ProjectWizardState) -> f32 {
    if wizard.preset_editor_mode == PresetEditorMode::None {
        36.0
    } else {
        70.0
    }
}

pub(super) fn render_presets_bar(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    rect: egui::Rect,
) -> Vec<PresetsBarAction> {
    let mut actions = Vec::new();

    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::Frame::new()
            .fill(EDITOR)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.set_width((rect.width() - 16.0).max(200.0));
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);

                let selected_preset: Option<ProjectPreset> = wizard.selected_preset().cloned();
                let selected_label = selected_preset
                    .as_ref()
                    .map(|p| {
                        if p.is_builtin {
                            format!("{} [Nativo]", p.name)
                        } else {
                            p.name.clone()
                        }
                    })
                    .unwrap_or_else(|| "Personalizado".to_owned());

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Preset:").size(11.5).color(MUTED));

                    egui::ComboBox::from_id_salt("project-wizard-preset-combo")
                        .width(176.0)
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    wizard.selected_preset_id.is_none(),
                                    "Personalizado (nenhum)",
                                )
                                .clicked()
                            {
                                actions.push(PresetsBarAction::Select(None));
                            }
                            for preset in &wizard.presets {
                                let is_selected = wizard
                                    .selected_preset_id
                                    .as_deref()
                                    .is_some_and(|id| id.eq_ignore_ascii_case(&preset.id));
                                let label_txt = if preset.is_builtin {
                                    format!("{} [Nativo]", preset.name)
                                } else {
                                    preset.name.clone()
                                };
                                let color = if is_selected {
                                    ACCENT
                                } else if preset.is_builtin {
                                    SECONDARY
                                } else {
                                    TEXT
                                };
                                if ui
                                    .selectable_label(
                                        is_selected,
                                        RichText::new(label_txt).size(11.5).color(color),
                                    )
                                    .clicked()
                                {
                                    actions.push(PresetsBarAction::Select(Some(preset.id.clone())));
                                }
                            }
                        });

                    if ide_secondary_button(ui, "Salvar…", Vec2::new(62.0, 24.0))
                        .on_hover_text("Salvar configuração atual como um novo Preset global")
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

                    if let Some(preset) = selected_preset.as_ref() {
                        if !preset.is_builtin
                            && ide_secondary_button(ui, "Editar", Vec2::new(52.0, 24.0))
                                .on_hover_text(
                                    "Editar nome e atualizar preset com os campos atuais",
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            wizard.preset_editor_mode = PresetEditorMode::EditSelected;
                            wizard.preset_name_input = preset.name.clone();
                            wizard.preset_status = None;
                        }

                        if ide_secondary_button(ui, "Duplicar", Vec2::new(66.0, 24.0))
                            .on_hover_text("Duplicar preset selecionado")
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
                                    .corner_radius(5)
                                    .min_size(Vec2::new(56.0, 24.0)),
                                )
                                .on_hover_text("Excluir preset de usuário")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            actions.push(PresetsBarAction::DeleteSelected);
                        }

                        if ide_secondary_button(ui, "Exportar…", Vec2::new(72.0, 24.0))
                            .on_hover_text("Exportar preset selecionado para arquivo .bhpreset")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            actions.push(PresetsBarAction::ExportSelected);
                        }
                    }

                    if ide_secondary_button(ui, "Importar…", Vec2::new(72.0, 24.0))
                        .on_hover_text("Importar arquivo .bhpreset")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        actions.push(PresetsBarAction::ImportFile);
                    }

                    if let Some((status_msg, is_err)) = &wizard.preset_status {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(status_msg).size(11.0).color(if *is_err {
                                        ERROR
                                    } else {
                                        SUCCESS
                                    }),
                                )
                                .truncate(),
                            )
                            .on_hover_text(status_msg);
                        });
                    }
                });

                if wizard.preset_editor_mode != PresetEditorMode::None {
                    let is_edit = wizard.preset_editor_mode == PresetEditorMode::EditSelected;
                    let prompt = if is_edit {
                        "Atualizar preset:"
                    } else {
                        "Novo preset:"
                    };
                    let confirm_label = if is_edit { "Atualizar" } else { "Salvar" };
                    let can_confirm = !wizard.preset_name_input.trim().is_empty();

                    ui.horizontal(|ui| {
                        ui.label(RichText::new(prompt).size(11.5).color(SECONDARY));
                        let input_w = (ui.available_width() - 178.0).max(120.0);
                        ui.add(
                            TextEdit::singleline(&mut wizard.preset_name_input)
                                .hint_text("Ex.: Faculdade")
                                .desired_width(input_w),
                        );
                        if ide_primary_button(ui, confirm_label, can_confirm, Vec2::new(76.0, 24.0))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            actions.push(if is_edit {
                                PresetsBarAction::ConfirmEditSelected
                            } else {
                                PresetsBarAction::ConfirmSaveNew
                            });
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Cancelar").size(11.5).color(SECONDARY),
                                )
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(5)
                                .min_size(Vec2::new(72.0, 24.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            wizard.preset_editor_mode = PresetEditorMode::None;
                        }
                    });
                }
            });
    });

    actions
}

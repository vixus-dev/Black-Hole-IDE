use super::super::BlackHoleApp;
use super::edit_ui::EditAction;
use super::helpers::{color32_to_rgba, ide_primary_button, ide_secondary_button, rgba_to_color32};
use crate::documents::same_file_path;
use crate::icons::{self, Icon};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, TEXT, WARNING, label,
};
use crate::workspace::{self, CLUSTER_COLOR_PRESETS};
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke, TextEdit, Vec2};
use std::path::PathBuf;

impl BlackHoleApp {
    pub(super) fn edit_cluster_draft_ui(
        &mut self,
        ui: &mut egui::Ui,
        left_w: f32,
        left_frame_inner_w: f32,
        active_project_choices: &[(PathBuf, String)],
        actions: &mut Vec<EditAction>,
    ) {
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, 28.),
            Layout::left_to_right(Align::Center),
            |ui| {
                icons::draw_inline(ui, Icon::Cluster, 14., ACCENT);
                let header = if self
                    .workspace
                    .edit_modal
                    .cluster_draft
                    .editing_cluster_id
                    .is_some()
                {
                    "Editar cluster"
                } else {
                    "Novo cluster"
                };
                label(ui, header, MUTED, 12.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ide_secondary_button(ui, "Voltar", Vec2::new(66., 26.)).clicked() {
                        actions.push(EditAction::CancelClusterDraft);
                    }
                });
            },
        );
        ui.add_space(4.);

        let draft_h = (ui.available_height() - 4.).max(180.);
        egui::Frame::new()
            .fill(EDITOR)
            .stroke(Stroke::new(1., ACCENT.gamma_multiply(0.6)))
            .corner_radius(7)
            .inner_margin(egui::Margin::same(9))
            .show(ui, |ui| {
                ui.set_max_width(left_frame_inner_w);
                egui::ScrollArea::vertical()
                    .id_salt("edit-ws-cluster-draft-scroll")
                    .max_height(draft_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let draft_inner_w = (left_frame_inner_w - 14.).max(180.);
                        ui.set_max_width(draft_inner_w);

                        label(ui, "Nome do cluster", MUTED, 12.0);
                        ui.add_space(4.);
                        ui.add(
                            TextEdit::singleline(
                                &mut self.workspace.edit_modal.cluster_draft.name_input,
                            )
                            .hint_text("Ex.: Microserviços, Core")
                            .desired_width((draft_inner_w - 8.).max(140.)),
                        );

                        ui.add_space(8.);
                        label(ui, "Escopo do cluster", MUTED, 12.0);
                        ui.add_space(4.);
                        ui.horizontal(|ui| {
                            let is_local = self.workspace.edit_modal.cluster_draft.is_local;
                            let global_btn = egui::Button::new(
                                RichText::new("Global")
                                    .size(12.0)
                                    .strong()
                                    .color(if !is_local { CANVAS } else { TEXT }),
                            )
                            .fill(if !is_local { ACCENT } else { RAISED })
                            .stroke(Stroke::new(1.0, if !is_local { ACCENT } else { BORDER }))
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(78., 26.));
                            if ui
                                .add(global_btn)
                                .on_hover_text("Disponível para importação em qualquer workspace")
                                .clicked()
                            {
                                self.workspace.edit_modal.cluster_draft.is_local = false;
                            }

                            let local_btn = egui::Button::new(
                                RichText::new("Local")
                                    .size(12.0)
                                    .strong()
                                    .color(if is_local { CANVAS } else { TEXT }),
                            )
                            .fill(if is_local { WARNING } else { RAISED })
                            .stroke(Stroke::new(1.0, if is_local { WARNING } else { BORDER }))
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(78., 26.));
                            if ui
                                .add(local_btn)
                                .on_hover_text(
                                    "Exclusivo deste workspace (não pode ser importado em outros workspaces nem exportado)",
                                )
                                .clicked()
                            {
                                self.workspace.edit_modal.cluster_draft.is_local = true;
                            }
                        });
                        ui.add_space(4.);
                        let scope_hint = if self.workspace.edit_modal.cluster_draft.is_local {
                            "Cluster local: existe apenas neste workspace e não pode ser exportado"
                        } else {
                            "Cluster global: pode ser importado em outros workspaces"
                        };
                        ui.label(RichText::new(scope_hint).size(12.0).color(MUTED));

                        ui.add_space(8.);
                        label(ui, "Paletas prontas", MUTED, 12.0);
                        ui.add_space(4.);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            for preset in CLUSTER_COLOR_PRESETS {
                                let selected = self
                                    .workspace
                                    .edit_modal
                                    .cluster_draft
                                    .preset_id
                                    .as_deref()
                                    == Some(preset.id);
                                let bg = rgba_to_color32(preset.bg_color);
                                let accent = rgba_to_color32(preset.accent_color);
                                let btn = egui::Button::new(
                                    RichText::new(preset.name).size(12.).color(if selected {
                                        TEXT
                                    } else {
                                        accent
                                    }),
                                )
                                .fill(bg)
                                .stroke(Stroke::new(if selected { 1.8 } else { 1.0 }, accent))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(0., 26.));
                                if ui.add(btn).clicked() {
                                    actions.push(EditAction::ApplyPreset(preset.id));
                                }
                            }
                        });

                        ui.add_space(8.);
                        label(ui, "Cores personalizadas", MUTED, 12.0);
                        ui.add_space(4.);
                        ui.label(
                            RichText::new(
                                "A cor de destaque define a borda do cluster expandido, o ícone do cluster e o cubo dos projetos internos",
                            )
                            .size(12.)
                            .color(SECONDARY),
                        );
                        ui.add_space(4.);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Cor de fundo:").size(12.0).color(SECONDARY),
                            );
                            let mut bg_c =
                                rgba_to_color32(self.workspace.edit_modal.cluster_draft.bg_color);
                            if ui.color_edit_button_srgba(&mut bg_c).changed() {
                                self.workspace.edit_modal.cluster_draft.bg_color =
                                    color32_to_rgba(bg_c);
                                self.workspace.edit_modal.cluster_draft.preset_id = None;
                            }
                            ui.add_space(8.);
                            ui.label(
                                RichText::new("Cor de destaque:")
                                    .size(12.0)
                                    .color(SECONDARY),
                            );
                            let mut acc_c = rgba_to_color32(
                                self.workspace.edit_modal.cluster_draft.accent_color,
                            );
                            if ui.color_edit_button_srgba(&mut acc_c).changed() {
                                self.workspace.edit_modal.cluster_draft.accent_color =
                                    color32_to_rgba(acc_c);
                                self.workspace.edit_modal.cluster_draft.preset_id = None;
                            }
                        });

                        // Pré-visualização com os projetos realmente marcados
                        ui.add_space(8.);
                        label(ui, "Pré-visualização", MUTED, 12.0);
                        ui.add_space(4.);
                        let preview_bg =
                            rgba_to_color32(self.workspace.edit_modal.cluster_draft.bg_color);
                        let preview_acc =
                            rgba_to_color32(self.workspace.edit_modal.cluster_draft.accent_color);
                        let marked_preview_names: Vec<String> = self
                            .workspace
                            .edit_modal
                            .cluster_draft
                            .selected_project_paths
                            .iter()
                            .map(|path| {
                                active_project_choices
                                    .iter()
                                    .find(|(p, _)| same_file_path(p, path))
                                    .map(|(_, name)| name.clone())
                                    .unwrap_or_else(|| {
                                        path.file_name()
                                            .unwrap_or(path.as_os_str())
                                            .to_string_lossy()
                                            .into_owned()
                                    })
                            })
                            .collect();
                        egui::Frame::new()
                            .fill(preview_bg)
                            .stroke(Stroke::new(1.2, preview_acc))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_max_width((draft_inner_w - 20.).max(140.));
                                ui.horizontal(|ui| {
                                    icons::draw_inline(ui, Icon::Cluster, 14., preview_acc);
                                    let preview_name = self
                                        .workspace
                                        .edit_modal
                                        .cluster_draft
                                        .name_input
                                        .trim();
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(if preview_name.is_empty() {
                                                "Prévia do cluster"
                                            } else {
                                                preview_name
                                            })
                                            .size(12.)
                                            .strong()
                                            .color(TEXT),
                                        )
                                        .truncate(),
                                    );
                                });
                                ui.add_space(4.);
                                if marked_preview_names.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.add_space(16.);
                                        ui.label(
                                            RichText::new("Nenhum projeto selecionado")
                                                .size(12.)
                                                .color(MUTED),
                                        );
                                    });
                                } else {
                                    egui::ScrollArea::vertical()
                                        .id_salt("edit-ws-cluster-preview-scroll")
                                        .max_height(88.)
                                        .show(ui, |ui| {
                                            for proj_name in &marked_preview_names {
                                                ui.horizontal(|ui| {
                                                    ui.add_space(16.);
                                                    icons::draw_inline(
                                                        ui,
                                                        Icon::Project,
                                                        13.,
                                                        preview_acc,
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(proj_name)
                                                                .size(12.0)
                                                                .color(TEXT),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(proj_name);
                                                });
                                            }
                                        });
                                }
                            });

                        ui.add_space(8.);
                        label(ui, "Projetos neste cluster", MUTED, 12.0);
                        ui.add_space(4.);
                        let editing_cid = self
                            .workspace
                            .edit_modal
                            .cluster_draft
                            .editing_cluster_id
                            .as_deref();
                        let eligible_project_choices: Vec<&(PathBuf, String)> =
                            active_project_choices
                                .iter()
                                .filter(|(p_path, _)| {
                                    !workspace::is_project_in_other_cluster(
                                        &self.workspace.clusters,
                                        &self.workspace.edit_modal.attached_cluster_ids,
                                        editing_cid,
                                        p_path,
                                    )
                                })
                                .collect();
                        if active_project_choices.is_empty() {
                            ui.label(
                                RichText::new("Nenhum projeto ativo neste workspace")
                                    .size(12.)
                                    .color(MUTED),
                            );
                        } else if eligible_project_choices.is_empty() {
                            ui.label(
                                RichText::new(
                                    "Todos os projetos deste workspace já estão em outros clusters",
                                )
                                .size(12.)
                                .color(MUTED),
                            );
                        } else {
                            for (p_path, p_name) in eligible_project_choices {
                                let mut in_cluster = self
                                    .workspace
                                    .edit_modal
                                    .cluster_draft
                                    .is_project_selected(p_path);
                                ui.horizontal(|ui| {
                                    if ui.checkbox(&mut in_cluster, "").changed() {
                                        actions.push(EditAction::ToggleClusterDraftProject(
                                            p_path.clone(),
                                        ));
                                    }
                                    icons::draw_inline(
                                        ui,
                                        Icon::Project,
                                        13.,
                                        if in_cluster { preview_acc } else { SECONDARY },
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(p_name).size(12.0).color(TEXT),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(p_name);
                                });
                            }
                        }

                        if let Some(err) = &self.workspace.edit_modal.cluster_draft.error {
                            ui.add_space(4.);
                            ui.label(RichText::new(err).size(12.).color(ERROR));
                        }

                        ui.add_space(12.);
                        ui.horizontal(|ui| {
                            if ide_primary_button(ui, "Salvar cluster", true, Vec2::new(116., 28.))
                                .clicked()
                            {
                                actions.push(EditAction::SaveClusterDraft);
                            }
                            if ide_secondary_button(ui, "Cancelar", Vec2::new(78., 28.)).clicked() {
                                actions.push(EditAction::CancelClusterDraft);
                            }
                        });
                    });
            });
    }
}

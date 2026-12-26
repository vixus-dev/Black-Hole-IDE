use super::super::BlackHoleApp;
use super::edit_ui::EditAction;
use super::helpers::{draw_id_status_icon, ide_danger_button, ide_restore_button};
use crate::icons::{self, Icon};
use crate::theme::{ACCENT, BORDER, ERROR, MUTED, SECONDARY, SURFACE, WARNING, label};
use eframe::egui::{self, Align, Layout, RichText, Stroke, TextEdit, Vec2};

impl BlackHoleApp {
    pub(super) fn edit_projects_section_ui(
        &mut self,
        ui: &mut egui::Ui,
        card_outer_w: f32,
        active_proj_count: usize,
        project_id_errors: &[Option<String>],
        actions: &mut Vec<EditAction>,
    ) {
        // Seção 1: Projetos do Workspace
        ui.horizontal(|ui| {
            icons::draw_inline(ui, Icon::Project, 13., ACCENT);
            label(
                ui,
                format!("Projetos ({active_proj_count})"),
                SECONDARY,
                12.0,
            );
        });
        ui.add_space(4.);

        if self.workspace.edit_modal.projects.is_empty() {
            ui.label(
                RichText::new(
                    "Nenhum projeto neste workspace. Use \"+ Pasta\" acima ou descubra projetos no painel ao lado",
                )
                .size(12.0)
                .color(MUTED),
            );
            return;
        }

        let proj_len = self.workspace.edit_modal.projects.len();
        let card_inner_w = (card_outer_w - 18.).max(180.);
        for idx in 0..proj_len {
            let removed = self.workspace.edit_modal.projects[idx].removed;
            let path_str = self.workspace.edit_modal.projects[idx]
                .path
                .display()
                .to_string();
            let pid_err = &project_id_errors[idx];

            let card_fill = if removed {
                ERROR.gamma_multiply(0.10)
            } else {
                SURFACE
            };
            let card_stroke = if removed {
                Stroke::new(1., ERROR.gamma_multiply(0.45))
            } else if pid_err.is_some() {
                Stroke::new(1., ERROR.gamma_multiply(0.8))
            } else {
                Stroke::new(1., BORDER)
            };

            egui::Frame::new()
                .fill(card_fill)
                .stroke(card_stroke)
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(8, 7))
                .show(ui, |ui| {
                    ui.set_max_width(card_inner_w);
                    ui.allocate_ui_with_layout(
                        Vec2::new(card_inner_w, 26.),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            let action_clicked = if removed {
                                ide_restore_button(ui, "Restaurar", Vec2::new(78., 26.)).clicked()
                            } else {
                                ide_danger_button(ui, "Remover", true, Vec2::new(74., 26.))
                                    .clicked()
                            };
                            if action_clicked {
                                actions.push(EditAction::ToggleRemoveProject(idx));
                            }

                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                icons::draw_inline(
                                    ui,
                                    Icon::Project,
                                    14.,
                                    if removed { MUTED } else { ACCENT },
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&path_str).size(12.0).color(MUTED),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&path_str);
                            });
                        },
                    );

                    if removed {
                        ui.add_space(4.);
                        ui.label(
                            RichText::new(
                                "Marcado para remoção ao salvar (arquivos em disco preservados)",
                            )
                            .size(12.0)
                            .color(WARNING),
                        );
                    } else {
                        ui.add_space(4.);
                        let field_gap = 8.0;
                        let col_w = ((card_inner_w - field_gap) * 0.5).floor().max(80.);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = field_gap;

                            ui.allocate_ui_with_layout(
                                Vec2::new(col_w, 46.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(col_w);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(col_w, 18.),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            label(ui, "Nome", MUTED, 12.);
                                        },
                                    );
                                    ui.add(
                                        TextEdit::singleline(
                                            &mut self.workspace.edit_modal.projects[idx].name_input,
                                        )
                                        .desired_width((col_w - 6.).max(70.)),
                                    );
                                },
                            );

                            ui.allocate_ui_with_layout(
                                Vec2::new(col_w, 46.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(col_w);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(col_w, 18.),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            label(ui, "ID", MUTED, 12.);
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| match pid_err {
                                                    None => {
                                                        draw_id_status_icon(
                                                            ui,
                                                            true,
                                                            "ID do projeto válido",
                                                        );
                                                    }
                                                    Some(err) => {
                                                        draw_id_status_icon(
                                                            ui,
                                                            false,
                                                            &format!("ID inválido: {err}"),
                                                        );
                                                    }
                                                },
                                            );
                                        },
                                    );
                                    ui.add(
                                        TextEdit::singleline(
                                            &mut self.workspace.edit_modal.projects[idx].id_input,
                                        )
                                        .desired_width((col_w - 6.).max(70.)),
                                    );
                                },
                            );
                        });
                    }
                });
            ui.add_space(4.);
        }
    }
}

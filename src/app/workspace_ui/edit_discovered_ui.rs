use super::super::BlackHoleApp;
use super::edit_ui::EditAction;
use super::helpers::{draw_id_status_icon, ide_primary_button, ide_secondary_button};
use crate::documents::same_file_path;
use crate::icons::{self, Icon};
use crate::theme::{ACCENT, BORDER, EDITOR, MUTED, SECONDARY, SURFACE, TEXT, label};
use crate::workspace::DiscoveredProject;
use eframe::egui::{self, Align, Layout, RichText, Stroke, Vec2};

impl BlackHoleApp {
    pub(super) fn edit_discovered_panel_ui(
        &mut self,
        ui: &mut egui::Ui,
        right_w: f32,
        body_h: f32,
        discovered: &[DiscoveredProject],
        scanned_folders_count: usize,
        actions: &mut Vec<EditAction>,
    ) {
        // Coluna Direita: Projetos Descobertos (painel dedicado em altura completa)
        ui.allocate_ui_with_layout(
            Vec2::new(right_w, body_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_max_width(right_w);
                let right_frame_inner_w = (right_w - 18.).max(180.);

                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, 28.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        label(ui, "Projetos descobertos", MUTED, 12.);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let pick_label = if discovered.is_empty() {
                                "Buscar em pasta"
                            } else {
                                "Outra pasta"
                            };
                            if ide_secondary_button(ui, pick_label, Vec2::new(0., 26.))
                                .on_hover_text(
                                    "Descobrir projetos em uma pasta (acumula seleções entre pastas)",
                                )
                                .clicked()
                            {
                                actions.push(EditAction::DiscoverProjectsInFolder);
                            }
                        });
                    },
                );

                let selected_new_count = self.workspace.edit_modal.selected_new_paths.len();

                if !discovered.is_empty() {
                    ui.add_space(4.);
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, 26.),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            let status_text = if scanned_folders_count > 1 {
                                format!(
                                    "{selected_new_count} selec. · {scanned_folders_count} pastas"
                                )
                            } else {
                                format!("{selected_new_count} selecionado(s)")
                            };
                            label(ui, status_text, ACCENT, 12.);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ide_secondary_button(ui, "Limpar", Vec2::new(58., 24.)).clicked()
                                {
                                    actions.push(EditAction::ClearSelectedDiscovered);
                                }
                                if ide_secondary_button(ui, "Todos", Vec2::new(54., 24.)).clicked()
                                {
                                    actions.push(EditAction::SelectAllDiscovered);
                                }
                            });
                        },
                    );
                }

                ui.add_space(4.);
                let add_btn_reserve = 38.0;
                let discovered_h = (ui.available_height() - add_btn_reserve - 4.).max(140.);

                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(1., BORDER))
                    .corner_radius(7)
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_max_width(right_frame_inner_w);
                        egui::ScrollArea::vertical()
                            .id_salt("edit-ws-discovered-scroll")
                            .max_height(discovered_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let row_outer_w = (right_frame_inner_w - 14.).max(150.);
                                ui.set_max_width(row_outer_w);

                                if discovered.is_empty() {
                                    ui.add_space(12.);
                                    ui.label(
                                        RichText::new(
                                            "Nenhuma pasta escaneada ainda.\n\nClique em \"Buscar em pasta\" acima para listar projetos disponíveis e marcá-los individualmente",
                                        )
                                        .size(12.0)
                                        .color(MUTED),
                                    );
                                    return;
                                }

                                for proj in discovered {
                                    let already_in =
                                        self.workspace.edit_modal.projects.iter().any(|p| {
                                            !p.removed && same_file_path(&p.path, &proj.path)
                                        });
                                    let mut checked = self
                                        .workspace
                                        .edit_modal
                                        .is_new_path_selected(&proj.path);
                                    let row_fill = if checked {
                                        ACCENT.gamma_multiply(0.14)
                                    } else {
                                        SURFACE
                                    };
                                    let row_stroke = if checked {
                                        Stroke::new(1., ACCENT.gamma_multiply(0.55))
                                    } else {
                                        Stroke::new(1., BORDER)
                                    };
                                    let path_str = proj.path.display().to_string();

                                    egui::Frame::new()
                                        .fill(row_fill)
                                        .stroke(row_stroke)
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::symmetric(8, 6))
                                        .show(ui, |ui| {
                                            ui.set_max_width((row_outer_w - 18.).max(130.));
                                            ui.horizontal(|ui| {
                                                if already_in {
                                                    draw_id_status_icon(
                                                        ui,
                                                        true,
                                                        "Já está neste workspace",
                                                    );
                                                } else if ui.checkbox(&mut checked, "").changed() {
                                                    actions.push(EditAction::ToggleDiscoveredNew(
                                                        proj.path.clone(),
                                                    ));
                                                }
                                                icons::draw_inline(
                                                    ui,
                                                    Icon::Project,
                                                    13.,
                                                    if already_in {
                                                        MUTED
                                                    } else if checked {
                                                        ACCENT
                                                    } else {
                                                        SECONDARY
                                                    },
                                                );
                                                if let Some(kind) = &proj.kind_label {
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            label(
                                                                ui,
                                                                kind,
                                                                if already_in {
                                                                    MUTED
                                                                } else {
                                                                    ACCENT
                                                                },
                                                                12.,
                                                            );
                                                            ui.with_layout(
                                                                Layout::left_to_right(
                                                                    Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(
                                                                                &proj.name,
                                                                            )
                                                                            .size(12.)
                                                                            .strong()
                                                                            .color(if already_in {
                                                                                MUTED
                                                                            } else {
                                                                                TEXT
                                                                            }),
                                                                        )
                                                                        .truncate(),
                                                                    )
                                                                    .on_hover_text(&proj.name);
                                                                },
                                                            );
                                                        },
                                                    );
                                                } else {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&proj.name)
                                                                .size(12.)
                                                                .strong()
                                                                .color(if already_in {
                                                                    MUTED
                                                                } else {
                                                                    TEXT
                                                                }),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&proj.name);
                                                }
                                            });
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&path_str)
                                                        .size(12.0)
                                                        .color(MUTED),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&path_str);
                                        });
                                    ui.add_space(4.);
                                }
                            });
                    });

                ui.add_space(8.);
                let can_add = selected_new_count > 0;
                let add_label = if can_add {
                    format!("Adicionar selecionados ({selected_new_count})")
                } else {
                    "Adicionar selecionados".to_owned()
                };
                if ide_primary_button(ui, &add_label, can_add, Vec2::new(right_w, 30.))
                    .on_disabled_hover_text("Marque um ou mais projetos descobertos acima")
                    .clicked()
                {
                    actions.push(EditAction::ApplySelectedDiscovered);
                }
            },
        );
    }
}

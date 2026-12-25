use super::super::BlackHoleApp;
use super::edit_ui::EditAction;
use super::helpers::{draw_cluster_swatch, ide_secondary_button, rgba_to_color32};
use crate::icons::{self, Icon};
use crate::theme::{ACCENT, BORDER, ERROR, MUTED, SECONDARY, SURFACE, TEXT, WARNING, label};
use crate::workspace::Cluster;
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke, Vec2};

impl BlackHoleApp {
    pub(super) fn edit_clusters_section_ui(
        &mut self,
        ui: &mut egui::Ui,
        card_outer_w: f32,
        clusters: &[Cluster],
        actions: &mut Vec<EditAction>,
    ) {
        // Seção 2: Clusters do Workspace
        ui.horizontal(|ui| {
            icons::draw_inline(ui, Icon::Cluster, 13., ACCENT);
            label(
                ui,
                format!("Clusters ({})", clusters.len()),
                SECONDARY,
                12.0,
            );
        });
        ui.add_space(4.);

        if clusters.is_empty() {
            ui.label(
                RichText::new(
                    "Nenhum cluster cadastrado para este workspace.\nClique em \"+ Novo cluster\" acima para criar e estilizar um cluster",
                )
                .size(12.0)
                .color(MUTED),
            );
            return;
        }

        let card_inner_w = (card_outer_w - 18.).max(180.);
        for cluster in clusters {
            let mut attached = self.workspace.edit_modal.is_cluster_attached(&cluster.id);
            let bg = rgba_to_color32(cluster.bg_color);
            let accent = rgba_to_color32(cluster.accent_color);

            egui::Frame::new()
                .fill(if attached { bg } else { SURFACE })
                .stroke(Stroke::new(1., if attached { accent } else { BORDER }))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_max_width(card_inner_w);
                    ui.allocate_ui_with_layout(
                        Vec2::new(card_inner_w, 26.),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            let trash_tip = if cluster.is_local() {
                                "Excluir cluster local"
                            } else {
                                "Excluir cluster global"
                            };
                            if icons::small_button(ui, Icon::Trash, trash_tip, 22., ERROR).clicked()
                            {
                                actions.push(EditAction::DeleteGlobalCluster(cluster.id.clone()));
                            }
                            if ide_secondary_button(ui, "Editar", Vec2::new(58., 26.)).clicked() {
                                actions.push(EditAction::StartEditCluster(cluster.id.clone()));
                            }

                            let (scope_badge, scope_color, scope_tip) = if cluster.is_local() {
                                (
                                    "Local",
                                    WARNING,
                                    "Cluster local (exclusivo deste workspace; não pode ser exportado)",
                                )
                            } else {
                                (
                                    "Global",
                                    SECONDARY,
                                    "Cluster global (pode ser importado em outros workspaces)",
                                )
                            };
                            egui::Frame::new()
                                .fill(scope_color.gamma_multiply(0.14))
                                .stroke(Stroke::new(1., scope_color.gamma_multiply(0.45)))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(egui::Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(scope_badge).size(12.).color(scope_color),
                                    )
                                    .on_hover_text(scope_tip);
                                });

                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                if ui
                                    .checkbox(&mut attached, "")
                                    .on_hover_text("Vincular/importar cluster neste workspace")
                                    .changed()
                                {
                                    actions.push(EditAction::ToggleAttachCluster(
                                        cluster.id.clone(),
                                    ));
                                }
                                draw_cluster_swatch(
                                    ui,
                                    cluster.bg_color,
                                    cluster.accent_color,
                                    14.,
                                );
                                icons::draw_inline(ui, Icon::Cluster, 14., accent);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&cluster.name)
                                            .size(12.5)
                                            .strong()
                                            .color(TEXT),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&cluster.name);
                            });
                        },
                    );
                    let p_count = cluster.project_paths.len();
                    let p_word = if p_count == 1 {
                        "projeto"
                    } else {
                        "projetos"
                    };
                    let status_desc = if cluster.is_local() {
                        if attached {
                            "local · vinculado"
                        } else {
                            "local · não vinculado"
                        }
                    } else if attached {
                        "global · vinculado"
                    } else {
                        "global · não vinculado"
                    };
                    ui.label(
                        RichText::new(format!("{p_count} {p_word} · {status_desc}"))
                            .size(12.0)
                            .color(MUTED),
                    );
                });
            ui.add_space(4.);
        }
    }
}

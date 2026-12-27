mod actions;
mod common_step;
mod config_mapping;
mod java_step;
mod maven_step;
mod modules_picker;
mod presets_bar;
mod preview_panel;
mod state;

use super::BlackHoleApp;
use super::workspace_ui::helpers::{ide_primary_button, ide_secondary_button};
use crate::icons::{self, Icon};
use crate::projects::ProjectKind;
use crate::theme::{ACCENT, BORDER, CANVAS, ERROR, MUTED, SECONDARY, SURFACE, TEXT};
use crate::workspace::Cluster;
use eframe::egui::{self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use java_step::render_java_step;
use maven_step::render_maven_step;
use presets_bar::{presets_bar_height, render_presets_bar};
use preview_panel::render_preview_panel;

pub(in crate::app) use state::ProjectWizardState;
#[cfg(test)]
pub(in crate::app) use state::{PresetEditorMode, WizardPreviewTab};

impl BlackHoleApp {
    pub(in crate::app) fn project_wizard_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.project_wizard.open {
            return;
        }
        self.ui.project_wizard.refresh_preview_if_needed();

        let viewport = ctx.input(|i| i.content_rect());
        let max_w = (viewport.width() - 16.0).max(360.0);
        let max_h = (viewport.height() - 16.0).max(320.0);
        let win_w = (viewport.width() - 40.0).clamp(680.0, 920.0).min(max_w);
        let win_h = (viewport.height() - 48.0).clamp(480.0, 660.0).min(max_h);

        let clusters: Vec<Cluster> = self
            .workspace
            .active_clusters()
            .into_iter()
            .cloned()
            .collect();
        let workspace_libs = self.workspace.libs.clone();

        let mut open = self.ui.project_wizard.open;
        let mut java_actions = Vec::new();
        let mut common_actions = Vec::new();
        let mut preset_actions = Vec::new();
        let mut next_kind: Option<ProjectKind> = None;
        let mut submit_requested = false;
        let mut cancel_requested = false;

        let window_title = match self.ui.project_wizard.kind {
            ProjectKind::Java => "Novo Projeto Java",
            ProjectKind::Maven => "Novo Projeto Maven",
        };

        let window_frame = egui::Frame::window(&ctx.global_style())
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(12));

        egui::Window::new(window_title)
            .id(egui::Id::unique("project-wizard-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fade_in(false)
            .fade_out(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .max_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(window_frame)
            .show(ctx, |ui| {
                let avail = ui.available_size();
                let (root_rect, _) = ui.allocate_exact_size(avail, Sense::hover());

                let header_h = 28.0;
                let presets_h = presets_bar_height(&self.ui.project_wizard);
                let footer_h = 40.0;
                let error_msg = self.ui.project_wizard.error.clone();
                let error_h = if error_msg.is_some() { 38.0 } else { 0.0 };

                let header_rect =
                    Rect::from_min_size(root_rect.min, Vec2::new(root_rect.width(), header_h));
                let presets_rect = Rect::from_min_size(
                    Pos2::new(root_rect.left(), header_rect.bottom() + 6.0),
                    Vec2::new(root_rect.width(), presets_h),
                );
                let mut body_top = presets_rect.bottom() + 6.0;

                if let Some(error) = &error_msg {
                    let err_rect = Rect::from_min_size(
                        Pos2::new(root_rect.left(), body_top),
                        Vec2::new(root_rect.width(), error_h),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(err_rect), |ui| {
                        egui::Frame::new()
                            .fill(ERROR.gamma_multiply(0.14))
                            .stroke(Stroke::new(1.0, ERROR.gamma_multiply(0.8)))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_max_width((err_rect.width() - 20.0).max(120.0));
                                ui.add(
                                    egui::Label::new(RichText::new(error).size(12.0).color(ERROR))
                                        .truncate(),
                                )
                                .on_hover_text(error);
                            });
                    });
                    body_top = err_rect.bottom() + 6.0;
                }

                let footer_rect = Rect::from_min_size(
                    Pos2::new(root_rect.left(), root_rect.bottom() - footer_h),
                    Vec2::new(root_rect.width(), footer_h),
                );
                let body_h = (footer_rect.top() - 8.0 - body_top).max(160.0);
                let body_rect = Rect::from_min_size(
                    Pos2::new(root_rect.left(), body_top),
                    Vec2::new(root_rect.width(), body_h),
                );

                // Cabeçalho do Wizard com alternador rápido Java / Maven
                ui.scope_builder(egui::UiBuilder::new().max_rect(header_rect), |ui| {
                    ui.horizontal_centered(|ui| {
                        icons::draw_inline(ui, Icon::Project, 18.0, ACCENT);
                        let heading = match self.ui.project_wizard.kind {
                            ProjectKind::Java => "Assistente de Novo Projeto · Java",
                            ProjectKind::Maven => "Assistente de Novo Projeto · Maven",
                        };
                        ui.label(RichText::new(heading).size(14.5).strong().color(TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("Simples / Avançado")
                                    .size(11.5)
                                    .color(SECONDARY),
                            );
                            ui.add_space(6.0);
                            for (kind, label_txt) in
                                [(ProjectKind::Maven, "Maven"), (ProjectKind::Java, "Java")]
                            {
                                let active = self.ui.project_wizard.kind == kind;
                                let btn = egui::Button::new(
                                    RichText::new(label_txt)
                                        .size(11.5)
                                        .strong()
                                        .color(if active { CANVAS } else { TEXT }),
                                )
                                .fill(if active { ACCENT } else { SURFACE })
                                .stroke(Stroke::new(1.0, if active { ACCENT } else { BORDER }))
                                .corner_radius(4)
                                .min_size(Vec2::new(56.0, 22.0));
                                if ui
                                    .add(btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    next_kind = Some(kind);
                                }
                            }
                        });
                    });
                });

                // Barra de Presets Globais
                preset_actions = render_presets_bar(ui, &mut self.ui.project_wizard, presets_rect);

                // Corpo dividido em duas colunas exatas
                let col_gap = 12.0;
                let left_w = ((body_rect.width() - col_gap) * 0.57).floor().max(260.0);
                let right_w = (body_rect.width() - left_w - col_gap).max(200.0);

                let left_rect = Rect::from_min_size(body_rect.min, Vec2::new(left_w, body_h));
                let right_rect = Rect::from_min_size(
                    Pos2::new(left_rect.right() + col_gap, body_rect.top()),
                    Vec2::new(right_w, body_h),
                );

                ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                    ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                    egui::ScrollArea::vertical()
                        .id_salt(("project-wizard-form", self.ui.project_wizard.kind))
                        .max_width(left_w)
                        .max_height(body_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| match self.ui.project_wizard.kind {
                            ProjectKind::Java => {
                                java_actions = render_java_step(
                                    ui,
                                    &mut self.ui.project_wizard,
                                    &clusters,
                                    &workspace_libs,
                                    left_w,
                                );
                            }
                            ProjectKind::Maven => {
                                common_actions = render_maven_step(
                                    ui,
                                    &mut self.ui.project_wizard,
                                    &clusters,
                                    left_w,
                                );
                            }
                        });
                });

                render_preview_panel(ui, &mut self.ui.project_wizard, right_rect);

                // Rodapé com Cancelar e Criar Projeto
                ui.painter().hline(
                    footer_rect.x_range(),
                    footer_rect.top() + 2.0,
                    Stroke::new(1.0, BORDER),
                );
                let footer_inner = Rect::from_min_max(
                    Pos2::new(footer_rect.left(), footer_rect.top() + 8.0),
                    footer_rect.max,
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(footer_inner), |ui| {
                    let can_create = self.ui.project_wizard.cached_plan.is_ok()
                        && self.ui.project_wizard.resolved_project_root().is_ok()
                        && self.ui.project_wizard.jdk_compatibility_warning().is_none();

                    ui.horizontal_centered(|ui| {
                        if ide_secondary_button(ui, "Cancelar", Vec2::new(96.0, 30.0))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            cancel_requested = true;
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ide_primary_button(
                                ui,
                                "Criar projeto",
                                can_create,
                                Vec2::new(136.0, 30.0),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                            {
                                submit_requested = true;
                            }

                            ui.label(
                                RichText::new(format!(
                                    "Alvo: {}",
                                    self.ui.project_wizard.java_version.display_label()
                                ))
                                .size(11.5)
                                .color(MUTED),
                            );
                        });
                    });
                });
            });

        if !open || cancel_requested {
            self.close_project_wizard();
            return;
        }

        if let Some(kind) = next_kind {
            self.ui.project_wizard.set_kind(kind);
        }

        for action in preset_actions {
            self.handle_preset_action(action);
        }
        for action in java_actions {
            self.handle_java_step_action(action);
        }
        for action in common_actions {
            self.handle_common_step_action(action);
        }

        if submit_requested {
            let _ = self.create_project_from_wizard();
        }
    }
}

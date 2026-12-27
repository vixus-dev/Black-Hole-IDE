mod actions;
mod chrome;
mod common_step;
mod config_mapping;
mod java_step;
mod maven_step;
mod modules_picker;
mod presets_bar;
mod preview_panel;
mod state;

use super::BlackHoleApp;
use crate::projects::{ProjectCreationMode, ProjectKind};
use crate::theme::{BORDER, ERROR, SURFACE};
use crate::workspace::Cluster;
use chrome::{
    render_footer, render_stepper, render_subheader, render_top_bar, update_window_drag_and_snap,
};
use common_step::render_start_step;
use eframe::egui::{self, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use java_step::{render_java_libraries_step, render_java_organization_step};
use maven_step::{render_maven_modules_step, render_maven_organization_step};
use presets_bar::render_presets_popover;
use preview_panel::render_preview_panel;

pub(in crate::app) use state::{ProjectWizardState, WizardStep};
#[cfg(test)]
pub(in crate::app) use state::{PresetEditorMode, WizardPreviewTab};

impl BlackHoleApp {
    pub(in crate::app) fn project_wizard_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.project_wizard.open {
            return;
        }
        self.ui.project_wizard.refresh_preview_if_needed();

        let screen_rect = ctx.content_rect();
        let min_w = 620.0_f32.min((screen_rect.width() - 16.0).max(360.0));
        let min_h = 440.0_f32.min((screen_rect.height() - 16.0).max(320.0));
        let min_size = Vec2::new(min_w, min_h);
        let max_size = screen_rect.size().max(min_size);
        let default_size = Vec2::new(
            (screen_rect.width() - 40.0).clamp(680.0, 960.0),
            (screen_rect.height() - 48.0).clamp(480.0, 660.0),
        )
        .min(max_size)
        .max(min_size);
        let default_pos = Pos2::new(
            (screen_rect.center().x - default_size.x * 0.5).max(screen_rect.left() + 4.0),
            (screen_rect.center().y - default_size.y * 0.5).max(screen_rect.top() + 4.0),
        );

        let win_id = egui::Id::unique("project-wizard-modal");
        let max_win_id = egui::Id::unique("project-wizard-modal-max");
        let header_id = win_id.with("__custom_header");
        let max_header_id = max_win_id.with("__custom_header");

        update_window_drag_and_snap(
            ctx,
            &mut self.ui.project_wizard,
            screen_rect,
            default_pos,
            default_size,
            win_id,
            header_id,
            max_header_id,
        );

        let maximized = self.ui.project_wizard.maximized;
        let pending_pos = self.ui.project_wizard.pending_pos.take();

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
        let mut presets_btn_rect: Option<Rect> = None;
        let mut toggle_maximize = false;
        let mut submit_requested = false;
        let mut cancel_requested = false;
        let mut next_step: Option<WizardStep> = None;

        let window_frame = egui::Frame::window(&ctx.global_style())
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(if maximized { 0 } else { 8 }))
            .inner_margin(egui::Margin::same(12));

        let window = if maximized {
            egui::Window::new("Novo projeto")
                .id(max_win_id)
                .open(&mut open)
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .drag_area(egui::containers::WindowDrag::Off)
                .fade_in(false)
                .fade_out(false)
                .fixed_rect(screen_rect)
                .frame(window_frame)
        } else {
            let mut win = egui::Window::new("Novo projeto")
                .id(win_id)
                .open(&mut open)
                .title_bar(false)
                .collapsible(false)
                .resizable(true)
                .drag_area(egui::containers::WindowDrag::Off)
                .fade_in(false)
                .fade_out(false)
                .constrain_to(screen_rect)
                .default_rect(Rect::from_min_size(default_pos, default_size))
                .min_size(min_size)
                .max_size(max_size)
                .frame(window_frame);
            if let Some(pos) = pending_pos {
                win = win.current_pos(pos);
            }
            win
        };

        window.show(ctx, |ui| {
            let avail = ui.available_size();
            let (root_rect, _) = ui.allocate_exact_size(avail, Sense::hover());

            let top_bar_h = 28.0;
            let subheader_h = 34.0;
            let show_stepper = self.ui.project_wizard.mode == ProjectCreationMode::Advanced;
            let stepper_h = if show_stepper { 34.0 } else { 0.0 };
            let footer_h = 40.0;
            let error_msg = self.ui.project_wizard.error.clone();
            let error_h = if error_msg.is_some() { 38.0 } else { 0.0 };

            let top_bar_rect =
                Rect::from_min_size(root_rect.min, Vec2::new(root_rect.width(), top_bar_h));
            render_top_bar(
                ui,
                top_bar_rect,
                header_id,
                max_header_id,
                maximized,
                &mut toggle_maximize,
                &mut cancel_requested,
            );

            let subheader_rect = Rect::from_min_size(
                Pos2::new(root_rect.left(), top_bar_rect.bottom() + 6.0),
                Vec2::new(root_rect.width(), subheader_h),
            );
            let (kind_choice, btn_rect) =
                render_subheader(ui, &mut self.ui.project_wizard, subheader_rect);
            next_kind = kind_choice;
            presets_btn_rect = btn_rect;

            let mut body_top = subheader_rect.bottom() + 6.0;
            if show_stepper {
                let stepper_rect = Rect::from_min_size(
                    Pos2::new(root_rect.left(), body_top),
                    Vec2::new(root_rect.width(), stepper_h),
                );
                render_stepper(ui, &mut self.ui.project_wizard, stepper_rect);
                body_top = stepper_rect.bottom() + 6.0;
            }

            if let Some(error) = &error_msg {
                let err_rect = Rect::from_min_size(
                    Pos2::new(root_rect.left(), body_top),
                    Vec2::new(root_rect.width(), error_h),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(err_rect), |ui| {
                    egui::Frame::new()
                        .fill(ERROR.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0, ERROR.gamma_multiply(0.8)))
                        .corner_radius(CornerRadius::same(6))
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

            // Corpo dividido em duas colunas
            let col_gap = 12.0;
            let left_w = ((body_rect.width() - col_gap) * 0.56).floor().max(260.0);
            let right_w = (body_rect.width() - left_w - col_gap).max(200.0);

            let left_rect = Rect::from_min_size(body_rect.min, Vec2::new(left_w, body_h));
            let right_rect = Rect::from_min_size(
                Pos2::new(left_rect.right() + col_gap, body_rect.top()),
                Vec2::new(right_w, body_h),
            );

            let active_step = if self.ui.project_wizard.mode == ProjectCreationMode::Simple {
                WizardStep::Start
            } else {
                self.ui.project_wizard.step
            };

            ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                let form_w = (left_w - 14.0).max(200.0);
                egui::ScrollArea::vertical()
                    .id_salt((
                        "project-wizard-form",
                        self.ui.project_wizard.kind,
                        active_step,
                    ))
                    .max_width(left_w)
                    .max_height(body_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width(form_w);
                        match active_step {
                            WizardStep::Start => {
                                let hint = match self.ui.project_wizard.kind {
                                    ProjectKind::Java => "Ex.: minha-aplicacao-java",
                                    ProjectKind::Maven => "Ex.: minha-api-maven",
                                };
                                common_actions = render_start_step(
                                    ui,
                                    &mut self.ui.project_wizard,
                                    &clusters,
                                    form_w,
                                    hint,
                                );
                            }
                            WizardStep::Organization => match self.ui.project_wizard.kind {
                                ProjectKind::Java => {
                                    render_java_organization_step(
                                        ui,
                                        &mut self.ui.project_wizard,
                                        form_w,
                                    );
                                }
                                ProjectKind::Maven => {
                                    render_maven_organization_step(
                                        ui,
                                        &mut self.ui.project_wizard,
                                        form_w,
                                    );
                                }
                            },
                            WizardStep::Modules => match self.ui.project_wizard.kind {
                                ProjectKind::Java => {
                                    java_actions = render_java_libraries_step(
                                        ui,
                                        &mut self.ui.project_wizard,
                                        &workspace_libs,
                                        form_w,
                                    );
                                }
                                ProjectKind::Maven => {
                                    render_maven_modules_step(
                                        ui,
                                        &mut self.ui.project_wizard,
                                        form_w,
                                    );
                                }
                            },
                        }
                    });
            });

            render_preview_panel(ui, &mut self.ui.project_wizard, &clusters, right_rect);

            let can_create = self.ui.project_wizard.cached_plan.is_ok()
                && self.ui.project_wizard.resolved_project_root().is_ok()
                && self.ui.project_wizard.jdk_compatibility_warning().is_none();
            let footer_out = render_footer(ui, &self.ui.project_wizard, footer_rect, can_create);
            if footer_out.cancel {
                cancel_requested = true;
            }
            if footer_out.submit {
                submit_requested = true;
            }
            if footer_out.next_step.is_some() {
                next_step = footer_out.next_step;
            }
        });

        if toggle_maximize {
            self.ui.project_wizard.maximized = !self.ui.project_wizard.maximized;
        }

        if let Some(anchor_rect) = presets_btn_rect {
            preset_actions =
                render_presets_popover(ctx, &mut self.ui.project_wizard, anchor_rect, screen_rect);
        }

        if !open || cancel_requested {
            self.close_project_wizard();
            return;
        }

        if let Some(kind) = next_kind {
            self.ui.project_wizard.set_kind(kind);
        }
        if let Some(step) = next_step {
            self.ui.project_wizard.step = step;
        }

        for action in preset_actions {
            self.handle_preset_action(action);
        }
        for action in common_actions {
            self.handle_common_step_action(action);
        }
        for action in java_actions {
            self.handle_java_step_action(action);
        }

        if submit_requested {
            let _ = self.create_project_from_wizard();
        }
    }
}

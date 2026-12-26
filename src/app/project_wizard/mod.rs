mod java_step;
mod preview_panel;
mod state;

use super::BlackHoleApp;
use super::workspace_ui::helpers::{ide_primary_button, ide_secondary_button};
use crate::icons::{self, Icon};
use crate::projects::{
    PostCreateEvent, PostCreateRequest, PostCreateStepOutcome, ProjectCreationMode,
    canonicalize_project_root, default_projects_base_dir, scaffold_project,
};
use crate::theme::{ACCENT, BORDER, ERROR, MUTED, SECONDARY, SURFACE, TEXT};
use crate::workspace::{self, Cluster};
use eframe::egui::{self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use java_step::{JavaStepAction, render_java_step};
use preview_panel::render_preview_panel;
use std::path::PathBuf;
use std::sync::Arc;

pub(in crate::app) use state::ProjectWizardState;

impl BlackHoleApp {
    pub(in crate::app) fn open_java_project_wizard(
        &mut self,
        preselected_cluster_id: Option<String>,
    ) {
        let base_dir = self
            .ui
            .preferences
            .default_projects_dir
            .clone()
            .unwrap_or_else(default_projects_base_dir);
        let notify = Arc::clone(&self.notify);
        self.ui
            .project_wizard
            .open_for_java(base_dir, preselected_cluster_id, notify);
    }

    pub(in crate::app) fn close_project_wizard(&mut self) {
        self.ui.project_wizard.close();
    }

    pub(in crate::app) fn poll_project_wizard_tasks(&mut self) {
        let events = self.ui.project_wizard.poll_background();
        let mut should_refresh = false;
        let mut notification: Option<(String, bool)> = None;

        for event in events {
            match event {
                PostCreateEvent::StepFinished {
                    step,
                    outcome,
                    refresh_explorer,
                    ..
                } => {
                    if refresh_explorer {
                        should_refresh = true;
                    }
                    if let PostCreateStepOutcome::Warning { message, .. } = outcome {
                        notification =
                            Some((format!("Aviso em {}: {message}", step.label()), true));
                    }
                }
                PostCreateEvent::Completed(summary) => {
                    if summary.refresh_explorer {
                        should_refresh = true;
                    }
                    if let Some(PostCreateStepOutcome::Warning { message, .. }) = summary.git_result
                    {
                        notification = Some((
                            format!(
                                "Projeto '{}' criado, mas git init falhou: {message}",
                                summary.project_name
                            ),
                            true,
                        ));
                    } else if let Some(PostCreateStepOutcome::Succeeded { .. }) = summary.git_result
                    {
                        notification = Some((
                            format!("Repositório Git inicializado em '{}'", summary.project_name),
                            false,
                        ));
                    }
                }
                PostCreateEvent::Started { .. } | PostCreateEvent::StepStarted { .. } => {}
            }
        }

        if should_refresh {
            self.refresh_projects();
        }
        if let Some(note) = notification {
            self.ui.notification = Some(note);
        }
    }

    pub(in crate::app) fn create_project_from_wizard(&mut self) -> Result<PathBuf, String> {
        self.ui.project_wizard.sync_manual_jdk_validation();
        let project_root = match self.ui.project_wizard.resolved_project_root() {
            Ok(root) => root,
            Err(err) => {
                self.ui.project_wizard.error = Some(err.clone());
                return Err(err);
            }
        };

        if let Some(warning) = self.ui.project_wizard.jdk_compatibility_warning() {
            self.ui.project_wizard.error = Some(warning.clone());
            return Err(warning);
        }

        let config = self.ui.project_wizard.to_java_project_config();
        let plan = match scaffold_project(&project_root, &config) {
            Ok(plan) => plan,
            Err(err) => {
                self.ui.project_wizard.error = Some(err.clone());
                return Err(err);
            }
        };

        if self.ui.project_wizard.save_as_default_projects_dir {
            let trimmed_base = self.ui.project_wizard.base_dir_input.trim();
            if !trimmed_base.is_empty() {
                self.ui.preferences.default_projects_dir = Some(PathBuf::from(trimmed_base));
                self.persist_preferences();
            }
        }

        let effective_jdk_home = config.jdk_home.clone();
        let selected_cluster_id = self.ui.project_wizard.selected_cluster_id.clone();
        let should_run_git_init = self.ui.project_wizard.mode == ProjectCreationMode::Advanced
            && self.ui.project_wizard.run_git_init
            && self.ui.project_wizard.tools_availability.git.available;
        let project_name = config.project_name.clone();

        self.ensure_active_workspace_for_persistence();
        let canonical_root = canonicalize_project_root(&project_root);

        if let Some(manifest) = self.workspace.active.as_mut() {
            let _ = workspace::add_project(manifest, &canonical_root);
            if effective_jdk_home.is_some() {
                let _ = workspace::set_project_jdk_home(
                    manifest,
                    &canonical_root,
                    effective_jdk_home.clone(),
                );
            }
        }

        if let Some(cluster_id) = selected_cluster_id.as_deref() {
            let scope_ids = self
                .workspace
                .active
                .as_ref()
                .map(|m| m.cluster_ids.clone())
                .unwrap_or_default();
            if self
                .workspace
                .store
                .move_project_to_cluster(&canonical_root, Some(cluster_id), &scope_ids)
                .is_ok()
            {
                self.workspace.refresh_clusters();
                self.explorer
                    .expanded_clusters
                    .insert(cluster_id.to_owned());
            }
        }

        self.ui.explorer_open = true;
        self.persist_active_workspace_and_flush();
        self.sync_active_workspace_projects();
        self.sync_project_jdk_homes();

        if let Some(main_entry) = plan.iter().find(|entry| {
            !entry.is_dir() && entry.relative_path.file_name() == Some("Main.java".as_ref())
        }) {
            let main_disk_path = canonical_root.join(&main_entry.relative_path);
            let _ = self.open_path(main_disk_path);
        }

        if should_run_git_init {
            let mut request = PostCreateRequest::new(canonical_root.clone(), &project_name);
            request.run_git_init = true;
            request.jdk_home = effective_jdk_home;
            let notify = Arc::clone(&self.notify);
            self.ui.project_wizard.submit_post_create(request, notify);
        }

        self.ui.project_wizard.close();
        self.ui.notification = Some((
            format!("Projeto Java '{project_name}' criado e montado no workspace"),
            false,
        ));
        Ok(canonical_root)
    }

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
        let mut step_actions = Vec::new();
        let mut submit_requested = false;
        let mut cancel_requested = false;

        let window_frame = egui::Frame::window(&ctx.global_style())
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(12));

        egui::Window::new("Novo Projeto Java")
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
                let footer_h = 40.0;
                let error_msg = self.ui.project_wizard.error.clone();
                let error_h = if error_msg.is_some() { 38.0 } else { 0.0 };

                let header_rect =
                    Rect::from_min_size(root_rect.min, Vec2::new(root_rect.width(), header_h));
                let mut body_top = header_rect.bottom() + 6.0;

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

                // Cabeçalho do Wizard
                ui.scope_builder(egui::UiBuilder::new().max_rect(header_rect), |ui| {
                    ui.horizontal_centered(|ui| {
                        icons::draw_inline(ui, Icon::Project, 18.0, ACCENT);
                        ui.label(
                            RichText::new("Assistente de Novo Projeto · Java")
                                .size(14.5)
                                .strong()
                                .color(TEXT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("Simples / Avançado")
                                    .size(11.5)
                                    .color(SECONDARY),
                            );
                        });
                    });
                });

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
                        .id_salt("project-wizard-java-form")
                        .max_width(left_w)
                        .max_height(body_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            step_actions = render_java_step(
                                ui,
                                &mut self.ui.project_wizard,
                                &clusters,
                                &workspace_libs,
                                left_w,
                            );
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

        for action in step_actions {
            self.handle_java_step_action(action);
        }

        if submit_requested {
            let _ = self.create_project_from_wizard();
        }
    }

    fn handle_java_step_action(&mut self, action: JavaStepAction) {
        match action {
            JavaStepAction::BrowseBaseDir => {
                let mut dialog =
                    rfd::FileDialog::new().set_title("Selecionar pasta-base do projeto");
                let cur = self.ui.project_wizard.base_dir_input.trim();
                if !cur.is_empty() {
                    let cur_path = PathBuf::from(cur);
                    if cur_path.is_dir() {
                        dialog = dialog.set_directory(&cur_path);
                    }
                }
                if let Some(folder) = dialog.pick_folder() {
                    self.ui.project_wizard.base_dir_input = folder.display().to_string();
                    self.ui.project_wizard.error = None;
                }
            }
            JavaStepAction::BrowseManualJdk => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Selecionar pasta raiz do JDK (contendo bin/javac)")
                    .pick_folder()
                {
                    self.ui.project_wizard.manual_jdk_input = folder.display().to_string();
                    self.ui.project_wizard.sync_manual_jdk_validation();
                    self.ui.project_wizard.error = None;
                }
            }
            JavaStepAction::ResetManualJdk => {
                self.ui.project_wizard.manual_jdk_input.clear();
                self.ui.project_wizard.sync_manual_jdk_validation();
                self.ui.project_wizard.error = None;
            }
            JavaStepAction::AddClasspathJars => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Selecionar bibliotecas .jar")
                    .add_filter("Bibliotecas Java (JAR)", &["jar"])
                    .pick_files()
                {
                    for file in files {
                        self.ui.project_wizard.add_classpath_jar(file);
                    }
                }
            }
            JavaStepAction::AddClasspathDir => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Selecionar pasta de classes ou JARs")
                    .pick_folder()
                {
                    self.ui.project_wizard.add_classpath_dir(folder);
                }
            }
            JavaStepAction::ToggleWorkspaceLib(path) => {
                self.ui.project_wizard.toggle_workspace_lib(path);
            }
            JavaStepAction::RemoveClasspath(idx) => {
                self.ui.project_wizard.remove_classpath_index(idx);
            }
            JavaStepAction::SetClasspathKind(idx, kind) => {
                self.ui.project_wizard.set_classpath_kind(idx, kind);
            }
        }
    }
}

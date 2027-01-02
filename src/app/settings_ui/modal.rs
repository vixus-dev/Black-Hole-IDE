use super::super::BlackHoleApp;
use super::super::state::{SettingsDraft, SettingsTab};
use super::assistant::{self, AssistantTabActions};
use super::changelog::{ChangelogBannerAction, draw_changelog_banner};
use super::general_appearance::{settings_tab_editor, settings_tab_themes};
use super::templates;
use crate::{
    changelog::APP_VERSION,
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING,
        label,
    },
};
use eframe::egui::{self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::time::Duration;

impl BlackHoleApp {
    pub(in crate::app) fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.settings_open {
            if self.ui.settings_draft.is_some() {
                self.ui.settings_draft = None;
                self.ui.recording_shortcut = None;
            }
            return;
        }
        if self.ui.settings_draft.is_none() {
            self.ui.settings_draft = Some(SettingsDraft::from_app(self));
        }

        let live_snapshot = SettingsDraft::from_app(self);
        let mut draft = self
            .ui
            .settings_draft
            .take()
            .unwrap_or_else(|| live_snapshot.clone());

        if let Some(recording_action) = self.ui.recording_shortcut {
            self.capture_shortcut_input(ctx, &mut draft, recording_action);
        }

        let screen_rect = ctx.content_rect();
        let min_w = 460.0_f32.min((screen_rect.width() - 16.0).max(320.0));
        let min_h = 340.0_f32.min((screen_rect.height() - 16.0).max(260.0));
        let min_size = Vec2::new(min_w, min_h);
        let max_size = (screen_rect.size() - Vec2::splat(8.0)).max(min_size);
        let default_size = Vec2::new(740.0, 500.0).min(max_size).max(min_size);
        let default_pos = Pos2::new(
            (screen_rect.center().x - default_size.x * 0.5).max(screen_rect.left() + 4.0),
            (screen_rect.center().y - default_size.y * 0.5).max(screen_rect.top() + 4.0),
        );

        let mut open = self.ui.settings_open;
        let mut open_changelog = false;
        let mut dismiss_changelog = false;
        let mut toggle_maximize = false;
        let mut action_save = false;
        let mut action_save_and_apply = false;
        let mut action_cancel = false;
        let mut pick_jdk_folder = false;
        let mut pick_projects_dir = false;
        let mut assistant_actions = AssistantTabActions::default();

        let unseen_changelog = self.has_unseen_changelog();
        let is_dirty = draft.has_unsaved_changes(&live_snapshot);
        let saved_recently = self
            .ui
            .settings_saved_feedback
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        let win_id = egui::Id::unique("settings-window");
        let max_win_id = egui::Id::unique("settings-window-max");
        let header_id = win_id.with("__custom_header");
        let max_header_id = max_win_id.with("__custom_header");

        let mut maximized = self.ui.settings_maximized;
        let mut pending_pos = self.ui.settings_pending_pos.take();

        // Comportamento de janela normal: arraste pela barra superior, snap ao bater no topo
        // para tela cheia e arraste para baixo quando maximizada para restaurar.
        if maximized {
            if let Some(resp) = ctx.read_response(max_header_id)
                && resp.dragged()
            {
                let pointer_pos = ctx.input(|i| i.pointer.interact_pos());
                let delta = ctx.input(|i| i.pointer.delta());
                if pointer_pos.is_some_and(|p| p.y > screen_rect.top() + 34.0) || delta.y > 4.0 {
                    maximized = false;
                    self.ui.settings_maximized = false;
                    self.ui.settings_snap_top_preview = false;
                    if let Some(p) = pointer_pos {
                        let normal_w = ctx
                            .memory(|m| m.area_rect(win_id))
                            .map(|r| r.width())
                            .unwrap_or(default_size.x);
                        let new_x = (p.x - normal_w * 0.5).clamp(
                            screen_rect.left(),
                            (screen_rect.right() - normal_w).max(screen_rect.left()),
                        );
                        let new_y = (p.y - 18.0).max(screen_rect.top() + 2.0);
                        pending_pos = Some(Pos2::new(new_x, new_y));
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
                    pending_pos = Some(cur + delta);
                }
                let pointer_pos = ctx.input(|i| i.pointer.interact_pos());
                let current_top = ctx
                    .memory(|m| m.area_rect(win_id))
                    .map(|r| r.top())
                    .unwrap_or(f32::INFINITY);
                self.ui.settings_snap_top_preview = pointer_pos.is_some_and(|p| {
                    p.y <= screen_rect.top() + 14.0
                        || (current_top <= screen_rect.top() + 2.0
                            && p.y <= screen_rect.top() + 36.0)
                });
            } else {
                if self.ui.settings_snap_top_preview
                    && (resp.drag_stopped() || !ctx.input(|i| i.pointer.primary_down()))
                {
                    maximized = true;
                    self.ui.settings_maximized = true;
                    if let Some(cur) = ctx.memory(|m| m.area_rect(win_id)).map(|r| r.min) {
                        self.ui.settings_pending_pos =
                            Some(Pos2::new(cur.x, cur.y.max(screen_rect.top() + 24.0)));
                    }
                }
                self.ui.settings_snap_top_preview = false;
            }
        }

        if !maximized && self.ui.settings_snap_top_preview {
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

        let window_frame = egui::Frame::window(&ctx.global_style())
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(if maximized { 0 } else { 8 }))
            .inner_margin(egui::Margin::same(10));

        let window = if maximized {
            egui::Window::new("Configurações")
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
            let mut win = egui::Window::new("Configurações")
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
            let (root_rect, _) = ui.allocate_exact_size(avail, Sense::click_and_drag());

            let header_h = 30.0;
            let footer_h = 38.0;
            let body_h = (root_rect.height() - header_h - footer_h).max(120.0);

            let header_rect =
                Rect::from_min_size(root_rect.min, Vec2::new(root_rect.width(), header_h));
            let body_rect = Rect::from_min_size(
                Pos2::new(root_rect.left(), header_rect.bottom()),
                Vec2::new(root_rect.width(), body_h),
            );
            let footer_rect = Rect::from_min_size(
                Pos2::new(root_rect.left(), body_rect.bottom()),
                Vec2::new(root_rect.width(), footer_h),
            );

            self.settings_header_ui(
                ui,
                header_rect,
                header_id,
                max_header_id,
                maximized,
                &mut toggle_maximize,
                &mut action_cancel,
            );

            let total_body_w = body_rect.width();
            let splitter_w = 8.0;
            let max_sidebar_w = (total_body_w * 0.42).clamp(132.0, 260.0);
            let collapsed = self.ui.settings_sidebar_collapsed;
            let sidebar_w = if collapsed {
                40.0
            } else {
                self.ui.settings_sidebar_width.clamp(116.0, max_sidebar_w)
            };
            let right_w = (total_body_w - sidebar_w - splitter_w).max(160.0);

            let sidebar_rect = Rect::from_min_size(body_rect.min, Vec2::new(sidebar_w, body_h));
            let split_rect_area = Rect::from_min_size(
                Pos2::new(sidebar_rect.right(), body_rect.top()),
                Vec2::new(splitter_w, body_h),
            );
            let right_rect = Rect::from_min_size(
                Pos2::new(split_rect_area.right(), body_rect.top()),
                Vec2::new(right_w, body_h),
            );

            self.settings_sidebar_and_splitter_ui(
                ui,
                sidebar_rect,
                split_rect_area,
                max_sidebar_w,
                unseen_changelog,
                &mut open_changelog,
            );

            // Coluna direita: aviso de nova versão (quando não dispensado/visto) + conteúdo da aba
            ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                ui.spacing_mut().button_padding = Vec2::new(8.0, 4.0);

                let content_top = if unseen_changelog {
                    let banner_rect = Rect::from_min_size(right_rect.min, Vec2::new(right_w, 54.0));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(banner_rect), |ui| {
                        match draw_changelog_banner(ui, right_w) {
                            ChangelogBannerAction::OpenChangelog => open_changelog = true,
                            ChangelogBannerAction::Dismiss => dismiss_changelog = true,
                            ChangelogBannerAction::None => {}
                        }
                    });
                    banner_rect.bottom() + 6.0
                } else {
                    right_rect.top()
                };

                let content_rect =
                    Rect::from_min_max(Pos2::new(right_rect.left(), content_top), right_rect.max);
                ui.painter().rect(
                    content_rect,
                    CornerRadius::same(7),
                    EDITOR,
                    Stroke::new(1.0, BORDER),
                    egui::StrokeKind::Inside,
                );

                let inner_rect = content_rect.shrink(10.0);
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
                    ui.set_clip_rect(inner_rect.intersect(ui.clip_rect()));
                    egui::ScrollArea::vertical()
                        .id_salt(("settings-tab-scroll", self.ui.settings_tab))
                        .max_width(inner_rect.width())
                        .max_height(inner_rect.height())
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_max_width((inner_rect.width() - 14.0).max(120.0));
                            match self.ui.settings_tab {
                                SettingsTab::General => {
                                    self.settings_tab_general(
                                        ui,
                                        &mut draft,
                                        &mut pick_jdk_folder,
                                        &mut pick_projects_dir,
                                    );
                                }
                                SettingsTab::Editor => {
                                    settings_tab_editor(ui, &mut draft);
                                }
                                SettingsTab::Assistant => {
                                    assistant::settings_tab_assistant(
                                        ui,
                                        &self.lsp,
                                        &mut draft,
                                        &mut assistant_actions,
                                    );
                                }
                                SettingsTab::Templates => {
                                    templates::settings_tab_templates(
                                        ui,
                                        &mut draft.template_catalog,
                                        &mut draft.templates_editor,
                                    );
                                }
                                SettingsTab::Themes => {
                                    settings_tab_themes(ui, &mut draft);
                                }
                                SettingsTab::Shortcuts => {
                                    self.settings_tab_shortcuts(ui, &mut draft);
                                }
                            }
                        });
                });
            });

            // Rodapé com status e botões "Salvar" e "Salvar e aplicar"
            ui.painter().hline(
                footer_rect.x_range(),
                footer_rect.top() + 3.0,
                Stroke::new(1.0, BORDER),
            );
            let footer_inner = Rect::from_min_max(
                Pos2::new(footer_rect.left(), footer_rect.top() + 7.0),
                footer_rect.max,
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(footer_inner), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                ui.spacing_mut().button_padding = Vec2::new(8.0, 4.0);
                ui.spacing_mut().interact_size.y = 26.0;
                ui.horizontal_centered(|ui| {
                    if is_dirty {
                        label(ui, "● Alterações não salvas", WARNING, 12.0);
                    } else if saved_recently {
                        label(ui, "✓ Configurações salvas", SUCCESS, 12.0);
                    } else {
                        label(ui, format!("Versão {APP_VERSION}"), MUTED, 12.0);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let apply_btn = egui::Button::new(
                            RichText::new("Salvar e aplicar")
                                .size(12.0)
                                .strong()
                                .color(CANVAS),
                        )
                        .fill(ACCENT)
                        .stroke(Stroke::new(1.0, ACCENT))
                        .corner_radius(6.0)
                        .min_size(Vec2::new(114.0, 26.0));
                        if ui
                            .add(apply_btn)
                            .on_hover_text("Salva as alterações e fecha as Configurações")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action_save_and_apply = true;
                        }

                        let save_btn = egui::Button::new(
                            RichText::new("Salvar").size(12.0).strong().color(TEXT),
                        )
                        .fill(RAISED)
                        .stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.65)))
                        .corner_radius(6.0)
                        .min_size(Vec2::new(76.0, 26.0));
                        if ui
                            .add(save_btn)
                            .on_hover_text("Salva as alterações e mantém esta janela aberta")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action_save = true;
                        }

                        let cancel_btn = egui::Button::new(
                            RichText::new("Cancelar").size(12.0).color(SECONDARY),
                        )
                        .fill(SURFACE)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(6.0)
                        .min_size(Vec2::new(76.0, 26.0));
                        if ui
                            .add(cancel_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action_cancel = true;
                        }
                    });
                });
            });
        });

        if toggle_maximize {
            self.ui.settings_maximized = !self.ui.settings_maximized;
        }

        if pick_jdk_folder
            && let Some(folder) = rfd::FileDialog::new()
                .set_title("Selecionar pasta raiz do JDK 21")
                .pick_folder()
        {
            draft.jdk_path_input = folder.display().to_string();
        }

        if pick_projects_dir {
            let mut dialog =
                rfd::FileDialog::new().set_title("Selecionar pasta padrão de projetos");
            let cur = draft.default_projects_dir_input.trim();
            if !cur.is_empty() {
                let cur_path = std::path::PathBuf::from(cur);
                if cur_path.is_dir() {
                    dialog = dialog.set_directory(&cur_path);
                }
            }
            if let Some(folder) = dialog.pick_folder() {
                draft.default_projects_dir_input = folder.display().to_string();
            }
        }

        if assistant_actions.pick_jdtls_folder {
            let mut dialog = rfd::FileDialog::new().set_title("Selecionar pasta do Eclipse JDT LS");
            let cur = draft.jdtls_manual_path_input.trim();
            if !cur.is_empty() {
                let cur_path = std::path::PathBuf::from(cur);
                if cur_path.is_dir() {
                    dialog = dialog.set_directory(&cur_path);
                }
            }
            if let Some(folder) = dialog.pick_folder() {
                draft.jdtls_manual_path_input = folder.display().to_string();
            }
        }

        if assistant_actions.pick_jdtls_jdk_folder {
            let mut dialog =
                rfd::FileDialog::new().set_title("Selecionar pasta raiz do JDK 21+ (JDT LS)");
            let cur = draft.jdtls_server_jdk_input.trim();
            if !cur.is_empty() {
                let cur_path = std::path::PathBuf::from(cur);
                if cur_path.is_dir() {
                    dialog = dialog.set_directory(&cur_path);
                }
            }
            if let Some(folder) = dialog.pick_folder() {
                draft.jdtls_server_jdk_input = folder.display().to_string();
            }
        }

        if assistant_actions.install_or_verify || assistant_actions.restart {
            let manual_jdtls = trimmed_path_opt(&draft.jdtls_manual_path_input);
            let manual_jdk = trimmed_path_opt(&draft.jdtls_server_jdk_input);
            self.lsp.apply_tool_preferences(manual_jdtls, manual_jdk);
        }
        if assistant_actions.install_or_verify {
            self.lsp.install_or_verify_jdtls();
        } else if assistant_actions.restart {
            self.lsp.restart_server();
        }
        if assistant_actions.cancel_install {
            self.lsp.cancel_tool_install();
        } else if assistant_actions.retry_install {
            self.lsp.retry_tool_install();
        }

        if open_changelog {
            self.open_changelog_modal();
        } else if dismiss_changelog {
            self.dismiss_changelog_banner();
        }

        if action_save_and_apply {
            self.apply_settings_draft(draft, true);
        } else if action_save {
            self.apply_settings_draft(draft, false);
        } else if action_cancel || !open {
            self.close_settings();
        } else {
            self.ui.settings_draft = Some(draft);
        }
    }
}

fn trimmed_path_opt(raw: &str) -> Option<std::path::PathBuf> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| std::path::PathBuf::from(trimmed))
}

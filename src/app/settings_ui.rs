use super::BlackHoleApp;
use super::palette::SearchScopeMode;
use super::state::{SettingsDraft, SettingsTab, ShortcutRecorder};
use crate::{
    changelog::{APP_VERSION, CHANGELOG_RELEASES, latest_release},
    documents::ProjectTreeFilter,
    icons::{self, Icon},
    settings::{ShortcutAction, ShortcutBinding, THEME_CATALOG, ThemeCardSpec, UiDensity},
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING,
        label,
    },
};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Key, Layout, Pos2, Rect, RichText, Sense, Stroke,
    TextEdit, Vec2,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

impl SettingsDraft {
    pub(super) fn from_app(app: &BlackHoleApp) -> Self {
        Self {
            font_size: app.ui.font_size,
            explorer_open: app.ui.explorer_open,
            console_open: app.ui.console_open,
            search_scope_mode: app.ui.search_scope_mode,
            auto_save_run: app.ui.auto_save_run,
            jdk_path_input: app.exec.jdk_path_input.clone(),
            preferences: app.ui.preferences.clone(),
        }
    }
}

impl BlackHoleApp {
    pub(super) fn project_tree_filter(&self) -> ProjectTreeFilter {
        ProjectTreeFilter {
            hide_class_files: self.ui.preferences.hide_class_files,
            hide_black_hole_dir: self.ui.preferences.hide_black_hole_dir,
        }
    }

    pub(super) fn open_settings(&mut self) {
        self.ui.settings_open = true;
        self.ui.settings_draft = Some(SettingsDraft::from_app(self));
        self.ui.recording_shortcut = None;
        self.ui.shortcut_recorder = ShortcutRecorder::default();
        self.ui.settings_snap_top_preview = false;
        self.ui.settings_saved_feedback = None;
    }

    pub(super) fn close_settings(&mut self) {
        self.ui.settings_open = false;
        self.ui.settings_draft = None;
        self.ui.recording_shortcut = None;
        self.ui.shortcut_recorder = ShortcutRecorder::default();
        self.ui.settings_snap_top_preview = false;
        self.ui.settings_saved_feedback = None;
    }

    pub(super) fn has_unseen_changelog(&self) -> bool {
        self.ui.preferences.auto_check_updates
            && self.ui.preferences.last_seen_changelog_version.as_deref() != Some(APP_VERSION)
    }

    pub(super) fn mark_changelog_seen(&mut self) {
        if self.ui.preferences.last_seen_changelog_version.as_deref() != Some(APP_VERSION) {
            self.ui.preferences.last_seen_changelog_version = Some(APP_VERSION.to_owned());
            if let Some(draft) = self.ui.settings_draft.as_mut() {
                draft.preferences.last_seen_changelog_version = Some(APP_VERSION.to_owned());
            }
            self.persist_preferences();
        }
    }

    pub(super) fn dismiss_changelog_banner(&mut self) {
        self.mark_changelog_seen();
    }

    pub(super) fn open_changelog_modal(&mut self) {
        self.ui.changelog_open = true;
        self.mark_changelog_seen();
    }

    pub(super) fn apply_settings_draft(&mut self, draft: SettingsDraft, close_after: bool) {
        let clamped_font = draft.font_size.clamp(12.0, 22.0);
        let console_changed = self.ui.console_open != draft.console_open;
        let jdk_changed = self.exec.jdk_path_input.trim() != draft.jdk_path_input.trim();
        let tree_filter_changed = self.ui.preferences.hide_class_files
            != draft.preferences.hide_class_files
            || self.ui.preferences.hide_black_hole_dir != draft.preferences.hide_black_hole_dir;

        self.ui.font_size = clamped_font;
        self.ui.explorer_open = draft.explorer_open;
        self.ui.console_open = draft.console_open;
        if console_changed {
            self.editor.layout.ensure_console(self.ui.console_open);
        }
        self.ui.search_scope_mode = draft.search_scope_mode;
        self.ui.auto_save_run = draft.auto_save_run;
        self.ui.preferences = draft.preferences;

        if tree_filter_changed {
            self.refresh_projects();
            self.ui.palette.invalidate();
        }

        if jdk_changed {
            self.exec.jdk_path_input = draft.jdk_path_input.trim().to_owned();
            if self.exec.jdk_path_input.is_empty() {
                self.apply_jdk_path(None);
            } else {
                self.apply_jdk_path(Some(PathBuf::from(self.exec.jdk_path_input.clone())));
            }
        }

        self.persist_preferences();
        self.persist_active_workspace();

        if close_after {
            self.close_settings();
        } else {
            self.ui.settings_draft = Some(SettingsDraft::from_app(self));
            self.ui.settings_saved_feedback = Some(Instant::now());
        }
    }

    pub(super) fn settings_ui(&mut self, ctx: &egui::Context) {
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

        let unseen_changelog = self.has_unseen_changelog();
        let is_dirty = draft != live_snapshot;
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

            // Cabeçalho compacto com título, maximizar/restaurar e fechar
            ui.scope_builder(egui::UiBuilder::new().max_rect(header_rect), |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let bar_rect =
                    Rect::from_min_size(header_rect.min, Vec2::new(header_rect.width(), 26.0));
                let active_header_id = if maximized { max_header_id } else { header_id };
                let header_resp = ui
                    .interact(bar_rect, active_header_id, Sense::click_and_drag())
                    .on_hover_cursor(if maximized {
                        egui::CursorIcon::Default
                    } else {
                        egui::CursorIcon::Grab
                    });

                let close_rect = Rect::from_min_size(
                    Pos2::new(bar_rect.right() - 24.0, bar_rect.center().y - 11.0),
                    Vec2::new(24.0, 22.0),
                );
                let max_rect = Rect::from_min_size(
                    Pos2::new(close_rect.left() - 28.0, bar_rect.center().y - 11.0),
                    Vec2::new(24.0, 22.0),
                );

                let max_resp = ui
                    .interact(
                        max_rect,
                        ui.scope_id().with("settings-header-maximize"),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(if maximized {
                        "Restaurar tamanho da janela"
                    } else {
                        "Maximizar janela (tela cheia)"
                    });
                let close_resp = ui
                    .interact(
                        close_rect,
                        ui.scope_id().with("settings-header-close"),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Fechar (Esc)");

                if max_resp.clicked() {
                    toggle_maximize = true;
                } else if close_resp.clicked() {
                    action_cancel = true;
                } else if header_resp.double_clicked()
                    && !max_resp.hovered()
                    && !close_resp.hovered()
                {
                    toggle_maximize = true;
                }

                let icon_rect = Rect::from_center_size(
                    Pos2::new(bar_rect.left() + 10.0, bar_rect.center().y),
                    Vec2::splat(13.0),
                );
                icons::draw(ui.painter(), icon_rect, Icon::Settings, ACCENT);
                ui.painter().text(
                    Pos2::new(icon_rect.right() + 7.0, bar_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "Configurações",
                    FontId::proportional(13.5),
                    TEXT,
                );

                draw_header_icon_button(ui.painter(), max_rect, &max_resp, false, |p, r, fg| {
                    draw_window_maximize_icon(p, r, maximized, fg);
                });
                draw_header_icon_button(ui.painter(), close_rect, &close_resp, true, |p, r, fg| {
                    icons::draw(p, r.shrink(4.0), Icon::Close, fg);
                });

                ui.painter().hline(
                    header_rect.x_range(),
                    header_rect.bottom() - 2.0,
                    Stroke::new(1.0, BORDER),
                );
            });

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

            // Coluna esquerda: categorias ajustável e retrátil
            ui.scope_builder(egui::UiBuilder::new().max_rect(sidebar_rect), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);

                if collapsed {
                    ui.horizontal(|ui| {
                        ui.add_space(5.0);
                        let (btn_rect, btn_resp) =
                            ui.allocate_exact_size(Vec2::new(30.0, 22.0), Sense::click());
                        let btn_resp = btn_resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Expandir categorias");
                        ui.painter().rect(
                            btn_rect,
                            CornerRadius::same(5),
                            if btn_resp.hovered() {
                                RAISED
                            } else {
                                Color32::from_rgb(20, 30, 40)
                            },
                            Stroke::new(
                                1.0,
                                if btn_resp.hovered() {
                                    ACCENT.gamma_multiply(0.6)
                                } else {
                                    BORDER
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        draw_double_chevron(
                            ui.painter(),
                            btn_rect,
                            false,
                            if btn_resp.hovered() {
                                ACCENT
                            } else {
                                SECONDARY
                            },
                        );
                        if btn_resp.clicked() {
                            self.ui.settings_sidebar_collapsed = false;
                        }
                    });
                    ui.add_space(4.0);
                } else {
                    ui.allocate_ui_with_layout(
                        Vec2::new(sidebar_w, 20.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            label(ui, "CATEGORIAS", MUTED, 10.0);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (btn_rect, btn_resp) =
                                    ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::click());
                                let btn_resp = btn_resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Retrair categorias");
                                ui.painter().rect(
                                    btn_rect,
                                    CornerRadius::same(4),
                                    if btn_resp.hovered() {
                                        RAISED
                                    } else {
                                        Color32::TRANSPARENT
                                    },
                                    Stroke::new(
                                        1.0,
                                        if btn_resp.hovered() {
                                            ACCENT.gamma_multiply(0.55)
                                        } else {
                                            Color32::TRANSPARENT
                                        },
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                draw_double_chevron(
                                    ui.painter(),
                                    btn_rect,
                                    true,
                                    if btn_resp.hovered() { ACCENT } else { MUTED },
                                );
                                if btn_resp.clicked() {
                                    self.ui.settings_sidebar_collapsed = true;
                                }
                            });
                        },
                    );
                    ui.add_space(4.0);
                }

                for tab in SettingsTab::ALL {
                    let selected = self.ui.settings_tab == tab;
                    let item_w = if collapsed { 36.0 } else { sidebar_w - 2.0 };
                    let (tab_rect, tab_resp) =
                        ui.allocate_exact_size(Vec2::new(item_w, 28.0), Sense::click());
                    let mut tab_resp = tab_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if collapsed {
                        tab_resp = tab_resp.on_hover_text(tab.label());
                    }
                    let fill = if selected {
                        Color32::from_rgb(28, 54, 68)
                    } else if tab_resp.hovered() {
                        RAISED
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if selected {
                        Stroke::new(1.0, ACCENT.gamma_multiply(0.7))
                    } else {
                        Stroke::NONE
                    };
                    ui.painter().rect(
                        tab_rect,
                        CornerRadius::same(6),
                        fill,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                    if selected {
                        let bar = Rect::from_min_size(
                            Pos2::new(tab_rect.left() + 2.5, tab_rect.top() + 6.0),
                            Vec2::new(2.5, tab_rect.height() - 12.0),
                        );
                        ui.painter().rect_filled(bar, CornerRadius::same(2), ACCENT);
                    }
                    let icon = match tab {
                        SettingsTab::General => Icon::Settings,
                        SettingsTab::Editor => Icon::Code,
                        SettingsTab::Themes => Icon::LayoutGrid,
                        SettingsTab::Shortcuts => Icon::SymbolMethod,
                    };
                    let icon_color = if selected { ACCENT } else { SECONDARY };
                    if collapsed {
                        let icon_rect =
                            Rect::from_center_size(tab_rect.center(), Vec2::splat(14.0));
                        icons::draw(ui.painter(), icon_rect, icon, icon_color);
                    } else {
                        let icon_rect = Rect::from_center_size(
                            Pos2::new(tab_rect.left() + 18.0, tab_rect.center().y),
                            Vec2::splat(13.5),
                        );
                        let fg = if selected { TEXT } else { SECONDARY };
                        icons::draw(ui.painter(), icon_rect, icon, icon_color);
                        let text_x = tab_rect.left() + 32.0;
                        let max_text_w = (tab_rect.right() - text_x - 6.0).max(20.0);
                        let mut job = egui::text::LayoutJob::single_section(
                            tab.label().to_owned(),
                            egui::TextFormat {
                                font_id: FontId::proportional(12.5),
                                color: fg,
                                ..Default::default()
                            },
                        );
                        job.wrap = egui::text::TextWrapping {
                            max_width: max_text_w,
                            max_rows: 1,
                            break_anywhere: true,
                            overflow_character: Some('…'),
                        };
                        let galley = ui.fonts_mut(|f| f.layout_job(job));
                        ui.painter().galley(
                            Pos2::new(text_x, tab_rect.center().y - galley.size().y * 0.5),
                            galley,
                            fg,
                        );
                    }
                    if tab_resp.clicked() {
                        self.ui.settings_tab = tab;
                        self.ui.recording_shortcut = None;
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.add_space(2.0);
                    let card_text = if collapsed {
                        APP_VERSION.to_owned()
                    } else if sidebar_w < 138.0 {
                        format!("v{APP_VERSION}")
                    } else {
                        format!("Black Hole IDE v{APP_VERSION}")
                    };
                    let card_w = if collapsed { 36.0 } else { sidebar_w - 2.0 };
                    let card_btn = egui::Button::new(
                        RichText::new(card_text)
                            .size(if collapsed { 9.5 } else { 11.0 })
                            .color(SECONDARY),
                    )
                    .fill(Color32::from_rgb(20, 30, 40))
                    .stroke(Stroke::new(
                        1.0,
                        if unseen_changelog {
                            SUCCESS.gamma_multiply(0.55)
                        } else {
                            BORDER
                        },
                    ))
                    .corner_radius(6.0)
                    .min_size(Vec2::new(card_w, 24.0));
                    if ui
                        .add(card_btn)
                        .on_hover_text(format!(
                            "Black Hole IDE v{APP_VERSION} — Abrir histórico de versões (Changelog)"
                        ))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_changelog = true;
                    }
                });
            });

            // Divisor arrastável para retrair ou aumentar categorias
            ui.scope_builder(egui::UiBuilder::new().max_rect(split_rect_area), |ui| {
                let (split_rect, split_resp) =
                    ui.allocate_exact_size(Vec2::new(splitter_w, body_h), Sense::click_and_drag());
                let split_resp = split_resp
                    .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                    .on_hover_text(
                        "Arrastar para ajustar categorias · Duplo clique para retrair/expandir",
                    );
                let split_color = if split_resp.dragged() {
                    ACCENT
                } else if split_resp.hovered() {
                    ACCENT.gamma_multiply(0.7)
                } else {
                    BORDER
                };
                let split_stroke_w = if split_resp.hovered() || split_resp.dragged() {
                    2.0
                } else {
                    1.0
                };
                ui.painter().vline(
                    split_rect.center().x,
                    split_rect.y_range(),
                    Stroke::new(split_stroke_w, split_color),
                );
                if split_resp.dragged() {
                    let dx = split_resp.drag_delta().x;
                    if collapsed {
                        if dx > 3.0 {
                            self.ui.settings_sidebar_collapsed = false;
                            self.ui.settings_sidebar_width = 132.0_f32.min(max_sidebar_w);
                        }
                    } else if dx.abs() > 0.0 {
                        let next_w = self.ui.settings_sidebar_width + dx;
                        if next_w < 84.0 {
                            self.ui.settings_sidebar_collapsed = true;
                        } else {
                            self.ui.settings_sidebar_width = next_w.clamp(116.0, max_sidebar_w);
                        }
                    }
                } else if split_resp.double_clicked() {
                    if collapsed {
                        self.ui.settings_sidebar_collapsed = false;
                        self.ui.settings_sidebar_width = 152.0_f32.min(max_sidebar_w);
                    } else {
                        self.ui.settings_sidebar_collapsed = true;
                    }
                }
            });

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
                    Color32::from_rgb(17, 25, 34),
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
                                    self.settings_tab_general(ui, &mut draft, &mut pick_jdk_folder);
                                }
                                SettingsTab::Editor => {
                                    settings_tab_editor(ui, &mut draft);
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
                        label(ui, "● Alterações não salvas", WARNING, 11.5);
                    } else if saved_recently {
                        label(ui, "✓ Configurações salvas", SUCCESS, 11.5);
                    } else {
                        label(ui, format!("Versão {APP_VERSION}"), MUTED, 11.0);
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
                            RichText::new("Cancelar").size(11.5).color(SECONDARY),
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

    fn capture_shortcut_input(
        &mut self,
        ctx: &egui::Context,
        draft: &mut SettingsDraft,
        recording_action: ShortcutAction,
    ) {
        // Evita que Enter ou Espaço acionem botões em foco durante a gravação do atalho.
        ctx.memory_mut(|m| {
            if let Some(focused) = m.focused() {
                m.surrender_focus(focused);
            }
        });

        let events = ctx.input(|i| i.events.clone());
        let live_mods = ctx.input(|i| i.modifiers);
        if self.ui.shortcut_recorder.keys.is_empty() {
            self.ui.shortcut_recorder.ctrl = live_mods.ctrl || live_mods.command;
            self.ui.shortcut_recorder.shift = live_mods.shift;
            self.ui.shortcut_recorder.alt = live_mods.alt;
        }

        let mut cancel_recording = false;
        let mut any_recorded_released = false;

        for event in events {
            match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => {
                    let ctrl = modifiers.ctrl || modifiers.command;
                    if key == Key::Escape
                        && !ctrl
                        && !modifiers.shift
                        && !modifiers.alt
                        && self.ui.shortcut_recorder.keys.is_empty()
                    {
                        cancel_recording = true;
                        break;
                    }
                    if is_modifier_key(key) {
                        self.ui.shortcut_recorder.ctrl |=
                            ctrl || matches!(key, Key::ControlLeft | Key::ControlRight);
                        self.ui.shortcut_recorder.shift |=
                            modifiers.shift || matches!(key, Key::ShiftLeft | Key::ShiftRight);
                        self.ui.shortcut_recorder.alt |=
                            modifiers.alt || matches!(key, Key::AltLeft | Key::AltRight);
                        continue;
                    }
                    self.ui.shortcut_recorder.ctrl |= ctrl;
                    self.ui.shortcut_recorder.shift |= modifiers.shift;
                    self.ui.shortcut_recorder.alt |= modifiers.alt;
                    if !self.ui.shortcut_recorder.keys.contains(&key)
                        && self.ui.shortcut_recorder.keys.len() < 3
                    {
                        self.ui.shortcut_recorder.keys.push(key);
                    }
                }
                egui::Event::Key {
                    key,
                    pressed: false,
                    ..
                } => {
                    if self.ui.shortcut_recorder.keys.contains(&key) {
                        any_recorded_released = true;
                    }
                }
                egui::Event::Cut => {
                    self.ui.shortcut_recorder.ctrl = true;
                    if !self.ui.shortcut_recorder.keys.contains(&Key::X)
                        && self.ui.shortcut_recorder.keys.len() < 3
                    {
                        self.ui.shortcut_recorder.keys.push(Key::X);
                    }
                }
                egui::Event::Copy => {
                    self.ui.shortcut_recorder.ctrl = true;
                    if !self.ui.shortcut_recorder.keys.contains(&Key::C)
                        && self.ui.shortcut_recorder.keys.len() < 3
                    {
                        self.ui.shortcut_recorder.keys.push(Key::C);
                    }
                }
                egui::Event::Paste(_) => {
                    self.ui.shortcut_recorder.ctrl = true;
                    if !self.ui.shortcut_recorder.keys.contains(&Key::V)
                        && self.ui.shortcut_recorder.keys.len() < 3
                    {
                        self.ui.shortcut_recorder.keys.push(Key::V);
                    }
                }
                _ => {}
            }
        }

        if cancel_recording {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            self.ui.recording_shortcut = None;
            self.ui.shortcut_recorder = ShortcutRecorder::default();
            return;
        }

        if !self.ui.shortcut_recorder.keys.is_empty() {
            let rec = &self.ui.shortcut_recorder;
            let all_released = !ctx.input(|i| rec.keys.iter().any(|k| i.key_down(*k)));
            if any_recorded_released || all_released {
                if let Some(binding) =
                    ShortcutBinding::from_keys(rec.ctrl, rec.shift, rec.alt, &rec.keys)
                {
                    let mods = binding.modifiers();
                    ctx.input_mut(|i| {
                        for k in binding.keys() {
                            i.consume_key(mods, k);
                        }
                    });
                    draft.preferences.shortcuts.set(recording_action, binding);
                }
                self.ui.recording_shortcut = None;
                self.ui.shortcut_recorder = ShortcutRecorder::default();
            } else {
                let mods = egui::Modifiers {
                    alt: rec.alt,
                    ctrl: rec.ctrl,
                    shift: rec.shift,
                    mac_cmd: false,
                    command: rec.ctrl,
                };
                ctx.input_mut(|i| {
                    for &k in &rec.keys {
                        i.consume_key(mods, k);
                    }
                });
            }
        }
    }

    fn settings_tab_general(
        &self,
        ui: &mut egui::Ui,
        draft: &mut SettingsDraft,
        pick_jdk_folder: &mut bool,
    ) {
        label(ui, "EXECUÇÃO JAVA (JDK 21)", MUTED, 11.0);
        ui.add_space(6.0);
        ui.checkbox(
            &mut draft.auto_save_run,
            "Salvar arquivos do projeto antes de executar",
        );
        ui.label(
            RichText::new(
                "Quando desligado (padrão), a IDE pergunta se você deseja salvar ou executar a última compilação válida.",
            )
            .size(12.0)
            .color(SECONDARY),
        );
        ui.add_space(10.0);

        label(ui, "Caminho do JDK 21 (JAVA_HOME)", TEXT, 13.0);
        match self.exec.runtime.jdk_status() {
            Ok(info) => {
                let mode = if self.exec.runtime.custom_jdk_home().is_some() {
                    "customizado"
                } else {
                    "automático"
                };
                ui.label(
                    RichText::new(format!(
                        "● Detectado ({mode}): JDK {} — {}",
                        info.version,
                        info.home.display()
                    ))
                    .size(11.5)
                    .color(SUCCESS),
                );
            }
            Err(error) => {
                ui.label(
                    RichText::new(format!("● {error}"))
                        .size(11.5)
                        .color(WARNING),
                );
            }
        }
        ui.add_space(4.0);
        ui.add(
            TextEdit::singleline(&mut draft.jdk_path_input)
                .hint_text("Detecção automática (C:\\Program Files\\Java\\jdk-21.0.10 / JAVA_HOME)")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Selecionar pasta…").clicked() {
                *pick_jdk_folder = true;
            }
            if ui.button("Usar automático").clicked() {
                draft.jdk_path_input.clear();
            }
        });
        ui.add_space(4.0);
        ui.checkbox(
            &mut draft.preferences.hide_class_files,
            "Esconder arquivos .class no Explorador e na busca rápida",
        );
        ui.checkbox(
            &mut draft.preferences.hide_black_hole_dir,
            "Esconder pasta .black-hole no Explorador e na busca rápida",
        );

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        label(ui, "PAINÉIS E BUSCA RÁPIDA", MUTED, 11.0);
        ui.add_space(4.0);
        ui.checkbox(&mut draft.explorer_open, "Mostrar painel do Explorador");
        ui.checkbox(&mut draft.console_open, "Mostrar painel de Console");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Escopo padrão da busca:");
            for mode in SearchScopeMode::ALL {
                let selected = draft.search_scope_mode == mode;
                let btn = egui::Button::new(
                    RichText::new(mode.label())
                        .size(12.0)
                        .strong()
                        .color(if selected { ACCENT } else { SECONDARY }),
                )
                .fill(if selected {
                    Color32::from_rgb(31, 61, 76)
                } else {
                    RAISED
                })
                .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
                .corner_radius(5.0);
                if ui
                    .add(btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    draft.search_scope_mode = mode;
                }
            }
        });

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        section_header_with_tag(ui, "COMPORTAMENTO DA IDE", "Preferências extras");
        ui.add_space(4.0);
        ui.checkbox(
            &mut draft.preferences.restore_last_workspace,
            "Restaurar último workspace automaticamente ao iniciar",
        );
        ui.checkbox(
            &mut draft.preferences.confirm_before_exit,
            "Confirmar antes de sair com alterações não salvas",
        );
        ui.checkbox(
            &mut draft.preferences.auto_save_on_focus_loss,
            "Salvar arquivos automaticamente ao alternar para outra janela",
        );
        ui.checkbox(
            &mut draft.preferences.show_execution_notifications,
            "Exibir notificações ao finalizar compilação e execução",
        );
        ui.checkbox(
            &mut draft.preferences.auto_check_updates,
            "Destacar aviso de novas versões e changelog nas Configurações",
        );
    }

    fn settings_tab_shortcuts(&mut self, ui: &mut egui::Ui, draft: &mut SettingsDraft) {
        ui.horizontal(|ui| {
            label(ui, "ATALHOS DO EDITOR E DA IDE", MUTED, 11.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Restaurar padrões").size(11.5).color(TEXT),
                        )
                        .fill(RAISED)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(5.0),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    draft.preferences.shortcuts.reset_all();
                    self.ui.recording_shortcut = None;
                }
            });
        });
        ui.add_space(4.0);
        ui.add(
            TextEdit::singleline(&mut self.ui.shortcut_filter)
                .hint_text("Filtrar ação ou atalho (ex: salvar, executar, F11, Ctrl+S)…")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);

        if let Some(recording_action) = self.ui.recording_shortcut {
            egui::Frame::new()
                .fill(Color32::from_rgb(24, 52, 66))
                .stroke(Stroke::new(1.0, ACCENT))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        label(
                            ui,
                            format!(
                                "Gravando atalho para '{}': pressione uma ou mais teclas (ex: F11, Ctrl+Enter, Ctrl+K+S) e solte. Esc cancela.",
                                recording_action.title()
                            ),
                            ACCENT,
                            12.0,
                        );
                    });
                });
            ui.add_space(6.0);
        }

        let needle = self.ui.shortcut_filter.trim().to_ascii_lowercase();
        for action in ShortcutAction::ALL {
            let binding = draft.preferences.shortcuts.get(action);
            let label_text = binding.format_label();
            if !needle.is_empty()
                && !action.title().to_ascii_lowercase().contains(&needle)
                && !action.description().to_ascii_lowercase().contains(&needle)
                && !label_text.to_ascii_lowercase().contains(&needle)
            {
                continue;
            }

            let is_recording = self.ui.recording_shortcut == Some(action);
            let is_default = draft.preferences.shortcuts.is_default(action);
            let conflict = draft.preferences.shortcuts.conflict_for(action);

            egui::Frame::new()
                .fill(if is_recording {
                    Color32::from_rgb(24, 48, 60)
                } else {
                    SURFACE
                })
                .stroke(Stroke::new(
                    1.0,
                    if is_recording {
                        ACCENT
                    } else if conflict.is_some() {
                        WARNING.gamma_multiply(0.7)
                    } else {
                        BORDER
                    },
                ))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    let row_w = ui.available_width();
                    let reserve_w = if is_default { 114.0 } else { 184.0 };
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width((row_w - reserve_w).max(120.0));
                            ui.label(
                                RichText::new(action.title())
                                    .size(12.5)
                                    .strong()
                                    .color(TEXT),
                            );
                            ui.label(
                                RichText::new(action.description())
                                    .size(11.0)
                                    .color(SECONDARY),
                            );
                            if let Some(other) = conflict {
                                ui.label(
                                    RichText::new(format!("⚠ Conflito com '{}'", other.title()))
                                        .size(11.0)
                                        .color(WARNING),
                                );
                            }
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let pill_text = if is_recording {
                                format_live_recording_label(&self.ui.shortcut_recorder)
                            } else {
                                label_text.clone()
                            };
                            let key_btn = egui::Button::new(
                                RichText::new(pill_text)
                                    .monospace()
                                    .size(11.5)
                                    .strong()
                                    .color(if is_recording { CANVAS } else { ACCENT }),
                            )
                            .fill(if is_recording {
                                ACCENT
                            } else {
                                Color32::from_rgb(20, 34, 46)
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if is_recording {
                                    ACCENT
                                } else {
                                    ACCENT.gamma_multiply(0.55)
                                },
                            ))
                            .corner_radius(5.0)
                            .min_size(Vec2::new(98.0, 24.0));
                            if ui
                                .add(key_btn)
                                .on_hover_text("Clique para alterar este atalho")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.ui.recording_shortcut =
                                    if is_recording { None } else { Some(action) };
                                self.ui.shortcut_recorder = ShortcutRecorder::default();
                            }

                            if !is_default
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Restaurar").size(11.0).color(SECONDARY),
                                        )
                                        .fill(RAISED)
                                        .stroke(Stroke::new(1.0, BORDER))
                                        .corner_radius(5.0)
                                        .min_size(Vec2::new(62.0, 24.0)),
                                    )
                                    .on_hover_text(format!(
                                        "Voltar para {}",
                                        action.default_binding().format_label()
                                    ))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                            {
                                draft.preferences.shortcuts.reset_one(action);
                                if is_recording {
                                    self.ui.recording_shortcut = None;
                                }
                            }
                        });
                    });
                });
            ui.add_space(3.0);
        }
    }

    pub(super) fn changelog_modal_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.changelog_open {
            return;
        }
        let mut close_modal = false;
        let modal_w = (ctx.content_rect().width() - 48.0).clamp(380.0, 620.0);
        egui::Modal::new(egui::Id::unique("changelog-modal")).show(ctx, |ui| {
            ui.set_width(modal_w);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.heading("Changelog — Black Hole IDE");
                    label(
                        ui,
                        "Histórico de recursos, melhorias e correções por versão.",
                        SECONDARY,
                        12.0,
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (x_rect, x_resp) =
                        ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
                    let x_resp = x_resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Fechar (Esc)");
                    draw_header_icon_button(ui.painter(), x_rect, &x_resp, true, |p, r, fg| {
                        icons::draw(p, r.shrink(4.0), Icon::Close, fg);
                    });
                    if x_resp.clicked() {
                        close_modal = true;
                    }

                    egui::Frame::new()
                        .fill(Color32::from_rgb(24, 58, 52))
                        .stroke(Stroke::new(1.0, SUCCESS.gamma_multiply(0.7)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            label(ui, format!("v{APP_VERSION}"), SUCCESS, 11.5);
                        });
                });
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            egui::ScrollArea::vertical()
                .id_salt("changelog-scroll")
                .max_width(modal_w)
                .max_height((ctx.content_rect().height() - 160.0).clamp(240.0, 480.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let cards_w = (ui.available_width() - 12.0).max(240.0);
                    let card_inner_w = (cards_w - 22.0).max(200.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(cards_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            for (idx, release) in CHANGELOG_RELEASES.iter().enumerate() {
                                let is_current = release.version == APP_VERSION;
                                egui::Frame::new()
                                    .fill(if is_current {
                                        Color32::from_rgb(20, 32, 44)
                                    } else {
                                        Color32::from_rgb(17, 25, 34)
                                    })
                                    .stroke(Stroke::new(
                                        1.0,
                                        if is_current {
                                            ACCENT.gamma_multiply(0.65)
                                        } else {
                                            BORDER
                                        },
                                    ))
                                    .corner_radius(7)
                                    .inner_margin(egui::Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_width(card_inner_w);
                                        ui.set_max_width(card_inner_w);
                                        ui.scope(|ui| {
                                            ui.set_max_width(card_inner_w);
                                            ui.horizontal_wrapped(|ui| {
                                                egui::Frame::new()
                                                    .fill(if is_current {
                                                        ACCENT.gamma_multiply(0.2)
                                                    } else {
                                                        RAISED
                                                    })
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        if is_current { ACCENT } else { BORDER },
                                                    ))
                                                    .corner_radius(5)
                                                    .inner_margin(egui::Margin::symmetric(7, 2))
                                                    .show(ui, |ui| {
                                                        label(
                                                            ui,
                                                            format!("v{}", release.version),
                                                            if is_current { ACCENT } else { TEXT },
                                                            11.5,
                                                        );
                                                    });
                                                if is_current {
                                                    egui::Frame::new()
                                                        .fill(Color32::from_rgb(24, 58, 52))
                                                        .corner_radius(5)
                                                        .inner_margin(egui::Margin::symmetric(6, 2))
                                                        .show(ui, |ui| {
                                                            label(ui, "ATUAL", SUCCESS, 10.0);
                                                        });
                                                }
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(release.title)
                                                            .size(13.0)
                                                            .strong()
                                                            .color(TEXT),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        label(ui, release.date, MUTED, 11.0);
                                                    },
                                                );
                                            });
                                        });
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(release.summary)
                                                    .size(12.0)
                                                    .color(SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                        for section in release.sections {
                                            ui.add_space(6.0);
                                            label(ui, section.title.to_uppercase(), ACCENT, 10.5);
                                            ui.add_space(2.0);
                                            for item in section.items {
                                                ui.horizontal_top(|ui| {
                                                    label(ui, "•", ACCENT, 12.0);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(*item)
                                                                .size(12.0)
                                                                .color(TEXT),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                            }
                                        }
                                    });
                                if idx + 1 < CHANGELOG_RELEASES.len() {
                                    ui.add_space(6.0);
                                }
                            }
                        },
                    );
                });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Fechar").size(12.0).strong().color(CANVAS),
                            )
                            .fill(ACCENT)
                            .corner_radius(6.0)
                            .min_size(Vec2::new(88.0, 26.0)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        close_modal = true;
                    }
                });
            });
        });

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            close_modal = true;
        }
        if close_modal {
            self.ui.changelog_open = false;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChangelogBannerAction {
    None,
    OpenChangelog,
    Dismiss,
}

fn draw_changelog_banner(ui: &mut egui::Ui, width: f32) -> ChangelogBannerAction {
    let latest = latest_release();
    let banner_h = 54.0;
    let (rect, banner_resp) = ui.allocate_exact_size(Vec2::new(width, banner_h), Sense::click());

    let close_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 26.0, rect.top() + 7.0),
        Vec2::new(18.0, 18.0),
    );
    let close_resp = ui
        .interact(
            close_rect,
            ui.scope_id().with("changelog-banner-dismiss"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Dispensar aviso desta versão");

    let banner_hovered = banner_resp.hovered() && !close_resp.hovered();
    let banner_resp = banner_resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Clique para abrir o Changelog completo desta versão");

    let fill = if banner_hovered {
        Color32::from_rgb(24, 62, 54)
    } else {
        Color32::from_rgb(18, 50, 44)
    };
    let stroke_color = if banner_hovered {
        SUCCESS
    } else {
        SUCCESS.gamma_multiply(0.75)
    };

    ui.painter().rect(
        rect,
        CornerRadius::same(7),
        fill,
        Stroke::new(1.0, stroke_color),
        egui::StrokeKind::Inside,
    );

    let badge_text = format!("NOVA VERSÃO · v{}", latest.version);
    let badge_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 10.0, rect.top() + 7.0),
        Vec2::new(136.0, 17.0),
    );
    ui.painter().rect(
        badge_rect,
        CornerRadius::same(4),
        SUCCESS.gamma_multiply(0.18),
        Stroke::new(1.0, SUCCESS.gamma_multiply(0.65)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        badge_text,
        FontId::proportional(10.0),
        SUCCESS,
    );

    let title_x = badge_rect.right() + 8.0;
    let title_max_w = (close_rect.left() - title_x - 8.0).max(40.0);
    let mut title_job = egui::text::LayoutJob::single_section(
        latest.title.to_owned(),
        egui::TextFormat {
            font_id: FontId::proportional(12.5),
            color: TEXT,
            ..Default::default()
        },
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: title_max_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.fonts_mut(|f| f.layout_job(title_job));
    ui.painter().galley(
        Pos2::new(title_x, badge_rect.center().y - title_galley.size().y * 0.5),
        title_galley,
        TEXT,
    );

    // Botão "X" para dispensar o aviso
    ui.painter().rect(
        close_rect,
        CornerRadius::same(4),
        if close_resp.hovered() {
            Color32::from_rgb(38, 86, 75)
        } else {
            Color32::from_rgb(20, 60, 52)
        },
        Stroke::new(
            1.0,
            if close_resp.hovered() {
                SUCCESS
            } else {
                SUCCESS.gamma_multiply(0.45)
            },
        ),
        egui::StrokeKind::Inside,
    );
    icons::draw(
        ui.painter(),
        close_rect.shrink(3.5),
        Icon::Close,
        if close_resp.hovered() { TEXT } else { SUCCESS },
    );

    let cta_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 118.0, rect.bottom() - 24.0),
        Vec2::new(108.0, 19.0),
    );
    ui.painter().rect(
        cta_rect,
        CornerRadius::same(5),
        Color32::from_rgb(24, 70, 62),
        Stroke::new(1.0, SUCCESS.gamma_multiply(0.75)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        cta_rect.center(),
        egui::Align2::CENTER_CENTER,
        "Ver changelog →",
        FontId::proportional(10.5),
        SUCCESS,
    );

    let teaser_x = rect.left() + 10.0;
    let teaser_max_w = (cta_rect.left() - teaser_x - 8.0).max(40.0);
    let mut teaser_job = egui::text::LayoutJob::single_section(
        latest.banner_teaser.to_owned(),
        egui::TextFormat {
            font_id: FontId::proportional(11.0),
            color: SECONDARY,
            ..Default::default()
        },
    );
    teaser_job.wrap = egui::text::TextWrapping {
        max_width: teaser_max_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let teaser_galley = ui.fonts_mut(|f| f.layout_job(teaser_job));
    ui.painter().galley(
        Pos2::new(teaser_x, cta_rect.center().y - teaser_galley.size().y * 0.5),
        teaser_galley,
        SECONDARY,
    );

    if close_resp.clicked() {
        ChangelogBannerAction::Dismiss
    } else if banner_resp.clicked() {
        ChangelogBannerAction::OpenChangelog
    } else {
        ChangelogBannerAction::None
    }
}

fn settings_tab_editor(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    label(ui, "TIPOGRAFIA E LEITURA", MUTED, 11.0);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Tamanho do código:");
        ui.add(egui::Slider::new(&mut draft.font_size, 12.0..=22.0).suffix(" px"));
    });
    ui.add_space(4.0);

    // Prévia ao vivo do tamanho da fonte
    egui::Frame::new()
        .fill(EDITOR)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("public static void main(String[] args) { System.out.println(\"Black Hole\"); }")
                    .font(FontId::monospace(draft.font_size.clamp(12.0, 22.0)))
                    .color(ACCENT),
            );
        });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    section_header_with_tag(
        ui,
        "FORMATAÇÃO E COMPORTAMENTO DO EDITOR",
        "Preferências extras",
    );
    ui.add_space(4.0);

    ui.horizontal_wrapped(|ui| {
        ui.label("Tamanho da tabulação:");
        for size in [2_u8, 4, 8] {
            let selected = draft.preferences.tab_size == size;
            let btn = egui::Button::new(
                RichText::new(format!("{size} espaços"))
                    .size(11.5)
                    .color(if selected { ACCENT } else { SECONDARY }),
            )
            .fill(if selected {
                Color32::from_rgb(31, 61, 76)
            } else {
                RAISED
            })
            .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
            .corner_radius(5.0);
            if ui
                .add(btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                draft.preferences.tab_size = size;
            }
        }
    });
    ui.add_space(3.0);
    ui.checkbox(
        &mut draft.preferences.insert_spaces,
        "Inserir espaços em vez de caractere Tab",
    );
    ui.checkbox(
        &mut draft.preferences.word_wrap,
        "Quebra automática de linha (Word Wrap)",
    );
    ui.checkbox(
        &mut draft.preferences.show_line_numbers,
        "Exibir números de linha na margem do editor",
    );
    ui.checkbox(
        &mut draft.preferences.highlight_current_line,
        "Destacar a linha atual do cursor",
    );
    ui.checkbox(
        &mut draft.preferences.auto_close_brackets,
        "Fechar automaticamente parênteses, chaves e aspas",
    );
    ui.checkbox(
        &mut draft.preferences.trim_trailing_whitespace,
        "Remover espaços extras no fim das linhas ao salvar",
    );
    ui.checkbox(
        &mut draft.preferences.format_on_save,
        "Formatar código Java automaticamente ao salvar",
    );
}

fn settings_tab_themes(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    label(ui, "SELEÇÃO DE TEMA", MUTED, 11.0);
    ui.add_space(3.0);
    label(
        ui,
        "Atualmente a IDE conta com o tema Obsidian / Glacier. Novos temas serão liberados em futuras atualizações.",
        SECONDARY,
        11.5,
    );
    ui.add_space(6.0);

    for spec in THEME_CATALOG {
        let is_selected = spec.id == Some(draft.preferences.theme_id);
        if draw_theme_preview_card(ui, spec, is_selected)
            && let Some(id) = spec.id
        {
            draft.preferences.theme_id = id;
        }
        ui.add_space(6.0);
    }

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(6.0);
    section_header_with_tag(ui, "AJUSTES VISUAIS DA INTERFACE", "Preferências extras");
    ui.add_space(4.0);
    ui.checkbox(
        &mut draft.preferences.glass_popups,
        "Efeito translúcido (glassmorphism) em menus e pop-ups",
    );
    ui.checkbox(
        &mut draft.preferences.accent_glow,
        "Realce ciano nos botões e bordas em foco",
    );
    ui.add_space(3.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Densidade da interface:");
        for density in UiDensity::ALL {
            let selected = draft.preferences.ui_density == density;
            let btn = egui::Button::new(
                RichText::new(density.label())
                    .size(11.5)
                    .color(if selected { ACCENT } else { SECONDARY }),
            )
            .fill(if selected {
                Color32::from_rgb(31, 61, 76)
            } else {
                RAISED
            })
            .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
            .corner_radius(5.0);
            if ui
                .add(btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                draft.preferences.ui_density = density;
            }
        }
    });
}

fn draw_theme_preview_card(ui: &mut egui::Ui, spec: &ThemeCardSpec, selected: bool) -> bool {
    let mut clicked = false;
    let card_frame = egui::Frame::new()
        .fill(if selected {
            Color32::from_rgb(22, 36, 48)
        } else {
            SURFACE
        })
        .stroke(Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected { ACCENT } else { BORDER },
        ))
        .corner_radius(7)
        .inner_margin(egui::Margin::same(8));

    let resp = card_frame
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            ui.set_width(avail_w);
            ui.horizontal(|ui| {
                // Miniatura visual responsiva do tema
                let preview_w = (avail_w * 0.33).clamp(108.0, 158.0);
                let preview_h = (preview_w * 0.56).round();
                let (preview_rect, _) =
                    ui.allocate_exact_size(Vec2::new(preview_w, preview_h), Sense::hover());
                paint_theme_mini_preview(ui.painter(), preview_rect, spec);

                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(spec.name)
                                .size(13.5)
                                .strong()
                                .color(if spec.available { TEXT } else { SECONDARY }),
                        );
                        if selected {
                            egui::Frame::new()
                                .fill(spec.accent.gamma_multiply(0.18))
                                .stroke(Stroke::new(1.0, spec.accent))
                                .corner_radius(4)
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    label(ui, "ATIVO", spec.accent, 10.0);
                                });
                        } else if !spec.available {
                            egui::Frame::new()
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(4)
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    label(ui, "EM BREVE", MUTED, 10.0);
                                });
                        }
                    });
                    ui.add_space(2.0);
                    label(ui, spec.subtitle, SECONDARY, 11.5);
                    ui.add_space(6.0);
                    // Paleta de cores do tema
                    ui.horizontal_wrapped(|ui| {
                        label(ui, "Paleta:", MUTED, 11.0);
                        for color in [
                            spec.canvas,
                            spec.editor,
                            spec.surface,
                            spec.accent,
                            spec.success,
                            spec.warning,
                            spec.error,
                        ] {
                            let (sw_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                            ui.painter().rect(
                                sw_rect,
                                CornerRadius::same(4),
                                color,
                                Stroke::new(1.0, spec.border),
                                egui::StrokeKind::Inside,
                            );
                        }
                    });
                });
            });
        })
        .response;

    if spec.available {
        let click_resp = ui
            .interact(
                resp.rect,
                ui.scope_id().with(("theme-card", spec.name)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        clicked = click_resp.clicked();
    }
    clicked
}

fn paint_theme_mini_preview(painter: &egui::Painter, rect: Rect, spec: &ThemeCardSpec) {
    painter.rect(
        rect,
        CornerRadius::same(6),
        spec.canvas,
        Stroke::new(1.0, spec.border),
        egui::StrokeKind::Inside,
    );

    let scale_x = (rect.width() / 166.0).clamp(0.65, 1.0);
    let scale_y = (rect.height() / 92.0).clamp(0.65, 1.0);

    // Barra superior mini
    let top_h = (14.0 * scale_y).round();
    let top_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + top_h));
    painter.rect_filled(
        top_rect,
        CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        },
        spec.surface,
    );
    for (idx, dot_color) in [spec.error, spec.warning, spec.success]
        .into_iter()
        .enumerate()
    {
        painter.circle_filled(
            Pos2::new(
                top_rect.left() + 8.0 * scale_x + idx as f32 * 7.5 * scale_x,
                top_rect.center().y,
            ),
            2.1 * scale_x,
            dot_color,
        );
    }
    // Pill executar na barra
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(top_rect.right() - 25.0 * scale_x, top_rect.top() + 3.0),
            Vec2::new(20.0 * scale_x, (top_h - 6.0).max(5.0)),
        ),
        CornerRadius::same(2),
        spec.accent,
    );

    // Sidebar esquerda mini
    let status_h = (10.0 * scale_y).round();
    let side_w = (38.0 * scale_x).round();
    let side_rect = Rect::from_min_max(
        Pos2::new(rect.left(), top_rect.bottom()),
        Pos2::new(rect.left() + side_w, rect.bottom() - status_h),
    );
    painter.rect_filled(
        side_rect,
        CornerRadius::ZERO,
        spec.surface.gamma_multiply(0.85),
    );
    for row in 0..4 {
        let y = side_rect.top() + (8.0 + row as f32 * 10.5) * scale_y;
        let w = (if row == 1 { 22.0 } else { 16.0 }) * scale_x;
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(side_rect.left() + 6.0 * scale_x, y),
                Vec2::new(w, 3.8),
            ),
            CornerRadius::same(2),
            if row == 1 {
                spec.accent
            } else {
                spec.secondary.gamma_multiply(0.45)
            },
        );
    }

    // Editor mini
    let ed_rect = Rect::from_min_max(
        Pos2::new(side_rect.right() + 1.0, top_rect.bottom()),
        Pos2::new(rect.right(), rect.bottom() - status_h),
    );
    painter.rect_filled(ed_rect, CornerRadius::ZERO, spec.editor);

    // Linhas simuladas de código Java
    let code_lines: [(f32, &[(f32, Color32)]); 5] = [
        (10.0, &[(24.0, spec.accent), (34.0, spec.text)]),
        (
            22.0,
            &[
                (18.0, spec.secondary),
                (26.0, spec.warning),
                (28.0, spec.text),
            ],
        ),
        (34.0, &[(36.0, spec.success), (24.0, spec.text)]),
        (46.0, &[(22.0, spec.accent), (32.0, spec.secondary)]),
        (58.0, &[(14.0, spec.text)]),
    ];
    for (dy, segments) in code_lines {
        let mut x = ed_rect.left() + 8.0 * scale_x;
        for (w, color) in segments {
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(x, ed_rect.top() + dy * scale_y),
                    Vec2::new(*w * scale_x, 4.0 * scale_y),
                ),
                CornerRadius::same(2),
                *color,
            );
            x += (*w + 4.5) * scale_x;
        }
    }

    // Barra de status mini
    let status_rect =
        Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - status_h), rect.max);
    painter.rect_filled(
        status_rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 6,
            se: 6,
        },
        spec.raised,
    );
}

fn section_header_with_tag(ui: &mut egui::Ui, title: &str, tag: &str) {
    ui.horizontal_wrapped(|ui| {
        label(ui, title, MUTED, 11.0);
        egui::Frame::new()
            .fill(RAISED)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(4)
            .inner_margin(egui::Margin::symmetric(6, 1))
            .show(ui, |ui| {
                label(ui, tag, SECONDARY, 10.0);
            });
    });
}

fn draw_header_icon_button(
    painter: &egui::Painter,
    rect: Rect,
    resp: &egui::Response,
    is_close: bool,
    draw_icon: impl FnOnce(&egui::Painter, Rect, Color32),
) {
    let hovered = resp.hovered();
    let fill = if hovered {
        if is_close {
            Color32::from_rgb(82, 34, 44)
        } else {
            RAISED
        }
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if hovered {
        Stroke::new(
            1.0,
            if is_close {
                Color32::from_rgb(200, 92, 110)
            } else {
                ACCENT.gamma_multiply(0.55)
            },
        )
    } else {
        Stroke::NONE
    };
    painter.rect(
        rect,
        CornerRadius::same(4),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    let fg = if hovered { TEXT } else { SECONDARY };
    draw_icon(painter, rect, fg);
}

fn draw_window_maximize_icon(painter: &egui::Painter, rect: Rect, maximized: bool, color: Color32) {
    let stroke = Stroke::new(1.25, color);
    let c = rect.center();
    if maximized {
        // Ícone de restaurar (dois quadrados sobrepostos)
        let front = Rect::from_min_size(Pos2::new(c.x - 4.5, c.y - 2.5), Vec2::new(7.0, 7.0));
        let back_top = Pos2::new(c.x - 2.0, c.y - 4.5);
        let back_rt = Pos2::new(c.x + 4.5, c.y - 4.5);
        let back_rb = Pos2::new(c.x + 4.5, c.y + 2.0);
        painter.add(egui::Shape::line(
            vec![
                Pos2::new(back_top.x, front.top()),
                back_top,
                back_rt,
                back_rb,
                Pos2::new(front.right(), back_rb.y),
            ],
            stroke,
        ));
        painter.rect_stroke(
            front,
            CornerRadius::same(1),
            stroke,
            egui::StrokeKind::Inside,
        );
    } else {
        // Ícone de maximizar (quadrado único)
        let box_rect = Rect::from_center_size(c, Vec2::splat(9.0));
        painter.rect_stroke(
            box_rect,
            CornerRadius::same(1),
            stroke,
            egui::StrokeKind::Inside,
        );
        painter.hline(
            box_rect.left()..=box_rect.right(),
            box_rect.top() + 1.5,
            Stroke::new(1.8, color),
        );
    }
}

fn draw_double_chevron(painter: &egui::Painter, rect: Rect, left: bool, color: Color32) {
    let stroke = Stroke::new(1.3, color);
    let c = rect.center();
    let dir = if left { -1.0 } else { 1.0 };
    for offset in [-2.5_f32, 2.0] {
        let cx = c.x + offset;
        painter.add(egui::Shape::line(
            vec![
                Pos2::new(cx - dir * 2.2, c.y - 3.2),
                Pos2::new(cx + dir * 1.4, c.y),
                Pos2::new(cx - dir * 2.2, c.y + 3.2),
            ],
            stroke,
        ));
    }
}

fn is_modifier_key(key: Key) -> bool {
    matches!(
        key,
        Key::ControlLeft
            | Key::ControlRight
            | Key::ShiftLeft
            | Key::ShiftRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

fn format_live_recording_label(rec: &ShortcutRecorder) -> String {
    if !rec.ctrl && !rec.shift && !rec.alt && rec.keys.is_empty() {
        return "Pressione teclas…".to_owned();
    }
    if let Some(binding) = ShortcutBinding::from_keys(rec.ctrl, rec.shift, rec.alt, &rec.keys) {
        return format!("{}…", binding.format_label());
    }
    let mut parts = Vec::new();
    if rec.ctrl {
        parts.push("Ctrl");
    }
    if rec.shift {
        parts.push("Shift");
    }
    if rec.alt {
        parts.push("Alt");
    }
    format!("{}+…", parts.join("+"))
}

use super::BlackHoleApp;
use crate::{
    icons::{self, Icon},
    runtime::RunState,
    settings::ShortcutAction,
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING,
        label,
    },
};
use eframe::egui::{self, Align, FontId, Layout, RichText, Sense, Stroke, Vec2};

impl BlackHoleApp {
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, SURFACE);
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 1., Stroke::new(1., BORDER));
        ui.horizontal_centered(|ui| {
            ui.add_space(16.);
            icons::logo(ui, 32.).on_hover_text("Black Hole");
            ui.add_space(12.);

            // Pill compacta do Workspace ativo (abre o dropdown de workspaces)
            let ws_active = self.workspace.active.is_some();
            let ws_name = self
                .workspace
                .active_name()
                .unwrap_or("Sessão temporária")
                .to_owned();
            let missing_count = self.workspace.missing_projects.len();
            let pill_max_w = if rect.width() < 1100. { 160. } else { 208. };
            let text_est = ws_name.chars().count() as f32 * 7.2 + 56.
                + if missing_count > 0 { 16. } else { 0. };
            let pill_w = text_est.clamp(112., pill_max_w);
            let (pill_rect, pill_resp) =
                ui.allocate_exact_size(Vec2::new(pill_w, 32.), Sense::click());
            self.workspace.dropdown_anchor = Some(pill_rect);
            let pill_tip = if ws_active {
                let loaded = self.explorer.projects.len();
                let libs = self.workspace.libs.len();
                if missing_count > 0 {
                    format!(
                        "Workspace: {ws_name}\n{loaded} carregado(s), {missing_count} ausente(s) · {libs} lib(s)\nClique para trocar ou gerenciar workspaces"
                    )
                } else {
                    format!(
                        "Workspace: {ws_name}\n{loaded} projeto(s) · {libs} lib(s)\nClique para trocar ou gerenciar workspaces"
                    )
                }
            } else {
                "Sessão temporária (sem workspace ativo)\nClique para trocar ou gerenciar workspaces"
                    .to_owned()
            };
            let pill_resp = pill_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(pill_tip);
            let pill_open = self.workspace.dropdown_open || self.workspace.manager_open;
            let pill_fill = if pill_open || pill_resp.hovered() {
                RAISED
            } else {
                EDITOR
            };
            let pill_stroke = if pill_open {
                Stroke::new(1., ACCENT)
            } else if pill_resp.hovered() {
                Stroke::new(1., ACCENT.gamma_multiply(0.55))
            } else {
                Stroke::new(1., BORDER)
            };
            ui.painter().rect(
                pill_rect,
                8.0,
                pill_fill,
                pill_stroke,
                egui::StrokeKind::Inside,
            );
            let pill_icon_rect = egui::Rect::from_center_size(
                egui::pos2(pill_rect.left() + 16., pill_rect.center().y),
                Vec2::splat(16.),
            );
            icons::draw(
                ui.painter(),
                pill_icon_rect,
                Icon::Workspace,
                if ws_active { ACCENT } else { SECONDARY },
            );
            let right_pad = if missing_count > 0 { 40. } else { 24. };
            let pill_text_x = pill_icon_rect.right() + 8.;
            let pill_text_w = (pill_rect.right() - pill_text_x - right_pad).max(36.);
            let mut pill_job = egui::text::LayoutJob::single_section(
                ws_name,
                egui::TextFormat {
                    font_id: FontId::proportional(12.0),
                    color: if ws_active { TEXT } else { SECONDARY },
                    ..Default::default()
                },
            );
            pill_job.wrap = egui::text::TextWrapping {
                max_width: pill_text_w,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let pill_galley = ui.fonts_mut(|f| f.layout_job(pill_job));
            ui.painter().galley(
                egui::pos2(
                    pill_text_x,
                    pill_rect.center().y - pill_galley.size().y * 0.5,
                ),
                pill_galley,
                TEXT,
            );
            if missing_count > 0 {
                let warn_rect = egui::Rect::from_center_size(
                    egui::pos2(pill_rect.right() - 28., pill_rect.center().y),
                    Vec2::splat(12.),
                );
                icons::draw(ui.painter(), warn_rect, Icon::StatusError, WARNING);
            }
            let chev_cx = pill_rect.right() - 12.;
            let chev_cy = pill_rect.center().y;
            let chev_color = if pill_resp.hovered() || pill_open {
                ACCENT
            } else {
                MUTED
            };
            let chev_pts = if self.workspace.dropdown_open {
                vec![
                    egui::pos2(chev_cx - 3.2, chev_cy + 1.6),
                    egui::pos2(chev_cx, chev_cy - 2.0),
                    egui::pos2(chev_cx + 3.2, chev_cy + 1.6),
                ]
            } else {
                vec![
                    egui::pos2(chev_cx - 3.2, chev_cy - 1.6),
                    egui::pos2(chev_cx, chev_cy + 2.0),
                    egui::pos2(chev_cx + 3.2, chev_cy - 1.6),
                ]
            };
            ui.painter()
                .add(egui::Shape::line(chev_pts, Stroke::new(1.5, chev_color)));
            if pill_resp.clicked() {
                if self.workspace.dropdown_open {
                    self.close_workspace_dropdown();
                } else {
                    self.open_workspace_dropdown(pill_rect);
                }
            }

            let right_controls_reserve = 140.;
            let max_search_for_space = (ui.available_width() - right_controls_reserve - 24.).max(180.);
            let search_width = (rect.width() * 0.34)
                .clamp(216., 420.)
                .min(max_search_for_space);
            let desired_left = rect.center().x - search_width * 0.5;
            let max_lead = (ui.available_width() - search_width - right_controls_reserve).max(12.);
            let lead_space = (desired_left - ui.cursor().left()).clamp(12., max_lead);
            ui.add_space(lead_space);
            let palette_key = self
                .ui
                .preferences
                .shortcuts
                .get(ShortcutAction::OpenPalette)
                .format_label();
            let (search_rect, response) =
                ui.allocate_exact_size(Vec2::new(search_width, 32.), Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    ui.is_enabled(),
                    format!("Buscar arquivo ou comando {palette_key}"),
                )
            });
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            let search_fill = if response.hovered() { RAISED } else { EDITOR };
            let search_stroke = if response.hovered() {
                Stroke::new(1., ACCENT.gamma_multiply(0.55))
            } else {
                Stroke::new(1., BORDER)
            };
            ui.painter().rect(
                search_rect,
                8.0,
                search_fill,
                search_stroke,
                egui::StrokeKind::Inside,
            );
            let search_icon_rect = egui::Rect::from_center_size(
                egui::pos2(search_rect.left() + 20., search_rect.center().y),
                Vec2::splat(16.),
            );
            icons::draw(ui.painter(), search_icon_rect, Icon::Search, MUTED);

            let keycap_galley = ui.fonts_mut(|f| {
                f.layout_no_wrap(palette_key, FontId::monospace(12.0), SECONDARY)
            });
            let keycap_w = keycap_galley.size().x + 12.;
            let keycap_rect = egui::Rect::from_center_size(
                egui::pos2(
                    search_rect.right() - 8. - keycap_w * 0.5,
                    search_rect.center().y,
                ),
                Vec2::new(keycap_w, 20.),
            );
            ui.painter().rect(
                keycap_rect,
                4.0,
                RAISED,
                Stroke::new(1., BORDER),
                egui::StrokeKind::Inside,
            );
            ui.painter().galley(
                egui::pos2(
                    keycap_rect.center().x - keycap_galley.size().x * 0.5,
                    keycap_rect.center().y - keycap_galley.size().y * 0.5,
                ),
                keycap_galley,
                SECONDARY,
            );

            let search_text_x = search_icon_rect.right() + 8.;
            let search_text_w = (keycap_rect.left() - 8. - search_text_x).max(24.);
            let mut search_job = egui::text::LayoutJob::single_section(
                "Buscar arquivo ou comando".to_owned(),
                egui::TextFormat {
                    font_id: FontId::proportional(12.0),
                    color: if response.hovered() { TEXT } else { SECONDARY },
                    ..Default::default()
                },
            );
            search_job.wrap = egui::text::TextWrapping {
                max_width: search_text_w,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let search_galley = ui.fonts_mut(|f| f.layout_job(search_job));
            ui.painter().galley(
                egui::pos2(
                    search_text_x,
                    search_rect.center().y - search_galley.size().y * 0.5,
                ),
                search_galley,
                SECONDARY,
            );
            if response.clicked() {
                self.open_palette();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(16.);
                let jdk_ok = !matches!(self.exec.runtime.cached_jdk_status(), Some(Err(_)))
                    || self
                        .editor
                        .target_document()
                        .is_some_and(|doc| doc.path.is_some());
                let has_target =
                    self.editor.target_document().is_some() || !self.explorer.projects.is_empty();
                let can_run = jdk_ok && has_target;
                let run_fg = if can_run { CANVAS } else { SECONDARY };
                let run_key = self
                    .ui
                    .preferences
                    .shortcuts
                    .get(ShortcutAction::Run)
                    .format_label();
                let settings_key = self
                    .ui
                    .preferences
                    .shortcuts
                    .get(ShortcutAction::OpenSettings)
                    .format_label();
                let run_resp = ui
                    .add_enabled_ui(can_run, |ui| {
                        let (run_rect, resp) =
                            ui.allocate_exact_size(Vec2::new(108., 32.), Sense::click());
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                ui.is_enabled(),
                                "Executar",
                            )
                        });
                        let run_fill = if !can_run {
                            RAISED
                        } else if resp.hovered() {
                            ACCENT.gamma_multiply(0.88)
                        } else {
                            ACCENT
                        };
                        let run_stroke = Stroke::new(1., if can_run { ACCENT } else { BORDER });
                        ui.painter().rect(
                            run_rect,
                            8.0,
                            run_fill,
                            run_stroke,
                            egui::StrokeKind::Inside,
                        );
                        let run_galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(
                                "Executar".to_owned(),
                                FontId::proportional(13.0),
                                run_fg,
                            )
                        });
                        let content_w = 16.0 + 8.0 + run_galley.size().x;
                        let start_x = run_rect.center().x - content_w * 0.5;
                        let play_rect = egui::Rect::from_center_size(
                            egui::pos2(start_x + 8.0, run_rect.center().y),
                            Vec2::splat(16.),
                        );
                        icons::draw(ui.painter(), play_rect, Icon::Play, run_fg);
                        ui.painter().galley(
                            egui::pos2(
                                play_rect.right() + 8.0,
                                run_rect.center().y - run_galley.size().y * 0.5,
                            ),
                            run_galley,
                            run_fg,
                        );
                        if can_run {
                            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                        } else {
                            resp
                        }
                    })
                    .inner
                    .on_hover_text(format!(
                        "Executar código Java · {run_key}\nInicia uma nova instância no Terminal"
                    ))
                    .on_disabled_hover_text(if !jdk_ok {
                        format!(
                            "JDK 21 não encontrado. Configure o caminho do JDK em Configurações ({settings_key})."
                        )
                    } else {
                        "Abra ou selecione um arquivo/projeto Java para executar.".to_owned()
                    });
                if run_resp.clicked() {
                    self.trigger_run();
                }
            });
        });
    }

    pub(super) fn rail(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter()
            .vline(rect.right() - 1., rect.y_range(), Stroke::new(1., BORDER));
        let explorer_key = self
            .ui
            .preferences
            .shortcuts
            .get(ShortcutAction::ToggleExplorer)
            .format_label();
        let palette_key = self
            .ui
            .preferences
            .shortcuts
            .get(ShortcutAction::OpenPalette)
            .format_label();
        let console_key = self
            .ui
            .preferences
            .shortcuts
            .get(ShortcutAction::ToggleConsole)
            .format_label();
        let settings_key = self
            .ui
            .preferences
            .shortcuts
            .get(ShortcutAction::OpenSettings)
            .format_label();
        let unseen_changelog = self.has_unseen_changelog();

        ui.vertical_centered(|ui| {
            ui.add_space(12.);
            if icons::button(
                ui,
                Icon::Files,
                &format!("Explorador · {explorer_key}"),
                self.ui.explorer_open,
            )
            .clicked()
            {
                self.ui.explorer_open = !self.ui.explorer_open;
                self.persist_active_workspace();
            }
            ui.add_space(8.);
            if icons::button(
                ui,
                Icon::Search,
                &format!("Buscar arquivos · {palette_key}"),
                self.ui.palette_open,
            )
            .clicked()
            {
                self.open_palette();
            }
            ui.add_space(8.);
            if icons::button(
                ui,
                Icon::Console,
                &format!("Console · {console_key}"),
                self.ui.console_open,
            )
            .clicked()
            {
                self.ui.console_open = !self.ui.console_open;
                self.editor.layout.ensure_console(self.ui.console_open);
                self.persist_active_workspace();
            }
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                ui.add_space(12.);
                let tip = if unseen_changelog {
                    format!("Configurações · {settings_key}\nNovidades da versão disponíveis")
                } else {
                    format!("Configurações · {settings_key}")
                };
                let settings_resp = icons::button(ui, Icon::Settings, &tip, self.ui.settings_open);
                if unseen_changelog {
                    let dot_center = egui::pos2(
                        settings_resp.rect.right() - 4.0,
                        settings_resp.rect.top() + 4.0,
                    );
                    ui.painter().circle_filled(dot_center, 3.0, SUCCESS);
                }
                if settings_resp.clicked() {
                    if self.ui.settings_open {
                        self.close_settings();
                    } else {
                        self.open_settings();
                    }
                }
            });
        });
    }

    pub(super) fn status_ui(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1., BORDER));
        let settings_key = self
            .ui
            .preferences
            .shortcuts
            .get(ShortcutAction::OpenSettings)
            .format_label();
        ui.horizontal_centered(|ui| {
            ui.add_space(12.);
            if let Some(Err(error)) = self.exec.runtime.cached_jdk_status() {
                let warn_resp = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.), Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 3.0, WARNING);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("JDK não configurado ({settings_key})"))
                                .size(12.)
                                .color(WARNING),
                        )
                        .selectable(false),
                    );
                });
                if ui
                    .interact(
                        warn_resp.response.rect,
                        ui.scope_id().with("status-jdk-missing"),
                        Sense::click(),
                    )
                    .on_hover_text(error)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.open_settings();
                }
            }
            let running_count = self
                .exec
                .instances
                .iter()
                .filter(|s| matches!(s.state, RunState::Preparing | RunState::Running { .. }))
                .count();
            if running_count > 0 {
                let active_badge = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    icons::draw_inline(ui, Icon::Play, 12., ACCENT);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{running_count} em execução"))
                                .size(12.)
                                .color(ACCENT),
                        )
                        .selectable(false),
                    );
                });
                let click_resp = ui
                    .interact(
                        active_badge.response.rect,
                        ui.scope_id().with("status-active-runs"),
                        Sense::click(),
                    )
                    .on_hover_text("Mostrar Terminal")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if click_resp.clicked() {
                    self.ui.console_open = true;
                    self.ui.problems_open = false;
                }
            }
            self.tools_hud_status_ui(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.);
                let active_doc = self
                    .editor
                    .active_index()
                    .map(|i| &self.editor.documents[i]);
                match active_doc.map(|d| &d.kind) {
                    Some(crate::documents::DocumentKind::Image {
                        format,
                        width,
                        height,
                        file_size,
                    }) => {
                        label(ui, "Somente leitura", MUTED, 12.);
                        ui.add_space(12.);
                        label(
                            ui,
                            super::media::format_file_size(*file_size),
                            SECONDARY,
                            12.,
                        );
                        if *width > 0 && *height > 0 {
                            ui.add_space(12.);
                            label(ui, format!("{width}×{height} px"), SECONDARY, 12.);
                        }
                        ui.add_space(12.);
                        label(ui, format.clone(), ACCENT, 12.);
                    }
                    Some(crate::documents::DocumentKind::Binary {
                        extension,
                        file_size,
                    }) => {
                        label(ui, "Binário", MUTED, 12.);
                        ui.add_space(12.);
                        label(
                            ui,
                            super::media::format_file_size(*file_size),
                            SECONDARY,
                            12.,
                        );
                        ui.add_space(12.);
                        label(ui, extension.clone(), SECONDARY, 12.);
                    }
                    _ => {
                        label(
                            ui,
                            format!("Ln {}, Col {}", self.editor.line, self.editor.column),
                            SECONDARY,
                            12.,
                        );
                        ui.add_space(12.);
                        let lang = active_doc.map(|d| d.language()).unwrap_or("—");
                        label(ui, lang, SECONDARY, 12.);
                        ui.add_space(12.);
                        let encoding = active_doc.map(|d| d.encoding_label()).unwrap_or("UTF-8");
                        label(ui, encoding, SECONDARY, 12.);
                    }
                }
                let pane_count = self.editor.layout.editor_pane_count();
                if pane_count > 1 {
                    ui.add_space(12.);
                    label(ui, format!("Split {pane_count}/16"), ACCENT, 12.);
                }
            });
        });
    }
}

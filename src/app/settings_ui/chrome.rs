use super::super::BlackHoleApp;
use super::super::state::SettingsTab;
use crate::{
    changelog::APP_VERSION,
    icons::{self, Icon},
    theme::{ACCENT, BORDER, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, TEXT, label},
};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, Vec2,
};

impl BlackHoleApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn settings_header_ui(
        &self,
        ui: &mut egui::Ui,
        header_rect: Rect,
        header_id: egui::Id,
        max_header_id: egui::Id,
        maximized: bool,
        toggle_maximize: &mut bool,
        action_cancel: &mut bool,
    ) {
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
                *toggle_maximize = true;
            } else if close_resp.clicked() {
                *action_cancel = true;
            } else if header_resp.double_clicked() && !max_resp.hovered() && !close_resp.hovered() {
                *toggle_maximize = true;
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
    }

    pub(super) fn settings_sidebar_and_splitter_ui(
        &mut self,
        ui: &mut egui::Ui,
        sidebar_rect: Rect,
        split_rect_area: Rect,
        max_sidebar_w: f32,
        unseen_changelog: bool,
        open_changelog: &mut bool,
    ) {
        let collapsed = self.ui.settings_sidebar_collapsed;
        let sidebar_w = sidebar_rect.width();
        let splitter_w = split_rect_area.width();
        let body_h = split_rect_area.height();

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
                        if btn_resp.hovered() { RAISED } else { EDITOR },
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
                        label(ui, "Categorias", MUTED, 12.0);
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
                    ACCENT.gamma_multiply(0.18)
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
                    SettingsTab::Assistant => Icon::SymbolKeyword,
                    SettingsTab::Templates => Icon::TemplatePrefix,
                    SettingsTab::Themes => Icon::LayoutGrid,
                    SettingsTab::Shortcuts => Icon::SymbolMethod,
                };
                let icon_color = if selected { ACCENT } else { SECONDARY };
                if collapsed {
                    let icon_rect = Rect::from_center_size(tab_rect.center(), Vec2::splat(14.0));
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
                let (card_rect, card_resp) =
                    ui.allocate_exact_size(Vec2::new(card_w, 24.0), Sense::click());
                let card_resp = card_resp
                    .on_hover_text(format!(
                        "Black Hole IDE v{APP_VERSION} — Abrir histórico de versões (Changelog)"
                    ))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect(
                    card_rect,
                    CornerRadius::same(6),
                    if card_resp.hovered() { RAISED } else { EDITOR },
                    Stroke::new(
                        1.0,
                        if unseen_changelog {
                            SUCCESS.gamma_multiply(0.55)
                        } else {
                            BORDER
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    card_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    card_text,
                    FontId::proportional(12.0),
                    if card_resp.hovered() { TEXT } else { SECONDARY },
                );
                if card_resp.clicked() {
                    *open_changelog = true;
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
    }
}

pub(super) fn draw_header_icon_button(
    painter: &egui::Painter,
    rect: Rect,
    resp: &egui::Response,
    is_close: bool,
    draw_icon: impl FnOnce(&egui::Painter, Rect, Color32),
) {
    let hovered = resp.hovered();
    let fill = if hovered {
        if is_close {
            ERROR.gamma_multiply(0.22)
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
                ERROR.gamma_multiply(0.8)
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

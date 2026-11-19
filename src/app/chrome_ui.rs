use super::BlackHoleApp;
use crate::{
    icons::{self, Icon},
    runtime::RunState,
    theme::{self, ACCENT, BORDER, CANVAS, MUTED, RAISED, SECONDARY, SURFACE, WARNING, label},
};
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Stroke, Vec2};

impl BlackHoleApp {
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        theme::gradient(ui.painter(), rect, Color32::from_rgb(30, 47, 61), SURFACE);
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 1., Stroke::new(1., BORDER));
        ui.horizontal_centered(|ui| {
            ui.add_space(16.);
            icons::logo(ui, 32.).on_hover_text("Black Hole");
            let search_width = (ui.available_width() - 220.).clamp(220., 440.);
            let desired_left = rect.center().x - search_width * 0.5;
            let max_lead = (ui.available_width() - search_width - 185.).max(16.);
            let lead_space = (desired_left - ui.cursor().left()).clamp(16., max_lead);
            ui.add_space(lead_space);
            let search_shadow = ui.painter().add(egui::Shape::Noop);
            let response = ui.add_sized(
                [search_width, 34.],
                egui::Button::new(
                    RichText::new("Buscar arquivo ou comando      Ctrl P")
                        .color(SECONDARY)
                        .size(12.),
                )
                .fill(Color32::from_rgb(18, 30, 41))
                .stroke(Stroke::new(1., Color32::from_rgb(57, 77, 92)))
                .corner_radius(7),
            );
            ui.painter().set(
                search_shadow,
                egui::Shape::Rect(
                    egui::epaint::Shadow {
                        offset: [2, 3],
                        blur: 8,
                        spread: 0,
                        color: Color32::from_black_alpha(95),
                    }
                    .as_shape(response.rect, 7),
                ),
            );
            ui.painter().hline(
                (response.rect.left() + 7.)..=(response.rect.right() - 7.),
                response.rect.bottom(),
                Stroke::new(1., Color32::from_rgba_unmultiplied(109, 148, 171, 35)),
            );
            if response.clicked() {
                self.ui.palette_open = true;
                self.ui.palette_focus = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.);
                let jdk_ok = self.exec.runtime.jdk_status().is_ok();
                let has_target =
                    self.editor.target_document().is_some() || !self.explorer.projects.is_empty();
                let can_run = jdk_ok && has_target;
                let run_shadow = ui.painter().add(egui::Shape::Noop);
                let run_fg = if can_run { CANVAS } else { SECONDARY };
                let run_fill = if can_run { ACCENT } else { RAISED };
                let run_button = egui::Button::new(
                    RichText::new("    Executar")
                        .size(13.)
                        .strong()
                        .color(run_fg),
                )
                .fill(run_fill)
                .stroke(Stroke::new(1., if can_run { ACCENT } else { BORDER }))
                .corner_radius(7)
                .min_size(Vec2::new(106., 34.));
                let run_resp = ui
                    .add_enabled(can_run, run_button)
                    .on_hover_text(
                        "Executar código Java · F5\nInicia uma nova instância no Terminal Nativo",
                    )
                    .on_disabled_hover_text(if !jdk_ok {
                        "JDK 21 não encontrado. Configure o caminho do JDK em Configurações (Ctrl+,)."
                    } else {
                        "Abra ou selecione um arquivo/projeto Java para executar."
                    });
                if can_run {
                    ui.painter().set(
                        run_shadow,
                        egui::Shape::Rect(
                            egui::epaint::Shadow {
                                offset: [2, 3],
                                blur: 8,
                                spread: 0,
                                color: Color32::from_black_alpha(110),
                            }
                            .as_shape(run_resp.rect, 7),
                        ),
                    );
                }
                let play_rect = egui::Rect::from_center_size(
                    egui::pos2(run_resp.rect.left() + 20., run_resp.rect.center().y),
                    Vec2::splat(16.),
                );
                icons::draw(ui.painter(), play_rect, Icon::Play, run_fg);
                if run_resp.clicked() {
                    self.trigger_run();
                }
                ui.add_space(6.);
                let save_shadow = ui.painter().add(egui::Shape::Noop);
                let save = icons::button(ui, Icon::Save, "Salvar · Ctrl+S", false);
                ui.painter().set(
                    save_shadow,
                    egui::Shape::Rect(
                        egui::epaint::Shadow {
                            offset: [2, 3],
                            blur: 6,
                            spread: 0,
                            color: Color32::from_black_alpha(110),
                        }
                        .as_shape(save.rect, 5),
                    ),
                );
                if save.clicked() && self.editor.active != 0 {
                    self.save_document(self.editor.active, false);
                }
            });
        });
    }

    pub(super) fn rail(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(12.);
            if icons::button(
                ui,
                Icon::Files,
                "Explorador · Ctrl+B",
                self.ui.explorer_open,
            )
            .clicked()
            {
                self.ui.explorer_open = !self.ui.explorer_open;
            }
            ui.add_space(10.);
            if icons::button(
                ui,
                Icon::Search,
                "Buscar arquivos · Ctrl+P",
                self.ui.palette_open,
            )
            .clicked()
            {
                self.ui.palette_open = true;
                self.ui.palette_focus = true;
            }
            ui.add_space(10.);
            if icons::button(
                ui,
                Icon::Console,
                "Console · Ctrl+J",
                self.ui.console_open,
            )
            .clicked()
            {
                self.ui.console_open = !self.ui.console_open;
            }
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                ui.add_space(12.);
                if icons::button(
                    ui,
                    Icon::Settings,
                    "Configurações",
                    self.ui.settings_open,
                )
                .clicked()
                {
                    self.ui.settings_open = !self.ui.settings_open;
                }
                ui.add_space(12.);
                ui.label(RichText::new("02").monospace().size(11.).color(MUTED))
                    .on_hover_text("Protótipo 02");
            });
        });
    }

    pub(super) fn status_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(12.);
            if let Err(error) = self.exec.runtime.jdk_status()
                && ui
                    .add(
                        egui::Button::new(
                            RichText::new("● JDK não configurado (Ctrl+,)")
                                .size(11.)
                                .color(WARNING),
                        )
                        .frame(false),
                    )
                    .on_hover_text(error)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                self.ui.settings_open = true;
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
                    icons::draw_inline(ui, Icon::Play, 11., ACCENT);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{running_count} em execução"))
                                .size(11.)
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
                    .on_hover_text("Mostrar Terminal Nativo")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if click_resp.clicked() {
                    self.ui.console_open = true;
                    self.ui.problems_open = false;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(13.);
                label(
                    ui,
                    format!("Ln {}, Col {}", self.editor.line, self.editor.column),
                    SECONDARY,
                    11.,
                );
                ui.add_space(10.);
                let lang = self
                    .editor
                    .active_index()
                    .map(|i| self.editor.documents[i].language())
                    .unwrap_or("—");
                label(ui, lang.to_uppercase(), SECONDARY, 11.);
                ui.add_space(10.);
                label(ui, "UTF-8", SECONDARY, 11.);
            });
        });
    }
}

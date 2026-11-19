use super::super::BlackHoleApp;
use super::presentation::{
    TerminalTabStatusKind, classify_terminal_tab, draw_slanted_guide_tab, format_elapsed,
};
use crate::{
    icons::{self, Icon},
    runtime::{RunState, StreamKind},
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT,
        WARNING, label,
    },
};
use eframe::egui::{
    self, Align, Color32, FontId, Key, Layout, RichText, Sense, Stroke, TextEdit, Vec2,
};
use std::time::Duration;

impl BlackHoleApp {
    pub(in crate::app) fn console_ui(&mut self, ui: &mut egui::Ui) {
        if self.exec.active_instance.is_none()
            || !self
                .exec
                .instances
                .iter()
                .any(|s| Some(s.id) == self.exec.active_instance)
        {
            self.exec.active_instance = self.exec.instances.last().map(|s| s.id);
        }

        let active_id = self.exec.active_instance;
        let active_is_running = active_id
            .and_then(|id| self.exec.instances.iter().find(|s| s.id == id))
            .is_some_and(|s| matches!(s.state, RunState::Preparing | RunState::Running { .. }));
        let any_running = self
            .exec
            .instances
            .iter()
            .any(|s| matches!(s.state, RunState::Preparing | RunState::Running { .. }));
        if any_running {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        let active_has_output = active_id
            .and_then(|id| self.exec.runtime.instance_output(id))
            .is_some_and(|out| !out.is_empty());

        let mut select_instance = None;
        let mut close_instance = None;
        let mut stop_clicked = false;
        let mut clear_clicked = false;
        let mut clear_history_clicked = false;

        let header_h = 30.0;
        let slant = 10.0;
        let header_rect =
            egui::Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), header_h));
        ui.painter().hline(
            header_rect.x_range(),
            header_rect.top(),
            Stroke::new(1., BORDER),
        );
        ui.painter().hline(
            header_rect.x_range(),
            header_rect.bottom() - 1.,
            Stroke::new(1., BORDER),
        );

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), header_h),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                let term_title = if self.exec.instances.is_empty() {
                    "Terminal".to_owned()
                } else {
                    format!("Terminal ({})", self.exec.instances.len())
                };
                let prob_count = if !self.exec.diagnostics.is_empty() {
                    self.exec.diagnostics.len()
                } else {
                    self.exec.history.len()
                };
                let prob_title = if prob_count == 0 {
                    "Problemas".to_owned()
                } else {
                    format!("Problemas ({prob_count})")
                };
                let prob_color = if !self.exec.diagnostics.is_empty() {
                    ERROR
                } else if self.ui.problems_open {
                    TEXT
                } else {
                    SECONDARY
                };

                let term_clicked = draw_slanted_guide_tab(
                    ui,
                    &term_title,
                    !self.ui.problems_open,
                    true,
                    header_h,
                    slant,
                    if !self.ui.problems_open {
                        TEXT
                    } else {
                        SECONDARY
                    },
                );
                if term_clicked {
                    self.ui.problems_open = false;
                }

                let prob_clicked = draw_slanted_guide_tab(
                    ui,
                    &prob_title,
                    self.ui.problems_open,
                    false,
                    header_h,
                    slant,
                    prob_color,
                );
                if prob_clicked {
                    self.ui.problems_open = true;
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    ui.add_space(4.);
                    if icons::button(ui, Icon::Close, "Recolher painel · Ctrl+J", false).clicked()
                    {
                        self.ui.console_open = false;
                    }
                    if self.ui.problems_open {
                        if !self.exec.history.is_empty()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Limpar histórico")
                                            .size(11.5)
                                            .color(SECONDARY),
                                    )
                                    .min_size(Vec2::new(98., 24.)),
                                )
                                .on_hover_text("Limpar histórico de execuções")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            clear_history_clicked = true;
                        }
                    } else if active_id.is_some() {
                        if ui
                            .add_enabled(
                                active_has_output,
                                egui::Button::new(
                                    RichText::new("Limpar").size(11.5).color(SECONDARY),
                                )
                                .min_size(Vec2::new(58., 24.)),
                            )
                            .on_hover_text("Limpar saída da instância ativa")
                            .clicked()
                        {
                            clear_clicked = true;
                        }
                        let stop_fg = if active_is_running { ERROR } else { SECONDARY };
                        let stop_fill = if active_is_running {
                            Color32::from_rgb(52, 28, 34)
                        } else {
                            SURFACE
                        };
                        let stop_stroke = if active_is_running { ERROR } else { BORDER };
                        let stop_btn = egui::Button::new(
                            RichText::new("   Parar").size(11.5).strong().color(stop_fg),
                        )
                        .fill(stop_fill)
                        .stroke(Stroke::new(1., stop_stroke))
                        .corner_radius(5)
                        .min_size(Vec2::new(68., 24.));
                        let stop_resp = ui
                            .add_enabled(active_is_running, stop_btn)
                            .on_hover_text("Encerrar processo Java desta instância")
                            .on_disabled_hover_text("Este processo já foi finalizado.");
                        let stop_icon_rect = egui::Rect::from_center_size(
                            egui::pos2(stop_resp.rect.left() + 14., stop_resp.rect.center().y),
                            Vec2::splat(12.),
                        );
                        icons::draw(ui.painter(), stop_icon_rect, Icon::Stop, stop_fg);
                        if stop_resp.clicked() {
                            stop_clicked = true;
                        }
                    }
                });
            },
        );

        if stop_clicked && let Some(id) = self.exec.active_instance {
            self.exec.runtime.stop_instance(id);
        }
        if clear_clicked && let Some(id) = self.exec.active_instance {
            self.exec.runtime.clear_instance_output(id);
        }
        if clear_history_clicked {
            self.exec.history.clear();
        }

        ui.add_space(6.);
        let body_height = ui.available_height().max(100.);

        if self.ui.problems_open {
            self.problems_tab_ui(ui, body_height);
            return;
        }

        let Some(active_id) = self.exec.active_instance else {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), body_height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.add_space(12.);
                    ui.horizontal(|ui| {
                        ui.add_space(14.);
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(36.), Sense::hover());
                        ui.painter().rect_filled(r, 8, RAISED);
                        icons::draw(ui.painter(), r, Icon::Console, SECONDARY);
                        ui.add_space(10.);
                        ui.vertical(|ui| {
                            label(ui, "Terminal Nativo Java pronto", TEXT, 13.);
                            ui.add_space(3.);
                            ui.label(
                                RichText::new(
                                    "Pressione Executar (F5) para compilar com javac e iniciar uma instância isolada.",
                                )
                                .size(12.)
                                .color(SECONDARY),
                            );
                        });
                    });
                },
            );
            return;
        };

        let Some(session_idx) = self.exec.instances.iter().position(|s| s.id == active_id) else {
            return;
        };

        let timing = self
            .exec
            .runtime
            .instance_timing(active_id)
            .unwrap_or_default();
        let meta_left = {
            let session = &self.exec.instances[session_idx];
            let build_str = session
                .build_number
                .map(|b| format!("Build #{b}"))
                .unwrap_or_else(|| "Build em preparação".to_owned());
            let pid_str = session
                .pid
                .map(|pid| format!(" · PID {pid}"))
                .unwrap_or_default();
            format!(
                "{} · {} · {}{}",
                session.project_name, session.main_class, build_str, pid_str
            )
        };
        let (status_badge, status_color) = match &self.exec.instances[session_idx].state {
            RunState::Preparing => ("● Preparando compilação…".to_owned(), WARNING),
            RunState::Running { .. } if timing.waiting_for_input => {
                ("● Aguardando entrada".to_owned(), ACCENT)
            }
            RunState::Running { .. } => ("● Em execução".to_owned(), SUCCESS),
            RunState::Exited { code: 0 } => ("● Concluído (código 0)".to_owned(), SUCCESS),
            RunState::Exited { code } => (format!("● Finalizado (código {code})"), ERROR),
            RunState::StoppedByUser => ("● Interrompido pelo usuário".to_owned(), WARNING),
            RunState::Failed { reason } => (format!("● {reason}"), ERROR),
        };
        let is_running = matches!(
            self.exec.instances[session_idx].state,
            RunState::Running { .. }
        );
        let show_stdin_bar = is_running && timing.waiting_for_input;
        let known_rev = self.exec.instances[session_idx].cached_output_rev;
        if let Some(fresh_buf) = self
            .exec
            .runtime
            .instance_output_if_changed(active_id, known_rev)
        {
            let session = &mut self.exec.instances[session_idx];
            session.cached_output_rev = Some(fresh_buf.revision());
            session.cached_output = std::sync::Arc::new(fresh_buf);
        }
        let output_buffer = std::sync::Arc::clone(&self.exec.instances[session_idx].cached_output);

        let total_w = ui.available_width();
        let right_w = 196.0_f32
            .clamp(175.0, (total_w * 0.28).max(175.0))
            .min(205.0);
        let divider_space = 12.0;
        let main_w = (total_w - right_w - divider_space).max(200.0);
        let mut send_line = None;

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            ui.allocate_ui_with_layout(
                Vec2::new(main_w, body_height),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(SURFACE)
                        .corner_radius(5)
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&meta_left).size(11.5).color(SECONDARY),
                                    )
                                    .truncate(),
                                );
                                if timing.started {
                                    let exec_str = format_elapsed(timing.program_elapsed);
                                    let real_str = format_elapsed(timing.real_elapsed);
                                    let exec_label = if timing.waiting_for_input {
                                        format!("· Exec {exec_str} (pausado)")
                                    } else {
                                        format!("· Exec {exec_str}")
                                    };
                                    ui.label(
                                        RichText::new(exec_label)
                                            .font(FontId::monospace(11.))
                                            .color(if timing.waiting_for_input {
                                                WARNING
                                            } else {
                                                ACCENT
                                            }),
                                    )
                                    .on_hover_text(
                                        "Tempo de execução do programa (pausa enquanto aguarda input)",
                                    );
                                    ui.label(
                                        RichText::new(format!("· Real {real_str}"))
                                            .font(FontId::monospace(11.))
                                            .color(SECONDARY),
                                    )
                                    .on_hover_text("Tempo real (total) desde o início da execução");
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    label(ui, status_badge, status_color, 11.5);
                                });
                            });
                        });

                    ui.add_space(5.);
                    let stdin_reserved = if show_stdin_bar { 46.0 } else { 0.0 };
                    let output_height = (ui.available_height() - stdin_reserved).max(52.);

                    egui::Frame::new()
                        .fill(EDITOR)
                        .stroke(Stroke::new(1., BORDER))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            let inner_h = (output_height - 14.).max(36.);
                            ui.set_min_height(inner_h);
                            ui.set_max_height(inner_h);
                            let mono_font = FontId::monospace(13.);
                            let row_height = ui.fonts_mut(|f| f.row_height(&mono_font)).max(15.);
                            let truncated_offset = usize::from(output_buffer.is_truncated());
                            let total_rows = truncated_offset + output_buffer.row_count();
                            egui::ScrollArea::both()
                                .id_salt(("terminal-output-scroll", active_id))
                                .max_height(inner_h)
                                .auto_shrink([false, false])
                                .stick_to_bottom(true)
                                .show_rows(ui, row_height, total_rows, |ui, row_range| {
                                    ui.spacing_mut().item_spacing.y = 2.;
                                    for row_idx in row_range {
                                        if output_buffer.is_truncated() && row_idx == 0 {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(
                                                        "[sistema] Saída anterior truncada para preservar o limite da sessão.",
                                                    )
                                                    .font(FontId::monospace(12.5))
                                                    .color(SECONDARY),
                                                )
                                                .wrap_mode(egui::TextWrapMode::Extend)
                                                .selectable(true),
                                            );
                                            continue;
                                        }
                                        let Some((stream, text, complete_line)) =
                                            output_buffer.row_at(row_idx - truncated_offset)
                                        else {
                                            continue;
                                        };
                                        if complete_line {
                                            let (line_text, color) = match stream {
                                                StreamKind::Stdout => {
                                                    (std::borrow::Cow::Borrowed(text), TEXT)
                                                }
                                                StreamKind::Stderr => {
                                                    (std::borrow::Cow::Borrowed(text), ERROR)
                                                }
                                                StreamKind::StdinEcho => {
                                                    (std::borrow::Cow::Owned(format!("> {text}")), ACCENT)
                                                }
                                                StreamKind::System => (
                                                    std::borrow::Cow::Owned(format!("[sistema] {text}")),
                                                    SECONDARY,
                                                ),
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(line_text.as_ref())
                                                        .font(mono_font.clone())
                                                        .color(color),
                                                )
                                                .wrap_mode(egui::TextWrapMode::Extend)
                                                .selectable(true),
                                            );
                                        } else {
                                            let color = match stream {
                                                StreamKind::Stderr => ERROR,
                                                _ => TEXT,
                                            };
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 2.;
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(text)
                                                            .font(mono_font.clone())
                                                            .color(color),
                                                    )
                                                    .wrap_mode(egui::TextWrapMode::Extend)
                                                    .selectable(true),
                                                );
                                                if is_running {
                                                    let (cursor_rect, _) = ui.allocate_exact_size(
                                                        Vec2::new(7., 14.),
                                                        Sense::hover(),
                                                    );
                                                    ui.painter()
                                                        .rect_filled(cursor_rect, 1, ACCENT);
                                                }
                                            });
                                        }
                                    }
                                });
                        });

                    if show_stdin_bar {
                        ui.add_space(6.);
                        egui::Frame::new()
                            .fill(SURFACE)
                            .stroke(Stroke::new(1., ACCENT.gamma_multiply(0.55)))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.;
                                    ui.label(
                                        RichText::new(">")
                                            .font(FontId::monospace(14.))
                                            .strong()
                                            .color(ACCENT),
                                    );
                                    let input_width = (ui.available_width() - 82.).max(80.);
                                    let session = &mut self.exec.instances[session_idx];
                                    let input_resp = ui.add(
                                        TextEdit::singleline(&mut session.stdin_input)
                                            .id(egui::Id::unique(("terminal-stdin", active_id)))
                                            .font(FontId::monospace(13.5))
                                            .hint_text(
                                                "Programa aguardando entrada — digite e pressione Enter…",
                                            )
                                            .desired_width(input_width),
                                    );
                                    if session.focus_stdin {
                                        input_resp.request_focus();
                                        session.focus_stdin = false;
                                    }
                                    let pressed_enter = input_resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter));
                                    let clicked_send = ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Enviar")
                                                    .size(12.)
                                                    .strong()
                                                    .color(CANVAS),
                                            )
                                            .fill(ACCENT)
                                            .corner_radius(5)
                                            .min_size(Vec2::new(68., 26.)),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked();
                                    if pressed_enter || clicked_send {
                                        send_line = Some(std::mem::take(&mut session.stdin_input));
                                        input_resp.request_focus();
                                    }
                                });
                            });
                    }
                },
            );

            let (div_rect, _) =
                ui.allocate_exact_size(Vec2::new(divider_space, body_height), Sense::hover());
            let div_x = div_rect.center().x.floor() + 0.5;
            ui.painter()
                .vline(div_x, div_rect.y_range(), Stroke::new(1., BORDER));

            ui.allocate_ui_with_layout(
                Vec2::new(right_w, body_height),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(17, 25, 34))
                        .stroke(Stroke::new(1., BORDER))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            let inner_w = (right_w - 14.).max(140.);
                            let inner_h = (body_height - 14.).max(40.);
                            ui.set_min_size(Vec2::new(inner_w, inner_h));
                            ui.set_max_size(Vec2::new(inner_w, inner_h));
                            ui.horizontal(|ui| {
                                ui.add_space(2.);
                                label(ui, "EXECUÇÕES", MUTED, 10.);
                            });
                            ui.add_space(4.);
                            egui::ScrollArea::vertical()
                                .id_salt("terminal-instances-right-tabs")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 5.;
                                    for session in &self.exec.instances {
                                        let is_active =
                                            Some(session.id) == self.exec.active_instance;
                                        let pres = classify_terminal_tab(&session.state);
                                        let short_main = session
                                            .main_class
                                            .rsplit('.')
                                            .next()
                                            .unwrap_or(&session.main_class);
                                        let card_fill = match (is_active, pres.is_error) {
                                            (true, true) => Color32::from_rgb(48, 29, 38),
                                            (true, false) => RAISED,
                                            (false, true) => Color32::from_rgb(34, 22, 29),
                                            (false, false) => SURFACE,
                                        };
                                        let card_stroke = if pres.is_error {
                                            Stroke::new(1.5, ERROR)
                                        } else if is_active {
                                            Stroke::new(1.5, ACCENT)
                                        } else {
                                            Stroke::new(1.0, BORDER)
                                        };
                                        let shown = egui::Frame::new()
                                            .fill(card_fill)
                                            .stroke(card_stroke)
                                            .corner_radius(5)
                                            .inner_margin(egui::Margin::symmetric(8, 5))
                                            .show(ui, |ui| {
                                                let content_w = ui.available_width().max(110.);
                                                ui.set_min_width(content_w);
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.;
                                                    let body_w = (content_w - 22.).max(70.);
                                                    let body_resp = ui.allocate_ui_with_layout(
                                                        Vec2::new(body_w, 32.),
                                                        Layout::left_to_right(Align::Center),
                                                        |ui| {
                                                            ui.set_min_size(Vec2::new(body_w, 32.));
                                                            ui.set_max_size(Vec2::new(body_w, 32.));
                                                            ui.spacing_mut().item_spacing.x = 7.;
                                                            let status_icon = match pres.kind {
                                                                TerminalTabStatusKind::Active => {
                                                                    Icon::StatusActive
                                                                }
                                                                TerminalTabStatusKind::Stopped => {
                                                                    Icon::StatusStopped
                                                                }
                                                                TerminalTabStatusKind::Error => {
                                                                    Icon::StatusError
                                                                }
                                                            };
                                                            icons::draw_inline(
                                                                ui,
                                                                status_icon,
                                                                15.,
                                                                pres.status_color,
                                                            );
                                                            ui.vertical(|ui| {
                                                                ui.spacing_mut().item_spacing.y =
                                                                    1.;
                                                                let title_text = RichText::new(
                                                                    format!(
                                                                        "#{} {}",
                                                                        session.id, short_main
                                                                    ),
                                                                )
                                                                .size(12.)
                                                                .color(if is_active {
                                                                    TEXT
                                                                } else {
                                                                    SECONDARY
                                                                });
                                                                let title_text = if is_active {
                                                                    title_text.strong()
                                                                } else {
                                                                    title_text
                                                                };
                                                                ui.add(
                                                                    egui::Label::new(title_text)
                                                                        .selectable(false)
                                                                        .truncate(),
                                                                );
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(
                                                                            &pres.status_label,
                                                                        )
                                                                        .size(10.5)
                                                                        .color(pres.status_color),
                                                                    )
                                                                    .selectable(false)
                                                                    .truncate(),
                                                                );
                                                            });
                                                        },
                                                    );
                                                    let click_resp = ui
                                                        .interact(
                                                            body_resp.response.rect,
                                                            ui.scope_id()
                                                                .with(("term-tab-select", session.id)),
                                                            Sense::click(),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    if click_resp.clicked() {
                                                        select_instance = Some(session.id);
                                                    }
                                                    if icons::small_button(
                                                        ui,
                                                        Icon::Close,
                                                        "Fechar aba desta instância",
                                                        16.,
                                                        if is_active { TEXT } else { SECONDARY },
                                                    )
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .clicked()
                                                    {
                                                        close_instance = Some(session.id);
                                                    }
                                                });
                                            });
                                        if is_active {
                                            let bar_rect = shown.response.rect;
                                            let bar_color =
                                                if pres.is_error { ERROR } else { ACCENT };
                                            ui.painter().vline(
                                                bar_rect.left() + 1.5,
                                                (bar_rect.top() + 4.)..=(bar_rect.bottom() - 4.),
                                                Stroke::new(2.5, bar_color),
                                            );
                                        }
                                    }
                                });
                        });
                },
            );
        });

        if let Some(line) = send_line
            && let Err(error) = self.exec.runtime.send_stdin_line(active_id, line)
        {
            self.failure(error);
        }
        if let Some(id) = select_instance {
            self.exec.active_instance = Some(id);
            ui.ctx().request_repaint();
        }
        if let Some(id) = close_instance {
            self.exec.runtime.stop_instance(id);
            self.exec.instances.retain(|s| s.id != id);
            if self.exec.active_instance == Some(id) {
                self.exec.active_instance = self.exec.instances.last().map(|s| s.id);
            }
            ui.ctx().request_repaint();
        }
    }
}

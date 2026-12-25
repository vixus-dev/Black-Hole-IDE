use super::super::BlackHoleApp;
use super::super::split::SplitDragPayload;
use super::presentation::{
    TerminalTabStatusKind, classify_terminal_tab, draw_console_tab, format_elapsed,
};
use crate::{
    icons::{self, Icon},
    runtime::{RunState, StreamKind},
    settings::ShortcutAction,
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

        let header_h = 32.0;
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

        let header_w = ui.available_width();
        let compact_header = header_w < 380.0;
        let mut close_console = false;
        let mut start_console_drag = false;

        ui.allocate_ui_with_layout(
            Vec2::new(header_w, header_h),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.;

                let term_title = if self.exec.instances.is_empty() {
                    "Terminal".to_owned()
                } else {
                    format!("Terminal ({})", self.exec.instances.len())
                };
                let prob_count = self.exec.diagnostics.len();
                let prob_title = if prob_count == 0 {
                    if compact_header {
                        "Prob.".to_owned()
                    } else {
                        "Problemas".to_owned()
                    }
                } else if compact_header {
                    format!("Prob. ({prob_count})")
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

                let term_resp = draw_console_tab(
                    ui,
                    &term_title,
                    !self.ui.problems_open,
                    header_h,
                    if !self.ui.problems_open {
                        TEXT
                    } else {
                        SECONDARY
                    },
                )
                .on_hover_text("Arrastar para mover ou dividir o Terminal");
                if term_resp.drag_started() {
                    start_console_drag = true;
                } else if term_resp.clicked() {
                    self.ui.problems_open = false;
                }

                let prob_resp =
                    draw_console_tab(ui, &prob_title, self.ui.problems_open, header_h, prob_color)
                        .on_hover_text("Arrastar para mover ou dividir o Terminal");
                if prob_resp.drag_started() {
                    start_console_drag = true;
                } else if prob_resp.clicked() {
                    self.ui.problems_open = true;
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    ui.add_space(4.);
                    if icons::button(ui, Icon::Close, "Recolher painel · Ctrl+J", false).clicked()
                    {
                        close_console = true;
                    }
                    if !self.ui.problems_open && active_id.is_some() {
                        if !compact_header
                            && ui
                                .add_enabled(
                                    active_has_output,
                                    egui::Button::new(
                                        RichText::new("Limpar").size(11.5).color(SECONDARY),
                                    )
                                    .min_size(Vec2::new(56., 24.)),
                                )
                                .on_hover_text("Limpar saída da instância ativa")
                                .clicked()
                        {
                            clear_clicked = true;
                        }
                        let stop_fg = if active_is_running { ERROR } else { SECONDARY };
                        let stop_fill = if active_is_running {
                            ERROR.gamma_multiply(0.18)
                        } else {
                            SURFACE
                        };
                        let stop_stroke = if active_is_running { ERROR } else { BORDER };
                        let icon_sz = 12.0;
                        let pad_x = 8.0;
                        let icon_gap = 6.0;
                        let stop_galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(
                                if compact_header {
                                    String::new()
                                } else {
                                    "Parar".to_owned()
                                },
                                FontId::proportional(12.0),
                                stop_fg,
                            )
                        });
                        let stop_w = if compact_header {
                            28.0
                        } else {
                            (pad_x * 2.0 + icon_sz + icon_gap + stop_galley.size().x)
                                .ceil()
                                .max(64.0)
                        };
                        let mut stop_resp = ui
                            .add_enabled_ui(active_is_running, |ui| {
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::new(stop_w, 24.0), Sense::click());
                                let bg = if active_is_running && resp.hovered() {
                                    ERROR.gamma_multiply(0.28)
                                } else {
                                    stop_fill
                                };
                                ui.painter().rect(
                                    rect,
                                    4.0,
                                    bg,
                                    Stroke::new(1.0, stop_stroke),
                                    egui::StrokeKind::Inside,
                                );
                                if compact_header {
                                    let icon_rect = egui::Rect::from_center_size(
                                        rect.center(),
                                        Vec2::splat(icon_sz),
                                    );
                                    icons::draw(ui.painter(), icon_rect, Icon::Stop, stop_fg);
                                } else {
                                    let content_w = icon_sz + icon_gap + stop_galley.size().x;
                                    let start_x = rect.center().x - content_w * 0.5;
                                    let icon_rect = egui::Rect::from_center_size(
                                        egui::pos2(start_x + icon_sz * 0.5, rect.center().y),
                                        Vec2::splat(icon_sz),
                                    );
                                    icons::draw(ui.painter(), icon_rect, Icon::Stop, stop_fg);
                                    ui.painter().galley(
                                        egui::pos2(
                                            start_x + icon_sz + icon_gap,
                                            rect.center().y - stop_galley.size().y * 0.5,
                                        ),
                                        stop_galley,
                                        stop_fg,
                                    );
                                }
                                resp
                            })
                            .inner;
                        if active_is_running {
                            stop_resp = stop_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        }
                        let stop_resp = stop_resp
                            .on_hover_text("Encerrar processo Java desta instância")
                            .on_disabled_hover_text("Este processo já foi finalizado");
                        if stop_resp.clicked() {
                            stop_clicked = true;
                        }
                    }
                });
            },
        );

        if start_console_drag && let Some(console_id) = self.editor.layout.console_pane_id() {
            self.editor.layout.drag = Some(SplitDragPayload::Pane {
                pane_id: console_id,
                label: "Terminal".to_owned(),
            });
        }
        if close_console {
            self.ui.console_open = false;
            self.persist_active_workspace();
        }

        if stop_clicked && let Some(id) = self.exec.active_instance {
            self.exec.runtime.stop_instance(id);
        }
        if clear_clicked && let Some(id) = self.exec.active_instance {
            self.exec.runtime.clear_instance_output(id);
        }

        ui.add_space(8.0);
        let body_height = ui.available_height().max(100.);

        if self.ui.problems_open {
            self.problems_tab_ui(ui, body_height);
            return;
        }

        let Some(active_id) = self.exec.active_instance else {
            let run_key = self
                .ui
                .preferences
                .shortcuts
                .get(ShortcutAction::Run)
                .format_label();
            let frame_w = ui.available_width().max(32.0);
            let frame_h = body_height.max(32.0);
            egui::Frame::new()
                .fill(EDITOR)
                .stroke(Stroke::new(1., BORDER))
                .corner_radius(4)
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    let inner_w = (frame_w - 34.0).max(0.0);
                    let inner_h = (frame_h - 34.0).max(0.0);
                    ui.set_min_size(Vec2::new(inner_w, inner_h));
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            icons::draw_inline(ui, Icon::Console, 20.0, MUTED);
                            ui.add_space(4.0);
                            label(ui, "Nenhuma execução ativa", TEXT, 13.0);
                            label(
                                ui,
                                format!(
                                    "Pressione {run_key} ou clique em Executar para compilar e rodar o projeto Java"
                                ),
                                SECONDARY,
                                12.0,
                            );
                        });
                    });
                });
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
        let narrow_console = total_w < 440.0;
        let mut send_line = None;

        if narrow_console {
            if self.exec.instances.len() > 1 {
                egui::ScrollArea::horizontal()
                    .id_salt("terminal-instances-compact-tabs")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for session in &self.exec.instances {
                                let is_active = Some(session.id) == self.exec.active_instance;
                                let pres = classify_terminal_tab(&session.state);
                                let short_main = session
                                    .main_class
                                    .rsplit('.')
                                    .next()
                                    .unwrap_or(&session.main_class);
                                let resp = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!(
                                                "#{} {}",
                                                session.id, short_main
                                            ))
                                            .size(11.0)
                                            .color(if is_active { TEXT } else { SECONDARY }),
                                        )
                                        .fill(if is_active { RAISED } else { SURFACE })
                                        .stroke(Stroke::new(
                                            1.0,
                                            if pres.is_error {
                                                ERROR
                                            } else if is_active {
                                                ACCENT
                                            } else {
                                                BORDER
                                            },
                                        ))
                                        .corner_radius(4.0)
                                        .min_size(Vec2::new(0.0, 22.0)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if resp.clicked() {
                                    select_instance = Some(session.id);
                                }
                            }
                        });
                    });
                ui.add_space(4.0);
            }
            let compact_body_h = ui.available_height().max(80.0);
            self.render_terminal_main_pane(
                ui,
                total_w,
                compact_body_h,
                active_id,
                session_idx,
                &meta_left,
                &timing,
                &status_badge,
                status_color,
                is_running,
                show_stdin_bar,
                &output_buffer,
                &mut send_line,
            );
        } else {
            let right_w = 196.0_f32
                .clamp(175.0, (total_w * 0.28).max(175.0))
                .min(205.0);
            let divider_space = 12.0;
            let main_w = (total_w - right_w - divider_space).max(200.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                self.render_terminal_main_pane(
                    ui,
                    main_w,
                    body_height,
                    active_id,
                    session_idx,
                    &meta_left,
                    &timing,
                    &status_badge,
                    status_color,
                    is_running,
                    show_stdin_bar,
                    &output_buffer,
                    &mut send_line,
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
                            .fill(EDITOR)
                            .stroke(Stroke::new(1., BORDER))
                            .corner_radius(4)
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                let inner_w = (right_w - 18.).max(140.);
                                let inner_h = (body_height - 18.).max(40.);
                                ui.set_min_size(Vec2::new(inner_w, inner_h));
                                ui.set_max_size(Vec2::new(inner_w, inner_h));
                                ui.horizontal(|ui| {
                                    ui.add_space(4.0);
                                    label(ui, "Execuções", MUTED, 12.0);
                                });
                                ui.add_space(4.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("terminal-instances-right-tabs")
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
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
                                                (true, true) => ERROR.gamma_multiply(0.18),
                                                (true, false) => RAISED,
                                                (false, true) => ERROR.gamma_multiply(0.10),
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
                                                .corner_radius(4)
                                                .inner_margin(egui::Margin::symmetric(8, 4))
                                                .show(ui, |ui| {
                                                    let content_w = ui.available_width().max(110.);
                                                    ui.set_min_width(content_w);
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 8.0;
                                                        let body_w = (content_w - 24.).max(70.);
                                                        let body_resp = ui.allocate_ui_with_layout(
                                                            Vec2::new(body_w, 32.),
                                                            Layout::left_to_right(Align::Center),
                                                            |ui| {
                                                                ui.set_min_size(Vec2::new(
                                                                    body_w, 32.,
                                                                ));
                                                                ui.set_max_size(Vec2::new(
                                                                    body_w, 32.,
                                                                ));
                                                                ui.spacing_mut().item_spacing.x =
                                                                    8.0;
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
                                                                    ui.spacing_mut()
                                                                        .item_spacing
                                                                        .y = 1.;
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
                                                                        egui::Label::new(
                                                                            title_text,
                                                                        )
                                                                        .selectable(false)
                                                                        .truncate(),
                                                                    );
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(
                                                                                &pres.status_label,
                                                                            )
                                                                            .size(10.5)
                                                                            .color(
                                                                                pres.status_color,
                                                                            ),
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
                                                                ui.scope_id().with((
                                                                    "term-tab-select",
                                                                    session.id,
                                                                )),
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
                                                            if is_active {
                                                                TEXT
                                                            } else {
                                                                SECONDARY
                                                            },
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                        {
                                                            close_instance = Some(session.id);
                                                        }
                                                    });
                                                });
                                            if is_active {
                                                let bar_rect = shown.response.rect;
                                                let bar_color = if pres.is_error {
                                                    ERROR
                                                } else {
                                                    ACCENT
                                                };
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
        }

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

    #[allow(clippy::too_many_arguments)]
    fn render_terminal_main_pane(
        &mut self,
        ui: &mut egui::Ui,
        main_w: f32,
        body_height: f32,
        active_id: crate::runtime::RunInstanceId,
        session_idx: usize,
        meta_left: &str,
        timing: &crate::runtime::InstanceTimingSnapshot,
        status_badge: &str,
        status_color: Color32,
        is_running: bool,
        show_stdin_bar: bool,
        output_buffer: &std::sync::Arc<crate::runtime::InstanceOutputBuffer>,
        send_line: &mut Option<String>,
    ) {
        let compact = main_w < 380.0;
        ui.allocate_ui_with_layout(
            Vec2::new(main_w, body_height),
            Layout::top_down(Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(5)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(meta_left).size(11.5).color(SECONDARY),
                                )
                                .truncate(),
                            );
                            if timing.started && !compact {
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
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(status_badge).size(11.5).color(status_color),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    });

                ui.add_space(4.0);
                let stdin_reserved = if show_stdin_bar { 46.0 } else { 0.0 };
                let output_height = (ui.available_height() - stdin_reserved).max(52.);

                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(1., BORDER))
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        let inner_h = (output_height - 18.).max(36.);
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
                                                    "[sistema] Saída anterior truncada para preservar o limite da sessão",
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
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(SURFACE)
                        .stroke(Stroke::new(1., ACCENT.gamma_multiply(0.55)))
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(12, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.;
                                ui.label(
                                    RichText::new(">")
                                        .font(FontId::monospace(14.))
                                        .strong()
                                        .color(ACCENT),
                                );
                                let input_width = (ui.available_width() - 82.).max(60.);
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
                                        .min_size(Vec2::new(64., 26.)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked();
                                if pressed_enter || clicked_send {
                                    *send_line = Some(std::mem::take(&mut session.stdin_input));
                                    input_resp.request_focus();
                                }
                            });
                        });
                }
            },
        );
    }
}

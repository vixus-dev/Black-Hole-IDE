use super::super::BlackHoleApp;
use super::presentation::{TerminalTabStatusKind, classify_terminal_tab, format_elapsed};
use crate::{
    documents::same_file_path,
    icons::{self, Icon},
    runtime::RunInstanceId,
    theme::{BORDER, EDITOR, ERROR, MUTED, SECONDARY, SURFACE, TEXT, label},
};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, Sense, Stroke, Vec2};
use std::collections::HashSet;

impl BlackHoleApp {
    pub(super) fn problems_tab_ui(&mut self, ui: &mut egui::Ui, body_height: f32) {
        let mut jump_target = None;
        let mut open_instance = None;
        let diagnostics = self.exec.diagnostics.clone();
        let history = self.exec.history.clone();
        let open_ids: HashSet<RunInstanceId> = self.exec.instances.iter().map(|s| s.id).collect();

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), body_height),
            Layout::top_down(Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(5)
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(16.), egui::Sense::hover());
                            icons::draw(ui.painter(), icon_rect, Icon::Code, SECONDARY);
                            label(
                                ui,
                                "Histórico de execuções e diagnósticos (javac)",
                                TEXT,
                                11.5,
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let summary = if !diagnostics.is_empty() {
                                    format!(
                                        "{} erro(s) · {} execução(ões)",
                                        diagnostics.len(),
                                        history.len()
                                    )
                                } else {
                                    format!("{} execução(ões) registrada(s)", history.len())
                                };
                                label(ui, summary, SECONDARY, 11.);
                            });
                        });
                    });
                ui.add_space(5.);

                let list_h = ui.available_height().max(48.);
                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(1., BORDER))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let inner_h = (list_h - 14.).max(36.);
                        ui.set_min_height(inner_h);
                        ui.set_max_height(inner_h);
                        egui::ScrollArea::vertical()
                            .id_salt("problems-diagnostics-scroll")
                            .max_height(inner_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 5.;
                                if !diagnostics.is_empty() {
                                    label(ui, "DIAGNÓSTICOS DE COMPILAÇÃO", ERROR, 10.5);
                                    for diag in &diagnostics {
                                        let file_name = diag
                                            .file
                                            .as_ref()
                                            .and_then(|p| p.file_name())
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| "javac".to_owned());
                                        let location = match (diag.line, diag.column) {
                                            (Some(line), Some(col)) => {
                                                format!("{file_name}:{line}:{col}")
                                            }
                                            (Some(line), None) => format!("{file_name}:{line}"),
                                            _ => file_name.clone(),
                                        };
                                        let row_text =
                                            format!("[ERRO]  {location}  —  {}", diag.message);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(row_text)
                                                        .font(FontId::monospace(12.5))
                                                        .color(ERROR),
                                                )
                                                .fill(Color32::from_rgb(36, 22, 28))
                                                .stroke(Stroke::new(1., ERROR.gamma_multiply(0.5))),
                                            )
                                            .on_hover_text(
                                                "Clique para posicionar o editor no arquivo/linha",
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            jump_target = Some((
                                                diag.file.clone(),
                                                file_name,
                                                diag.line.unwrap_or(1),
                                                diag.column.unwrap_or(1),
                                            ));
                                        }
                                    }
                                    ui.add_space(6.);
                                }

                                label(ui, "HISTÓRICO DE EXECUÇÕES", MUTED, 10.5);
                                if history.is_empty() {
                                    ui.add_space(4.);
                                    label(
                                        ui,
                                        "Nenhuma execução registrada nesta sessão. Pressione Executar (F5) para iniciar.",
                                        SECONDARY,
                                        12.,
                                    );
                                } else {
                                    for entry in history.iter().rev() {
                                        let pres = classify_terminal_tab(&entry.state);
                                        let short_main = entry
                                            .main_class
                                            .rsplit('.')
                                            .next()
                                            .unwrap_or(&entry.main_class);
                                        let build_part = entry
                                            .build_number
                                            .map(|b| format!("Build #{b}"))
                                            .unwrap_or_else(|| "Sem build".to_owned());
                                        let pid_part = entry
                                            .pid
                                            .map(|p| format!(" · PID {p}"))
                                            .unwrap_or_default();
                                        let time_part = if entry.timing.started {
                                            format!(
                                                " · Exec {} · Real {}",
                                                format_elapsed(entry.timing.program_elapsed),
                                                format_elapsed(entry.timing.real_elapsed)
                                            )
                                        } else {
                                            String::new()
                                        };
                                        let still_open = open_ids.contains(&entry.instance_id);
                                        let frame_resp = egui::Frame::new()
                                            .fill(if pres.is_error {
                                                Color32::from_rgb(34, 22, 29)
                                            } else {
                                                SURFACE
                                            })
                                            .stroke(Stroke::new(
                                                1.,
                                                if pres.is_error {
                                                    ERROR.gamma_multiply(0.55)
                                                } else {
                                                    BORDER
                                                },
                                            ))
                                            .corner_radius(5)
                                            .inner_margin(egui::Margin::symmetric(10, 6))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 8.;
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
                                                        14.,
                                                        pres.status_color,
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "#{} {}",
                                                            entry.instance_id, short_main
                                                        ))
                                                        .size(12.)
                                                        .strong()
                                                        .color(TEXT),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} · {}{}{}",
                                                            entry.project_name,
                                                            build_part,
                                                            pid_part,
                                                            time_part
                                                        ))
                                                        .font(FontId::monospace(11.))
                                                        .color(SECONDARY),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            label(
                                                                ui,
                                                                &pres.status_label,
                                                                pres.status_color,
                                                                11.5,
                                                            );
                                                        },
                                                    );
                                                });
                                            });
                                        if still_open {
                                            let resp = ui
                                                .interact(
                                                    frame_resp.response.rect,
                                                    ui.scope_id()
                                                        .with(("history-open", entry.instance_id)),
                                                    Sense::click(),
                                                )
                                                .on_hover_text(
                                                    "Clique para abrir esta execução no Terminal",
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if resp.clicked() {
                                                open_instance = Some(entry.instance_id);
                                            }
                                        }
                                    }
                                }
                            });
                    });
            },
        );

        if let Some(id) = open_instance {
            self.exec.active_instance = Some(id);
            self.ui.problems_open = false;
        }

        if let Some((path_opt, file_name, line, col)) = jump_target {
            if let Some(doc_id) = self
                .editor
                .documents
                .iter()
                .find(|d| {
                    (match (&d.path, &path_opt) {
                        (Some(a), Some(b)) => same_file_path(a, b),
                        _ => false,
                    }) || d.name.eq_ignore_ascii_case(&file_name)
                })
                .map(|d| d.id)
            {
                self.editor.activate(doc_id);
                self.editor.line = line;
                self.editor.column = col;
            } else if let Some(path) = path_opt
                && path.is_file()
            {
                self.open_path(path);
                self.editor.line = line;
                self.editor.column = col;
            }
        }
    }
}

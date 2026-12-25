use super::super::BlackHoleApp;
use crate::{
    documents::same_file_path,
    icons::{self, Icon},
    theme::{BORDER, EDITOR, ERROR, SECONDARY, SURFACE, TEXT, label},
};
use eframe::egui::{self, Align, FontId, Layout, RichText, Stroke, Vec2};

impl BlackHoleApp {
    pub(super) fn problems_tab_ui(&mut self, ui: &mut egui::Ui, body_height: f32) {
        let mut jump_target = None;
        let diagnostics = self.exec.diagnostics.clone();

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), body_height),
            Layout::top_down(Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(16.), egui::Sense::hover());
                            icons::draw(ui.painter(), icon_rect, Icon::Code, SECONDARY);
                            label(ui, "Diagnósticos de compilação (javac)", TEXT, 12.0);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let summary = if diagnostics.is_empty() {
                                    "Nenhum problema".to_owned()
                                } else {
                                    format!("{} erro(s)", diagnostics.len())
                                };
                                label(ui, summary, SECONDARY, 11.);
                            });
                        });
                    });
                ui.add_space(4.0);

                let list_h = ui.available_height().max(48.);
                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(1., BORDER))
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        let inner_h = (list_h - 18.).max(36.);
                        ui.set_min_height(inner_h);
                        ui.set_max_height(inner_h);
                        egui::ScrollArea::vertical()
                            .id_salt("problems-diagnostics-scroll")
                            .max_height(inner_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                if diagnostics.is_empty() {
                                    ui.add_space(4.0);
                                    label(ui, "Nenhum problema encontrado", SECONDARY, 12.0);
                                } else {
                                    label(ui, "Diagnósticos de compilação", ERROR, 12.0);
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
                                                .fill(ERROR.gamma_multiply(0.12))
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
                                }
                            });
                    });
            },
        );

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
                self.editor.jump_to(doc_id, line, col);
            } else if let Some(path) = path_opt
                && path.is_file()
                && self.open_path(path)
            {
                let id = self.editor.active;
                self.editor.jump_to(id, line, col);
            }
        }
    }
}

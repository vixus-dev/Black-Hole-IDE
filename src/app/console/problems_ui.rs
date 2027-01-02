use super::super::BlackHoleApp;
use super::super::diagnostics::ProblemDiagnosticItem;
use crate::{
    documents::same_file_path,
    icons::{self, Icon},
    lsp::DiagnosticSeverity,
    runtime::CompileDiagnostic,
    theme::{ACCENT, BORDER, EDITOR, ERROR, SECONDARY, SURFACE, TEXT, WARNING, label},
};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, Stroke, Vec2};
use std::path::PathBuf;

fn severity_badge_and_color(severity: DiagnosticSeverity) -> (&'static str, Color32) {
    match severity {
        DiagnosticSeverity::Error => ("ERRO", ERROR),
        DiagnosticSeverity::Warning => ("AVISO", WARNING),
        DiagnosticSeverity::Information => ("INFO", ACCENT),
        DiagnosticSeverity::Hint => ("DICA", SECONDARY),
    }
}

fn format_source_and_code(source: Option<&str>, code: Option<&str>) -> String {
    match (
        source.map(str::trim).filter(|s| !s.is_empty()),
        code.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(src), Some(cd)) => format!("  [{src} · {cd}]"),
        (Some(src), None) => format!("  [{src}]"),
        (None, Some(cd)) => format!("  [{cd}]"),
        (None, None) => String::new(),
    }
}

fn format_jdtls_problem_row(item: &ProblemDiagnosticItem) -> String {
    let (sev_tag, _) = severity_badge_and_color(item.severity);
    let meta = format_source_and_code(item.source.as_deref(), item.code.as_deref());
    format!(
        "[JDT LS] [{sev_tag}]  {}:{}:{}  —  {}{meta}",
        item.display_name, item.line, item.col, item.message
    )
}

fn format_javac_problem_row(diag: &CompileDiagnostic) -> (String, String) {
    let file_name = diag
        .file
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "javac".to_owned());
    let location = match (diag.line, diag.column) {
        (Some(line), Some(col)) => format!("{file_name}:{line}:{col}"),
        (Some(line), None) => format!("{file_name}:{line}"),
        _ => file_name.clone(),
    };
    let row = format!("[javac] [ERRO]  {location}  —  {}", diag.message);
    (file_name, row)
}

fn format_problems_summary(jdtls_counts: (usize, usize, usize), javac_count: usize) -> String {
    let (jdt_err, jdt_warn, jdt_info) = jdtls_counts;
    let jdt_total = jdt_err + jdt_warn + jdt_info;
    if jdt_total == 0 && javac_count == 0 {
        return "Nenhum problema".to_owned();
    }

    let mut parts = Vec::new();
    if jdt_total > 0 {
        let mut sub = Vec::new();
        if jdt_err > 0 {
            sub.push(format!("{jdt_err} erro(s)"));
        }
        if jdt_warn > 0 {
            sub.push(format!("{jdt_warn} aviso(s)"));
        }
        if jdt_info > 0 {
            sub.push(format!("{jdt_info} info(s)"));
        }
        parts.push(format!("JDT LS: {}", sub.join(", ")));
    }
    if javac_count > 0 {
        parts.push(format!("javac: {javac_count} erro(s)"));
    }
    parts.join("  ·  ")
}

fn problem_row_button(
    ui: &mut egui::Ui,
    row_text: String,
    color: Color32,
    hover_text: &str,
) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(row_text)
                .font(FontId::monospace(12.5))
                .color(color),
        )
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1., color.gamma_multiply(0.5))),
    )
    .on_hover_text(hover_text)
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl BlackHoleApp {
    pub(super) fn problems_tab_ui(&mut self, ui: &mut egui::Ui, body_height: f32) {
        let mut jump_target: Option<(Option<PathBuf>, String, usize, usize)> = None;
        let jdtls_items = self.diagnostics.problem_items();
        let jdtls_counts = self.diagnostics.counts();
        let javac_diagnostics = self.exec.diagnostics.clone();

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
                            label(ui, "Problemas (JDT LS & javac)", TEXT, 12.0);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let summary =
                                    format_problems_summary(jdtls_counts, javac_diagnostics.len());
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
                                if jdtls_items.is_empty() && javac_diagnostics.is_empty() {
                                    ui.add_space(4.0);
                                    label(ui, "Nenhum problema encontrado", SECONDARY, 12.0);
                                    return;
                                }

                                if !jdtls_items.is_empty() {
                                    label(
                                        ui,
                                        format!(
                                            "Eclipse JDT LS — tempo real ({})",
                                            jdtls_items.len()
                                        ),
                                        ACCENT,
                                        12.0,
                                    );
                                    for item in &jdtls_items {
                                        let (_, color) = severity_badge_and_color(item.severity);
                                        let row_text = format_jdtls_problem_row(item);
                                        let hover = match &item.path {
                                            Some(p) => format!(
                                                "{}\nClique para posicionar o editor no arquivo/linha",
                                                p.display()
                                            ),
                                            None => format!(
                                                "{}\nClique para posicionar o editor no arquivo/linha",
                                                item.uri
                                            ),
                                        };
                                        if problem_row_button(ui, row_text, color, &hover).clicked()
                                        {
                                            jump_target = Some((
                                                item.path.clone(),
                                                item.display_name.clone(),
                                                item.line.max(1),
                                                item.col.max(1),
                                            ));
                                        }
                                    }
                                }

                                if !javac_diagnostics.is_empty() {
                                    if !jdtls_items.is_empty() {
                                        ui.add_space(8.0);
                                    }
                                    label(
                                        ui,
                                        format!(
                                            "Compilação F5 (javac) — último build ({})",
                                            javac_diagnostics.len()
                                        ),
                                        ERROR,
                                        12.0,
                                    );
                                    for diag in &javac_diagnostics {
                                        let (file_name, row_text) = format_javac_problem_row(diag);
                                        let hover = match &diag.file {
                                            Some(p) => format!(
                                                "{}\nClique para posicionar o editor no arquivo/linha",
                                                p.display()
                                            ),
                                            None => "Clique para posicionar o editor no arquivo/linha"
                                                .to_owned(),
                                        };
                                        if problem_row_button(ui, row_text, ERROR, &hover).clicked()
                                        {
                                            jump_target = Some((
                                                diag.file.clone(),
                                                file_name,
                                                diag.line.unwrap_or(1).max(1),
                                                diag.column.unwrap_or(1).max(1),
                                            ));
                                        }
                                    }
                                }
                            });
                    });
            },
        );

        if let Some((path_opt, file_name, line, col)) = jump_target {
            self.navigate_to_problem_location(path_opt, &file_name, line, col);
        }
    }

    fn navigate_to_problem_location(
        &mut self,
        path_opt: Option<PathBuf>,
        file_name: &str,
        line: usize,
        col: usize,
    ) {
        if let Some(target_path) = path_opt.as_deref()
            && let Some(doc_id) = self
                .editor
                .documents
                .iter()
                .find(|d| {
                    d.path
                        .as_deref()
                        .is_some_and(|p| same_file_path(p, target_path))
                })
                .map(|d| d.id)
        {
            self.jump_to_doc(doc_id, line, col);
            return;
        }

        if let Some(path) = path_opt
            && path.is_file()
            && self.open_path(path)
        {
            let id = self.editor.active;
            self.jump_to_doc(id, line, col);
            return;
        }

        if let Some(doc_id) = self
            .editor
            .documents
            .iter()
            .find(|d| d.name.eq_ignore_ascii_case(file_name))
            .map(|d| d.id)
        {
            self.jump_to_doc(doc_id, line, col);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_maps_to_distinct_labels_and_colors() {
        assert_eq!(
            severity_badge_and_color(DiagnosticSeverity::Error),
            ("ERRO", ERROR)
        );
        assert_eq!(
            severity_badge_and_color(DiagnosticSeverity::Warning),
            ("AVISO", WARNING)
        );
        assert_eq!(
            severity_badge_and_color(DiagnosticSeverity::Information),
            ("INFO", ACCENT)
        );
        assert_eq!(
            severity_badge_and_color(DiagnosticSeverity::Hint),
            ("DICA", SECONDARY)
        );
    }

    #[test]
    fn formats_jdtls_and_javac_rows_with_distinct_badges_and_metadata() {
        let item = ProblemDiagnosticItem {
            uri: "file:///C:/proj/Main.java".to_owned(),
            path: Some(PathBuf::from("C:/proj/Main.java")),
            display_name: "Main.java".to_owned(),
            line: 12,
            col: 5,
            severity: DiagnosticSeverity::Warning,
            message: "unused import".to_owned(),
            source: Some("Java".to_owned()),
            code: Some("268435844".to_owned()),
        };
        assert_eq!(
            format_jdtls_problem_row(&item),
            "[JDT LS] [AVISO]  Main.java:12:5  —  unused import  [Java · 268435844]"
        );

        let javac = CompileDiagnostic {
            file: Some(PathBuf::from("C:/proj/Main.java")),
            line: Some(15),
            column: Some(9),
            message: "';' expected".to_owned(),
        };
        let (file_name, row) = format_javac_problem_row(&javac);
        assert_eq!(file_name, "Main.java");
        assert_eq!(row, "[javac] [ERRO]  Main.java:15:9  —  ';' expected");
    }

    #[test]
    fn summary_coexists_both_sources_and_handles_empty() {
        assert_eq!(format_problems_summary((0, 0, 0), 0), "Nenhum problema");
        assert_eq!(
            format_problems_summary((2, 1, 3), 1),
            "JDT LS: 2 erro(s), 1 aviso(s), 3 info(s)  ·  javac: 1 erro(s)"
        );
        assert_eq!(format_problems_summary((0, 2, 0), 0), "JDT LS: 2 aviso(s)");
        assert_eq!(format_problems_summary((0, 0, 0), 4), "javac: 4 erro(s)");
    }
}

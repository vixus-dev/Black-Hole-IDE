use super::state::{ProjectWizardState, WizardPreviewTab};
use crate::icons::{self, Icon};
use crate::projects::{PlannedFile, PlannedFileKind, ProjectKind};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SURFACE, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, CornerRadius, FontId, Layout, RichText, Sense, Stroke, Vec2};
use std::path::Component;

pub(super) fn render_preview_panel(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    rect: egui::Rect,
) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        let width = rect.width();

        ui.allocate_ui_with_layout(
            Vec2::new(width, 22.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                label(ui, "Preview ao vivo", MUTED, 12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let kind_tag = match wizard.kind {
                        ProjectKind::Java => "Java",
                        ProjectKind::Maven => "Maven",
                    };
                    let badge = format!(
                        "{kind_tag} {} · {}",
                        wizard.java_version.display_code(),
                        wizard.mode.display_name()
                    );
                    ui.label(RichText::new(badge).size(11.5).color(ACCENT));
                });
            },
        );

        let box_rect =
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.top() + 26.0), rect.max);
        ui.painter().rect(
            box_rect,
            CornerRadius::same(7),
            EDITOR,
            Stroke::new(1.0, BORDER),
            egui::StrokeKind::Inside,
        );

        let inner_rect = box_rect.shrink(9.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
            ui.set_clip_rect(inner_rect.intersect(ui.clip_rect()));
            let inner_w = inner_rect.width();

            let root_name = if wizard.project_name.trim().is_empty() {
                "<nome-do-projeto>"
            } else {
                wizard.project_name.trim()
            };
            ui.horizontal(|ui| {
                icons::draw_inline(ui, Icon::Project, 14.0, ACCENT);
                ui.add(
                    egui::Label::new(RichText::new(root_name).size(12.5).strong().color(TEXT))
                        .truncate(),
                );
                if let Ok(plan) = &wizard.cached_plan {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{} itens", plan.len()))
                                .size(11.0)
                                .color(MUTED),
                        );
                    });
                }
            });

            if wizard.kind == ProjectKind::Maven {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (tab, title) in [
                        (WizardPreviewTab::Tree, "Árvore de arquivos"),
                        (WizardPreviewTab::PomXml, "pom.xml"),
                    ] {
                        let active = wizard.preview_tab == tab;
                        let btn = egui::Button::new(
                            RichText::new(title).size(11.5).strong().color(if active {
                                CANVAS
                            } else {
                                SECONDARY
                            }),
                        )
                        .fill(if active { ACCENT } else { SURFACE })
                        .stroke(Stroke::new(1.0, if active { ACCENT } else { BORDER }))
                        .corner_radius(4)
                        .min_size(Vec2::new(84.0, 22.0));
                        if ui
                            .add(btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            wizard.preview_tab = tab;
                        }
                    }
                });
            }

            ui.separator();

            if wizard.kind == ProjectKind::Maven && wizard.preview_tab == WizardPreviewTab::PomXml {
                render_pom_xml_preview(ui, wizard, inner_w);
            } else {
                render_tree_preview(ui, wizard, inner_w);
            }
        });
    });
}

fn render_pom_xml_preview(ui: &mut egui::Ui, wizard: &ProjectWizardState, inner_w: f32) {
    match &wizard.cached_pom_xml {
        Err(err) => {
            ui.add_space(10.0);
            let display_msg = if wizard.project_name.trim().is_empty() {
                "Informe o nome do projeto ao lado para visualizar o pom.xml gerado em tempo real."
            } else {
                err.as_str()
            };
            let color = if wizard.project_name.trim().is_empty() {
                MUTED
            } else {
                WARNING
            };
            ui.add(egui::Label::new(RichText::new(display_msg).size(12.0).color(color)).wrap());
        }
        Ok(xml) => {
            let avail_h = ui.available_height().max(80.0);
            egui::ScrollArea::both()
                .id_salt("project-wizard-pom-xml-preview")
                .max_width(inner_w)
                .max_height(avail_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(xml).font(FontId::monospace(11.5)).color(TEXT),
                        )
                        .extend(),
                    );
                });
        }
    }
}

fn render_tree_preview(ui: &mut egui::Ui, wizard: &mut ProjectWizardState, inner_w: f32) {
    match &wizard.cached_plan {
        Err(err) => {
            ui.add_space(10.0);
            let display_msg = if wizard.project_name.trim().is_empty() {
                "Informe o nome do projeto ao lado para visualizar a árvore de arquivos e pastas em tempo real."
            } else {
                err.as_str()
            };
            let color = if wizard.project_name.trim().is_empty() {
                MUTED
            } else {
                WARNING
            };
            ui.add(egui::Label::new(RichText::new(display_msg).size(12.0).color(color)).wrap());
        }
        Ok(plan) => {
            let selected_preview_text =
                wizard
                    .preview_selected_path
                    .as_deref()
                    .and_then(|selected| {
                        plan.iter().find_map(|file| {
                            if file.relative_display_path() == selected {
                                file.preview_text()
                                    .map(|txt| (selected.to_owned(), txt.to_owned()))
                            } else {
                                None
                            }
                        })
                    });

            let snippet_h = if selected_preview_text.is_some() {
                124.0
            } else {
                0.0
            };
            let tree_h = (ui.available_height() - snippet_h - 4.0).max(80.0);
            let mut clicked_path: Option<String> = None;

            egui::ScrollArea::vertical()
                .id_salt("project-wizard-preview-tree")
                .max_width(inner_w)
                .max_height(tree_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let row_max_w = (inner_w - 14.0).max(120.0);
                    ui.set_max_width(row_max_w);
                    for entry in plan {
                        if draw_preview_tree_row(
                            ui,
                            entry,
                            row_max_w,
                            wizard.preview_selected_path.as_deref(),
                        ) {
                            let rel = entry.relative_display_path();
                            if wizard.preview_selected_path.as_deref() == Some(rel.as_str()) {
                                clicked_path = Some(String::new());
                            } else {
                                clicked_path = Some(rel);
                            }
                        }
                    }
                });

            if let Some(next_selected) = clicked_path {
                wizard.preview_selected_path = if next_selected.is_empty() {
                    None
                } else {
                    Some(next_selected)
                };
            }

            if let Some((path, content)) = selected_preview_text {
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(5)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_max_width((inner_w - 14.0).max(120.0));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&path).size(11.0).strong().color(ACCENT),
                                )
                                .truncate(),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Fechar").clicked() {
                                    wizard.preview_selected_path = None;
                                }
                            });
                        });
                        egui::ScrollArea::vertical()
                            .id_salt("project-wizard-file-snippet")
                            .max_height(78.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(content)
                                            .font(FontId::monospace(11.0))
                                            .color(SECONDARY),
                                    )
                                    .wrap(),
                                );
                            });
                    });
            }
        }
    }
}

fn draw_preview_tree_row(
    ui: &mut egui::Ui,
    entry: &PlannedFile,
    max_width: f32,
    selected_path: Option<&str>,
) -> bool {
    let rel_display = entry.relative_display_path();
    let depth = entry
        .relative_path
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count()
        .saturating_sub(1);
    let indent = (depth as f32 * 14.0).min((max_width * 0.45).max(0.0));
    let leaf_name = entry
        .relative_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&rel_display);

    let (icon, icon_color) = preview_icon_for_entry(entry, leaf_name);
    let selectable = matches!(entry.kind, PlannedFileKind::TextFile { .. });
    let is_selected = selected_path == Some(rel_display.as_str());

    let (rect, mut resp) = ui.allocate_exact_size(
        Vec2::new(max_width, 22.0),
        if selectable {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if selectable {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    if is_selected {
        ui.painter()
            .rect_filled(rect, 4.0, ACCENT.gamma_multiply(0.16));
    } else if selectable && resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, RAISED);
    }

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 8.0 + indent, rect.center().y),
        Vec2::splat(13.0),
    );
    icons::draw(ui.painter(), icon_rect, icon, icon_color);

    let suffix = match &entry.kind {
        PlannedFileKind::Directory => "/",
        PlannedFileKind::BinaryCopy { .. } => " (cópia)",
        PlannedFileKind::TextFile { .. } => "",
    };
    let text_x = icon_rect.right() + 6.0;
    let avail_text_w = (rect.right() - text_x - 4.0).max(40.0);
    let mut job = egui::text::LayoutJob::single_section(
        format!("{leaf_name}{suffix}"),
        egui::TextFormat {
            font_id: FontId::proportional(12.0),
            color: if entry.is_dir() { TEXT } else { SECONDARY },
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: avail_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(
        egui::pos2(text_x, rect.center().y - galley.size().y * 0.5),
        galley,
        TEXT,
    );

    if let PlannedFileKind::BinaryCopy { source } = &entry.kind {
        resp = resp.on_hover_text(format!("Origem: {}", source.display()));
    } else if selectable {
        resp = resp.on_hover_text(format!("Clique para inspecionar {rel_display}"));
    }

    selectable && resp.clicked()
}

fn preview_icon_for_entry(entry: &PlannedFile, name: &str) -> (Icon, egui::Color32) {
    if entry.is_dir() {
        return (Icon::Folder, ACCENT);
    }
    if matches!(entry.kind, PlannedFileKind::BinaryCopy { .. }) {
        return (Icon::Archive, SECONDARY);
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".java") {
        (Icon::FileJava, ACCENT)
    } else if lower.ends_with(".md") {
        (Icon::FileMarkdown, SECONDARY)
    } else if lower.ends_with(".xml") {
        (Icon::FileXml, SECONDARY)
    } else if lower.ends_with(".dat")
        || lower == ".gitignore"
        || lower == ".env"
        || lower == ".env.example"
        || lower.ends_with(".properties")
    {
        (Icon::FileConfig, MUTED)
    } else {
        (Icon::File, SECONDARY)
    }
}

use super::state::{ProjectWizardState, WizardPreviewTab};
use crate::app::java_project_widgets::detected_jdk_for_version;
use crate::icons::{self, Icon};
use crate::projects::{
    DEFAULT_MAVEN_GROUP_ID, DEFAULT_MAVEN_VERSION, PlannedFile, PlannedFileKind,
    ProjectCreationMode, ProjectKind, slugify_maven_artifact_id,
};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SURFACE, TEXT, WARNING, label,
};
use crate::workspace::Cluster;
use eframe::egui::{self, Align, CornerRadius, FontId, Layout, RichText, Sense, Stroke, Vec2};
use std::path::Component;

pub(super) fn render_preview_panel(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    clusters: &[Cluster],
    rect: egui::Rect,
) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        let width = rect.width();

        // Cabeçalho limpo sem badges de modo/versão nos cantos
        ui.allocate_ui_with_layout(
            Vec2::new(width, 24.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                label(ui, "Preview ao vivo", MUTED, 12.0);
                if let Ok(plan) = &wizard.cached_plan {
                    ui.label(
                        RichText::new(format!("· {} itens", plan.len()))
                            .size(11.0)
                            .color(MUTED),
                    );
                }

                if wizard.kind == ProjectKind::Maven {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (tab, title) in [
                            (WizardPreviewTab::PomXml, "pom.xml"),
                            (WizardPreviewTab::Tree, "Árvore"),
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
                            .corner_radius(CornerRadius::same(4))
                            .min_size(Vec2::new(68.0, 22.0));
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
            },
        );

        let summary_h = 84.0;
        let box_bottom = (rect.bottom() - summary_h - 8.0).max(rect.top() + 120.0);
        let box_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.top() + 28.0),
            egui::pos2(rect.right(), box_bottom),
        );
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
            });

            ui.separator();

            if wizard.kind == ProjectKind::Maven && wizard.preview_tab == WizardPreviewTab::PomXml {
                render_pom_xml_preview(ui, wizard, inner_w);
            } else {
                render_tree_preview(ui, wizard, inner_w);
            }
        });

        let summary_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left(), box_bottom + 8.0),
            rect.max,
        );
        render_summary_card(ui, wizard, clusters, summary_rect);
    });
}

fn render_summary_card(
    ui: &mut egui::Ui,
    wizard: &ProjectWizardState,
    clusters: &[Cluster],
    rect: egui::Rect,
) {
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        EDITOR,
        Stroke::new(1.0, BORDER),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink2(Vec2::new(10.0, 8.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(inner.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);

        let runtime_value = if !wizard.manual_jdk_input.trim().is_empty() {
            if let Some(Ok(info)) = wizard.manual_jdk_status.as_ref() {
                format!("JDK {} manual", info.version)
            } else {
                "JDK manual".to_owned()
            }
        } else if let Some(jdk) = detected_jdk_for_version(&wizard.detected_jdks, wizard.java_version)
        {
            format!("JDK {} (Detectado)", jdk.version)
        } else {
            format!("{} (Auto)", wizard.java_version.display_label())
        };

        let cluster_name = wizard
            .selected_cluster_id
            .as_deref()
            .and_then(|id| clusters.iter().find(|c| c.id == id))
            .map(|c| c.name.as_str());
        let target_path = wizard.display_target_path();
        let dest_value = if let Some(cluster) = cluster_name {
            format!("{target_path} · {cluster}")
        } else {
            target_path
        };

        let (third_label, third_value) = match wizard.kind {
            ProjectKind::Maven => {
                let group = if wizard.mode == ProjectCreationMode::Advanced && wizard.use_group {
                    let g = wizard.group_id_input.trim();
                    if g.is_empty() {
                        DEFAULT_MAVEN_GROUP_ID
                    } else {
                        g
                    }
                } else {
                    DEFAULT_MAVEN_GROUP_ID
                };
                let artifact = if wizard.mode == ProjectCreationMode::Advanced {
                    let a = wizard.artifact_id_input.trim();
                    if a.is_empty() { "<artifact>" } else { a }.to_owned()
                } else if wizard.project_name.trim().is_empty() {
                    "<artifact>".to_owned()
                } else {
                    slugify_maven_artifact_id(wizard.project_name.trim())
                };
                let version = if wizard.mode == ProjectCreationMode::Advanced {
                    let v = wizard.maven_version_input.trim();
                    if v.is_empty() {
                        DEFAULT_MAVEN_VERSION
                    } else {
                        v
                    }
                } else {
                    DEFAULT_MAVEN_VERSION
                };
                let deps_count = if wizard.mode == ProjectCreationMode::Advanced {
                    wizard.selected_modules.len() + wizard.manual_dependencies.len()
                } else {
                    0
                };
                (
                    "Coordenada",
                    format!("{group}:{artifact}:{version} · {deps_count} deps"),
                )
            }
            ProjectKind::Java => {
                let pkg = if wizard.mode == ProjectCreationMode::Advanced {
                    let p = wizard.base_package.trim();
                    if p.is_empty() { "(raiz src/)" } else { p }
                } else {
                    "(raiz src/)"
                };
                let cp_count = if wizard.mode == ProjectCreationMode::Advanced {
                    wizard.classpath.len()
                } else {
                    0
                };
                (
                    "Estrutura",
                    format!("{pkg} · {cp_count} bibliotecas"),
                )
            }
        };

        for (key, val) in [
            ("Runtime", runtime_value),
            ("Destino", dest_value),
            (third_label, third_value),
        ] {
            ui.horizontal(|ui| {
                ui.add_sized(
                    Vec2::new(72.0, 18.0),
                    egui::Label::new(RichText::new(key).size(11.0).color(MUTED)),
                );
                ui.add(
                    egui::Label::new(RichText::new(&val).size(11.0).color(SECONDARY)).truncate(),
                )
                .on_hover_text(&val);
            });
        }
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
            let avail_h = ui.available_height().max(60.0);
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
                118.0
            } else {
                0.0
            };
            let tree_h = (ui.available_height() - snippet_h - 4.0).max(60.0);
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
                    .corner_radius(CornerRadius::same(5))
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
                            .max_height(74.0)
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

use super::state::ProjectWizardState;
use crate::app::workspace_ui::helpers::ide_secondary_button;
use crate::projects::{
    MavenModuleCatalogProvider, MavenModuleCategory, MavenScope, OfflineMavenCatalog,
};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SURFACE, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, Layout, RichText, Stroke, TextEdit, Vec2};

pub(super) fn render_modules_picker(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    content_w: f32,
) {
    label(ui, "Catálogo de Módulos Maven", MUTED, 12.0);

    // Alerta inline de incompatibilidade com versão Java + botão de correção em 1 clique
    let issues = wizard.maven_compatibility_issues();
    if !issues.is_empty() {
        let recommended = wizard.recommended_java_for_selected_modules();
        egui::Frame::new()
            .fill(WARNING.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0, WARNING.gamma_multiply(0.85)))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_max_width((content_w - 18.0).max(160.0));
                for issue in &issues {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("⚠ {}", issue.message))
                                .size(11.5)
                                .color(WARNING),
                        )
                        .wrap(),
                    );
                }
                if let Some(target_java) = recommended {
                    ui.add_space(4.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!(
                                    "Ajustar para {}",
                                    target_java.display_label()
                                ))
                                .size(11.5)
                                .strong()
                                .color(CANVAS),
                            )
                            .fill(WARNING)
                            .stroke(Stroke::new(1.0, WARNING))
                            .corner_radius(4),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        wizard.apply_recommended_java_for_modules();
                    }
                }
            });
        ui.add_space(4.0);
    }

    // Busca rápida local no catálogo
    let clear_w = if wizard.module_search_query.is_empty() {
        0.0
    } else {
        56.0
    };
    let search_w = (content_w - clear_w - if clear_w > 0.0 { 6.0 } else { 0.0 }).max(140.0);
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut wizard.module_search_query)
                .hint_text("Buscar módulos (ex.: lombok, spring, junit, postgres, .env)…")
                .desired_width(search_w),
        );
        if clear_w > 0.0
            && ide_secondary_button(ui, "Limpar", Vec2::new(56.0, 24.0))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            wizard.module_search_query.clear();
        }
    });

    let catalog = OfflineMavenCatalog;
    let matches = catalog.search_modules(&wizard.module_search_query);
    if matches.is_empty() {
        ui.label(
            RichText::new("Nenhum módulo encontrado para a busca informada.")
                .size(11.5)
                .color(MUTED),
        );
    } else {
        for category in MavenModuleCategory::all() {
            let in_category: Vec<_> = matches
                .iter()
                .copied()
                .filter(|m| m.category == category)
                .collect();
            if in_category.is_empty() {
                continue;
            }
            ui.add_space(3.0);
            label(ui, category.display_name(), SECONDARY, 11.5);
            for module in in_category {
                let is_selected = wizard.has_maven_module(module.id);
                let min_java_issue = module
                    .min_java_major
                    .is_some_and(|min_major| wizard.java_version.major < min_major);
                let fill = if is_selected {
                    ACCENT.gamma_multiply(0.12)
                } else {
                    SURFACE
                };
                let stroke = if is_selected {
                    Stroke::new(1.0, ACCENT.gamma_multiply(0.75))
                } else {
                    Stroke::new(1.0, BORDER)
                };
                egui::Frame::new()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(5)
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_max_width((content_w - 18.0).max(160.0));
                        ui.horizontal(|ui| {
                            let mut checked = is_selected;
                            if ui.checkbox(&mut checked, "").changed() {
                                wizard.toggle_maven_module(module.id);
                            }
                            ui.vertical(|ui| {
                                ui.set_max_width((content_w - 56.0).max(120.0));
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(module.name)
                                            .size(12.0)
                                            .strong()
                                            .color(if is_selected { ACCENT } else { TEXT }),
                                    );
                                    if let Some(min_major) = module.min_java_major {
                                        let badge_color =
                                            if min_java_issue { WARNING } else { MUTED };
                                        ui.label(
                                            RichText::new(format!("Java {min_major}+"))
                                                .size(10.5)
                                                .color(badge_color),
                                        );
                                    }
                                });
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(module.summary).size(11.0).color(MUTED),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                    });
            }
        }
    }

    ui.add_space(6.0);
    label(
        ui,
        "Coordenada manual (groupId:artifactId:version)",
        SECONDARY,
        11.5,
    );
    let scope_w = 88.0;
    let add_btn_w = 78.0;
    let coord_w = (content_w - scope_w - add_btn_w - 12.0).max(100.0);
    ui.horizontal(|ui| {
        let input_resp = ui.add(
            TextEdit::singleline(&mut wizard.manual_dep_input)
                .hint_text("groupId:artifactId:version")
                .desired_width(coord_w),
        );
        if input_resp.changed() {
            wizard.manual_dep_error = None;
        }
        egui::ComboBox::from_id_salt("project-wizard-manual-dep-scope")
            .width(scope_w)
            .selected_text(wizard.manual_dep_scope.as_str())
            .show_ui(ui, |ui| {
                for scope in [
                    MavenScope::Compile,
                    MavenScope::Provided,
                    MavenScope::Runtime,
                    MavenScope::Test,
                ] {
                    ui.selectable_value(&mut wizard.manual_dep_scope, scope, scope.as_str());
                }
            });
        let enter_pressed =
            input_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ide_secondary_button(ui, "Adicionar", Vec2::new(add_btn_w, 24.0))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
            || enter_pressed)
            && let Err(err) = wizard.add_manual_dependency_from_input()
        {
            wizard.manual_dep_error = Some(err);
        }
    });

    if let Some(err) = &wizard.manual_dep_error {
        ui.add(egui::Label::new(RichText::new(err).size(11.0).color(ERROR)).wrap());
    }

    if !wizard.manual_dependencies.is_empty() {
        let mut remove_idx = None;
        for (idx, dep) in wizard.manual_dependencies.iter().enumerate() {
            let ver = dep.version.as_deref().unwrap_or("gerenciada");
            let coord_label = format!("{}:{}:{}", dep.group_id, dep.artifact_id, ver);
            egui::Frame::new()
                .fill(EDITOR)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(5)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.set_max_width((content_w - 18.0).max(160.0));
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("×").size(12.0).color(ERROR))
                                        .fill(CANVAS)
                                        .stroke(Stroke::new(1.0, BORDER))
                                        .min_size(Vec2::new(22.0, 20.0)),
                                )
                                .on_hover_text("Remover dependência")
                                .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                            ui.add(
                                egui::Button::new(
                                    RichText::new(dep.scope.as_str()).size(10.5).color(MUTED),
                                )
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, BORDER))
                                .sense(egui::Sense::hover()),
                            );
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&coord_label).size(11.5).color(TEXT),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&coord_label);
                            });
                        });
                    });
                });
        }
        if let Some(idx) = remove_idx {
            wizard.remove_manual_dependency(idx);
        }
    }
}

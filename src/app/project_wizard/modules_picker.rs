use super::common_step::text_edit_30;
use super::state::ProjectWizardState;
use crate::app::workspace_ui::helpers::ide_secondary_button;
use crate::projects::{
    MavenModuleCatalogProvider, MavenModuleCategory, MavenScope, OfflineMavenCatalog,
};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SURFACE, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, CornerRadius, FontId, Layout, RichText, Stroke, Vec2};

pub(super) fn render_modules_picker(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    content_w: f32,
) {
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
    ui.spacing_mut().interact_size.y = 30.0;

    // Alerta inline de incompatibilidade com versão Java + botão de correção em 1 clique
    let issues = wizard.maven_compatibility_issues();
    if !issues.is_empty() {
        let recommended = wizard.recommended_java_for_selected_modules();
        egui::Frame::new()
            .fill(WARNING.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0, WARNING.gamma_multiply(0.85)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_max_width((content_w - 20.0).max(160.0));
                for issue in &issues {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("! {}", issue.message))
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
                            .corner_radius(CornerRadius::same(5))
                            .min_size(Vec2::new(140.0, 26.0)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        wizard.apply_recommended_java_for_modules();
                    }
                }
            });
    }

    // Busca rápida local no catálogo + contador de selecionados
    let selected_count = wizard.selected_modules.len() + wizard.manual_dependencies.len();
    let count_label = if selected_count == 1 {
        "1 selecionada".to_owned()
    } else {
        format!("{selected_count} selecionadas")
    };
    let count_w = 98.0;
    let clear_w = if wizard.module_search_query.is_empty() {
        0.0
    } else {
        60.0
    };
    let extra_gap = if clear_w > 0.0 { 12.0 } else { 6.0 };
    let search_w = (content_w - clear_w - count_w - extra_gap).max(110.0);

    ui.horizontal(|ui| {
        text_edit_30(
            ui,
            &mut wizard.module_search_query,
            "Buscar módulos (spring, lombok, junit, postgres, .env)…",
            search_w,
        );
        if clear_w > 0.0
            && ide_secondary_button(ui, "Limpar", Vec2::new(clear_w, 30.0))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            wizard.module_search_query.clear();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(count_label)
                    .size(11.5)
                    .color(if selected_count > 0 { ACCENT } else { MUTED }),
            );
        });
    });

    // Listagem limpa estilo Protótipo 3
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
            ui.add_space(4.0);
            label(ui, category.display_name(), SECONDARY, 11.5);
            for module in in_category {
                let is_selected = wizard.has_maven_module(module.id);
                let min_java_issue = module
                    .min_java_major
                    .is_some_and(|min_major| wizard.java_version.major < min_major);
                let fill = if is_selected {
                    ACCENT.gamma_multiply(0.10)
                } else {
                    EDITOR
                };
                let stroke = if is_selected {
                    Stroke::new(1.0, ACCENT.gamma_multiply(0.75))
                } else {
                    Stroke::new(1.0, BORDER)
                };
                let coord_hint = module
                    .dependencies
                    .first()
                    .map(|dep| format!("{}:{}", dep.group_id, dep.artifact_id))
                    .unwrap_or_default();

                egui::Frame::new()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_max_width((content_w - 20.0).max(160.0));
                        ui.horizontal(|ui| {
                            let mut checked = is_selected;
                            if ui.checkbox(&mut checked, "").changed() {
                                wizard.toggle_maven_module(module.id);
                            }

                            let badge_txt = module
                                .min_java_major
                                .map(|m| format!("Java {m}+"))
                                .unwrap_or_else(|| category_short_label(category).to_owned());
                            let badge_color = if min_java_issue { WARNING } else { MUTED };
                            let text_w = (content_w - 118.0).max(110.0);

                            ui.vertical(|ui| {
                                ui.set_max_width(text_w);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(module.name)
                                            .size(12.0)
                                            .strong()
                                            .color(if is_selected { ACCENT } else { TEXT }),
                                    );
                                    if !coord_hint.is_empty() {
                                        ui.label(
                                            RichText::new(&coord_hint)
                                                .font(FontId::monospace(10.5))
                                                .color(MUTED),
                                        );
                                    }
                                });
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(module.summary).size(11.0).color(SECONDARY),
                                    )
                                    .wrap(),
                                );
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(badge_txt).size(10.5).color(badge_color));
                            });
                        });
                    });
            }
        }
    }

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    // Seção Adicionar coordenada manual com descrição opcional
    label(ui, "Adicionar coordenada manual", SECONDARY, 12.0);
    let scope_w = 92.0;
    let add_btn_w = 84.0;
    let coord_w = (content_w - scope_w - add_btn_w - 12.0).max(110.0);
    let mut trigger_add = false;

    ui.horizontal(|ui| {
        let input_resp = text_edit_30(
            ui,
            &mut wizard.manual_dep_input,
            "groupId:artifactId:version",
            coord_w,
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
        if ide_secondary_button(ui, "Adicionar", Vec2::new(add_btn_w, 30.0))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
            || (input_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
        {
            trigger_add = true;
        }
    });

    label(ui, "Descrição (opcional)", MUTED, 11.5);
    let desc_resp = text_edit_30(
        ui,
        &mut wizard.manual_dep_description,
        "Descrição opcional da dependência (ex.: utilitários acadêmicos)",
        content_w,
    );
    if desc_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        trigger_add = true;
    }

    if trigger_add && let Err(err) = wizard.add_manual_dependency_from_input() {
        wizard.manual_dep_error = Some(err);
    }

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
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_max_width((content_w - 20.0).max(160.0));
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("×").size(12.0).color(ERROR))
                                        .fill(SURFACE)
                                        .stroke(Stroke::new(1.0, BORDER))
                                        .corner_radius(CornerRadius::same(4))
                                        .min_size(Vec2::new(22.0, 22.0)),
                                )
                                .on_hover_text("Remover dependência")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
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
                                .corner_radius(CornerRadius::same(4))
                                .sense(egui::Sense::hover()),
                            );
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&coord_label)
                                            .font(FontId::monospace(11.5))
                                            .color(TEXT),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&coord_label);
                            });
                        });
                    });
                    if let Some(desc) = dep.description.as_deref().filter(|d| !d.trim().is_empty())
                    {
                        ui.add(
                            egui::Label::new(RichText::new(desc).size(11.0).color(MUTED)).wrap(),
                        );
                    }
                });
        }
        if let Some(idx) = remove_idx {
            wizard.remove_manual_dependency(idx);
        }
    }
}

const fn category_short_label(category: MavenModuleCategory) -> &'static str {
    match category {
        MavenModuleCategory::Productivity => "Produtividade",
        MavenModuleCategory::SpringBoot => "Spring",
        MavenModuleCategory::Testing => "Testes",
        MavenModuleCategory::JsonAndLogging => "JSON & Logs",
        MavenModuleCategory::Database => "Banco",
    }
}

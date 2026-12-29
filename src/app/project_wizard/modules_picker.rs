use super::chrome::draw_chevron_button;
use super::common_step::text_edit_30;
use super::state::ProjectWizardState;
use crate::app::workspace_ui::helpers::ide_secondary_button;
use crate::icons::{self, Icon};
use crate::projects::{
    MavenModuleCatalogProvider, MavenModuleCategory, MavenScope, OfflineMavenCatalog,
};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SURFACE, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, Vec2};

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
            "Buscar módulos (spring, lombok, junit, postgres, dotenv)…",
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
                let is_expanded = wizard.expanded_modules.contains(module.id);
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
                } else if min_java_issue {
                    Stroke::new(1.0, WARNING.gamma_multiply(0.55))
                } else {
                    Stroke::new(1.0, BORDER)
                };

                egui::Frame::new()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.set_max_width((content_w - 20.0).max(160.0));
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = 24.0;
                            let mut checked = is_selected;
                            if ui.checkbox(&mut checked, "").changed() {
                                wizard.toggle_maven_module(module.id);
                            }

                            let name_color = if is_selected {
                                ACCENT
                            } else if min_java_issue {
                                WARNING
                            } else {
                                TEXT
                            };
                            let mut name_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(module.name)
                                        .size(12.0)
                                        .strong()
                                        .color(name_color),
                                )
                                .truncate(),
                            );
                            if min_java_issue
                                && let Some(min_major) = module.min_java_major
                            {
                                name_resp = name_resp
                                    .on_hover_text(format!("Requer Java {min_major}+"));
                            }
                            let _ = name_resp;

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (chev_rect, chev_resp) = ui
                                    .allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
                                let chev_resp = chev_resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(if is_expanded {
                                        "Ocultar detalhes"
                                    } else {
                                        "Mostrar detalhes"
                                    });
                                if chev_resp.hovered() || is_expanded {
                                    ui.painter().rect_filled(
                                        chev_rect,
                                        CornerRadius::same(4),
                                        if is_expanded {
                                            ACCENT.gamma_multiply(0.14)
                                        } else {
                                            RAISED
                                        },
                                    );
                                }
                                icons::draw(
                                    ui.painter(),
                                    Rect::from_center_size(chev_rect.center(), Vec2::splat(11.0)),
                                    if is_expanded {
                                        Icon::ChevronUp
                                    } else {
                                        Icon::ChevronDown
                                    },
                                    if is_expanded {
                                        ACCENT
                                    } else if min_java_issue {
                                        WARNING
                                    } else {
                                        SECONDARY
                                    },
                                );
                                if chev_resp.clicked() {
                                    if is_expanded {
                                        wizard.expanded_modules.remove(module.id);
                                    } else {
                                        wizard.expanded_modules.insert(module.id.to_owned());
                                    }
                                }
                            });
                        });

                        if is_expanded {
                            ui.indent(("module-details", module.id), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(module.summary).size(11.0).color(SECONDARY),
                                    )
                                    .wrap(),
                                );
                                for dep in module.dependencies {
                                    let coord = match dep.version {
                                        Some(ver) => {
                                            format!("{}:{}:{ver}", dep.group_id, dep.artifact_id)
                                        }
                                        None => format!("{}:{}", dep.group_id, dep.artifact_id),
                                    };
                                    ui.label(
                                        RichText::new(coord)
                                            .font(FontId::monospace(10.5))
                                            .color(MUTED),
                                    );
                                }
                                if let Some(min_major) = module.min_java_major {
                                    ui.label(
                                        RichText::new(format!("Requer Java {min_major}+"))
                                            .size(10.5)
                                            .color(if min_java_issue { WARNING } else { MUTED }),
                                    );
                                }
                            });
                        }
                    });
            }
        }
    }

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    // Seção recolhível Adicionar coordenada manual com descrição opcional
    let manual_btn_w = 212.0_f32.min(content_w);
    if draw_chevron_button(
        ui,
        "Adicionar coordenada manual",
        wizard.manual_dep_expanded,
        wizard.manual_dep_expanded,
        manual_btn_w,
        28.0,
    )
    .clicked()
    {
        wizard.manual_dep_expanded = !wizard.manual_dep_expanded;
    }

    if wizard.manual_dep_expanded {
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
                            let (rm_rect, rm_resp) =
                                ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
                            let rm_resp = rm_resp
                                .on_hover_text("Remover dependência")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.painter().rect(
                                rm_rect,
                                CornerRadius::same(4),
                                if rm_resp.hovered() {
                                    ERROR.gamma_multiply(0.16)
                                } else {
                                    SURFACE
                                },
                                Stroke::new(
                                    1.0,
                                    if rm_resp.hovered() {
                                        ERROR.gamma_multiply(0.75)
                                    } else {
                                        BORDER
                                    },
                                ),
                                egui::StrokeKind::Inside,
                            );
                            icons::draw(ui.painter(), rm_rect.shrink(5.0), Icon::Close, ERROR);
                            if rm_resp.clicked() {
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

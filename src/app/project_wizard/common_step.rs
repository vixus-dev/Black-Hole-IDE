use super::state::ProjectWizardState;
use crate::app::java_project_widgets::{detected_jdk_for_version, render_java_version_combo};
use crate::app::workspace_ui::helpers::{draw_cluster_swatch, ide_secondary_button};
use crate::projects::validate_project_name;
use crate::theme::{
    ACCENT, BORDER, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, TEXT, WARNING, label,
};
use crate::workspace::Cluster;
use eframe::egui::{self, Align, Align2, CornerRadius, Layout, RichText, Stroke, TextEdit, Vec2};
use std::path::Path;

pub(super) enum CommonStepAction {
    BrowseBaseDir,
    BrowseManualJdk,
    ResetManualJdk,
}

pub(super) fn text_edit_30(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    ui.add_sized(
        Vec2::new(width.max(60.0), 30.0),
        TextEdit::singleline(value)
            .hint_text(hint)
            .align(Align2::LEFT_CENTER)
            .margin(egui::Margin::symmetric(8, 5)),
    )
}

pub(super) fn render_start_step(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    clusters: &[Cluster],
    content_w: f32,
    name_hint: &str,
) -> Vec<CommonStepAction> {
    let mut actions = Vec::new();
    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
    ui.spacing_mut().interact_size.y = 30.0;

    label(ui, "Nome do projeto", SECONDARY, 12.0);
    text_edit_30(ui, &mut wizard.project_name, name_hint, content_w);
    let trimmed_name = wizard.project_name.trim();
    if !trimmed_name.is_empty()
        && let Err(err) = validate_project_name(trimmed_name)
    {
        ui.label(RichText::new(err).size(11.5).color(ERROR));
    }

    let final_path = wizard.display_target_path();
    ui.add(
        egui::Label::new(
            RichText::new(format!("Pasta final: {final_path}"))
                .size(11.5)
                .color(MUTED),
        )
        .truncate(),
    )
    .on_hover_text(final_path);

    ui.add_space(4.0);
    label(ui, "Versão Java", SECONDARY, 12.0);
    if let Some(next_spec) = render_java_version_combo(
        ui,
        "project-wizard-java-version",
        wizard.java_version,
        &wizard.detected_jdks,
        wizard.jdk_discovery_in_progress,
        true,
        content_w,
    ) {
        wizard.java_version = next_spec;
        wizard.java_version_user_selected = true;
    }

    ui.add_space(4.0);
    let extras_summary = build_extras_summary(wizard, clusters);
    ui.horizontal(|ui| {
        let toggle_txt = if wizard.extras_expanded {
            "Extras ▴"
        } else {
            "Extras ▾"
        };
        let active = wizard.extras_expanded;
        let btn = egui::Button::new(
            RichText::new(toggle_txt)
                .size(12.0)
                .strong()
                .color(if active { ACCENT } else { TEXT }),
        )
        .fill(if active {
            ACCENT.gamma_multiply(0.14)
        } else {
            RAISED
        })
        .stroke(Stroke::new(1.0, if active { ACCENT } else { BORDER }))
        .corner_radius(CornerRadius::same(6))
        .min_size(Vec2::new(88.0, 28.0));
        if ui
            .add(btn)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            wizard.extras_expanded = !wizard.extras_expanded;
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(
                egui::Label::new(RichText::new(&extras_summary).size(11.5).color(MUTED)).truncate(),
            )
            .on_hover_text(&extras_summary);
        });
    });

    if wizard.extras_expanded {
        render_extras_panel(ui, wizard, clusters, content_w, &mut actions);
    }

    actions
}

fn build_extras_summary(wizard: &ProjectWizardState, clusters: &[Cluster]) -> String {
    let base_leaf = Path::new(wizard.base_dir_input.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Pasta-base");
    let jdk_part = if !wizard.manual_jdk_input.trim().is_empty() {
        "JDK manual".to_owned()
    } else if detected_jdk_for_version(&wizard.detected_jdks, wizard.java_version).is_some() {
        format!("JDK {} Auto", wizard.java_version.display_code())
    } else {
        "JDK Auto".to_owned()
    };
    if let Some(cluster_name) = wizard
        .selected_cluster_id
        .as_deref()
        .and_then(|id| clusters.iter().find(|c| c.id == id))
        .map(|c| c.name.as_str())
    {
        format!("{base_leaf} · {cluster_name} · {jdk_part}")
    } else {
        format!("{base_leaf} · {jdk_part}")
    }
}

fn render_extras_panel(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    clusters: &[Cluster],
    content_w: f32,
    actions: &mut Vec<CommonStepAction>,
) {
    let inner_w = (content_w - 22.0).max(160.0);
    egui::Frame::new()
        .fill(EDITOR)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            ui.spacing_mut().interact_size.y = 30.0;

            label(ui, "Pasta-base", SECONDARY, 12.0);
            let browse_w = 92.0;
            let dir_input_w = (inner_w - browse_w - 6.0).max(110.0);
            ui.horizontal(|ui| {
                let resp = text_edit_30(
                    ui,
                    &mut wizard.base_dir_input,
                    "Selecione a pasta-base dos projetos",
                    dir_input_w,
                );
                if resp.changed() {
                    wizard.create_in_workspace_dir = false;
                    wizard.previous_base_dir_before_workspace = None;
                }
                if ide_secondary_button(ui, "Procurar…", Vec2::new(browse_w, 30.0))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    actions.push(CommonStepAction::BrowseBaseDir);
                }
            });

            ui.checkbox(
                &mut wizard.save_as_default_projects_dir,
                "Definir como padrão para novos projetos",
            );

            if let Some(ws_name) = wizard.active_workspace_name.clone() {
                let mut in_ws = wizard.create_in_workspace_dir;
                if ui
                    .checkbox(&mut in_ws, format!("Criar na pasta do workspace ({ws_name})"))
                    .changed()
                {
                    wizard.set_create_in_workspace_dir(in_ws);
                }
            }

            if !clusters.is_empty() {
                ui.horizontal(|ui| {
                    label(ui, "Cluster:", SECONDARY, 12.0);
                    let selected_name = wizard
                        .selected_cluster_id
                        .as_deref()
                        .and_then(|id| clusters.iter().find(|c| c.id == id))
                        .map(|c| c.name.as_str())
                        .unwrap_or("Sem cluster (raiz do workspace)");
                    egui::ComboBox::from_id_salt("project-wizard-cluster-combo")
                        .width((inner_w - 64.0).max(120.0))
                        .selected_text(selected_name)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    wizard.selected_cluster_id.is_none(),
                                    "Sem cluster (raiz do workspace)",
                                )
                                .clicked()
                            {
                                wizard.selected_cluster_id = None;
                            }
                            for cluster in clusters {
                                let is_selected =
                                    wizard.selected_cluster_id.as_deref() == Some(&cluster.id);
                                ui.horizontal(|ui| {
                                    draw_cluster_swatch(
                                        ui,
                                        cluster.bg_color,
                                        cluster.accent_color,
                                        12.0,
                                    );
                                    if ui.selectable_label(is_selected, &cluster.name).clicked() {
                                        wizard.selected_cluster_id = Some(cluster.id.clone());
                                    }
                                });
                            }
                        });
                });
            }

            ui.add_space(2.0);
            label(ui, "Pasta JDK manual (opcional)", SECONDARY, 12.0);
            let has_manual = !wizard.manual_jdk_input.trim().is_empty();
            let jdk_btn_w = 92.0;
            let auto_btn_w = 54.0;
            let buttons_w = if has_manual {
                jdk_btn_w + auto_btn_w + 12.0
            } else {
                jdk_btn_w + 6.0
            };
            let jdk_input_w = (inner_w - buttons_w).max(100.0);
            ui.horizontal(|ui| {
                text_edit_30(
                    ui,
                    &mut wizard.manual_jdk_input,
                    "Automático (usar JDK detectado)",
                    jdk_input_w,
                );
                if ide_secondary_button(ui, "Pasta JDK…", Vec2::new(jdk_btn_w, 30.0))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    actions.push(CommonStepAction::BrowseManualJdk);
                }
                if has_manual
                    && ide_secondary_button(ui, "Auto", Vec2::new(auto_btn_w, 30.0))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                {
                    actions.push(CommonStepAction::ResetManualJdk);
                }
            });

            if let Some(warning) = wizard.jdk_compatibility_warning() {
                ui.add(egui::Label::new(RichText::new(warning).size(11.5).color(WARNING)).wrap());
            } else if has_manual && let Some(Ok(info)) = wizard.manual_jdk_status.as_ref() {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "JDK manual válido: {} ({})",
                            info.version,
                            info.home.display()
                        ))
                        .size(11.5)
                        .color(SUCCESS),
                    )
                    .truncate(),
                )
                .on_hover_text(info.home.display().to_string());
            }
        });
}

pub(super) fn render_git_init_checkbox(ui: &mut egui::Ui, wizard: &mut ProjectWizardState) {
    let git_available = wizard.tools_availability.git.available;
    let git_tip = if wizard.tool_probe_in_progress {
        "Verificando disponibilidade do Git em segundo plano…".to_owned()
    } else if git_available {
        wizard.tools_availability.git.message.clone()
    } else {
        format!(
            "Git não detectado na máquina ({}).",
            wizard.tools_availability.git.message
        )
    };
    ui.add_enabled(
        git_available,
        egui::Checkbox::new(
            &mut wizard.run_git_init,
            "Inicializar repositório Git (git init)",
        ),
    )
    .on_hover_text(&git_tip)
    .on_disabled_hover_text(&git_tip);
}

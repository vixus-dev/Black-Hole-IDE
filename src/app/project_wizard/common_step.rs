use super::state::ProjectWizardState;
use crate::app::java_project_widgets::{
    ManualJdkWidgetAction, render_java_version_combo, render_manual_jdk_input,
};
use crate::app::workspace_ui::helpers::{draw_cluster_swatch, ide_secondary_button};
use crate::projects::{ProjectCreationMode, validate_project_name};
use crate::theme::{ACCENT, BORDER, ERROR, MUTED, SECONDARY, SURFACE, TEXT, label};
use crate::workspace::Cluster;
use eframe::egui::{self, CornerRadius, RichText, Stroke, TextEdit, Vec2};

pub(super) enum CommonStepAction {
    BrowseBaseDir,
    BrowseManualJdk,
    ResetManualJdk,
}

pub(super) fn render_mode_selector(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    content_w: f32,
    simple_subtitle: &str,
    advanced_subtitle: &str,
) {
    label(ui, "Modo de criação", MUTED, 12.0);
    let card_gap = 8.0;
    let card_w = ((content_w - card_gap) * 0.5).floor().max(120.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = card_gap;
        for (mode, title, subtitle) in [
            (ProjectCreationMode::Simple, "Simples", simple_subtitle),
            (ProjectCreationMode::Advanced, "Avançado", advanced_subtitle),
        ] {
            let selected = wizard.mode == mode;
            let fill = if selected {
                ACCENT.gamma_multiply(0.16)
            } else {
                SURFACE
            };
            let stroke = if selected {
                Stroke::new(1.25, ACCENT)
            } else {
                Stroke::new(1.0, BORDER)
            };
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(card_w, 46.0), egui::Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                fill,
                stroke,
                egui::StrokeKind::Inside,
            );
            let inner = rect.shrink2(Vec2::new(10.0, 6.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                ui.label(RichText::new(title).size(12.5).strong().color(if selected {
                    ACCENT
                } else {
                    TEXT
                }));
                ui.add(
                    egui::Label::new(RichText::new(subtitle).size(11.0).color(MUTED)).truncate(),
                );
            });
            if resp.clicked() {
                wizard.mode = mode;
            }
        }
    });
}

pub(super) fn render_identity_and_destination(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    clusters: &[Cluster],
    content_w: f32,
    name_hint: &str,
    actions: &mut Vec<CommonStepAction>,
) {
    label(ui, "Identificação e destino", MUTED, 12.0);
    label(ui, "Nome do projeto", SECONDARY, 12.0);
    ui.add(
        TextEdit::singleline(&mut wizard.project_name)
            .hint_text(name_hint)
            .desired_width(content_w),
    );
    let trimmed_name = wizard.project_name.trim();
    if !trimmed_name.is_empty()
        && let Err(err) = validate_project_name(trimmed_name)
    {
        ui.label(RichText::new(err).size(11.5).color(ERROR));
    }

    label(ui, "Pasta-base", SECONDARY, 12.0);
    let browse_w = 92.0;
    let dir_input_w = (content_w - browse_w - 6.0).max(120.0);
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut wizard.base_dir_input)
                .hint_text("Selecione a pasta onde a pasta do projeto será criada")
                .desired_width(dir_input_w),
        );
        if ide_secondary_button(ui, "Procurar…", Vec2::new(browse_w, 26.0))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            actions.push(CommonStepAction::BrowseBaseDir);
        }
    });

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

    ui.checkbox(
        &mut wizard.save_as_default_projects_dir,
        "Definir esta pasta como padrão para novos projetos",
    );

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
                .width((content_w - 68.0).max(140.0))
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
                            draw_cluster_swatch(ui, cluster.bg_color, cluster.accent_color, 12.0);
                            if ui.selectable_label(is_selected, &cluster.name).clicked() {
                                wizard.selected_cluster_id = Some(cluster.id.clone());
                            }
                        });
                    }
                });
        });
    }
}

pub(super) fn render_java_version_section(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    content_w: f32,
    actions: &mut Vec<CommonStepAction>,
) {
    label(ui, "Versão do Java e JDK", MUTED, 12.0);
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

    label(
        ui,
        "Pasta JDK manual do projeto (opcional)",
        SECONDARY,
        11.5,
    );
    let compatibility_warning = wizard.jdk_compatibility_warning();
    if let Some(action) = render_manual_jdk_input(
        ui,
        &mut wizard.manual_jdk_input,
        wizard.manual_jdk_status.as_ref(),
        compatibility_warning.as_deref(),
        "Automático (usar JDK detectado)",
        "Auto",
        content_w,
    ) {
        match action {
            ManualJdkWidgetAction::Browse => actions.push(CommonStepAction::BrowseManualJdk),
            ManualJdkWidgetAction::Reset => actions.push(CommonStepAction::ResetManualJdk),
        }
    }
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

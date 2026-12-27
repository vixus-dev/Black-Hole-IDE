use super::state::ProjectWizardState;
use crate::app::workspace_ui::helpers::{draw_cluster_swatch, ide_secondary_button};
use crate::projects::{
    JavaVersionSpec, ProjectCreationMode, SUPPORTED_JAVA_VERSIONS, validate_project_name,
};
use crate::theme::{
    ACCENT, BORDER, ERROR, MUTED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING, label,
};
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
    let selected_detected = wizard
        .detected_jdk_for_version(wizard.java_version)
        .is_some();
    let selected_label = format_java_combo_label(wizard.java_version, selected_detected);
    egui::ComboBox::from_id_salt("project-wizard-java-version")
        .width(content_w)
        .selected_text(selected_label)
        .show_ui(ui, |ui| {
            for spec in SUPPORTED_JAVA_VERSIONS {
                let detected = wizard.detected_jdk_for_version(spec).is_some();
                let item_label = format_java_combo_label(spec, detected);
                let is_selected = wizard.java_version == spec;
                let text = if detected {
                    RichText::new(item_label).color(if is_selected { ACCENT } else { SUCCESS })
                } else {
                    RichText::new(item_label).color(if is_selected { ACCENT } else { TEXT })
                };
                if ui.selectable_label(is_selected, text).clicked() {
                    wizard.java_version = spec;
                    wizard.java_version_user_selected = true;
                }
            }
        });

    if wizard.jdk_discovery_in_progress {
        ui.label(
            RichText::new("● Buscando JDKs instalados na máquina…")
                .size(11.5)
                .color(SECONDARY),
        );
    } else if let Some(jdk) = wizard.detected_jdk_for_version(wizard.java_version) {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "● JDK {} detectado: {}",
                    jdk.version,
                    jdk.home.display()
                ))
                .size(11.5)
                .color(SUCCESS),
            )
            .truncate(),
        )
        .on_hover_text(jdk.home.display().to_string());
    } else {
        ui.label(
            RichText::new(format!(
                "● Nenhum JDK {} detectado automaticamente (usará o padrão do runtime ou pasta manual)",
                wizard.java_version.display_code()
            ))
            .size(11.5)
            .color(WARNING),
        );
    }

    label(
        ui,
        "Pasta JDK manual do projeto (opcional)",
        SECONDARY,
        11.5,
    );
    let has_manual_jdk = !wizard.manual_jdk_input.trim().is_empty();
    let jdk_btn_w = if has_manual_jdk { 148.0 } else { 96.0 };
    let jdk_input_w = (content_w - jdk_btn_w - 6.0).max(100.0);
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut wizard.manual_jdk_input)
                .hint_text("Automático (usar JDK detectado)")
                .desired_width(jdk_input_w),
        );
        if ide_secondary_button(ui, "Pasta JDK…", Vec2::new(90.0, 26.0))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            actions.push(CommonStepAction::BrowseManualJdk);
        }
        if has_manual_jdk
            && ide_secondary_button(ui, "Auto", Vec2::new(50.0, 26.0))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            actions.push(CommonStepAction::ResetManualJdk);
        }
    });

    if let Some(warning) = wizard.jdk_compatibility_warning() {
        ui.label(RichText::new(warning).size(11.5).color(WARNING));
    } else if has_manual_jdk && let Some(Ok(info)) = &wizard.manual_jdk_status {
        ui.label(
            RichText::new(format!(
                "✓ JDK manual válido: {} ({})",
                info.version,
                info.home.display()
            ))
            .size(11.5)
            .color(SUCCESS),
        );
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

fn format_java_combo_label(spec: JavaVersionSpec, detected: bool) -> String {
    let base = spec.display_label();
    if detected {
        format!("{base} · Detectado")
    } else {
        base
    }
}

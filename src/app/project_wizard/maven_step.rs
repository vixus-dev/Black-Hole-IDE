use super::common_step::{
    CommonStepAction, render_git_init_checkbox, render_identity_and_destination,
    render_java_version_section, render_mode_selector,
};
use super::modules_picker::render_modules_picker;
use super::state::ProjectWizardState;
use crate::app::workspace_ui::helpers::ide_secondary_button;
use crate::projects::{
    DEFAULT_MAVEN_VERSION, ProjectCreationMode, validate_java_package,
    validate_maven_coordinate_part, validate_maven_version,
};
use crate::theme::{BORDER, ERROR, MUTED, SECONDARY, WARNING, label};
use crate::workspace::Cluster;
use eframe::egui::{self, RichText, Stroke, TextEdit, Vec2};

pub(super) fn render_maven_step(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    clusters: &[Cluster],
    max_width: f32,
) -> Vec<CommonStepAction> {
    let mut actions = Vec::new();
    let content_w = (max_width - 14.0).max(200.0);
    ui.set_max_width(content_w);
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);

    render_mode_selector(
        ui,
        wizard,
        content_w,
        "Nome, destino, Java e Main",
        "Coordenadas, módulos, Wrapper e Git",
    );

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    render_identity_and_destination(
        ui,
        wizard,
        clusters,
        content_w,
        "Ex.: minha-api-maven",
        &mut actions,
    );

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    render_java_version_section(ui, wizard, content_w, &mut actions);

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    label(ui, "Estrutura Maven", MUTED, 12.0);
    ui.checkbox(
        &mut wizard.create_main_class,
        "Criar classe Main (Main.java)",
    );

    if wizard.mode == ProjectCreationMode::Advanced {
        ui.add_space(4.0);
        label(ui, "Coordenadas do pom.xml", MUTED, 12.0);

        label(ui, "artifactId", SECONDARY, 12.0);
        let auto_btn_w = if wizard.artifact_id_user_edited {
            54.0
        } else {
            0.0
        };
        let artifact_w =
            (content_w - auto_btn_w - if auto_btn_w > 0.0 { 6.0 } else { 0.0 }).max(120.0);
        ui.horizontal(|ui| {
            let resp = ui.add(
                TextEdit::singleline(&mut wizard.artifact_id_input)
                    .hint_text("Sincronizado com o nome do projeto")
                    .desired_width(artifact_w),
            );
            if resp.changed() {
                wizard.artifact_id_user_edited = true;
            }
            if auto_btn_w > 0.0
                && ide_secondary_button(ui, "Auto", Vec2::new(54.0, 24.0))
                    .on_hover_text("Voltar a sincronizar artifactId com o nome do projeto")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                wizard.artifact_id_user_edited = false;
                wizard.sync_artifact_id_from_name();
            }
        });
        let trimmed_artifact = wizard.artifact_id_input.trim();
        if !trimmed_artifact.is_empty()
            && let Err(err) = validate_maven_coordinate_part(trimmed_artifact, "artifactId")
        {
            ui.label(RichText::new(err).size(11.5).color(ERROR));
        }

        label(ui, "Versão do artefato", SECONDARY, 12.0);
        ui.add(
            TextEdit::singleline(&mut wizard.maven_version_input)
                .hint_text(DEFAULT_MAVEN_VERSION)
                .desired_width(content_w),
        );
        let trimmed_ver = wizard.maven_version_input.trim();
        if !trimmed_ver.is_empty()
            && let Err(err) = validate_maven_version(trimmed_ver)
        {
            ui.label(RichText::new(err).size(11.5).color(ERROR));
        }

        ui.add_space(2.0);
        ui.checkbox(&mut wizard.use_group, "Pertence a um grupo");
        if wizard.use_group {
            label(ui, "groupId", SECONDARY, 12.0);
            ui.add(
                TextEdit::singleline(&mut wizard.group_id_input)
                    .hint_text("Ex.: com.gemini.inc")
                    .desired_width(content_w),
            );

            egui::Frame::new()
                .fill(WARNING.gamma_multiply(0.11))
                .stroke(Stroke::new(1.0, WARNING.gamma_multiply(0.7)))
                .corner_radius(5)
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_max_width((content_w - 18.0).max(160.0));
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Aviso: cada '.' no groupId cria uma subpasta em src/main/java/ (ex.: com.gemini.inc -> src/main/java/com/gemini/inc/Main.java).",
                            )
                            .size(11.0)
                            .color(WARNING),
                        )
                        .wrap(),
                    );
                });

            let trimmed_group = wizard.group_id_input.trim();
            if trimmed_group.is_empty() {
                ui.label(
                    RichText::new("Informe o groupId ou desmarque 'Pertence a um grupo'.")
                        .size(11.5)
                        .color(ERROR),
                );
            } else if let Err(err) = validate_java_package(trimmed_group) {
                ui.label(RichText::new(err).size(11.5).color(ERROR));
            }
        }

        ui.add_space(4.0);
        label(ui, "Descrição (opcional)", SECONDARY, 12.0);
        ui.add(
            TextEdit::singleline(&mut wizard.description)
                .hint_text("Ex.: API REST Maven gerenciada pela Black Hole IDE")
                .desired_width(content_w),
        );

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        render_modules_picker(ui, wizard, content_w);

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        label(ui, "Arquivos auxiliares, Git e Wrapper", MUTED, 12.0);
        ui.checkbox(&mut wizard.create_gitignore, "Gerar .gitignore");
        ui.checkbox(&mut wizard.create_readme, "Gerar README.md");
        render_git_init_checkbox(ui, wizard);

        let mvn_available = wizard.tools_availability.maven.available;
        let mvn_tip = if wizard.tool_probe_in_progress {
            "Verificando disponibilidade do Maven (mvn) em segundo plano…".to_owned()
        } else if mvn_available {
            wizard.tools_availability.maven.message.clone()
        } else {
            format!(
                "Maven (mvn) não encontrado na máquina ({}). Instale o Maven ou configure MAVEN_HOME para gerar o wrapper.",
                wizard.tools_availability.maven.message
            )
        };
        ui.add_enabled(
            mvn_available,
            egui::Checkbox::new(
                &mut wizard.generate_maven_wrapper,
                "Gerar Maven Wrapper (mvnw / mvnw.cmd)",
            ),
        )
        .on_hover_text(&mvn_tip)
        .on_disabled_hover_text(&mvn_tip);

        let _ = BORDER;
    }

    actions
}

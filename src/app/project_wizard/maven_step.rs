use super::common_step::{render_column_top_label, render_git_init_checkbox, text_edit_30};
use super::modules_picker::render_modules_picker;
use super::state::ProjectWizardState;
use crate::app::workspace_ui::helpers::ide_secondary_button;
use crate::projects::{
    DEFAULT_MAVEN_VERSION, validate_java_package, validate_maven_coordinate_part,
    validate_maven_version,
};
use crate::theme::{ERROR, MUTED, SECONDARY, label};
use eframe::egui::{self, RichText, Vec2};

pub(super) fn render_maven_organization_step(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    content_w: f32,
) {
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
    ui.spacing_mut().interact_size.y = 30.0;

    render_column_top_label(ui, "artifactId", content_w);
    let auto_btn_w = if wizard.artifact_id_user_edited {
        56.0
    } else {
        0.0
    };
    let artifact_w =
        (content_w - auto_btn_w - if auto_btn_w > 0.0 { 6.0 } else { 0.0 }).max(120.0);
    ui.horizontal(|ui| {
        let resp = text_edit_30(
            ui,
            &mut wizard.artifact_id_input,
            "Sincronizado com o nome do projeto",
            artifact_w,
        );
        if resp.changed() {
            wizard.artifact_id_user_edited = true;
        }
        if auto_btn_w > 0.0
            && ide_secondary_button(ui, "Auto", Vec2::new(auto_btn_w, 30.0))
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
    text_edit_30(
        ui,
        &mut wizard.maven_version_input,
        DEFAULT_MAVEN_VERSION,
        content_w,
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
        text_edit_30(
            ui,
            &mut wizard.group_id_input,
            "Ex.: com.gemini.inc",
            content_w,
        );
        ui.label(
            RichText::new("Cada '.' no groupId cria uma subpasta em src/main/java/.")
                .size(11.0)
                .color(MUTED),
        )
        .on_hover_text(
            "Ex.: com.gemini.inc gera src/main/java/com/gemini/inc/Main.java.",
        );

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
    text_edit_30(
        ui,
        &mut wizard.description,
        "Ex.: API REST Maven gerenciada pela Black Hole IDE",
        content_w,
    );

    ui.add_space(4.0);
    ui.checkbox(&mut wizard.create_main_class, "Gerar Main.java");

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
        egui::Checkbox::new(&mut wizard.generate_maven_wrapper, "Gerar Maven Wrapper"),
    )
    .on_hover_text(&mvn_tip)
    .on_disabled_hover_text(&mvn_tip);
}

pub(super) fn render_maven_modules_step(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    content_w: f32,
) {
    render_modules_picker(ui, wizard, content_w);
}

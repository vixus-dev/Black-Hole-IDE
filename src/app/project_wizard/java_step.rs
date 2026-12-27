use super::common_step::{
    CommonStepAction, render_git_init_checkbox, render_identity_and_destination,
    render_java_version_section, render_mode_selector,
};
use super::state::ProjectWizardState;
use crate::app::java_project_widgets::{ClasspathEditorAction, render_classpath_editor};
use crate::projects::{ClasspathEntryKind, ProjectCreationMode, validate_java_package};
use crate::theme::{ERROR, MUTED, SECONDARY, label};
use crate::workspace::Cluster;
use eframe::egui::{self, RichText, TextEdit, Vec2};
use std::path::PathBuf;

pub(super) enum JavaStepAction {
    Common(CommonStepAction),
    AddClasspathJars,
    AddClasspathDir,
    ToggleWorkspaceLib(PathBuf),
    RemoveClasspath(usize),
    SetClasspathKind(usize, ClasspathEntryKind),
}

pub(super) fn render_java_step(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    clusters: &[Cluster],
    workspace_libs: &[PathBuf],
    max_width: f32,
) -> Vec<JavaStepAction> {
    let mut actions = Vec::new();
    let mut common_actions = Vec::new();
    let content_w = (max_width - 14.0).max(200.0);
    ui.set_max_width(content_w);
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);

    render_mode_selector(
        ui,
        wizard,
        content_w,
        "Nome, destino, Java e Main",
        "Pacote, Classpath, README e Git",
    );

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    render_identity_and_destination(
        ui,
        wizard,
        clusters,
        content_w,
        "Ex.: minha-aplicacao-java",
        &mut common_actions,
    );

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    render_java_version_section(ui, wizard, content_w, &mut common_actions);

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    label(ui, "Estrutura e arquivos", MUTED, 12.0);
    ui.checkbox(
        &mut wizard.create_main_class,
        "Criar classe Main (Main.java)",
    );

    if wizard.mode == ProjectCreationMode::Advanced {
        ui.add_space(4.0);
        label(ui, "Descrição (opcional)", SECONDARY, 12.0);
        ui.add(
            TextEdit::singleline(&mut wizard.description)
                .hint_text("Ex.: Serviço CLI para processamento de pedidos")
                .desired_width(content_w),
        );

        label(ui, "Pacote base (opcional)", SECONDARY, 12.0);
        ui.add(
            TextEdit::singleline(&mut wizard.base_package)
                .hint_text("Ex.: com.empresa.app")
                .desired_width(content_w),
        );
        ui.label(
            RichText::new(
                "Cada '.' cria uma subpasta em src/ (ex.: com.app -> src/com/app/Main.java).",
            )
            .size(11.0)
            .color(MUTED),
        );
        let trimmed_pkg = wizard.base_package.trim();
        if !trimmed_pkg.is_empty()
            && let Err(err) = validate_java_package(trimmed_pkg)
        {
            ui.label(RichText::new(err).size(11.5).color(ERROR));
        }

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        for cp_action in render_classpath_editor(ui, &wizard.classpath, workspace_libs, content_w) {
            match cp_action {
                ClasspathEditorAction::AddJars => actions.push(JavaStepAction::AddClasspathJars),
                ClasspathEditorAction::AddDir => actions.push(JavaStepAction::AddClasspathDir),
                ClasspathEditorAction::ToggleWorkspaceLib(path) => {
                    actions.push(JavaStepAction::ToggleWorkspaceLib(path));
                }
                ClasspathEditorAction::Remove(idx) => {
                    actions.push(JavaStepAction::RemoveClasspath(idx));
                }
                ClasspathEditorAction::SetKind(idx, kind) => {
                    actions.push(JavaStepAction::SetClasspathKind(idx, kind));
                }
            }
        }

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        label(ui, "Arquivos auxiliares e Git", MUTED, 12.0);
        ui.checkbox(&mut wizard.create_gitignore, "Gerar .gitignore");
        ui.checkbox(&mut wizard.create_readme, "Gerar README.md");
        render_git_init_checkbox(ui, wizard);
    }

    let mut merged = Vec::with_capacity(common_actions.len() + actions.len());
    merged.extend(common_actions.into_iter().map(JavaStepAction::Common));
    merged.extend(actions);
    merged
}

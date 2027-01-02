use super::common_step::{render_column_top_label, render_git_init_checkbox, text_edit_30};
use super::state::ProjectWizardState;
use crate::app::java_project_widgets::{ClasspathEditorAction, render_classpath_editor};
use crate::projects::{ClasspathEntryKind, validate_java_package};
use crate::theme::{BORDER, EDITOR, ERROR, MUTED, SECONDARY, label};
use eframe::egui::{self, CornerRadius, RichText, Stroke, Vec2};
use std::path::PathBuf;

pub(super) enum JavaStepAction {
    AddClasspathJars,
    AddClasspathDir,
    ToggleWorkspaceLib(PathBuf),
    RemoveClasspath(usize),
    SetClasspathKind(usize, ClasspathEntryKind),
}

pub(super) fn render_java_organization_step(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    content_w: f32,
) {
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
    ui.spacing_mut().interact_size.y = 30.0;

    render_column_top_label(ui, "Pacote base (opcional)", content_w);
    text_edit_30(
        ui,
        &mut wizard.base_package,
        "Ex.: com.empresa.app",
        content_w,
    );
    ui.label(
        RichText::new("Cada '.' cria uma subpasta em src/ (ex.: com.app → src/com/app).")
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
    label(ui, "Descrição (opcional)", SECONDARY, 12.0);
    text_edit_30(
        ui,
        &mut wizard.description,
        "Ex.: Serviço CLI para processamento de pedidos",
        content_w,
    );

    ui.add_space(4.0);
    ui.checkbox(&mut wizard.create_main_class, "Gerar Main.java");

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    label(ui, "Arquivos auxiliares e Git", MUTED, 12.0);
    ui.checkbox(&mut wizard.create_gitignore, "Gerar .gitignore");
    ui.checkbox(&mut wizard.create_readme, "Gerar README.md");
    render_git_init_checkbox(ui, wizard);
}

pub(super) fn render_java_libraries_step(
    ui: &mut egui::Ui,
    wizard: &mut ProjectWizardState,
    workspace_libs: &[PathBuf],
    content_w: f32,
) -> Vec<JavaStepAction> {
    let mut actions = Vec::new();
    let inner_w = (content_w - 22.0).max(160.0);

    egui::Frame::new()
        .fill(EDITOR)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

            for cp_action in render_classpath_editor(ui, &wizard.classpath, workspace_libs, inner_w)
            {
                match cp_action {
                    ClasspathEditorAction::AddJars => {
                        actions.push(JavaStepAction::AddClasspathJars)
                    }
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
        });

    actions
}

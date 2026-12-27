use super::common_step::{
    CommonStepAction, render_git_init_checkbox, render_identity_and_destination,
    render_java_version_section, render_mode_selector,
};
use super::state::ProjectWizardState;
use crate::app::workspace_ui::helpers::ide_secondary_button;
use crate::icons::{self, Icon};
use crate::projects::{ClasspathEntryKind, ProjectCreationMode, validate_java_package};
use crate::theme::{ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, TEXT, label};
use crate::workspace::Cluster;
use eframe::egui::{self, Align, Layout, RichText, Stroke, TextEdit, Vec2};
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

        label(ui, "Classpath (bibliotecas JAR e pastas)", MUTED, 12.0);
        ui.horizontal(|ui| {
            if ide_secondary_button(ui, "Adicionar JAR…", Vec2::new(118.0, 26.0))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(JavaStepAction::AddClasspathJars);
            }
            if ide_secondary_button(ui, "Adicionar pasta…", Vec2::new(124.0, 26.0))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(JavaStepAction::AddClasspathDir);
            }
        });

        if !workspace_libs.is_empty() {
            ui.add_space(2.0);
            label(ui, "Bibliotecas do Workspace", SECONDARY, 11.5);
            for lib_path in workspace_libs {
                let mut checked = wizard.has_workspace_lib(lib_path);
                let lib_name = lib_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("lib.jar");
                if ui
                    .checkbox(&mut checked, lib_name)
                    .on_hover_text(lib_path.display().to_string())
                    .changed()
                {
                    actions.push(JavaStepAction::ToggleWorkspaceLib(lib_path.clone()));
                }
            }
        }

        let custom_entries: Vec<(usize, _)> = wizard
            .classpath
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind != ClasspathEntryKind::WorkspaceLib)
            .map(|(idx, entry)| (idx, entry.clone()))
            .collect();

        if custom_entries.is_empty() && workspace_libs.is_empty() {
            ui.label(
                RichText::new("Nenhuma biblioteca adicionada ao classpath.")
                    .size(11.5)
                    .color(MUTED),
            );
        } else {
            for (idx, entry) in custom_entries {
                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(5)
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_max_width((content_w - 18.0).max(160.0));
                        ui.horizontal(|ui| {
                            icons::draw_inline(
                                ui,
                                if entry.is_dir {
                                    Icon::Folder
                                } else {
                                    Icon::Archive
                                },
                                13.0,
                                ACCENT,
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("×").size(12.0).color(ERROR))
                                            .fill(CANVAS)
                                            .stroke(Stroke::new(1.0, BORDER))
                                            .min_size(Vec2::new(22.0, 20.0)),
                                    )
                                    .on_hover_text("Remover do classpath")
                                    .clicked()
                                {
                                    actions.push(JavaStepAction::RemoveClasspath(idx));
                                }

                                if !entry.is_dir {
                                    let next_kind = if entry.kind == ClasspathEntryKind::CopyToLib {
                                        ClasspathEntryKind::Reference
                                    } else {
                                        ClasspathEntryKind::CopyToLib
                                    };
                                    let mode_text = if entry.kind == ClasspathEntryKind::CopyToLib {
                                        "Copiar para lib/"
                                    } else {
                                        "Referenciar"
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(mode_text).size(11.0).color(TEXT),
                                            )
                                            .fill(RAISED)
                                            .stroke(Stroke::new(1.0, BORDER))
                                            .min_size(Vec2::new(98.0, 20.0)),
                                        )
                                        .on_hover_text("Clique para alternar entre copiar para lib/ e referenciar caminho")
                                        .clicked()
                                    {
                                        actions.push(JavaStepAction::SetClasspathKind(
                                            idx, next_kind,
                                        ));
                                    }
                                } else {
                                    ui.label(
                                        RichText::new("Referenciar pasta")
                                            .size(11.0)
                                            .color(MUTED),
                                    );
                                }

                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(entry.file_label())
                                                .size(12.0)
                                                .color(TEXT),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(entry.path.display().to_string());
                                });
                            });
                        });
                    });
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

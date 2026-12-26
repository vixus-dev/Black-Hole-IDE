use super::state::ProjectWizardState;
use crate::app::workspace_ui::helpers::{draw_cluster_swatch, ide_secondary_button};
use crate::icons::{self, Icon};
use crate::projects::{
    ClasspathEntryKind, JavaVersionSpec, ProjectCreationMode, SUPPORTED_JAVA_VERSIONS,
    validate_java_package, validate_project_name,
};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT,
    WARNING, label,
};
use crate::workspace::Cluster;
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke, TextEdit, Vec2};
use std::path::PathBuf;

pub(super) enum JavaStepAction {
    BrowseBaseDir,
    BrowseManualJdk,
    ResetManualJdk,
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
    let content_w = (max_width - 14.0).max(200.0);
    ui.set_max_width(content_w);
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);

    // 1. Seletor de Modo (Simples vs Avançado)
    label(ui, "Modo de criação", MUTED, 12.0);
    let card_gap = 8.0;
    let card_w = ((content_w - card_gap) * 0.5).floor().max(120.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = card_gap;
        for (mode, title, subtitle) in [
            (
                ProjectCreationMode::Simple,
                "Simples",
                "Nome, destino, Java e Main",
            ),
            (
                ProjectCreationMode::Advanced,
                "Avançado",
                "Pacote, Classpath, README e Git",
            ),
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

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    // 2. Identificação do Projeto
    label(ui, "Identificação e destino", MUTED, 12.0);
    label(ui, "Nome do projeto", SECONDARY, 12.0);
    ui.add(
        TextEdit::singleline(&mut wizard.project_name)
            .hint_text("Ex.: minha-aplicacao-java")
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
            actions.push(JavaStepAction::BrowseBaseDir);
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

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    // 3. Versão Java (1.8-25) e JDK do Projeto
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
            actions.push(JavaStepAction::BrowseManualJdk);
        }
        if has_manual_jdk
            && ide_secondary_button(ui, "Auto", Vec2::new(50.0, 26.0))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            actions.push(JavaStepAction::ResetManualJdk);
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

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    // 4. Opções Simples & Avançado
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

        // Classpath Manager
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

    actions
}

fn format_java_combo_label(spec: JavaVersionSpec, detected: bool) -> String {
    let base = spec.display_label();
    if detected {
        format!("{base} · Detectado")
    } else {
        base
    }
}

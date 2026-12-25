use super::super::BlackHoleApp;
use super::helpers::{
    draw_cluster_swatch, ide_primary_button, ide_secondary_button, rgba_to_color32,
};
use crate::icons::{self, Icon};
use crate::theme::{ACCENT, BORDER, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SURFACE, TEXT, label};
use crate::workspace::{self, Cluster};
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke, TextEdit, Vec2};
use std::path::PathBuf;

impl BlackHoleApp {
    pub(in crate::app) fn new_workspace_wizard_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.wizard.open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let win_w = (viewport.width() - 48.).clamp(620., 840.);
        let win_h = (viewport.height() - 60.).clamp(440., 610.);

        enum WizardAction {
            PickFolder,
            ToggleProject(PathBuf),
            SelectAllProjects,
            ClearSelectedProjects,
            ToggleCluster(String),
            CreateWithSelection,
            CreateEmpty,
            Cancel,
        }

        let mut actions: Vec<WizardAction> = Vec::new();
        let mut open = self.workspace.wizard.open;
        let clusters: Vec<Cluster> = self
            .workspace
            .importable_global_clusters(&[])
            .into_iter()
            .cloned()
            .collect();
        let discovered = self.workspace.wizard.discovered_projects.clone();
        let scanned_folders = self.workspace.wizard.scanned_folders.clone();
        let selected_count = self.workspace.wizard.selected_project_paths.len();
        let selected_cluster_count = self.workspace.wizard.selected_cluster_ids.len();
        let wizard_error = self.workspace.wizard.error.clone();

        egui::Window::new("Novo Workspace")
            .id(egui::Id::unique("new-workspace-wizard-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .max_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let total_w = ui.available_width().min(win_w);
                ui.set_max_width(total_w);

                ui.horizontal(|ui| {
                    icons::draw_inline(ui, Icon::Workspace, 18., ACCENT);
                    ui.label(
                        RichText::new("Assistente de Novo Workspace")
                            .size(14.5)
                            .strong()
                            .color(TEXT),
                    );
                });
                ui.add_space(8.);

                if let Some(error) = &wizard_error {
                    egui::Frame::new()
                        .fill(ERROR.gamma_multiply(0.14))
                        .stroke(Stroke::new(1., ERROR.gamma_multiply(0.8)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_max_width((total_w - 20.).max(200.));
                            ui.label(RichText::new(error).size(12.).color(ERROR));
                        });
                    ui.add_space(8.);
                }

                let footer_h = 44.;
                let body_h = (ui.available_height() - footer_h - 12.).max(220.);
                let gap = 12.0;
                let left_w = ((total_w - gap) * 0.45).floor().max(220.);
                let right_w = (total_w - left_w - gap).max(220.);

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    // Coluna Esquerda: Nome, seleção de pastas acumulativa e clusters globais
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(left_w);
                            label(ui, "Nome do workspace", MUTED, 12.);
                            ui.add_space(4.);
                            ui.add(
                                TextEdit::singleline(&mut self.workspace.wizard.name)
                                    .hint_text("Ex.: Backend Java 21")
                                    .desired_width((left_w - 4.).max(140.)),
                            );

                            ui.add_space(12.);
                            label(ui, "Projetos por pasta", MUTED, 12.);
                            ui.add_space(4.);
                            ui.label(
                                RichText::new(
                                    "Escolha uma pasta para listar os projetos ao lado. Você pode repetir para acumular projetos de várias pastas",
                                )
                                .size(12.0)
                                .color(SECONDARY),
                            );
                            ui.add_space(8.);
                            let pick_label = if scanned_folders.is_empty() {
                                "Selecionar pasta"
                            } else {
                                "Selecionar outra pasta"
                            };
                            if ide_secondary_button(ui, pick_label, Vec2::new(158., 28.)).clicked()
                            {
                                actions.push(WizardAction::PickFolder);
                            }

                            if !scanned_folders.is_empty() {
                                ui.add_space(8.);
                                label(
                                    ui,
                                    format!(
                                        "{} pasta(s) escaneada(s) · {} projeto(s) selecionado(s)",
                                        scanned_folders.len(),
                                        selected_count
                                    ),
                                    ACCENT,
                                    12.,
                                );
                                egui::ScrollArea::vertical()
                                    .id_salt("wizard-scanned-folders")
                                    .max_height(52.)
                                    .show(ui, |ui| {
                                        for folder in &scanned_folders {
                                            let full = folder.display().to_string();
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("• {full}"))
                                                        .size(12.0)
                                                        .color(MUTED),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(full);
                                        }
                                    });
                            } else {
                                ui.add_space(4.);
                                ui.label(
                                    RichText::new(
                                        "Opcional: você também pode criar um workspace vazio",
                                    )
                                    .size(12.)
                                    .color(MUTED),
                                );
                            }

                            ui.add_space(12.);
                            ui.horizontal(|ui| {
                                icons::draw_inline(ui, Icon::Cluster, 14., ACCENT);
                                label(ui, "Importar clusters globais", MUTED, 12.);
                            });
                            ui.add_space(4.);

                            let clusters_h = (ui.available_height() - 4.).max(80.);
                            let left_inner_w = (left_w - 18.).max(160.);
                            egui::Frame::new()
                                .fill(EDITOR)
                                .stroke(Stroke::new(1., BORDER))
                                .corner_radius(6)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_max_width(left_inner_w);
                                    egui::ScrollArea::vertical()
                                        .id_salt("wizard-clusters-scroll")
                                        .max_height(clusters_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if clusters.is_empty() {
                                                ui.label(
                                                    RichText::new(
                                                        "Nenhum cluster global salvo ainda",
                                                    )
                                                    .size(12.0)
                                                    .color(MUTED),
                                                );
                                                return;
                                            }
                                            for cluster in &clusters {
                                                let mut checked = self
                                                    .workspace
                                                    .wizard
                                                    .is_cluster_selected(&cluster.id);
                                                let accent = rgba_to_color32(cluster.accent_color);
                                                ui.horizontal(|ui| {
                                                    if ui.checkbox(&mut checked, "").changed() {
                                                        actions.push(WizardAction::ToggleCluster(
                                                            cluster.id.clone(),
                                                        ));
                                                    }
                                                    draw_cluster_swatch(
                                                        ui,
                                                        cluster.bg_color,
                                                        cluster.accent_color,
                                                        14.,
                                                    );
                                                    icons::draw_inline(
                                                        ui,
                                                        Icon::Cluster,
                                                        14.,
                                                        accent,
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&cluster.name)
                                                                .size(12.)
                                                                .color(TEXT),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&cluster.name);
                                                    let p_count = cluster.project_paths.len();
                                                    ui.label(
                                                        RichText::new(format!("({p_count})"))
                                                            .size(12.)
                                                            .color(MUTED),
                                                    );
                                                });
                                            }
                                        });
                                });
                        },
                    );

                    // Coluna Direita (painel lateral): Projetos descobertos com checkboxes
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(right_w);
                            ui.allocate_ui_with_layout(
                                Vec2::new(right_w, 28.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    label(ui, "Projetos descobertos", MUTED, 12.);
                                    if !discovered.is_empty() {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ide_secondary_button(
                                                    ui,
                                                    "Limpar",
                                                    Vec2::new(60., 26.),
                                                )
                                                .clicked()
                                                {
                                                    actions
                                                        .push(WizardAction::ClearSelectedProjects);
                                                }
                                                if ide_secondary_button(
                                                    ui,
                                                    "Todos",
                                                    Vec2::new(56., 26.),
                                                )
                                                .clicked()
                                                {
                                                    actions.push(WizardAction::SelectAllProjects);
                                                }
                                            },
                                        );
                                    }
                                },
                            );
                            ui.add_space(4.);

                            let side_h = (ui.available_height() - 4.).max(140.);
                            let right_inner_w = (right_w - 18.).max(160.);
                            egui::Frame::new()
                                .fill(EDITOR)
                                .stroke(Stroke::new(1., BORDER))
                                .corner_radius(7)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_max_width(right_inner_w);
                                    egui::ScrollArea::vertical()
                                        .id_salt("wizard-discovered-projects")
                                        .max_height(side_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            if discovered.is_empty() {
                                                ui.add_space(16.);
                                                ui.label(
                                                    RichText::new(
                                                        "Nenhuma pasta selecionada ainda.\n\nClique em \"Selecionar pasta\" para descobrir projetos e marcá-los individualmente, ou crie um workspace vazio",
                                                    )
                                                    .size(12.)
                                                    .color(MUTED),
                                                );
                                                return;
                                            }

                                            for proj in &discovered {
                                                let mut checked = self
                                                    .workspace
                                                    .wizard
                                                    .is_project_selected(&proj.path);
                                                let row_fill = if checked {
                                                    ACCENT.gamma_multiply(0.14)
                                                } else {
                                                    SURFACE
                                                };
                                                let row_stroke = if checked {
                                                    Stroke::new(1., ACCENT.gamma_multiply(0.55))
                                                } else {
                                                    Stroke::new(1., BORDER)
                                                };
                                                let path_str = proj.path.display().to_string();
                                                egui::Frame::new()
                                                    .fill(row_fill)
                                                    .stroke(row_stroke)
                                                    .corner_radius(6)
                                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                                    .show(ui, |ui| {
                                                        ui.set_max_width(
                                                            (right_inner_w - 18.).max(140.),
                                                        );
                                                        ui.horizontal(|ui| {
                                                            if ui
                                                                .checkbox(&mut checked, "")
                                                                .changed()
                                                            {
                                                                actions.push(
                                                                    WizardAction::ToggleProject(
                                                                        proj.path.clone(),
                                                                    ),
                                                                );
                                                            }
                                                            icons::draw_inline(
                                                                ui,
                                                                Icon::Project,
                                                                14.,
                                                                if checked {
                                                                    ACCENT
                                                                } else {
                                                                    SECONDARY
                                                                },
                                                            );
                                                            if let Some(kind) = &proj.kind_label {
                                                                ui.with_layout(
                                                                    Layout::right_to_left(
                                                                        Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        label(
                                                                            ui, kind, ACCENT, 12.0,
                                                                        );
                                                                        ui.with_layout(
                                                                            Layout::left_to_right(
                                                                                Align::Center,
                                                                            ),
                                                                            |ui| {
                                                                                ui.add(
                                                                                    egui::Label::new(
                                                                                        RichText::new(
                                                                                            &proj.name,
                                                                                        )
                                                                                        .size(12.5)
                                                                                        .strong()
                                                                                        .color(TEXT),
                                                                                    )
                                                                                    .truncate(),
                                                                                )
                                                                                .on_hover_text(
                                                                                    &proj.name,
                                                                                );
                                                                            },
                                                                        );
                                                                    },
                                                                );
                                                            } else {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(&proj.name)
                                                                            .size(12.5)
                                                                            .strong()
                                                                            .color(TEXT),
                                                                    )
                                                                    .truncate(),
                                                                )
                                                                .on_hover_text(&proj.name);
                                                            }
                                                        });
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&path_str)
                                                                    .size(12.0)
                                                                    .color(MUTED),
                                                            )
                                                            .truncate(),
                                                        )
                                                        .on_hover_text(&path_str);
                                                    });
                                                ui.add_space(4.);
                                            }
                                        });
                                });
                        },
                    );
                });

                ui.add_space(12.);

                let can_create = !self.workspace.wizard.name.trim().is_empty();
                let has_attachments = selected_count > 0 || selected_cluster_count > 0;

                ui.horizontal(|ui| {
                    if ide_secondary_button(ui, "Cancelar", Vec2::new(92., 32.)).clicked() {
                        actions.push(WizardAction::Cancel);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let primary_label = if selected_count > 0 && selected_cluster_count > 0 {
                            format!(
                                "Criar workspace ({selected_count} proj., {selected_cluster_count} cl.)"
                            )
                        } else if selected_count > 0 {
                            format!("Criar workspace ({selected_count} proj.)")
                        } else if selected_cluster_count > 0 {
                            let c_word = if selected_cluster_count == 1 {
                                "cluster"
                            } else {
                                "clusters"
                            };
                            format!("Criar workspace ({selected_cluster_count} {c_word})")
                        } else {
                            "Criar workspace vazio".to_owned()
                        };
                        if ide_primary_button(ui, &primary_label, can_create, Vec2::new(172., 32.))
                            .clicked()
                        {
                            actions.push(WizardAction::CreateWithSelection);
                        }

                        if has_attachments
                            && ui
                                .add_enabled(
                                    can_create,
                                    egui::Button::new(
                                        RichText::new("Criar vazio").size(12.).color(if can_create {
                                            TEXT
                                        } else {
                                            MUTED
                                        }),
                                    )
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::new(102., 32.)),
                                )
                                .on_hover_text(
                                    "Cria o workspace sem vincular projetos ou clusters selecionados",
                                )
                                .clicked()
                        {
                            actions.push(WizardAction::CreateEmpty);
                        }
                    });
                });
            });

        if !open {
            self.close_new_workspace_wizard();
        }

        for action in actions {
            match action {
                WizardAction::PickFolder => {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Selecionar pasta para buscar projetos")
                        .pick_folder()
                    {
                        match workspace::discover_projects_in_folder(&folder) {
                            Ok(projects) => {
                                self.workspace.wizard.error = None;
                                self.workspace.wizard.add_discovered(folder, projects);
                            }
                            Err(err) => {
                                self.workspace.wizard.error = Some(err);
                            }
                        }
                    }
                }
                WizardAction::ToggleProject(path) => {
                    self.workspace.wizard.toggle_project_selection(&path);
                }
                WizardAction::SelectAllProjects => {
                    let all_paths: Vec<PathBuf> = self
                        .workspace
                        .wizard
                        .discovered_projects
                        .iter()
                        .map(|p| p.path.clone())
                        .collect();
                    for path in all_paths {
                        if !self.workspace.wizard.is_project_selected(&path) {
                            self.workspace.wizard.selected_project_paths.push(path);
                        }
                    }
                }
                WizardAction::ClearSelectedProjects => {
                    self.workspace.wizard.selected_project_paths.clear();
                }
                WizardAction::ToggleCluster(cluster_id) => {
                    self.workspace.wizard.toggle_cluster_selection(&cluster_id);
                }
                WizardAction::CreateWithSelection => {
                    let _ = self.create_workspace_from_wizard(false);
                }
                WizardAction::CreateEmpty => {
                    let _ = self.create_workspace_from_wizard(true);
                }
                WizardAction::Cancel => {
                    self.close_new_workspace_wizard();
                }
            }
        }
    }
}

use super::super::BlackHoleApp;
use super::super::state::{ClusterDraftState, EditableProjectEntry};
use super::helpers::{draw_id_status_icon, ide_primary_button, ide_secondary_button};
use crate::documents::same_file_path;
use crate::icons::{self, Icon};
use crate::theme::{ACCENT, BORDER, EDITOR, ERROR, MUTED, TEXT, label};
use crate::workspace::{self, Cluster};
use eframe::egui::{self, Align, Layout, RichText, Stroke, TextEdit, Vec2};
use std::path::PathBuf;

pub(super) enum EditAction {
    AddSingleProjectFolder,
    DiscoverProjectsInFolder,
    ToggleDiscoveredNew(PathBuf),
    SelectAllDiscovered,
    ClearSelectedDiscovered,
    ApplySelectedDiscovered,
    ToggleRemoveProject(usize),
    ToggleAttachCluster(String),
    StartNewCluster,
    StartEditCluster(String),
    DeleteGlobalCluster(String),
    ApplyPreset(&'static str),
    ToggleClusterDraftProject(PathBuf),
    SaveClusterDraft,
    CancelClusterDraft,
    SaveWorkspace,
    Cancel,
}

impl BlackHoleApp {
    pub(in crate::app) fn edit_workspace_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.edit_modal.open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let win_w = (viewport.width() - 48.).clamp(640., 940.);
        let win_h = (viewport.height() - 56.).clamp(480., 660.);

        let mut actions: Vec<EditAction> = Vec::new();
        let mut open = self.workspace.edit_modal.open;
        let original_id = self.workspace.edit_modal.original_id.clone();
        let summaries = self.workspace.summaries.clone();
        let clusters: Vec<Cluster> = self
            .workspace
            .workspace_visible_clusters(&original_id)
            .into_iter()
            .cloned()
            .collect();
        let discovered = self.workspace.edit_modal.discovered_projects.clone();
        let scanned_folders_count = self.workspace.edit_modal.scanned_folders.len();
        let modal_error = self.workspace.edit_modal.error.clone();
        let cluster_draft_open = self.workspace.edit_modal.cluster_draft_open;

        // Validação ao vivo do ID do workspace
        let trimmed_ws_id = self.workspace.edit_modal.id_input.trim().to_owned();
        let ws_id_validation = if let Err(err) = workspace::validate_workspace_id(&trimmed_ws_id) {
            Err(err)
        } else if trimmed_ws_id != original_id
            && summaries.iter().any(|s| {
                if cfg!(windows) {
                    s.id.eq_ignore_ascii_case(&trimmed_ws_id)
                        && !s.id.eq_ignore_ascii_case(&original_id)
                } else {
                    s.id == trimmed_ws_id
                }
            })
        {
            Err(format!(
                "Já existe outro workspace com o ID '{trimmed_ws_id}'."
            ))
        } else {
            Ok(())
        };

        // Pré-calcula validação de IDs de projetos ativos
        let project_id_errors: Vec<Option<String>> = self
            .workspace
            .edit_modal
            .projects
            .iter()
            .enumerate()
            .map(|(idx, entry)| {
                if entry.removed {
                    return None;
                }
                let cur_pid = entry.id_input.trim();
                if let Err(err) = workspace::validate_project_id(cur_pid) {
                    Some(err)
                } else if self.workspace.edit_modal.projects.iter().enumerate().any(
                    |(other_idx, other)| {
                        other_idx != idx && !other.removed && other.id_input.trim() == cur_pid
                    },
                ) {
                    Some(format!("ID '{cur_pid}' duplicado neste workspace."))
                } else {
                    None
                }
            })
            .collect();
        let all_project_ids_valid = project_id_errors.iter().all(Option::is_none);

        // Snapshot dos projetos ativos para atribuição a clusters
        let active_project_choices: Vec<(PathBuf, String)> = self
            .workspace
            .edit_modal
            .projects
            .iter()
            .filter(|p| !p.removed)
            .map(|p| {
                let display = if p.name_input.trim().is_empty() {
                    p.path
                        .file_name()
                        .unwrap_or(p.path.as_os_str())
                        .to_string_lossy()
                        .into_owned()
                } else {
                    p.name_input.trim().to_owned()
                };
                (p.path.clone(), display)
            })
            .collect();

        let active_proj_count = active_project_choices.len();

        egui::Window::new("Editar Workspace")
            .id(egui::Id::unique("edit-workspace-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .max_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let total_w = ui.available_width().min(win_w);
                ui.set_max_width(total_w);

                // Cabeçalho + Identidade do Workspace (Nome e ID)
                ui.horizontal(|ui| {
                    icons::draw_inline(ui, Icon::Workspace, 18., ACCENT);
                    ui.label(
                        RichText::new("Configurações do Workspace")
                            .size(14.5)
                            .strong()
                            .color(TEXT),
                    );
                });
                ui.add_space(6.);

                let id_frame_inner_w = (total_w - 22.).max(360.);
                let id_gap = 12.0;
                let half_w = ((id_frame_inner_w - id_gap) * 0.5).floor().max(150.);

                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(
                        1.,
                        if ws_id_validation.is_ok() {
                            BORDER
                        } else {
                            ERROR.gamma_multiply(0.7)
                        },
                    ))
                    .corner_radius(7)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(id_frame_inner_w);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = id_gap;

                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 48.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(half_w);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(half_w, 18.),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            label(ui, "Nome do workspace", MUTED, 12.0);
                                        },
                                    );
                                    ui.add_space(4.);
                                    ui.add(
                                        TextEdit::singleline(
                                            &mut self.workspace.edit_modal.name_input,
                                        )
                                        .hint_text("Nome do workspace")
                                        .desired_width((half_w - 6.).max(120.)),
                                    );
                                },
                            );

                            ui.allocate_ui_with_layout(
                                Vec2::new(half_w, 48.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(half_w);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(half_w, 18.),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            label(ui, "Identificador (ID)", MUTED, 12.0);
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| match &ws_id_validation {
                                                    Ok(()) => {
                                                        draw_id_status_icon(ui, true, "ID válido");
                                                    }
                                                    Err(err) => {
                                                        draw_id_status_icon(
                                                            ui,
                                                            false,
                                                            &format!("ID inválido: {err}"),
                                                        );
                                                    }
                                                },
                                            );
                                        },
                                    );
                                    ui.add_space(4.);
                                    ui.add(
                                        TextEdit::singleline(
                                            &mut self.workspace.edit_modal.id_input,
                                        )
                                        .hint_text("meu-workspace")
                                        .desired_width((half_w - 6.).max(120.)),
                                    );
                                },
                            );
                        });
                    });

                if let Some(err) = &modal_error {
                    ui.add_space(8.);
                    egui::Frame::new()
                        .fill(ERROR.gamma_multiply(0.14))
                        .stroke(Stroke::new(1., ERROR.gamma_multiply(0.8)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_max_width((total_w - 20.).max(200.));
                            ui.label(RichText::new(err).size(12.0).color(ERROR));
                        });
                }

                ui.add_space(8.);

                let footer_h = 44.;
                let body_h = (ui.available_height() - footer_h - 12.).max(220.);
                let col_gap = 12.0;
                let left_w = ((total_w - col_gap) * 0.56).floor().max(300.);
                let right_w = (total_w - left_w - col_gap).max(240.);

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;

                    // Coluna Esquerda: Projetos + Clusters do Workspace (ou editor inline de cluster)
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, body_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(left_w);
                            let left_frame_inner_w = (left_w - 18.).max(220.);

                            if cluster_draft_open {
                                self.edit_cluster_draft_ui(
                                    ui,
                                    left_w,
                                    left_frame_inner_w,
                                    &active_project_choices,
                                    &mut actions,
                                );
                            } else {
                                // Cabeçalho da coluna esquerda: Projetos e Clusters do Workspace
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, 28.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        label(ui, "Projetos e clusters", MUTED, 12.);
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ide_secondary_button(
                                                    ui,
                                                    "+ Novo cluster",
                                                    Vec2::new(0., 26.),
                                                )
                                                .on_hover_text("Criar e estilizar um novo cluster")
                                                .clicked()
                                                {
                                                    actions.push(EditAction::StartNewCluster);
                                                }
                                                if ide_secondary_button(
                                                    ui,
                                                    "+ Pasta",
                                                    Vec2::new(0., 26.),
                                                )
                                                .on_hover_text(
                                                    "Adicionar uma pasta de projeto diretamente",
                                                )
                                                .clicked()
                                                {
                                                    actions
                                                        .push(EditAction::AddSingleProjectFolder);
                                                }
                                            },
                                        );
                                    },
                                );
                                ui.add_space(4.);

                                let contents_h = (ui.available_height() - 4.).max(160.);
                                egui::Frame::new()
                                    .fill(EDITOR)
                                    .stroke(Stroke::new(1., BORDER))
                                    .corner_radius(7)
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_max_width(left_frame_inner_w);
                                        egui::ScrollArea::vertical()
                                            .id_salt("edit-ws-contents-scroll")
                                            .max_height(contents_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                let card_outer_w =
                                                    (left_frame_inner_w - 14.).max(200.);
                                                ui.set_max_width(card_outer_w);

                                                self.edit_projects_section_ui(
                                                    ui,
                                                    card_outer_w,
                                                    active_proj_count,
                                                    &project_id_errors,
                                                    &mut actions,
                                                );

                                                ui.add_space(8.);
                                                ui.separator();
                                                ui.add_space(8.);

                                                self.edit_clusters_section_ui(
                                                    ui,
                                                    card_outer_w,
                                                    &clusters,
                                                    &mut actions,
                                                );
                                            });
                                    });
                            }
                        },
                    );

                    // Coluna Direita: Projetos Descobertos (painel dedicado em altura completa)
                    self.edit_discovered_panel_ui(
                        ui,
                        right_w,
                        body_h,
                        &discovered,
                        scanned_folders_count,
                        &mut actions,
                    );
                });

                ui.add_space(12.);

                let name_valid = !self.workspace.edit_modal.name_input.trim().is_empty();
                let can_save = name_valid && ws_id_validation.is_ok() && all_project_ids_valid;
                let save_disabled_tip = if !name_valid {
                    "Informe um nome para o workspace"
                } else if ws_id_validation.is_err() {
                    "Corrija o identificador (ID) do workspace (passe o mouse no ícone vermelho)"
                } else {
                    "Corrija os identificadores (IDs) de projeto inválidos ou duplicados"
                };

                ui.horizontal(|ui| {
                    if ide_secondary_button(ui, "Cancelar", Vec2::new(96., 32.)).clicked() {
                        actions.push(EditAction::Cancel);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ide_primary_button(
                            ui,
                            "Salvar alterações",
                            can_save,
                            Vec2::new(148., 32.),
                        )
                        .on_disabled_hover_text(save_disabled_tip)
                        .clicked()
                        {
                            actions.push(EditAction::SaveWorkspace);
                        }
                    });
                });
            });

        if !open {
            self.close_edit_workspace();
        }

        for action in actions {
            self.handle_edit_action(action);
        }
    }

    fn handle_edit_action(&mut self, action: EditAction) {
        match action {
            EditAction::AddSingleProjectFolder => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Selecionar pasta do projeto")
                    .pick_folder()
                {
                    let existing_idx = self
                        .workspace
                        .edit_modal
                        .projects
                        .iter()
                        .position(|p| same_file_path(&p.path, &folder));
                    if let Some(idx) = existing_idx {
                        self.workspace.edit_modal.projects[idx].removed = false;
                    } else {
                        let default_id = self.unique_draft_project_id(&folder);
                        let name = folder
                            .file_name()
                            .unwrap_or(folder.as_os_str())
                            .to_string_lossy()
                            .into_owned();
                        self.workspace
                            .edit_modal
                            .projects
                            .push(EditableProjectEntry {
                                path: folder,
                                original_id: default_id.clone(),
                                id_input: default_id,
                                name_input: name,
                                removed: false,
                            });
                    }
                    self.workspace.edit_modal.error = None;
                }
            }
            EditAction::DiscoverProjectsInFolder => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Selecionar pasta para buscar projetos")
                    .pick_folder()
                {
                    match workspace::discover_projects_in_folder(&folder) {
                        Ok(projects) => {
                            self.workspace.edit_modal.error = None;
                            self.workspace.edit_modal.add_discovered(folder, projects);
                        }
                        Err(err) => {
                            self.workspace.edit_modal.error = Some(err);
                        }
                    }
                }
            }
            EditAction::ToggleDiscoveredNew(path) => {
                self.workspace.edit_modal.toggle_new_path(&path);
            }
            EditAction::SelectAllDiscovered => {
                let candidates: Vec<PathBuf> = self
                    .workspace
                    .edit_modal
                    .discovered_projects
                    .iter()
                    .filter(|proj| {
                        !self
                            .workspace
                            .edit_modal
                            .projects
                            .iter()
                            .any(|p| !p.removed && same_file_path(&p.path, &proj.path))
                    })
                    .map(|proj| proj.path.clone())
                    .collect();
                for path in candidates {
                    if !self.workspace.edit_modal.is_new_path_selected(&path) {
                        self.workspace.edit_modal.selected_new_paths.push(path);
                    }
                }
            }
            EditAction::ClearSelectedDiscovered => {
                self.workspace.edit_modal.selected_new_paths.clear();
            }
            EditAction::ApplySelectedDiscovered => {
                let paths = std::mem::take(&mut self.workspace.edit_modal.selected_new_paths);
                for folder in paths {
                    if let Some(existing) = self
                        .workspace
                        .edit_modal
                        .projects
                        .iter_mut()
                        .find(|p| same_file_path(&p.path, &folder))
                    {
                        existing.removed = false;
                    } else {
                        let default_id = self.unique_draft_project_id(&folder);
                        let name = folder
                            .file_name()
                            .unwrap_or(folder.as_os_str())
                            .to_string_lossy()
                            .into_owned();
                        self.workspace
                            .edit_modal
                            .projects
                            .push(EditableProjectEntry {
                                path: folder,
                                original_id: default_id.clone(),
                                id_input: default_id,
                                name_input: name,
                                removed: false,
                            });
                    }
                }
            }
            EditAction::ToggleRemoveProject(idx) => {
                if let Some(entry) = self.workspace.edit_modal.projects.get_mut(idx) {
                    entry.removed = !entry.removed;
                }
            }
            EditAction::ToggleAttachCluster(cluster_id) => {
                self.workspace
                    .edit_modal
                    .toggle_cluster_attached(&cluster_id);
            }
            EditAction::StartNewCluster => {
                self.workspace.edit_modal.cluster_draft = ClusterDraftState::new_default();
                self.workspace.edit_modal.cluster_draft_open = true;
            }
            EditAction::StartEditCluster(cluster_id) => {
                if let Some(cluster) = self.workspace.find_cluster(&cluster_id).cloned() {
                    self.workspace.edit_modal.cluster_draft =
                        ClusterDraftState::from_cluster(&cluster);
                    self.workspace.edit_modal.cluster_draft_open = true;
                }
            }
            EditAction::DeleteGlobalCluster(cluster_id) => {
                self.flush_workspace_persistence();
                match self.workspace.store.delete_cluster(&cluster_id) {
                    Ok(_) => {
                        self.workspace
                            .edit_modal
                            .attached_cluster_ids
                            .retain(|id| id != &cluster_id);
                        if let Some(active) = self.workspace.active.as_mut() {
                            active.cluster_ids.retain(|id| id != &cluster_id);
                        }
                        self.workspace.refresh_clusters();
                        self.refresh_workspace_summaries();
                    }
                    Err(err) => {
                        self.workspace.edit_modal.error = Some(err);
                    }
                }
            }
            EditAction::ApplyPreset(preset_id) => {
                if let Some(preset) = workspace::find_cluster_preset(preset_id) {
                    self.workspace.edit_modal.cluster_draft.apply_preset(preset);
                }
            }
            EditAction::ToggleClusterDraftProject(path) => {
                self.workspace
                    .edit_modal
                    .cluster_draft
                    .toggle_project(&path);
            }
            EditAction::SaveClusterDraft => {
                let _ = self.save_edit_workspace_cluster_draft();
            }
            EditAction::CancelClusterDraft => {
                self.workspace.edit_modal.cluster_draft_open = false;
                self.workspace.edit_modal.cluster_draft = ClusterDraftState::default();
            }
            EditAction::SaveWorkspace => {
                let _ = self.commit_edit_workspace();
            }
            EditAction::Cancel => {
                self.close_edit_workspace();
            }
        }
    }
}

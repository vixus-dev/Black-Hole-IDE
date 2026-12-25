use super::super::BlackHoleApp;
use super::super::state::{ContextSubmenu, NewItemMockKind, NewNestedSubmenu};
use super::tree::{ExplorerNodeKind, is_java_explorer_selection, rgba_to_color32};
use crate::{
    documents::same_file_path,
    explorer_ops::ExportFormat,
    icons::{self, Icon},
    theme::{
        self, ACCENT, ERROR, GLASS_POPUP_HIGHLIGHT, GLASS_POPUP_HOVER, GLASS_POPUP_SEPARATOR,
        MUTED, SECONDARY, TEXT, WARNING,
    },
};
use eframe::egui::{self, Color32, FontId, RichText, Sense, Stroke, Vec2};
use std::path::PathBuf;

impl BlackHoleApp {
    pub(in crate::app) fn explorer_context_menu_ui(&mut self, ctx: &egui::Context) {
        let Some(mut menu) = self.explorer.context_menu.clone() else {
            return;
        };

        let viewport = ctx.input(|i| i.content_rect());
        let menu_w = 236.0_f32;
        let est_menu_h = 280.0_f32;
        let clamped_x = menu.pos.x.clamp(
            viewport.left() + 6.0,
            (viewport.right() - menu_w - 6.0).max(6.0),
        );
        let clamped_y = menu.pos.y.clamp(
            viewport.top() + 6.0,
            (viewport.bottom() - est_menu_h - 6.0).max(6.0),
        );
        let menu_pos = egui::pos2(clamped_x, clamped_y);

        let target = menu.target.clone();
        let target_cluster_id = target
            .as_ref()
            .filter(|t| t.kind == ExplorerNodeKind::Cluster)
            .and_then(|t| t.cluster_id().map(str::to_owned));
        let is_cluster = target_cluster_id.is_some();
        let is_missing_project = target
            .as_ref()
            .is_some_and(|t| t.kind == ExplorerNodeKind::MissingProject);
        let is_disk_project = target.as_ref().is_some_and(|t| {
            matches!(
                t.kind,
                ExplorerNodeKind::Project | ExplorerNodeKind::MissingProject
            ) && t.disk_path.is_some()
        });
        let is_sample_project = target.as_ref().is_some_and(|t| {
            t.kind == ExplorerNodeKind::Project
                && t.disk_path.is_none()
                && t.key == "sample://orbit-demo"
        });
        let has_active_workspace = self.workspace.active.is_some();
        let can_export_workspace_zip =
            target.is_none() && has_active_workspace && !self.explorer.projects.is_empty();
        let can_run_java = !is_missing_project
            && !is_cluster
            && target.as_ref().is_some_and(is_java_explorer_selection);
        let can_copy = !is_missing_project
            && !is_cluster
            && target.as_ref().is_some_and(|t| t.disk_path.is_some());
        let can_paste = !is_missing_project && !is_cluster && self.explorer.clipboard.is_some();
        let can_export = !is_missing_project && !is_cluster && target.is_some();
        let can_delete_disk = !is_missing_project
            && !is_cluster
            && target.as_ref().is_some_and(|t| t.disk_path.is_some());
        let can_remove_workspace = target.as_ref().is_some_and(|t| match t.kind {
            ExplorerNodeKind::Cluster => true,
            ExplorerNodeKind::Project => t.disk_path.is_some() || t.key == "sample://orbit-demo",
            ExplorerNodeKind::MissingProject => t.disk_path.is_some(),
            ExplorerNodeKind::File => {
                if let Some(p) = &t.disk_path {
                    self.editor
                        .documents
                        .iter()
                        .any(|d| d.path.as_ref().is_some_and(|dp| same_file_path(dp, p)))
                } else if let Some(s) = t.sample_file {
                    self.editor
                        .documents
                        .iter()
                        .any(|d| d.path.is_none() && d.name == s)
                } else {
                    false
                }
            }
            ExplorerNodeKind::Folder | ExplorerNodeKind::Package => false,
        });
        let can_delete_menu = can_delete_disk || can_remove_workspace;

        let active_clusters_info: Vec<(String, String, Color32, bool)> = self
            .workspace
            .active_clusters()
            .into_iter()
            .map(|c| {
                let contains_target = target
                    .as_ref()
                    .and_then(|t| t.disk_path.as_deref())
                    .is_some_and(|p| c.contains_project(p));
                (
                    c.id.clone(),
                    c.name.clone(),
                    rgba_to_color32(c.accent_color),
                    contains_target,
                )
            })
            .collect();
        let target_in_any_cluster = active_clusters_info.iter().any(|(_, _, _, has)| *has);

        let attached_ids: Vec<String> = self
            .workspace
            .active
            .as_ref()
            .map(|m| m.cluster_ids.clone())
            .unwrap_or_default();
        let importable_clusters: Vec<(String, String, Color32, usize)> = self
            .workspace
            .importable_global_clusters(&attached_ids)
            .into_iter()
            .map(|c| {
                (
                    c.id.clone(),
                    c.name.clone(),
                    rgba_to_color32(c.accent_color),
                    c.project_paths.len(),
                )
            })
            .collect();
        let target_cluster = target_cluster_id
            .as_deref()
            .and_then(|id| self.workspace.find_cluster(id));
        let target_cluster_accent = target_cluster
            .map(|c| rgba_to_color32(c.accent_color))
            .unwrap_or(ACCENT);
        let target_cluster_is_local = target_cluster.is_some_and(|c| c.is_local());

        enum MenuAction {
            RunJava,
            RelocateMissing,
            ManageWorkspaces,
            ExportWorkspaceZip,
            NewCluster(Option<PathBuf>),
            EditCluster(String),
            ImportCluster(String),
            DetachCluster(String),
            DeleteClusterGlobal(String),
            MoveProjectToCluster(PathBuf, Option<String>),
            NewMock(NewItemMockKind),
            ImportProject,
            Export(ExportFormat),
            Copy,
            Paste,
            RemoveWorkspace,
            DeleteFromDisk,
        }

        let mut chosen_action: Option<MenuAction> = None;

        let main_area = egui::Area::new(egui::Id::unique("explorer-context-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu_pos)
            .interactable(true)
            .show(ctx, |ui| {
                theme::context_menu_frame().show(ui, |ui| {
                    ui.set_width(menu_w - 10.0);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                    // Cabeçalho contextual discreto mostrando o alvo selecionado
                    let header_text = match &target {
                        Some(sel) if sel.kind == ExplorerNodeKind::MissingProject => {
                            format!("{} (ausente)", sel.name)
                        }
                        Some(sel) if sel.kind == ExplorerNodeKind::Cluster => {
                            if target_cluster_is_local {
                                format!("Cluster local: {}", sel.name)
                            } else {
                                format!("Cluster global: {}", sel.name)
                            }
                        }
                        Some(sel) => sel.name.clone(),
                        None => self
                            .workspace
                            .active_name()
                            .unwrap_or("Workspace")
                            .to_owned(),
                    };
                    let header_color = if is_missing_project {
                        WARNING
                    } else if is_cluster {
                        target_cluster_accent
                    } else {
                        MUTED
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(header_text)
                                .size(11.0)
                                .color(header_color)
                                .strong(),
                        );
                    });
                    draw_context_menu_separator(ui);

                    if let Some(cid) = &target_cluster_id {
                        let edit_resp = draw_context_menu_row(
                            ui,
                            Icon::Cluster,
                            SECONDARY,
                            "Editar cluster e cores…",
                            None,
                            false,
                            true,
                            false,
                        );
                        if edit_resp.hovered() {
                            menu.open_submenu = None;
                        }
                        if edit_resp.clicked() {
                            chosen_action = Some(MenuAction::EditCluster(cid.clone()));
                        }

                        let new_resp = draw_context_menu_row(
                            ui,
                            Icon::Plus,
                            SECONDARY,
                            "Novo",
                            None,
                            true,
                            true,
                            menu.open_submenu == Some(ContextSubmenu::New),
                        );
                        if new_resp.hovered() || new_resp.clicked() {
                            menu.open_submenu = Some(ContextSubmenu::New);
                            menu.submenu_anchor_y = new_resp.rect.top();
                        }

                        draw_context_menu_separator(ui);

                        if !target_cluster_is_local {
                            let detach_resp = draw_context_menu_row(
                                ui,
                                Icon::RemoveFromWorkspace,
                                WARNING,
                                "Remover do workspace",
                                None,
                                false,
                                true,
                                false,
                            );
                            if detach_resp.hovered() {
                                menu.open_submenu = None;
                            }
                            if detach_resp.clicked() {
                                chosen_action = Some(MenuAction::DetachCluster(cid.clone()));
                            }
                        }

                        let delete_label = if target_cluster_is_local {
                            "Excluir cluster local"
                        } else {
                            "Excluir cluster global"
                        };
                        let delete_global_resp = draw_context_menu_row(
                            ui,
                            Icon::Trash,
                            ERROR,
                            delete_label,
                            None,
                            false,
                            true,
                            false,
                        );
                        if delete_global_resp.hovered() {
                            menu.open_submenu = None;
                        }
                        if delete_global_resp.clicked() {
                            chosen_action = Some(MenuAction::DeleteClusterGlobal(cid.clone()));
                        }
                    } else {
                        if is_missing_project {
                            let relocate_resp = draw_context_menu_row(
                                ui,
                                Icon::Folder,
                                SECONDARY,
                                "Realocar pasta…",
                                None,
                                false,
                                true,
                                false,
                            );
                            if relocate_resp.hovered() {
                                menu.open_submenu = None;
                            }
                            if relocate_resp.clicked() {
                                chosen_action = Some(MenuAction::RelocateMissing);
                            }

                            let remove_resp = draw_context_menu_row(
                                ui,
                                Icon::RemoveFromWorkspace,
                                WARNING,
                                "Remover projeto do workspace",
                                None,
                                false,
                                can_remove_workspace,
                                false,
                            );
                            if remove_resp.hovered() {
                                menu.open_submenu = None;
                            }
                            if can_remove_workspace && remove_resp.clicked() {
                                chosen_action = Some(MenuAction::RemoveWorkspace);
                            }
                            draw_context_menu_separator(ui);
                        }

                        if is_sample_project {
                            let remove_demo_resp = draw_context_menu_row(
                                ui,
                                Icon::RemoveFromWorkspace,
                                WARNING,
                                "Remover exemplo do workspace",
                                Some("Del"),
                                false,
                                true,
                                false,
                            );
                            if remove_demo_resp.hovered() {
                                menu.open_submenu = None;
                            }
                            if remove_demo_resp.clicked() {
                                chosen_action = Some(MenuAction::RemoveWorkspace);
                            }
                            draw_context_menu_separator(ui);
                        }

                        if can_run_java {
                            let run_resp = draw_context_menu_row(
                                ui,
                                Icon::Play,
                                SECONDARY,
                                "Executar",
                                Some("F5"),
                                false,
                                true,
                                false,
                            );
                            if run_resp.hovered() {
                                menu.open_submenu = None;
                            }
                            if run_resp.clicked() {
                                chosen_action = Some(MenuAction::RunJava);
                            }
                            draw_context_menu_separator(ui);
                        }

                        // 1. Novo ▸ (cluster, linguagens, nova pasta, novo arquivo)
                        let new_resp = draw_context_menu_row(
                            ui,
                            Icon::Plus,
                            SECONDARY,
                            "Novo",
                            None,
                            true,
                            true,
                            menu.open_submenu == Some(ContextSubmenu::New),
                        );
                        if new_resp.hovered() || new_resp.clicked() {
                            menu.open_submenu = Some(ContextSubmenu::New);
                            menu.submenu_anchor_y = new_resp.rect.top();
                        }

                        draw_context_menu_separator(ui);

                        // 2. Importar / Exportar
                        let import_resp = draw_context_menu_row(
                            ui,
                            Icon::Import,
                            SECONDARY,
                            "Importar projeto...",
                            None,
                            false,
                            true,
                            false,
                        );
                        if import_resp.hovered() {
                            menu.open_submenu = None;
                        }
                        if import_resp.clicked() {
                            chosen_action = Some(MenuAction::ImportProject);
                        }

                        if !importable_clusters.is_empty() {
                            let import_cluster_resp = draw_context_menu_row(
                                ui,
                                Icon::Cluster,
                                SECONDARY,
                                "Importar cluster",
                                None,
                                true,
                                true,
                                menu.open_submenu == Some(ContextSubmenu::ImportCluster),
                            );
                            if import_cluster_resp.hovered() || import_cluster_resp.clicked() {
                                menu.open_submenu = Some(ContextSubmenu::ImportCluster);
                                menu.submenu_anchor_y = import_cluster_resp.rect.top();
                            }
                        }

                        let export_resp = draw_context_menu_row(
                            ui,
                            Icon::Export,
                            SECONDARY,
                            "Exportar",
                            None,
                            true,
                            can_export,
                            menu.open_submenu == Some(ContextSubmenu::Export),
                        );
                        if can_export && (export_resp.hovered() || export_resp.clicked()) {
                            menu.open_submenu = Some(ContextSubmenu::Export);
                            menu.submenu_anchor_y = export_resp.rect.top();
                        } else if export_resp.hovered() {
                            menu.open_submenu = None;
                        }

                        if is_disk_project {
                            let move_cluster_resp = draw_context_menu_row(
                                ui,
                                Icon::Cluster,
                                SECONDARY,
                                "Mover para cluster",
                                None,
                                true,
                                true,
                                menu.open_submenu == Some(ContextSubmenu::MoveToCluster),
                            );
                            if move_cluster_resp.hovered() || move_cluster_resp.clicked() {
                                menu.open_submenu = Some(ContextSubmenu::MoveToCluster);
                                menu.submenu_anchor_y = move_cluster_resp.rect.top();
                            }
                        }

                        draw_context_menu_separator(ui);

                        // 3. Copiar / Colar
                        let copy_resp = draw_context_menu_row(
                            ui,
                            Icon::Copy,
                            SECONDARY,
                            "Copiar",
                            Some("Ctrl+C"),
                            false,
                            can_copy,
                            false,
                        );
                        if copy_resp.hovered() {
                            menu.open_submenu = None;
                        }
                        if can_copy && copy_resp.clicked() {
                            chosen_action = Some(MenuAction::Copy);
                        }

                        let paste_resp = draw_context_menu_row(
                            ui,
                            Icon::Paste,
                            SECONDARY,
                            "Colar",
                            Some("Ctrl+V"),
                            false,
                            can_paste,
                            false,
                        );
                        if paste_resp.hovered() {
                            menu.open_submenu = None;
                        }
                        if can_paste && paste_resp.clicked() {
                            chosen_action = Some(MenuAction::Paste);
                        }

                        draw_context_menu_separator(ui);

                        // 4. Workspace: gerenciar + ZIP do workspace (somente na área vazia)
                        if target.is_none() {
                            let ws_resp = draw_context_menu_row(
                                ui,
                                Icon::Workspace,
                                SECONDARY,
                                "Gerenciar workspaces…",
                                None,
                                false,
                                true,
                                false,
                            );
                            if ws_resp.hovered() {
                                menu.open_submenu = None;
                            }
                            if ws_resp.clicked() {
                                chosen_action = Some(MenuAction::ManageWorkspaces);
                            }

                            if has_active_workspace {
                                let ws_zip_resp = draw_context_menu_row(
                                    ui,
                                    Icon::Archive,
                                    SECONDARY,
                                    "Exportar ZIP do workspace",
                                    Some(".zip"),
                                    false,
                                    can_export_workspace_zip,
                                    false,
                                );
                                if ws_zip_resp.hovered() {
                                    menu.open_submenu = None;
                                }
                                if can_export_workspace_zip && ws_zip_resp.clicked() {
                                    chosen_action = Some(MenuAction::ExportWorkspaceZip);
                                }
                            }
                            draw_context_menu_separator(ui);
                        }

                        // 5. Deletar ▸
                        let delete_resp = draw_context_menu_row(
                            ui,
                            Icon::Trash,
                            ERROR,
                            "Deletar",
                            None,
                            true,
                            can_delete_menu,
                            menu.open_submenu == Some(ContextSubmenu::Delete),
                        );
                        if can_delete_menu && (delete_resp.hovered() || delete_resp.clicked()) {
                            menu.open_submenu = Some(ContextSubmenu::Delete);
                            menu.submenu_anchor_y = delete_resp.rect.top();
                        } else if delete_resp.hovered() {
                            menu.open_submenu = None;
                        }
                    }
                });
            });

        let main_rect = main_area.response.rect;
        // Reflexo sutil no topo do painel glassmorphism
        ctx.layer_painter(main_area.response.layer_id).hline(
            (main_rect.left() + 9.0)..=(main_rect.right() - 9.0),
            main_rect.top() + 1.0,
            Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
        );

        if menu.open_submenu != Some(ContextSubmenu::New) {
            menu.open_nested = None;
        }

        let mut submenu_rect: Option<egui::Rect> = None;
        let mut nested_rect: Option<egui::Rect> = None;
        if let Some(sub) = menu.open_submenu {
            let sub_w = match sub {
                ContextSubmenu::New => 244.0_f32,
                ContextSubmenu::Export => 216.0_f32,
                ContextSubmenu::Delete => 246.0_f32,
                ContextSubmenu::MoveToCluster | ContextSubmenu::ImportCluster => 246.0_f32,
            };
            let est_sub_h = match sub {
                ContextSubmenu::New => 154.0_f32,
                ContextSubmenu::Export => 78.0_f32,
                ContextSubmenu::Delete => 78.0_f32,
                ContextSubmenu::MoveToCluster => {
                    (active_clusters_info.len() as f32 * 30.0 + 96.0).min(300.0)
                }
                ContextSubmenu::ImportCluster => {
                    (importable_clusters.len() as f32 * 30.0 + 24.0).min(300.0)
                }
            };
            let sub_x = if main_rect.right() + 4.0 + sub_w <= viewport.right() - 6.0 {
                main_rect.right() + 4.0
            } else {
                (main_rect.left() - sub_w - 4.0).max(viewport.left() + 6.0)
            };
            let sub_y = (menu.submenu_anchor_y - 6.0).clamp(
                viewport.top() + 6.0,
                (viewport.bottom() - est_sub_h - 6.0).max(6.0),
            );

            let sub_area = egui::Area::new(egui::Id::unique("explorer-context-submenu"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(sub_x, sub_y))
                .interactable(true)
                .show(ctx, |ui| {
                    theme::context_menu_frame().show(ui, |ui| {
                        ui.set_width(sub_w - 10.0);
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        match sub {
                            ContextSubmenu::New => {
                                // 1. Novo cluster (opção real)
                                let cluster_resp = draw_context_menu_row(
                                    ui,
                                    Icon::Cluster,
                                    SECONDARY,
                                    "Novo cluster",
                                    None,
                                    false,
                                    true,
                                    false,
                                );
                                if cluster_resp.hovered() {
                                    menu.open_nested = None;
                                }
                                if cluster_resp.clicked() {
                                    let preselect = if is_disk_project {
                                        target.as_ref().and_then(|t| t.disk_path.clone())
                                    } else {
                                        None
                                    };
                                    chosen_action = Some(MenuAction::NewCluster(preselect));
                                }
                                draw_context_menu_separator(ui);

                                let java_resp = draw_context_menu_row(
                                    ui,
                                    Icon::FileJava,
                                    SECONDARY,
                                    "Java",
                                    None,
                                    true,
                                    true,
                                    menu.open_nested == Some(NewNestedSubmenu::Java),
                                );
                                if java_resp.hovered() || java_resp.clicked() {
                                    menu.open_nested = Some(NewNestedSubmenu::Java);
                                    menu.nested_anchor_y = java_resp.rect.top();
                                }
                                draw_context_menu_separator(ui);

                                let folder_resp = draw_context_menu_row(
                                    ui,
                                    Icon::Folder,
                                    SECONDARY,
                                    "Nova pasta",
                                    None,
                                    false,
                                    true,
                                    false,
                                );
                                if folder_resp.hovered() {
                                    menu.open_nested = None;
                                }
                                if folder_resp.clicked() {
                                    chosen_action =
                                        Some(MenuAction::NewMock(NewItemMockKind::Folder));
                                }
                                let file_resp = draw_context_menu_row(
                                    ui,
                                    Icon::File,
                                    SECONDARY,
                                    "Novo arquivo",
                                    None,
                                    true,
                                    true,
                                    menu.open_nested == Some(NewNestedSubmenu::File),
                                );
                                if file_resp.hovered() || file_resp.clicked() {
                                    menu.open_nested = Some(NewNestedSubmenu::File);
                                    menu.nested_anchor_y = file_resp.rect.top();
                                }
                            }
                            ContextSubmenu::MoveToCluster => {
                                let project_path =
                                    target.as_ref().and_then(|t| t.disk_path.clone());
                                if active_clusters_info.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new("Nenhum cluster neste workspace")
                                                .size(11.5)
                                                .color(MUTED),
                                        );
                                    });
                                } else {
                                    for (cid, cname, accent, contains) in &active_clusters_info {
                                        if draw_context_menu_row(
                                            ui,
                                            Icon::Cluster,
                                            *accent,
                                            cname,
                                            if *contains { Some("atual") } else { None },
                                            false,
                                            project_path.is_some(),
                                            false,
                                        )
                                        .clicked()
                                            && let Some(path) = project_path.clone()
                                        {
                                            chosen_action = Some(MenuAction::MoveProjectToCluster(
                                                path,
                                                Some(cid.clone()),
                                            ));
                                        }
                                    }
                                }
                                if target_in_any_cluster {
                                    draw_context_menu_separator(ui);
                                    if draw_context_menu_row(
                                        ui,
                                        Icon::RemoveFromWorkspace,
                                        WARNING,
                                        "Remover do cluster",
                                        None,
                                        false,
                                        project_path.is_some(),
                                        false,
                                    )
                                    .clicked()
                                        && let Some(path) = project_path.clone()
                                    {
                                        chosen_action =
                                            Some(MenuAction::MoveProjectToCluster(path, None));
                                    }
                                }
                                draw_context_menu_separator(ui);
                                if draw_context_menu_row(
                                    ui,
                                    Icon::Plus,
                                    SECONDARY,
                                    "Novo cluster com este projeto…",
                                    None,
                                    false,
                                    true,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::NewCluster(project_path));
                                }
                            }
                            ContextSubmenu::ImportCluster => {
                                for (cid, cname, accent, count) in &importable_clusters {
                                    let hint = format!("{count} proj.");
                                    if draw_context_menu_row(
                                        ui,
                                        Icon::Cluster,
                                        *accent,
                                        cname,
                                        Some(&hint),
                                        false,
                                        true,
                                        false,
                                    )
                                    .clicked()
                                    {
                                        chosen_action =
                                            Some(MenuAction::ImportCluster(cid.clone()));
                                    }
                                }
                            }
                            ContextSubmenu::Export => {
                                if draw_context_menu_row(
                                    ui,
                                    Icon::Archive,
                                    SECONDARY,
                                    "Exportar como ZIP",
                                    Some(".zip"),
                                    false,
                                    can_export,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::Export(ExportFormat::Zip));
                                }
                                if draw_context_menu_row(
                                    ui,
                                    Icon::Archive,
                                    SECONDARY,
                                    "Exportar como JAR",
                                    Some(".jar"),
                                    false,
                                    can_export,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::Export(ExportFormat::Jar));
                                }
                            }
                            ContextSubmenu::Delete => {
                                let remove_label = match target.as_ref().map(|t| t.kind) {
                                    Some(
                                        ExplorerNodeKind::Project
                                        | ExplorerNodeKind::MissingProject,
                                    ) => "Remover projeto do workspace",
                                    Some(ExplorerNodeKind::Cluster) => {
                                        "Remover cluster do workspace"
                                    }
                                    _ => "Remover do workspace",
                                };
                                if draw_context_menu_row(
                                    ui,
                                    Icon::RemoveFromWorkspace,
                                    WARNING,
                                    remove_label,
                                    None,
                                    false,
                                    can_remove_workspace,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::RemoveWorkspace);
                                }
                                let erase_label = match target.as_ref().map(|t| t.kind) {
                                    Some(
                                        ExplorerNodeKind::Project
                                        | ExplorerNodeKind::MissingProject,
                                    ) => "Apagar projeto do disco...",
                                    Some(ExplorerNodeKind::Folder | ExplorerNodeKind::Package) => {
                                        "Apagar pasta do disco..."
                                    }
                                    _ => "Apagar arquivo do disco...",
                                };
                                if draw_context_menu_row(
                                    ui,
                                    Icon::Trash,
                                    ERROR,
                                    erase_label,
                                    Some("Del"),
                                    false,
                                    can_delete_disk,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::DeleteFromDisk);
                                }
                            }
                        }
                    });
                });

            let srect = sub_area.response.rect;
            ctx.layer_painter(sub_area.response.layer_id).hline(
                (srect.left() + 9.0)..=(srect.right() - 9.0),
                srect.top() + 1.0,
                Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
            );
            submenu_rect = Some(srect);

            // Opções simuladas de Java e de arquivos complementares.
            if sub == ContextSubmenu::New
                && let Some(nested) = menu.open_nested
            {
                let nested_w = 244.0_f32;
                let est_nested_h = match nested {
                    NewNestedSubmenu::Java => 240.0_f32,
                    NewNestedSubmenu::File => 210.0,
                };
                let sub_on_right = srect.left() >= main_rect.right();
                let nested_x =
                    if sub_on_right && srect.right() + 4.0 + nested_w <= viewport.right() - 6.0 {
                        srect.right() + 4.0
                    } else {
                        (srect.left() - nested_w - 4.0).max(viewport.left() + 6.0)
                    };
                let nested_y = (menu.nested_anchor_y - 6.0).clamp(
                    viewport.top() + 6.0,
                    (viewport.bottom() - est_nested_h - 6.0).max(6.0),
                );

                let nested_area = egui::Area::new(egui::Id::unique("explorer-context-nested"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(egui::pos2(nested_x, nested_y))
                    .interactable(true)
                    .show(ctx, |ui| {
                        theme::context_menu_frame().show(ui, |ui| {
                            ui.set_width(nested_w - 10.0);
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                            match nested {
                                NewNestedSubmenu::Java => {
                                    let project_items = [
                                        (
                                            Icon::Project,
                                            SECONDARY,
                                            "Projeto Java",
                                            NewItemMockKind::JavaProject,
                                        ),
                                        (
                                            Icon::Project,
                                            SECONDARY,
                                            "Projeto Maven",
                                            NewItemMockKind::MavenProject,
                                        ),
                                    ];
                                    for (icon, color, label_txt, kind) in project_items {
                                        if draw_mock_row(ui, icon, color, label_txt) {
                                            chosen_action = Some(MenuAction::NewMock(kind));
                                        }
                                    }
                                    draw_context_menu_separator(ui);
                                    let java_items = [
                                        (
                                            Icon::Package,
                                            SECONDARY,
                                            "Novo Pacote",
                                            NewItemMockKind::Package,
                                        ),
                                        (
                                            Icon::JavaClass,
                                            SECONDARY,
                                            "Nova Classe",
                                            NewItemMockKind::Class,
                                        ),
                                        (
                                            Icon::JavaInterface,
                                            SECONDARY,
                                            "Nova Interface",
                                            NewItemMockKind::Interface,
                                        ),
                                        (
                                            Icon::JavaRecord,
                                            SECONDARY,
                                            "Novo Record",
                                            NewItemMockKind::Record,
                                        ),
                                        (
                                            Icon::JavaEnum,
                                            SECONDARY,
                                            "Novo Enum",
                                            NewItemMockKind::Enum,
                                        ),
                                    ];
                                    for (icon, color, label_txt, kind) in java_items {
                                        if draw_mock_row(ui, icon, color, label_txt) {
                                            chosen_action = Some(MenuAction::NewMock(kind));
                                        }
                                    }
                                }
                                NewNestedSubmenu::File => {
                                    for (icon, label_txt) in [
                                        (Icon::File, "Dockerfile"),
                                        (Icon::File, ".dockerignore"),
                                        (Icon::Code, "SQL (.sql)"),
                                    ] {
                                        if draw_mock_row(ui, icon, SECONDARY, label_txt) {
                                            chosen_action = Some(MenuAction::NewMock(
                                                NewItemMockKind::FileOfType(label_txt),
                                            ));
                                        }
                                    }
                                    draw_context_menu_separator(ui);
                                    for (icon, label_txt) in [
                                        (Icon::File, "Texto (.txt)"),
                                        (Icon::FileMarkdown, "Markdown (.md)"),
                                    ] {
                                        if draw_mock_row(ui, icon, SECONDARY, label_txt) {
                                            chosen_action = Some(MenuAction::NewMock(
                                                NewItemMockKind::FileOfType(label_txt),
                                            ));
                                        }
                                    }
                                    if draw_mock_row(ui, Icon::File, SECONDARY, "Outra extensão...")
                                    {
                                        chosen_action = Some(MenuAction::NewMock(
                                            NewItemMockKind::FileWithExtension,
                                        ));
                                    }
                                }
                            }
                        });
                    });
                let nrect = nested_area.response.rect;
                ctx.layer_painter(nested_area.response.layer_id).hline(
                    (nrect.left() + 9.0)..=(nrect.right() - 9.0),
                    nrect.top() + 1.0,
                    Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
                );
                nested_rect = Some(nrect);
            }
        }

        if let Some(action) = chosen_action {
            self.explorer.context_menu = None;
            match action {
                MenuAction::RunJava => {
                    if let Some(sel) = target {
                        self.run_explorer_java_target(sel);
                    }
                }
                MenuAction::RelocateMissing => {
                    if let Some(path) = target.and_then(|sel| sel.disk_path) {
                        self.relocate_missing_project_dialog(path);
                    }
                }
                MenuAction::ManageWorkspaces => self.open_workspace_manager(),
                MenuAction::ExportWorkspaceZip => {
                    if let Err(error) = self.export_active_workspace_zip() {
                        self.failure(error);
                    }
                }
                MenuAction::NewCluster(preselect) => self.open_new_cluster_dialog(preselect),
                MenuAction::EditCluster(cluster_id) => self.open_edit_cluster_dialog(&cluster_id),
                MenuAction::ImportCluster(cluster_id) => {
                    self.import_global_cluster_into_active_workspace(&cluster_id);
                }
                MenuAction::DetachCluster(cluster_id) => {
                    self.detach_cluster_from_active_workspace(&cluster_id);
                }
                MenuAction::DeleteClusterGlobal(cluster_id) => {
                    self.delete_global_cluster(&cluster_id);
                }
                MenuAction::MoveProjectToCluster(path, target_cluster_id) => {
                    self.move_project_to_cluster(path, target_cluster_id);
                }
                MenuAction::NewMock(kind) => self.trigger_new_item_mock(kind, target),
                MenuAction::ImportProject => self.folder_dialog(),
                MenuAction::Export(format) => self.export_explorer_target(target, format),
                MenuAction::Copy => self.copy_explorer_target(target),
                MenuAction::Paste => self.paste_into_explorer_target(target),
                MenuAction::RemoveWorkspace => self.remove_from_workspace(target),
                MenuAction::DeleteFromDisk => self.request_delete_from_disk(target),
            }
            return;
        }

        // Fecha ao clicar fora do menu e do submenu
        let clicked_outside = !menu.just_opened
            && ctx.input(|i| i.pointer.any_pressed())
            && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|pos| {
                let in_main = main_rect.contains(pos);
                let in_sub = submenu_rect.is_some_and(|r| r.contains(pos));
                let in_nested = nested_rect.is_some_and(|r| r.contains(pos));
                !in_main && !in_sub && !in_nested
            });

        if clicked_outside {
            self.explorer.context_menu = None;
        } else {
            menu.just_opened = false;
            self.explorer.context_menu = Some(menu);
        }
    }
}

/// Linha de item mock (sem submenu); retorna `true` quando clicada.
fn draw_mock_row(ui: &mut egui::Ui, icon: Icon, color: Color32, label_text: &str) -> bool {
    draw_context_menu_row(
        ui,
        icon,
        color,
        label_text,
        Some("mock"),
        false,
        true,
        false,
    )
    .clicked()
}
fn draw_context_menu_separator(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 7.0), Sense::hover());
    ui.painter().hline(
        (rect.left() + 6.0)..=(rect.right() - 6.0),
        rect.center().y,
        Stroke::new(1.0, GLASS_POPUP_SEPARATOR),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_context_menu_row(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_color: Color32,
    label_text: &str,
    hint: Option<&str>,
    has_submenu: bool,
    enabled: bool,
    active_submenu: bool,
) -> egui::Response {
    let row_h = 28.0;
    let width = ui.available_width().max(120.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, row_h), sense);
    if enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    let highlighted = enabled && (resp.hovered() || active_submenu);
    if highlighted {
        ui.painter().rect_filled(rect, 6.0, GLASS_POPUP_HOVER);
        ui.painter().rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0, ACCENT.gamma_multiply(0.32)),
            egui::StrokeKind::Inside,
        );
    }

    let effective_icon_color = if enabled {
        icon_color
    } else {
        MUTED.gamma_multiply(0.55)
    };
    let effective_text_color = if !enabled {
        MUTED.gamma_multiply(0.6)
    } else if highlighted {
        TEXT
    } else {
        SECONDARY
    };

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 16.0, rect.center().y),
        Vec2::splat(15.0),
    );
    icons::draw(ui.painter(), icon_rect, icon, effective_icon_color);

    let text_galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            label_text.to_owned(),
            FontId::proportional(13.0),
            effective_text_color,
        )
    });
    ui.painter().galley(
        egui::pos2(
            icon_rect.right() + 9.0,
            rect.center().y - text_galley.size().y * 0.5,
        ),
        text_galley,
        effective_text_color,
    );

    if has_submenu {
        let chev_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            Vec2::splat(12.0),
        );
        icons::draw(
            ui.painter(),
            chev_rect,
            Icon::ChevronRight,
            if highlighted { ACCENT } else { MUTED },
        );
    } else if let Some(hint_text) = hint {
        let hint_color = if !enabled {
            MUTED.gamma_multiply(0.5)
        } else if hint_text == "mock" {
            MUTED.gamma_multiply(0.85)
        } else {
            MUTED
        };
        let hint_galley = ui.fonts_mut(|f| {
            f.layout_no_wrap(hint_text.to_owned(), FontId::proportional(11.0), hint_color)
        });
        ui.painter().galley(
            egui::pos2(
                rect.right() - hint_galley.size().x - 8.0,
                rect.center().y - hint_galley.size().y * 0.5,
            ),
            hint_galley,
            hint_color,
        );
    }

    resp
}

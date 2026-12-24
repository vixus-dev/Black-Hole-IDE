use super::super::BlackHoleApp;
use super::super::split::SplitDragPayload;
use super::super::state::{
    CachedExplorerSections, ClusterFingerprint, ExplorerContextMenu, ExplorerSectionsFingerprint,
    ExplorerSelection,
};
use super::tree::{
    ActiveDocumentKey, ExplorerAction, ExplorerClusterNode, ExplorerNode, ExplorerNodeKind,
    build_explorer_sections, explorer_node_icon_and_color,
};
use crate::{
    icons::{self, Icon},
    theme::{
        self, ACCENT, ERROR, GLASS_POPUP_HIGHLIGHT, MUTED, RAISED, SECONDARY, SUCCESS, TEXT,
        WARNING, label,
    },
};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, Sense, Stroke, Vec2};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

impl BlackHoleApp {
    pub(in crate::app) fn explorer_ui(&mut self, ui: &mut egui::Ui) {
        let panel_rect = ui.max_rect();
        if ui.ctx().input(|i| i.pointer.any_pressed())
            && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
        {
            if panel_rect.contains(pos) {
                self.explorer.focused = true;
            } else if self.explorer.context_menu.is_none() {
                self.explorer.focused = false;
            }
        }

        ui.horizontal(|ui| {
            label(ui, "EXPLORADOR", SECONDARY, 11.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if icons::small_button(
                    ui,
                    Icon::Refresh,
                    "Atualizar workspace e remover pastas ausentes",
                    24.,
                    ACCENT,
                )
                .clicked()
                {
                    self.refresh_workspace_and_prune_missing();
                }
            });
        });
        ui.add_space(8.);
        let mut sample_open = None;
        let mut path_open = None;
        let mut drag_file: Option<SplitDragPayload> = None;
        let mut relocate_missing: Option<PathBuf> = None;
        let mut clicked_selection: Option<ExplorerSelection> = None;
        let mut right_clicked: Option<(egui::Pos2, ExplorerSelection)> = None;
        let mut empty_clicked = false;
        let mut empty_right_clicked: Option<egui::Pos2> = None;

        let show_sample_demo = self.workspace.should_show_sample_demo();
        let active_clusters = self.workspace.active_clusters();
        let fingerprint = ExplorerSectionsFingerprint {
            tree_rev: self.explorer.tree_rev,
            show_sample_demo,
            active_ws_id: self.workspace.active.as_ref().map(|m| m.id.clone()),
            manifest_projects: self
                .workspace
                .active
                .as_ref()
                .map(|m| {
                    m.projects
                        .iter()
                        .map(|p| (p.id.clone(), p.path.clone(), p.label.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            loaded_projects: self
                .explorer
                .projects
                .iter()
                .map(|p| (p.path.clone(), p.name.clone()))
                .collect(),
            missing_projects: self
                .workspace
                .missing_projects
                .iter()
                .map(|m| (m.reference.path.clone(), m.reference.display_name()))
                .collect(),
            clusters: active_clusters
                .iter()
                .map(|c| ClusterFingerprint {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    is_local: c.is_local(),
                    bg_color: c.bg_color,
                    accent_color: c.accent_color,
                    project_paths: c.project_paths.clone(),
                })
                .collect(),
            open_docs: self
                .editor
                .documents
                .iter()
                .map(|d| (d.id, d.name.clone(), d.path.clone()))
                .collect(),
        };

        let cache_hit = self
            .explorer
            .sections_cache
            .as_ref()
            .is_some_and(|cached| cached.fingerprint == fingerprint);
        if !cache_hit {
            let manifest_order = self
                .workspace
                .active
                .as_ref()
                .map(|m| m.projects.as_slice());
            let sections = build_explorer_sections(
                &self.explorer.projects,
                &self.workspace.missing_projects,
                manifest_order,
                &active_clusters,
                &self.editor.documents,
                show_sample_demo,
            );
            self.explorer.sections_cache = Some(CachedExplorerSections {
                fingerprint,
                sections,
            });
        }

        let active_doc_key =
            ActiveDocumentKey::from_documents(&self.editor.documents, self.editor.active);
        let sections = &self
            .explorer
            .sections_cache
            .as_ref()
            .expect("explorer sections cache populated")
            .sections;
        let selected_key = self.explorer.selected.as_ref().map(|s| s.key.as_str());
        let expanded_clusters = &mut self.explorer.expanded_clusters;
        let expanded_nodes = &mut self.explorer.expanded_nodes;

        let scroll_out = egui::ScrollArea::vertical()
            .id_salt("explorer-scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                if sections.is_empty() {
                    ui.add_space(10.);
                    ui.label(
                        RichText::new("Nenhum projeto neste workspace.")
                            .size(12.5)
                            .color(SECONDARY),
                    );
                    ui.add_space(4.);
                    ui.label(
                        RichText::new(
                            "Clique com o botão direito para importar pastas ou criar um cluster.",
                        )
                        .size(11.5)
                        .color(MUTED),
                    );
                }

                // 1. Clusters primeiro (recolhíveis/expansíveis)
                for (index, cluster) in sections.clusters.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(6.);
                    }
                    render_cluster_section_with_drag(
                        ui,
                        cluster,
                        active_doc_key.as_ref(),
                        selected_key,
                        expanded_clusters,
                        expanded_nodes,
                        &mut sample_open,
                        &mut path_open,
                        &mut drag_file,
                        &mut relocate_missing,
                        &mut clicked_selection,
                        &mut right_clicked,
                    );
                }

                // 2. Projetos independentes (fora de clusters)
                if !sections.standalone_projects.is_empty() && !sections.clusters.is_empty() {
                    ui.add_space(10.);
                }
                for (index, root) in sections.standalone_projects.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(8.);
                    }
                    render_explorer_node(
                        ui,
                        root,
                        0,
                        &[],
                        true,
                        None,
                        active_doc_key.as_ref(),
                        selected_key,
                        expanded_nodes,
                        &mut sample_open,
                        &mut path_open,
                        &mut drag_file,
                        &mut relocate_missing,
                        &mut clicked_selection,
                        &mut right_clicked,
                    );
                }

                // 3. Arquivos isolados por último
                if !sections.isolated_files.is_empty() {
                    if !sections.clusters.is_empty() || !sections.standalone_projects.is_empty() {
                        ui.add_space(10.);
                        let sep_w = ui.available_width().max(80.0);
                        let (sep_rect, _) =
                            ui.allocate_exact_size(Vec2::new(sep_w, 6.0), Sense::hover());
                        ui.painter().hline(
                            (sep_rect.left() + 4.0)..=(sep_rect.right() - 4.0),
                            sep_rect.center().y,
                            Stroke::new(1.0, Color32::from_rgb(44, 62, 78)),
                        );
                        ui.add_space(2.);
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        label(ui, "ARQUIVOS ISOLADOS", MUTED, 10.0);
                    });
                    ui.add_space(3.);
                    for file_node in &sections.isolated_files {
                        render_explorer_node(
                            ui,
                            file_node,
                            0,
                            &[],
                            true,
                            None,
                            active_doc_key.as_ref(),
                            selected_key,
                            expanded_nodes,
                            &mut sample_open,
                            &mut path_open,
                            &mut drag_file,
                            &mut relocate_missing,
                            &mut clicked_selection,
                            &mut right_clicked,
                        );
                    }
                }

                let remaining = ui.available_size_before_wrap();
                let empty_h = remaining.y.max(36.0);
                let (_, empty_resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width().max(100.0), empty_h),
                    Sense::click(),
                );
                if empty_resp.secondary_clicked() {
                    let pos = empty_resp
                        .interact_pointer_pos()
                        .unwrap_or(empty_resp.rect.left_top());
                    empty_right_clicked = Some(pos);
                } else if empty_resp.clicked() {
                    empty_clicked = true;
                }
            });
        let _ = scroll_out;
        if let Some(pos) = empty_right_clicked {
            self.explorer.focused = true;
            self.explorer.context_menu = Some(ExplorerContextMenu {
                pos,
                target: None,
                open_submenu: None,
                submenu_anchor_y: pos.y,
                open_nested: None,
                nested_anchor_y: pos.y,
                just_opened: true,
            });
        } else if empty_clicked {
            self.explorer.focused = true;
        }
        if let Some(sel) = clicked_selection {
            self.explorer.selected = Some(sel);
            self.explorer.focused = true;
        }
        if let Some((pos, sel)) = right_clicked {
            self.explorer.selected = Some(sel.clone());
            self.explorer.focused = true;
            self.explorer.context_menu = Some(ExplorerContextMenu {
                pos,
                target: Some(sel),
                open_submenu: None,
                submenu_anchor_y: pos.y,
                open_nested: None,
                nested_anchor_y: pos.y,
                just_opened: true,
            });
        }
        if let Some(drag) = drag_file {
            self.editor.layout.drag = Some(drag);
        }
        if let Some(name) = sample_open {
            self.sample(name);
        }
        if let Some(path) = path_open {
            self.open_path(path);
        }
        if let Some(old_path) = relocate_missing {
            self.relocate_missing_project_dialog(old_path);
        }
    }

    pub(in crate::app) fn delete_confirm_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.explorer.pending_delete.clone() else {
            return;
        };
        let mut cancel = false;
        let mut confirm = false;
        let kind_label = match pending.kind {
            ExplorerNodeKind::Cluster => "cluster",
            ExplorerNodeKind::Project => "projeto",
            ExplorerNodeKind::MissingProject => "projeto ausente",
            ExplorerNodeKind::Folder => "pasta",
            ExplorerNodeKind::Package => "pacote",
            ExplorerNodeKind::File => "arquivo",
        };
        egui::Modal::new(egui::Id::unique("delete-confirm-modal")).show(ctx, |ui| {
            ui.set_width(470.);
            ui.horizontal(|ui| {
                icons::draw_inline(ui, Icon::Trash, 20.0, ERROR);
                ui.add_space(6.0);
                ui.heading(format!("Apagar {kind_label} permanentemente?"));
            });
            ui.add_space(8.);
            ui.label(
                RichText::new(format!("Item: {}", pending.name))
                    .size(14.)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(4.);
            ui.label(
                RichText::new(crate::documents::format_project_display_path(
                    &pending.path,
                    &self.explorer.projects,
                ))
                .monospace()
                .size(12.)
                .color(SECONDARY),
            );
            ui.add_space(10.);
            ui.label(
                RichText::new("Esta ação apaga permanentemente do disco e não pode ser desfeita.")
                    .color(ERROR),
            );
            ui.add_space(14.);
            ui.horizontal(|ui| {
                if ui.button("Cancelar").clicked() {
                    cancel = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let delete_btn = egui::Button::new(
                        RichText::new("Apagar permanentemente").strong().color(TEXT),
                    )
                    .fill(Color32::from_rgb(138, 42, 54))
                    .stroke(Stroke::new(1.0, ERROR));
                    if ui.add(delete_btn).clicked() {
                        confirm = true;
                    }
                });
            });
        });
        if cancel {
            self.explorer.pending_delete = None;
        } else if confirm {
            self.confirm_delete_from_disk();
        }
    }

    pub(in crate::app) fn export_toast_ui(&mut self, ctx: &egui::Context) {
        let Some(toast) = self.explorer.export_toast.clone() else {
            return;
        };
        let now = Instant::now();
        if now >= toast.expires_at {
            self.explorer.export_toast = None;
            return;
        }
        ctx.request_repaint_after(
            toast
                .expires_at
                .saturating_duration_since(now)
                .min(Duration::from_millis(250)),
        );

        let viewport = ctx.input(|i| i.content_rect());
        let toast_w = 320.0_f32;
        let toast_pos = egui::pos2(
            (viewport.right() - toast_w - 18.0).max(12.0),
            (viewport.bottom() - 98.0).max(74.0),
        );
        let mut dismiss = false;

        let area = egui::Area::new(egui::Id::unique("export-toast"))
            .order(egui::Order::Foreground)
            .fixed_pos(toast_pos)
            .interactable(true)
            .show(ctx, |ui| {
                theme::context_menu_frame()
                    .stroke(Stroke::new(1.0, SUCCESS.gamma_multiply(0.65)))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(toast_w - 24.0);
                        ui.horizontal(|ui| {
                            let (badge_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                            ui.painter().circle_filled(
                                badge_rect.center(),
                                12.0,
                                SUCCESS.gamma_multiply(0.18),
                            );
                            icons::draw(ui.painter(), badge_rect.shrink(4.0), Icon::Check, SUCCESS);
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(&toast.title)
                                        .size(13.0)
                                        .strong()
                                        .color(SUCCESS),
                                );
                                ui.label(RichText::new(&toast.detail).size(12.0).color(SECONDARY));
                            });
                            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                                if icons::small_button(ui, Icon::Close, "Fechar", 18.0, SECONDARY)
                                    .clicked()
                                {
                                    dismiss = true;
                                }
                            });
                        });
                    });
            });

        let rect = area.response.rect;
        ctx.layer_painter(area.response.layer_id).hline(
            (rect.left() + 9.0)..=(rect.right() - 9.0),
            rect.top() + 1.0,
            Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
        );

        if dismiss {
            self.explorer.export_toast = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_cluster_header_row(
    ui: &mut egui::Ui,
    cluster: &ExplorerClusterNode,
    is_expanded: bool,
    selected: bool,
    pending_highlight: bool,
    expanded_clusters: &mut HashSet<String>,
    clicked_selection: &mut Option<ExplorerSelection>,
    right_clicked: &mut Option<(egui::Pos2, ExplorerSelection)>,
) -> bool {
    let row_h = 26.0;
    let row_w = ui.available_width().max(100.0);
    let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
    let scope_label = if cluster.is_local { "Local" } else { "Global" };
    let tooltip = format!(
        "Cluster ({scope_label}): {} ({} projeto(s))\nClique para {} · Botão direito para editar cores ou gerenciar",
        cluster.name,
        cluster.projects.len(),
        if is_expanded { "recolher" } else { "expandir" }
    );
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip);

    if selected {
        ui.painter().rect_filled(
            row_rect.shrink2(Vec2::new(1.0, 1.0)),
            5.0,
            cluster.accent_color.gamma_multiply(0.18),
        );
    } else if resp.hovered() && !pending_highlight {
        ui.painter().rect_filled(
            row_rect.shrink2(Vec2::new(1.0, 1.0)),
            5.0,
            Color32::from_white_alpha(14),
        );
    }

    let left_x = row_rect.left() + 6.0;
    let chev_cx = left_x + 5.0;
    let chev_cy = row_rect.center().y;
    let chev_pts = if is_expanded {
        vec![
            egui::pos2(chev_cx - 3.2, chev_cy - 1.6),
            egui::pos2(chev_cx, chev_cy + 2.2),
            egui::pos2(chev_cx + 3.2, chev_cy - 1.6),
        ]
    } else {
        vec![
            egui::pos2(chev_cx - 1.6, chev_cy - 3.2),
            egui::pos2(chev_cx + 2.2, chev_cy),
            egui::pos2(chev_cx - 1.6, chev_cy + 3.2),
        ]
    };
    ui.painter().add(egui::Shape::line(
        chev_pts,
        Stroke::new(1.35, cluster.accent_color),
    ));

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(left_x + 21.0, row_rect.center().y),
        Vec2::splat(16.0),
    );
    icons::draw(ui.painter(), icon_rect, Icon::Cluster, cluster.accent_color);

    // Badge com contagem de projetos à direita
    let count_text = cluster.projects.len().to_string();
    let count_galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(count_text, FontId::proportional(10.5), cluster.accent_color)
    });
    let badge_w = (count_galley.size().x + 10.0).max(18.0);
    let badge_rect = egui::Rect::from_center_size(
        egui::pos2(row_rect.right() - badge_w * 0.5 - 6.0, row_rect.center().y),
        Vec2::new(badge_w, 16.0),
    );
    ui.painter()
        .rect_filled(badge_rect, 8.0, cluster.accent_color.gamma_multiply(0.18));
    ui.painter().galley(
        egui::pos2(
            badge_rect.center().x - count_galley.size().x * 0.5,
            badge_rect.center().y - count_galley.size().y * 0.5,
        ),
        count_galley,
        cluster.accent_color,
    );

    let text_x = left_x + 34.0;
    let max_text_w = (badge_rect.left() - text_x - 6.0).max(20.0);
    let mut job = egui::text::LayoutJob::single_section(
        cluster.name.clone(),
        egui::TextFormat {
            font_id: FontId::proportional(13.0),
            color: TEXT,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(
        egui::pos2(text_x, row_rect.center().y - galley.size().y * 0.5),
        galley,
        TEXT,
    );

    let make_selection = || ExplorerSelection {
        key: cluster.key.clone(),
        name: cluster.name.clone(),
        kind: ExplorerNodeKind::Cluster,
        disk_path: None,
        sample_file: None,
    };

    if resp.secondary_clicked() {
        let pos = resp
            .interact_pointer_pos()
            .unwrap_or(resp.rect.left_bottom());
        *right_clicked = Some((pos, make_selection()));
    } else if resp.clicked() {
        *clicked_selection = Some(make_selection());
        if !expanded_clusters.remove(&cluster.id) {
            expanded_clusters.insert(cluster.id.clone());
        }
    }
    resp.hovered()
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn render_cluster_section(
    ui: &mut egui::Ui,
    cluster: &ExplorerClusterNode,
    active_doc_key: Option<&ActiveDocumentKey>,
    selected_key: Option<&str>,
    expanded_clusters: &mut HashSet<String>,
    expanded_nodes: &mut HashSet<String>,
    sample_open: &mut Option<&'static str>,
    path_open: &mut Option<PathBuf>,
    relocate_missing: &mut Option<PathBuf>,
    clicked_selection: &mut Option<ExplorerSelection>,
    right_clicked: &mut Option<(egui::Pos2, ExplorerSelection)>,
) -> egui::Response {
    let mut unused_drag = None;
    render_cluster_section_with_drag(
        ui,
        cluster,
        active_doc_key,
        selected_key,
        expanded_clusters,
        expanded_nodes,
        sample_open,
        path_open,
        &mut unused_drag,
        relocate_missing,
        clicked_selection,
        right_clicked,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_cluster_section_with_drag(
    ui: &mut egui::Ui,
    cluster: &ExplorerClusterNode,
    active_doc_key: Option<&ActiveDocumentKey>,
    selected_key: Option<&str>,
    expanded_clusters: &mut HashSet<String>,
    expanded_nodes: &mut HashSet<String>,
    sample_open: &mut Option<&'static str>,
    path_open: &mut Option<PathBuf>,
    drag_file: &mut Option<SplitDragPayload>,
    relocate_missing: &mut Option<PathBuf>,
    clicked_selection: &mut Option<ExplorerSelection>,
    right_clicked: &mut Option<(egui::Pos2, ExplorerSelection)>,
) -> egui::Response {
    let is_expanded = expanded_clusters.contains(&cluster.id);
    let selected = selected_key.is_some_and(|k| k == cluster.key);

    // A largura da borda precisa existir desde `begin` para que a margem usada no cálculo do
    // conteúdo seja idêntica à usada em `end`; caso contrário o frame cresce a cada frame.
    let mut prepared = egui::Frame::new()
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(5, 5))
        .stroke(Stroke::new(1.25, Color32::TRANSPARENT))
        .begin(ui);
    let header_hovered = {
        let inner_ui = &mut prepared.content_ui;
        inner_ui.set_min_width(inner_ui.available_width());
        inner_ui.spacing_mut().item_spacing.y = 0.0;
        let hovered = render_cluster_header_row(
            inner_ui,
            cluster,
            is_expanded,
            selected,
            !is_expanded,
            expanded_clusters,
            clicked_selection,
            right_clicked,
        );
        if is_expanded {
            let div_w = inner_ui.available_width().max(60.0);
            let (div_rect, _) = inner_ui.allocate_exact_size(Vec2::new(div_w, 6.0), Sense::hover());
            inner_ui.painter().hline(
                (div_rect.left() + 4.0)..=(div_rect.right() - 4.0),
                div_rect.center().y,
                Stroke::new(1.0, cluster.accent_color.gamma_multiply(0.32)),
            );

            if cluster.projects.is_empty() {
                inner_ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Nenhum projeto neste cluster")
                            .size(11.5)
                            .color(SECONDARY),
                    );
                });
                inner_ui.add_space(2.0);
            } else {
                for (idx, project) in cluster.projects.iter().enumerate() {
                    if idx > 0 {
                        inner_ui.add_space(4.0);
                    }
                    render_explorer_node(
                        inner_ui,
                        project,
                        0,
                        &[],
                        true,
                        Some(cluster.accent_color),
                        active_doc_key,
                        selected_key,
                        expanded_nodes,
                        sample_open,
                        path_open,
                        drag_file,
                        relocate_missing,
                        clicked_selection,
                        right_clicked,
                    );
                }
            }
        }
        hovered
    };

    if is_expanded {
        prepared.frame.fill = cluster.bg_color;
        prepared.frame.stroke.color = cluster.accent_color;
    } else {
        prepared.frame.fill = if selected {
            cluster.bg_color.gamma_multiply(0.85)
        } else if header_hovered {
            cluster.bg_color.gamma_multiply(0.65)
        } else {
            cluster.bg_color.gamma_multiply(0.42)
        };
        prepared.frame.stroke.color = if selected || header_hovered {
            cluster.accent_color
        } else {
            cluster.accent_color.gamma_multiply(0.55)
        };
    }
    prepared.end(ui)
}

#[allow(clippy::too_many_arguments)]
fn render_explorer_node(
    ui: &mut egui::Ui,
    node: &ExplorerNode,
    depth: usize,
    ancestors_have_next: &[bool],
    is_last: bool,
    project_accent_override: Option<Color32>,
    active_doc_key: Option<&ActiveDocumentKey>,
    selected_key: Option<&str>,
    expanded_nodes: &mut HashSet<String>,
    sample_open: &mut Option<&'static str>,
    path_open: &mut Option<PathBuf>,
    drag_file: &mut Option<SplitDragPayload>,
    relocate_missing: &mut Option<PathBuf>,
    clicked_selection: &mut Option<ExplorerSelection>,
    right_clicked: &mut Option<(egui::Pos2, ExplorerSelection)>,
) {
    let is_expandable = matches!(
        node.kind,
        ExplorerNodeKind::Project | ExplorerNodeKind::Folder | ExplorerNodeKind::Package
    );
    let is_missing = node.kind == ExplorerNodeKind::MissingProject;
    let is_expanded = is_expandable && expanded_nodes.contains(&node.key);
    let is_draggable_file = node.kind == ExplorerNodeKind::File
        && matches!(
            node.action,
            Some(ExplorerAction::Path(_) | ExplorerAction::Sample(_))
        );

    let row_h = 24.0;
    let row_w = ui.available_width().max(100.0);
    let indent_w = 16.0_f32;
    let left_pad = 6.0_f32;
    let sense = if is_draggable_file {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (row_rect, mut response) = ui.allocate_exact_size(Vec2::new(row_w, row_h), sense);

    if ui.is_rect_visible(row_rect) {
        let selected = selected_key.is_some_and(|k| k == node.key)
            || active_doc_key.is_some_and(|active| active.matches_node(node));

        if selected {
            ui.painter().rect_filled(
                row_rect.shrink2(Vec2::new(2., 1.)),
                4.0,
                if is_missing {
                    Color32::from_rgb(76, 54, 34)
                } else {
                    Color32::from_rgb(33, 73, 87)
                },
            );
        } else if response.hovered() {
            ui.painter().rect_filled(
                row_rect.shrink2(Vec2::new(2., 1.)),
                4.0,
                if is_missing {
                    Color32::from_rgb(56, 44, 30)
                } else {
                    RAISED.gamma_multiply(0.75)
                },
            );
        }

        let guide_stroke = Stroke::new(1.0, Color32::from_rgb(56, 77, 96));
        let cy = row_rect.center().y.floor() + 0.5;

        if depth > 0 {
            for (lvl, &has_next) in ancestors_have_next.iter().enumerate() {
                if has_next {
                    let x =
                        (row_rect.left() + left_pad + lvl as f32 * indent_w + 6.0).floor() + 0.5;
                    ui.painter().line_segment(
                        [
                            egui::pos2(x, row_rect.top()),
                            egui::pos2(x, row_rect.bottom()),
                        ],
                        guide_stroke,
                    );
                }
            }
            let trunk_x =
                (row_rect.left() + left_pad + (depth - 1) as f32 * indent_w + 6.0).floor() + 0.5;
            let vert_bottom = if is_last { cy } else { row_rect.bottom() };
            ui.painter().line_segment(
                [
                    egui::pos2(trunk_x, row_rect.top()),
                    egui::pos2(trunk_x, vert_bottom),
                ],
                guide_stroke,
            );
            let content_x = row_rect.left() + left_pad + depth as f32 * indent_w;
            let branch_end_x = if is_expandable {
                content_x + 1.0
            } else {
                content_x + 3.0
            };
            ui.painter().line_segment(
                [egui::pos2(trunk_x, cy), egui::pos2(branch_end_x, cy)],
                guide_stroke,
            );
        }

        let content_x = row_rect.left() + left_pad + depth as f32 * indent_w;
        let (icon, icon_color, text_color) =
            explorer_node_icon_and_color(node, selected, project_accent_override);
        let text_x = if is_expandable {
            let chev_cx = content_x + 6.0;
            let chev_cy = row_rect.center().y;
            let chev_pts = if is_expanded {
                vec![
                    egui::pos2(chev_cx - 3.0, chev_cy - 1.5),
                    egui::pos2(chev_cx, chev_cy + 2.0),
                    egui::pos2(chev_cx + 3.0, chev_cy - 1.5),
                ]
            } else {
                vec![
                    egui::pos2(chev_cx - 1.5, chev_cy - 3.0),
                    egui::pos2(chev_cx + 2.0, chev_cy),
                    egui::pos2(chev_cx - 1.5, chev_cy + 3.0),
                ]
            };
            ui.painter()
                .add(egui::Shape::line(chev_pts, Stroke::new(1.3, SECONDARY)));
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(content_x + 21.0, row_rect.center().y),
                Vec2::splat(15.0),
            );
            icons::draw(ui.painter(), icon_rect, icon, icon_color);
            content_x + 33.0
        } else if is_missing {
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(content_x + 21.0, row_rect.center().y),
                Vec2::splat(15.0),
            );
            icons::draw(ui.painter(), icon_rect, icon, icon_color);
            content_x + 33.0
        } else {
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(content_x + 12.0, row_rect.center().y),
                Vec2::splat(14.5),
            );
            icons::draw(ui.painter(), icon_rect, icon, icon_color);
            content_x + 24.0
        };

        let display_name = if is_missing {
            format!("{} (ausente)", node.name)
        } else {
            node.name.clone()
        };
        let max_text_w = (row_rect.right() - text_x - 6.0).max(20.0);
        let mut job = egui::text::LayoutJob::single_section(
            display_name,
            egui::TextFormat {
                font_id: FontId::proportional(13.0),
                color: text_color,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: max_text_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let text_pos = egui::pos2(text_x, row_rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, text_color);

        if let Some(hover) = &node.hover {
            response = response.on_hover_text(hover);
        }
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let make_selection = || ExplorerSelection {
            key: node.key.clone(),
            name: node.name.clone(),
            kind: node.kind,
            disk_path: node.disk_path.clone(),
            sample_file: match &node.action {
                Some(ExplorerAction::Sample(name)) => Some(*name),
                _ => None,
            },
        };
        if response.secondary_clicked() {
            let pos = response
                .interact_pointer_pos()
                .unwrap_or(response.rect.left_bottom());
            *right_clicked = Some((pos, make_selection()));
        } else if is_draggable_file && response.drag_started() {
            match &node.action {
                Some(ExplorerAction::Sample(name)) => {
                    *drag_file = Some(SplitDragPayload::ExplorerFile {
                        path: None,
                        sample_name: Some(*name),
                        label: node.name.clone(),
                    });
                }
                Some(ExplorerAction::Path(path)) => {
                    *drag_file = Some(SplitDragPayload::ExplorerFile {
                        path: Some(path.clone()),
                        sample_name: None,
                        label: node.name.clone(),
                    });
                }
                None => (),
            }
        } else if is_missing && response.double_clicked() {
            *clicked_selection = Some(make_selection());
            if let Some(path) = &node.disk_path {
                *relocate_missing = Some(path.clone());
            }
        } else if response.clicked() {
            *clicked_selection = Some(make_selection());
            if is_expandable {
                if !expanded_nodes.remove(&node.key) {
                    expanded_nodes.insert(node.key.clone());
                }
            } else {
                match &node.action {
                    Some(ExplorerAction::Sample(name)) => *sample_open = Some(name),
                    Some(ExplorerAction::Path(path)) => *path_open = Some(path.clone()),
                    None => (),
                }
            }
        }
    }

    if is_expanded {
        let mut child_ancestors = ancestors_have_next.to_vec();
        if depth > 0 {
            child_ancestors.push(!is_last);
        }
        let child_count = node.children.len();
        for (idx, child) in node.children.iter().enumerate() {
            render_explorer_node(
                ui,
                child,
                depth + 1,
                &child_ancestors,
                idx + 1 == child_count && !node.truncated,
                project_accent_override,
                active_doc_key,
                selected_key,
                expanded_nodes,
                sample_open,
                path_open,
                drag_file,
                relocate_missing,
                clicked_selection,
                right_clicked,
            );
        }
        if node.truncated {
            ui.horizontal(|ui| {
                ui.add_space(left_pad + (depth + 1) as f32 * indent_w + 6.0);
                label(ui, "Árvore limitada nesta pasta", WARNING, 11.);
            });
        }
    }
}

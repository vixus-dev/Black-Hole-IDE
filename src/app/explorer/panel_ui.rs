use super::super::BlackHoleApp;
use super::super::state::{ExplorerContextMenu, ExplorerSelection};
use super::tree::{
    ExplorerAction, ExplorerNode, ExplorerNodeKind, build_explorer_trees,
    explorer_node_icon_and_color, is_explorer_node_selected,
};
use crate::{
    documents::Document,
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

        let can_copy = self.explorer.selected.as_ref().is_some_and(|sel| {
            sel.disk_path.is_some() && sel.kind != ExplorerNodeKind::MissingProject
        });
        let can_paste = self.explorer.clipboard.is_some();

        // Faixa compacta do workspace ativo no topo do Explorador
        let ws_label = self
            .workspace
            .active_name()
            .unwrap_or("Sessão temporária")
            .to_owned();
        let ws_active = self.workspace.active.is_some();
        let missing_count = self.workspace.missing_projects.len();
        let strip_w = ui.available_width().max(120.);
        let (strip_rect, strip_resp) =
            ui.allocate_exact_size(Vec2::new(strip_w, 28.0), Sense::click());
        let strip_resp = strip_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if ws_active {
                format!(
                    "Workspace ativo: {ws_label}\nClique para trocar, criar, gerenciar bibliotecas libs/ ou exportar JAR"
                )
            } else {
                "Sessão temporária (sem workspace salvo)\nClique para criar ou abrir um workspace"
                    .to_owned()
            });
        let strip_fill = if strip_resp.hovered() || self.workspace.manager_open {
            Color32::from_rgb(35, 51, 66)
        } else {
            Color32::from_rgb(20, 31, 42)
        };
        let strip_stroke = if self.workspace.manager_open {
            Stroke::new(1.0, ACCENT.gamma_multiply(0.75))
        } else {
            Stroke::new(1.0, Color32::from_rgb(47, 65, 80))
        };
        ui.painter().rect(
            strip_rect,
            6.0,
            strip_fill,
            strip_stroke,
            egui::StrokeKind::Inside,
        );
        let ws_icon_rect = egui::Rect::from_center_size(
            egui::pos2(strip_rect.left() + 14.0, strip_rect.center().y),
            Vec2::splat(14.0),
        );
        icons::draw(
            ui.painter(),
            ws_icon_rect,
            Icon::Project,
            if ws_active { ACCENT } else { SECONDARY },
        );
        let right_reserve = if missing_count > 0 { 44.0 } else { 22.0 };
        let ws_text_x = ws_icon_rect.right() + 7.0;
        let ws_text_max_w = (strip_rect.right() - ws_text_x - right_reserve).max(40.0);
        let mut ws_job = egui::text::LayoutJob::single_section(
            ws_label,
            egui::TextFormat {
                font_id: FontId::proportional(12.5),
                color: if ws_active { TEXT } else { SECONDARY },
                ..Default::default()
            },
        );
        ws_job.wrap = egui::text::TextWrapping {
            max_width: ws_text_max_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let ws_galley = ui.fonts_mut(|f| f.layout_job(ws_job));
        ui.painter().galley(
            egui::pos2(ws_text_x, strip_rect.center().y - ws_galley.size().y * 0.5),
            ws_galley,
            TEXT,
        );
        if missing_count > 0 {
            let warn_rect = egui::Rect::from_center_size(
                egui::pos2(strip_rect.right() - 28.0, strip_rect.center().y),
                Vec2::splat(13.0),
            );
            icons::draw(ui.painter(), warn_rect, Icon::StatusError, WARNING);
        }
        let chev_rect = egui::Rect::from_center_size(
            egui::pos2(strip_rect.right() - 12.0, strip_rect.center().y),
            Vec2::splat(11.0),
        );
        icons::draw(
            ui.painter(),
            chev_rect,
            Icon::ChevronRight,
            if strip_resp.hovered() { ACCENT } else { MUTED },
        );
        if strip_resp.clicked() {
            if self.workspace.manager_open {
                self.close_workspace_manager();
            } else {
                self.open_workspace_manager();
            }
        }
        ui.add_space(8.);

        ui.horizontal(|ui| {
            label(ui, "EXPLORADOR", SECONDARY, 11.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if icons::small_button(
                    ui,
                    Icon::Import,
                    "Importar projeto / Adicionar pasta",
                    24.,
                    ACCENT,
                )
                .clicked()
                {
                    self.folder_dialog();
                }
                let paste_resp = ui.add_enabled_ui(can_paste, |ui| {
                    let tip = if let Some(clip) = &self.explorer.clipboard {
                        format!("Colar '{}' · Ctrl+V", clip.name)
                    } else {
                        "Colar · Ctrl+V (copie um arquivo, pasta ou projeto primeiro)".to_owned()
                    };
                    icons::small_button(
                        ui,
                        Icon::Paste,
                        &tip,
                        24.,
                        if can_paste { TEXT } else { MUTED },
                    )
                });
                if can_paste && paste_resp.inner.clicked() {
                    self.paste_into_explorer_target(None);
                }
                let copy_resp = ui.add_enabled_ui(can_copy, |ui| {
                    let tip = if let Some(sel) = &self.explorer.selected {
                        if sel.kind == ExplorerNodeKind::MissingProject {
                            "Copiar indisponível para projeto ausente".to_owned()
                        } else if sel.disk_path.is_some() {
                            format!("Copiar '{}' · Ctrl+C", sel.name)
                        } else {
                            "Copiar · Ctrl+C (disponível para projetos em disco)".to_owned()
                        }
                    } else {
                        "Copiar · Ctrl+C (selecione um arquivo, pasta ou projeto)".to_owned()
                    };
                    icons::small_button(
                        ui,
                        Icon::Copy,
                        &tip,
                        24.,
                        if can_copy { TEXT } else { MUTED },
                    )
                });
                if can_copy && copy_resp.inner.clicked() {
                    self.copy_explorer_target(None);
                }
            });
        });
        ui.add_space(8.);
        let mut sample_open = None;
        let mut path_open = None;
        let mut relocate_missing: Option<PathBuf> = None;
        let mut clicked_selection: Option<ExplorerSelection> = None;
        let mut right_clicked: Option<(egui::Pos2, ExplorerSelection)> = None;
        let manifest_order = self
            .workspace
            .active
            .as_ref()
            .map(|m| m.projects.as_slice());
        let trees = build_explorer_trees(
            &self.explorer.projects,
            &self.workspace.missing_projects,
            manifest_order,
            self.workspace.should_show_sample_demo(),
        );
        let scroll_out = egui::ScrollArea::vertical()
            .id_salt("explorer-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                if trees.is_empty() {
                    ui.add_space(10.);
                    ui.label(
                        RichText::new("Nenhum projeto neste workspace.")
                            .size(12.5)
                            .color(SECONDARY),
                    );
                    ui.add_space(4.);
                    ui.label(
                        RichText::new(
                            "Use o botão de importar acima ou clique com o botão direito para adicionar pastas.",
                        )
                        .size(11.5)
                        .color(MUTED),
                    );
                }
                for (index, root) in trees.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(8.);
                    }
                    render_explorer_node(
                        ui,
                        root,
                        0,
                        &[],
                        true,
                        &self.editor.documents,
                        self.editor.active,
                        self.explorer.selected.as_ref().map(|s| s.key.as_str()),
                        &mut self.explorer.expanded_nodes,
                        &mut sample_open,
                        &mut path_open,
                        &mut relocate_missing,
                        &mut clicked_selection,
                        &mut right_clicked,
                    );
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
                    self.explorer.focused = true;
                    self.explorer.context_menu = Some(ExplorerContextMenu {
                        pos,
                        target: None,
                        open_submenu: None,
                        submenu_anchor_y: pos.y,
                        just_opened: true,
                    });
                } else if empty_resp.clicked() {
                    self.explorer.focused = true;
                }
            });
        let _ = scroll_out;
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
                just_opened: true,
            });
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
                RichText::new(pending.path.display().to_string())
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
fn render_explorer_node(
    ui: &mut egui::Ui,
    node: &ExplorerNode,
    depth: usize,
    ancestors_have_next: &[bool],
    is_last: bool,
    documents: &[Document],
    active: u64,
    selected_key: Option<&str>,
    expanded_nodes: &mut HashSet<String>,
    sample_open: &mut Option<&'static str>,
    path_open: &mut Option<PathBuf>,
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
    let selected = selected_key.is_some_and(|k| k == node.key)
        || is_explorer_node_selected(node.action.as_ref(), documents, active);

    let row_h = 24.0;
    let row_w = ui.available_width().max(100.0);
    let (row_rect, mut response) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());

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

    let indent_w = 16.0_f32;
    let left_pad = 6.0_f32;
    let guide_stroke = Stroke::new(1.0, Color32::from_rgb(56, 77, 96));
    let cy = row_rect.center().y.floor() + 0.5;

    if depth > 0 {
        for (lvl, &has_next) in ancestors_have_next.iter().enumerate() {
            if has_next {
                let x = (row_rect.left() + left_pad + lvl as f32 * indent_w + 6.0).floor() + 0.5;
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
    let (icon, icon_color, text_color) = explorer_node_icon_and_color(node, selected);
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
                documents,
                active,
                selected_key,
                expanded_nodes,
                sample_open,
                path_open,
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

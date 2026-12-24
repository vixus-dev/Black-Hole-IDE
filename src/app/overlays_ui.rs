use super::BlackHoleApp;
use super::explorer::tree::rgba_to_color32;
use super::state::PendingClose;
use crate::{
    documents::same_normalized_path,
    icons::{self, Icon},
    runtime::ProjectKey,
    theme::{
        ACCENT, BORDER, CANVAS, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, TEXT, WARNING, label,
    },
    workspace::CLUSTER_COLOR_PRESETS,
};
use eframe::egui::{
    self, Align, Color32, FontId, Key, Layout, RichText, Sense, Stroke, TextEdit, Vec2,
};
use std::path::PathBuf;

impl BlackHoleApp {
    pub(super) fn cluster_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.cluster_dialog.open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let win_w = (viewport.width() - 40.0).clamp(640.0, 756.0);
        let win_h = (viewport.height() - 88.0).clamp(420.0, 540.0);
        let body_h = (win_h - 62.0).max(300.0);
        let left_col_w = ((win_w - 42.0) * 0.59).floor();
        let right_col_w = (win_w - 42.0 - left_col_w - 10.0).max(210.0);
        let right_scroll_h = (body_h - 46.0).max(200.0);

        let is_editing = self.workspace.cluster_dialog.editing_cluster_id.is_some();
        let editing_id = self.workspace.cluster_dialog.editing_cluster_id.clone();
        let title = if is_editing {
            "Editar Cluster"
        } else {
            "Novo Cluster"
        };

        // Coleta todos os projetos do workspace ativo (ou sessão atual)
        let mut all_workspace_projects: Vec<(String, PathBuf)> = Vec::new();
        if let Some(manifest) = self.workspace.active.as_ref() {
            for proj in &manifest.projects {
                all_workspace_projects.push((proj.display_name(), proj.path.clone()));
            }
        } else {
            for proj in &self.explorer.projects {
                if proj.is_dir {
                    all_workspace_projects.push((proj.name.clone(), proj.path.clone()));
                }
            }
        }
        let total_workspace_projects = all_workspace_projects.len();

        let active_cluster_ids: std::collections::HashSet<&str> = self
            .workspace
            .active
            .as_ref()
            .map(|m| m.cluster_ids.iter().map(String::as_str).collect())
            .unwrap_or_default();

        // Índice O(1) em memória dos projetos que já pertencem a OUTRO cluster do workspace (Req 3)
        let other_cluster_keys: std::collections::HashSet<String> = self
            .workspace
            .clusters
            .iter()
            .filter(|c| {
                active_cluster_ids.contains(c.id.as_str())
                    && editing_id.as_deref() != Some(c.id.as_str())
            })
            .flat_map(|c| c.project_paths.iter())
            .map(|p| crate::documents::normalized_path_key(p))
            .collect();

        let mut eligible_projects: Vec<(String, PathBuf)> = all_workspace_projects
            .iter()
            .filter(|(_, path)| {
                !other_cluster_keys.contains(&crate::documents::normalized_path_key(path))
            })
            .cloned()
            .collect();
        let mut eligible_keys: std::collections::HashSet<String> = eligible_projects
            .iter()
            .map(|(_, p)| crate::documents::normalized_path_key(p))
            .collect();

        // Mantém projetos já vinculados ao cluster em edição mesmo se fora do manifesto
        for selected in &self.workspace.cluster_dialog.selected_project_paths {
            let sel_key = crate::documents::normalized_path_key(selected);
            if !other_cluster_keys.contains(&sel_key) && eligible_keys.insert(sel_key) {
                let fallback_name = selected
                    .file_name()
                    .unwrap_or(selected.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                eligible_projects.push((fallback_name, selected.clone()));
            }
        }

        // Remove defensivamente qualquer seleção que já pertença a outro cluster
        self.workspace
            .cluster_dialog
            .selected_project_paths
            .retain(|p| !other_cluster_keys.contains(&crate::documents::normalized_path_key(p)));

        let mut open = self.workspace.cluster_dialog.open;
        let mut submit = false;
        let mut cancel = false;

        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .max_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let dialog = &mut self.workspace.cluster_dialog;
                ui.set_max_width(win_w - 20.0);

                ui.horizontal_top(|ui| {
                    // =====================================================
                    // COLUNA ESQUERDA: Nome, Escopo, Paletas, Cores, Preview
                    // =====================================================
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_col_w, body_h),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_width(left_col_w);
                            ui.set_max_width(left_col_w);
                            let left_inner_w = left_col_w - 8.0;

                            egui::ScrollArea::vertical()
                                .id_salt("cluster-dialog-left-scroll")
                                .max_height(body_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_width(left_inner_w);
                                    ui.set_max_width(left_inner_w);

                                    label(ui, "IDENTIFICAÇÃO", MUTED, 11.0);
                                    ui.add_space(3.0);
                                    let name_resp = ui.add(
                                        TextEdit::singleline(&mut dialog.name_input)
                                            .hint_text("Ex.: Exercicios Faculdade, Aulas Faculdade")
                                            .desired_width(left_inner_w - 4.0),
                                    );
                                    if name_resp.changed() {
                                        dialog.error = None;
                                    }
                                    if name_resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter))
                                    {
                                        submit = true;
                                    }

                                    ui.add_space(8.0);
                                    label(ui, "ESCOPO DO CLUSTER", MUTED, 11.0);
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let toggle_w = (left_inner_w - 10.0) * 0.5;
                                        let global_selected = !dialog.is_local;
                                        let global_btn = egui::Button::new(
                                            RichText::new("Global")
                                                .size(12.5)
                                                .strong()
                                                .color(if global_selected {
                                                    TEXT
                                                } else {
                                                    SECONDARY
                                                }),
                                        )
                                        .fill(if global_selected {
                                            Color32::from_rgb(26, 62, 76)
                                        } else {
                                            RAISED
                                        })
                                        .stroke(Stroke::new(
                                            if global_selected { 1.4 } else { 1.0 },
                                            if global_selected { ACCENT } else { BORDER },
                                        ))
                                        .corner_radius(6.0)
                                        .min_size(Vec2::new(toggle_w, 26.0));
                                        if ui
                                            .add(global_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            dialog.is_local = false;
                                        }

                                        let local_selected = dialog.is_local;
                                        let local_btn = egui::Button::new(
                                            RichText::new("Local")
                                                .size(12.5)
                                                .strong()
                                                .color(if local_selected {
                                                    TEXT
                                                } else {
                                                    SECONDARY
                                                }),
                                        )
                                        .fill(if local_selected {
                                            Color32::from_rgb(44, 52, 68)
                                        } else {
                                            RAISED
                                        })
                                        .stroke(Stroke::new(
                                            if local_selected { 1.4 } else { 1.0 },
                                            if local_selected { WARNING } else { BORDER },
                                        ))
                                        .corner_radius(6.0)
                                        .min_size(Vec2::new(toggle_w, 26.0));
                                        if ui
                                            .add(local_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            dialog.is_local = true;
                                        }
                                    });
                                    ui.add_space(2.0);
                                    let scope_hint = if dialog.is_local {
                                        "Local: existe apenas neste workspace e não pode ser importado ou exportado."
                                    } else {
                                        "Global: disponível para importação em outros workspaces e exportável."
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(scope_hint)
                                                .size(10.8)
                                                .color(if dialog.is_local {
                                                    WARNING
                                                } else {
                                                    MUTED
                                                }),
                                        )
                                        .wrap(),
                                    );

                                    ui.add_space(8.0);
                                    label(ui, "PALETAS PRONTAS", MUTED, 11.0);
                                    ui.add_space(4.0);
                                    let chip_gap_x = 6.0;
                                    let chip_w = (left_inner_w - chip_gap_x - 4.0) * 0.5;
                                    let chip_h = 25.0;
                                    for row in CLUSTER_COLOR_PRESETS.chunks(2) {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = chip_gap_x;
                                            for preset in row {
                                                let is_selected =
                                                    dialog.preset_id.as_deref() == Some(preset.id);
                                                let p_bg = rgba_to_color32(preset.bg_color);
                                                let p_accent = rgba_to_color32(preset.accent_color);
                                                let (chip_rect, chip_resp) = ui.allocate_exact_size(
                                                    Vec2::new(chip_w, chip_h),
                                                    Sense::click(),
                                                );
                                                let chip_resp = chip_resp
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                                let stroke = if is_selected {
                                                    Stroke::new(1.8, p_accent)
                                                } else if chip_resp.hovered() {
                                                    Stroke::new(1.2, p_accent.gamma_multiply(0.85))
                                                } else {
                                                    Stroke::new(1.0, p_accent.gamma_multiply(0.45))
                                                };
                                                ui.painter().rect(
                                                    chip_rect,
                                                    6.0,
                                                    p_bg,
                                                    stroke,
                                                    egui::StrokeKind::Inside,
                                                );
                                                let icon_rect = egui::Rect::from_center_size(
                                                    egui::pos2(
                                                        chip_rect.left() + 14.0,
                                                        chip_rect.center().y,
                                                    ),
                                                    Vec2::splat(13.5),
                                                );
                                                icons::draw(
                                                    ui.painter(),
                                                    icon_rect,
                                                    Icon::Cluster,
                                                    p_accent,
                                                );
                                                let label_color =
                                                    if is_selected || chip_resp.hovered() {
                                                        TEXT
                                                    } else {
                                                        Color32::from_rgb(206, 217, 228)
                                                    };
                                                let text_galley = ui.fonts_mut(|f| {
                                                    f.layout_no_wrap(
                                                        preset.name.to_owned(),
                                                        FontId::proportional(11.6),
                                                        label_color,
                                                    )
                                                });
                                                ui.painter().galley(
                                                    egui::pos2(
                                                        icon_rect.right() + 7.0,
                                                        chip_rect.center().y
                                                            - text_galley.size().y * 0.5,
                                                    ),
                                                    text_galley,
                                                    label_color,
                                                );
                                                if chip_resp.clicked() {
                                                    dialog.apply_preset(preset);
                                                }
                                            }
                                        });
                                        ui.add_space(3.0);
                                    }

                                    // Req 2: CORES PERSONALIZADAS -> Descrição -> Botões de cor
                                    ui.add_space(5.0);
                                    label(ui, "CORES PERSONALIZADAS", MUTED, 11.0);
                                    ui.add_space(2.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "A cor de destaque define a borda do cluster expandido, o ícone do cluster e o cubo dos projetos internos.",
                                            )
                                            .size(10.8)
                                            .color(SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(5.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Cor de fundo:")
                                                .size(12.0)
                                                .color(SECONDARY),
                                        );
                                        let mut bg_c = rgba_to_color32(dialog.bg_color);
                                        if egui::color_picker::color_edit_button_srgba(
                                            ui,
                                            &mut bg_c,
                                            egui::color_picker::Alpha::OnlyBlend,
                                        )
                                        .changed()
                                        {
                                            dialog.bg_color = bg_c.to_srgba_unmultiplied();
                                            dialog.preset_id = None;
                                        }

                                        ui.add_space(14.0);
                                        ui.label(
                                            RichText::new("Cor de destaque:")
                                                .size(12.0)
                                                .color(SECONDARY),
                                        );
                                        let mut accent_c = rgba_to_color32(dialog.accent_color);
                                        if egui::color_picker::color_edit_button_srgba(
                                            ui,
                                            &mut accent_c,
                                            egui::color_picker::Alpha::Opaque,
                                        )
                                        .changed()
                                        {
                                            let mut rgba = accent_c.to_srgba_unmultiplied();
                                            rgba[3] = 255;
                                            dialog.accent_color = rgba;
                                            dialog.preset_id = None;
                                        }
                                    });

                                    // Req 6: PRÉ-VISUALIZAÇÃO exibindo os projetos realmente marcados
                                    ui.add_space(8.0);
                                    label(ui, "PRÉ-VISUALIZAÇÃO", MUTED, 11.0);
                                    ui.add_space(3.0);
                                    let preview_bg = rgba_to_color32(dialog.bg_color);
                                    let preview_accent = rgba_to_color32(dialog.accent_color);
                                    let preview_name = if dialog.name_input.trim().is_empty() {
                                        "Meu Cluster".to_owned()
                                    } else {
                                        dialog.name_input.trim().to_owned()
                                    };
                                    let marked_project_names: Vec<String> = dialog
                                        .selected_project_paths
                                        .iter()
                                        .map(|path| {
                                            eligible_projects
                                                .iter()
                                                .find(|(_, p)| same_normalized_path(p, path))
                                                .map(|(name, _)| name.clone())
                                                .unwrap_or_else(|| {
                                                    path.file_name()
                                                        .unwrap_or(path.as_os_str())
                                                        .to_string_lossy()
                                                        .into_owned()
                                                })
                                        })
                                        .collect();

                                    egui::Frame::new()
                                        .fill(preview_bg)
                                        .stroke(Stroke::new(1.25, preview_accent))
                                        .corner_radius(8.0)
                                        .inner_margin(egui::Margin::symmetric(10, 6))
                                        .show(ui, |ui| {
                                            let frame_inner_w = (left_inner_w - 24.0).max(160.0);
                                            ui.set_width(frame_inner_w);
                                            ui.set_max_width(frame_inner_w);

                                            // Cabeçalho da pré-visualização
                                            let header_w = ui.available_width().max(80.0);
                                            let (h_rect, _) = ui.allocate_exact_size(
                                                Vec2::new(header_w, 20.0),
                                                Sense::hover(),
                                            );
                                            let h_icon = egui::Rect::from_center_size(
                                                egui::pos2(h_rect.left() + 8.0, h_rect.center().y),
                                                Vec2::splat(15.0),
                                            );
                                            icons::draw(
                                                ui.painter(),
                                                h_icon,
                                                Icon::Cluster,
                                                preview_accent,
                                            );

                                            let scope_tag =
                                                if dialog.is_local { "Local" } else { "Global" };
                                            let tag_galley = ui.fonts_mut(|f| {
                                                f.layout_no_wrap(
                                                    scope_tag.to_owned(),
                                                    FontId::proportional(10.0),
                                                    preview_accent,
                                                )
                                            });
                                            let tag_w = tag_galley.size().x + 10.0;
                                            let tag_rect = egui::Rect::from_center_size(
                                                egui::pos2(
                                                    h_rect.right() - tag_w * 0.5,
                                                    h_rect.center().y,
                                                ),
                                                Vec2::new(tag_w, 16.0),
                                            );
                                            ui.painter().rect_filled(
                                                tag_rect,
                                                8.0,
                                                preview_accent.gamma_multiply(0.18),
                                            );
                                            ui.painter().galley(
                                                egui::pos2(
                                                    tag_rect.center().x
                                                        - tag_galley.size().x * 0.5,
                                                    tag_rect.center().y
                                                        - tag_galley.size().y * 0.5,
                                                ),
                                                tag_galley,
                                                preview_accent,
                                            );

                                            let name_x = h_icon.right() + 7.0;
                                            let max_name_w =
                                                (tag_rect.left() - name_x - 8.0).max(20.0);
                                            let mut name_job =
                                                egui::text::LayoutJob::single_section(
                                                    preview_name,
                                                    egui::TextFormat {
                                                        font_id: FontId::proportional(13.0),
                                                        color: TEXT,
                                                        ..Default::default()
                                                    },
                                                );
                                            name_job.wrap = egui::text::TextWrapping {
                                                max_width: max_name_w,
                                                max_rows: 1,
                                                break_anywhere: true,
                                                overflow_character: Some('…'),
                                            };
                                            let name_galley =
                                                ui.fonts_mut(|f| f.layout_job(name_job));
                                            ui.painter().galley(
                                                egui::pos2(
                                                    name_x,
                                                    h_rect.center().y
                                                        - name_galley.size().y * 0.5,
                                                ),
                                                name_galley,
                                                TEXT,
                                            );

                                            let (div_rect, _) = ui.allocate_exact_size(
                                                Vec2::new(header_w, 6.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().hline(
                                                div_rect.left()..=div_rect.right(),
                                                div_rect.center().y,
                                                Stroke::new(
                                                    1.0,
                                                    preview_accent.gamma_multiply(0.32),
                                                ),
                                            );

                                            if marked_project_names.is_empty() {
                                                ui.label(
                                                    RichText::new("Nenhum projeto selecionado")
                                                        .size(11.5)
                                                        .color(SECONDARY),
                                                );
                                            } else {
                                                egui::ScrollArea::vertical()
                                                    .id_salt("cluster-preview-marked-projects")
                                                    .max_height(60.0)
                                                    .auto_shrink([false, true])
                                                    .show(ui, |ui| {
                                                        for proj_name in &marked_project_names {
                                                            let row_w =
                                                                ui.available_width().max(60.0);
                                                            let (p_rect, _) = ui
                                                                .allocate_exact_size(
                                                                    Vec2::new(row_w, 19.0),
                                                                    Sense::hover(),
                                                                );
                                                            let p_icon =
                                                                egui::Rect::from_center_size(
                                                                    egui::pos2(
                                                                        p_rect.left() + 14.0,
                                                                        p_rect.center().y,
                                                                    ),
                                                                    Vec2::splat(13.5),
                                                                );
                                                            icons::draw(
                                                                ui.painter(),
                                                                p_icon,
                                                                Icon::Project,
                                                                preview_accent,
                                                            );
                                                            let p_text_x = p_icon.right() + 7.0;
                                                            let p_max_w =
                                                                (p_rect.right() - p_text_x - 4.0)
                                                                    .max(20.0);
                                                            let mut p_job =
                                                                egui::text::LayoutJob::single_section(
                                                                    proj_name.clone(),
                                                                    egui::TextFormat {
                                                                        font_id:
                                                                            FontId::proportional(
                                                                                12.0,
                                                                            ),
                                                                        color: TEXT,
                                                                        ..Default::default()
                                                                    },
                                                                );
                                                            p_job.wrap = egui::text::TextWrapping {
                                                                max_width: p_max_w,
                                                                max_rows: 1,
                                                                break_anywhere: true,
                                                                overflow_character: Some('…'),
                                                            };
                                                            let p_galley = ui
                                                                .fonts_mut(|f| f.layout_job(p_job));
                                                            ui.painter().galley(
                                                                egui::pos2(
                                                                    p_text_x,
                                                                    p_rect.center().y
                                                                        - p_galley.size().y * 0.5,
                                                                ),
                                                                p_galley,
                                                                TEXT,
                                                            );
                                                        }
                                                    });
                                            }
                                        });
                                });
                        },
                    );

                    // Divisor vertical entre as duas colunas
                    let (vsep_rect, _) =
                        ui.allocate_exact_size(Vec2::new(10.0, body_h), Sense::hover());
                    ui.painter().vline(
                        vsep_rect.center().x,
                        vsep_rect.top()..=vsep_rect.bottom(),
                        Stroke::new(1.0, BORDER),
                    );

                    // =====================================================
                    // COLUNA DIREITA: PROJETOS NESTE CLUSTER (Req 3 & Req 5)
                    // =====================================================
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_col_w, body_h),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_width(right_col_w);
                            ui.set_max_width(right_col_w);

                            let preview_accent = rgba_to_color32(dialog.accent_color);
                            ui.horizontal(|ui| {
                                label(ui, "PROJETOS NESTE CLUSTER", MUTED, 11.0);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let count = dialog.selected_project_paths.len();
                                    label(
                                        ui,
                                        format!("{count} marcado(s)"),
                                        if count > 0 { preview_accent } else { MUTED },
                                        10.5,
                                    );
                                });
                            });
                            ui.add_space(6.0);

                            egui::Frame::new()
                                .fill(Color32::from_rgb(17, 26, 36))
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(8.0)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    let inner_w = right_col_w - 18.0;
                                    ui.set_width(inner_w);
                                    ui.set_max_width(inner_w);
                                    ui.set_min_height(right_scroll_h);
                                    ui.set_max_height(right_scroll_h);

                                    if total_workspace_projects == 0 {
                                        ui.add_space(8.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(
                                                    "Nenhum projeto no workspace ainda. Você pode criar o cluster vazio e mover projetos depois pelo menu de contexto.",
                                                )
                                                .size(12.0)
                                                .color(SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                    } else if eligible_projects.is_empty() {
                                        ui.add_space(8.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(
                                                    "Todos os projetos deste workspace já estão em outros clusters.",
                                                )
                                                .size(12.0)
                                                .color(SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                        ui.add_space(6.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(
                                                    "Remova um projeto do cluster atual para torná-lo disponível aqui.",
                                                )
                                                .size(11.0)
                                                .color(MUTED),
                                            )
                                            .wrap(),
                                        );
                                    } else {
                                        egui::ScrollArea::vertical()
                                            .id_salt("cluster-dialog-projects")
                                            .max_height(right_scroll_h - 4.0)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.set_max_width(inner_w - 6.0);
                                                ui.spacing_mut().item_spacing.y = 4.0;
                                                for (proj_name, proj_path) in &eligible_projects {
                                                    let checked =
                                                        dialog.is_project_selected(proj_path);
                                                    let row_w = (inner_w - 10.0).max(120.0);
                                                    let (row_rect, row_resp) =
                                                        ui.allocate_exact_size(
                                                            Vec2::new(row_w, 38.0),
                                                            Sense::click(),
                                                        );
                                                    let row_resp = row_resp
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .on_hover_text(
                                                            crate::documents::clean_display_path(
                                                                proj_path,
                                                            ),
                                                        );
                                                    let row_fill = if checked {
                                                        preview_accent.gamma_multiply(0.14)
                                                    } else if row_resp.hovered() {
                                                        RAISED.gamma_multiply(0.75)
                                                    } else {
                                                        Color32::from_rgb(21, 32, 44)
                                                    };
                                                    let row_stroke = if checked {
                                                        Stroke::new(
                                                            1.0,
                                                            preview_accent.gamma_multiply(0.6),
                                                        )
                                                    } else {
                                                        Stroke::new(1.0, BORDER.gamma_multiply(0.6))
                                                    };
                                                    ui.painter().rect(
                                                        row_rect,
                                                        6.0,
                                                        row_fill,
                                                        row_stroke,
                                                        egui::StrokeKind::Inside,
                                                    );

                                                    // Checkbox customizada compacta
                                                    let cb_rect = egui::Rect::from_center_size(
                                                        egui::pos2(
                                                            row_rect.left() + 14.0,
                                                            row_rect.center().y,
                                                        ),
                                                        Vec2::splat(14.0),
                                                    );
                                                    ui.painter().rect(
                                                        cb_rect,
                                                        3.0,
                                                        if checked {
                                                            preview_accent
                                                        } else {
                                                            Color32::from_rgb(16, 24, 34)
                                                        },
                                                        Stroke::new(
                                                            1.0,
                                                            if checked {
                                                                preview_accent
                                                            } else {
                                                                SECONDARY
                                                            },
                                                        ),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    if checked {
                                                        icons::draw(
                                                            ui.painter(),
                                                            cb_rect.shrink(2.0),
                                                            Icon::Check,
                                                            CANVAS,
                                                        );
                                                    }

                                                    // Ícone do projeto
                                                    let icon_rect = egui::Rect::from_center_size(
                                                        egui::pos2(
                                                            cb_rect.right() + 13.0,
                                                            row_rect.center().y,
                                                        ),
                                                        Vec2::splat(14.0),
                                                    );
                                                    icons::draw(
                                                        ui.painter(),
                                                        icon_rect,
                                                        Icon::Project,
                                                        if checked {
                                                            preview_accent
                                                        } else {
                                                            SECONDARY
                                                        },
                                                    );

                                                    // Nome + caminho truncados sem expandir largura
                                                    let text_x = icon_rect.right() + 7.0;
                                                    let text_max_w =
                                                        (row_rect.right() - text_x - 8.0).max(20.0);
                                                    let mut name_job =
                                                        egui::text::LayoutJob::single_section(
                                                            proj_name.clone(),
                                                            egui::TextFormat {
                                                                font_id: FontId::proportional(12.5),
                                                                color: TEXT,
                                                                ..Default::default()
                                                            },
                                                        );
                                                    name_job.wrap = egui::text::TextWrapping {
                                                        max_width: text_max_w,
                                                        max_rows: 1,
                                                        break_anywhere: true,
                                                        overflow_character: Some('…'),
                                                    };
                                                    let name_galley =
                                                        ui.fonts_mut(|f| f.layout_job(name_job));
                                                    ui.painter().galley(
                                                        egui::pos2(text_x, row_rect.top() + 5.0),
                                                        name_galley,
                                                        TEXT,
                                                    );

                                                    let mut path_job =
                                                        egui::text::LayoutJob::single_section(
                                                            crate::documents::clean_display_path(
                                                                proj_path,
                                                            ),
                                                            egui::TextFormat {
                                                                font_id: FontId::proportional(10.0),
                                                                color: MUTED,
                                                                ..Default::default()
                                                            },
                                                        );
                                                    path_job.wrap = egui::text::TextWrapping {
                                                        max_width: text_max_w,
                                                        max_rows: 1,
                                                        break_anywhere: true,
                                                        overflow_character: Some('…'),
                                                    };
                                                    let path_galley =
                                                        ui.fonts_mut(|f| f.layout_job(path_job));
                                                    ui.painter().galley(
                                                        egui::pos2(text_x, row_rect.top() + 21.0),
                                                        path_galley,
                                                        MUTED,
                                                    );

                                                    if row_resp.clicked() {
                                                        dialog.toggle_project(proj_path);
                                                    }
                                                }
                                            });
                                    }
                                });
                        },
                    );
                });

                if let Some(error) = &dialog.error {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(error).size(12.0).color(ERROR)).wrap());
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let cancel_btn = egui::Button::new(RichText::new("Cancelar").color(SECONDARY))
                        .fill(RAISED)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(6.0)
                        .min_size(Vec2::new(96.0, 28.0));
                    if ui
                        .add(cancel_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        cancel = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let save_text = if is_editing {
                            "Salvar alterações"
                        } else {
                            "Criar cluster"
                        };
                        let save_btn =
                            egui::Button::new(RichText::new(save_text).strong().color(CANVAS))
                                .fill(ACCENT)
                                .stroke(Stroke::new(1.0, ACCENT))
                                .corner_radius(6.0)
                                .min_size(Vec2::new(132.0, 28.0));
                        if ui
                            .add(save_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            });

        if cancel || !open {
            self.workspace.cluster_dialog.open = false;
            self.workspace.cluster_dialog.error = None;
        } else if submit {
            self.save_cluster_dialog();
        }
    }

    pub(super) fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.settings_open {
            return;
        }
        let mut open = self.ui.settings_open;
        let mut settings_dirty = false;
        egui::Window::new("Seu espaço, seu ritmo")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                label(ui, "APARÊNCIA", MUTED, 11.);
                ui.add_space(8.);
                label(ui, "Obsidian / Glacier", TEXT, 15.);
                ui.label(
                    RichText::new("Vidro frio, relevo sutil e leitura sem distrações.")
                        .color(SECONDARY)
                        .size(12.),
                );
                ui.add_space(14.);
                ui.horizontal(|ui| {
                    ui.label("Tamanho do código");
                    let slider_resp = ui.add(
                        egui::Slider::new(&mut self.ui.font_size, 12.0..=22.0).suffix(" px"),
                    );
                    if slider_resp.drag_stopped() || slider_resp.lost_focus() {
                        settings_dirty = true;
                    }
                });
                ui.add_space(8.);
                if ui
                    .checkbox(&mut self.ui.explorer_open, "Mostrar explorador")
                    .changed()
                {
                    settings_dirty = true;
                }
                if ui
                    .checkbox(&mut self.ui.console_open, "Mostrar painel de console")
                    .changed()
                {
                    self.editor.layout.ensure_console(self.ui.console_open);
                    settings_dirty = true;
                }
                ui.add_space(12.);
                ui.separator();
                ui.add_space(10.);
                label(ui, "BUSCA (CTRL+P)", MUTED, 11.);
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    ui.label("Escopo padrão:");
                    for mode in super::palette::SearchScopeMode::ALL {
                        let selected = self.ui.search_scope_mode == mode;
                        let btn = egui::Button::new(
                            RichText::new(mode.label())
                                .size(12.0)
                                .strong()
                                .color(if selected { ACCENT } else { SECONDARY }),
                        )
                        .fill(if selected {
                            Color32::from_rgb(31, 61, 76)
                        } else {
                            RAISED
                        })
                        .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
                        .corner_radius(5.0);
                        if ui
                            .add(btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.ui.search_scope_mode = mode;
                        }
                    }
                });
                ui.label(
                    RichText::new(
                        "Você também pode alternar entre Projeto, Cluster e Global diretamente no pesquisador (clique no canto inferior esquerdo ou use Ctrl+ / Ctrl-).",
                    )
                    .size(12.)
                    .color(SECONDARY),
                );
                ui.add_space(15.);
                ui.separator();
                ui.add_space(12.);
                label(ui, "EXECUÇÃO JAVA (JDK 21)", MUTED, 11.);
                ui.add_space(6.);
                if ui
                    .checkbox(
                        &mut self.ui.auto_save_run,
                        "Salvar arquivos do projeto antes de executar",
                    )
                    .changed()
                {
                    settings_dirty = true;
                }
                ui.label(
                    RichText::new(
                        "Quando desligado (padrão), a IDE pergunta se você deseja salvar ou executar a última compilação válida.",
                    )
                    .size(12.)
                    .color(SECONDARY),
                );
                ui.add_space(10.);
                label(ui, "Caminho do JDK 21 (JAVA_HOME)", TEXT, 13.);
                match self.exec.runtime.jdk_status() {
                    Ok(info) => {
                        let mode = if self.exec.runtime.custom_jdk_home().is_some() {
                            "customizado"
                        } else {
                            "automático"
                        };
                        ui.label(
                            RichText::new(format!(
                                "● Detectado ({mode}): JDK {} — {}",
                                info.version,
                                info.home.display()
                            ))
                            .size(11.5)
                            .color(SUCCESS),
                        );
                    }
                    Err(error) => {
                        ui.label(RichText::new(format!("● {error}")).size(11.5).color(WARNING));
                    }
                }
                ui.add_space(4.);
                ui.add(
                    TextEdit::singleline(&mut self.exec.jdk_path_input)
                        .hint_text(
                            "Detecção automática (C:\\Program Files\\Java\\jdk-21.0.10 / JAVA_HOME)",
                        )
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    if ui.button("Aplicar caminho").clicked() {
                        let trimmed = self.exec.jdk_path_input.trim().to_owned();
                        if trimmed.is_empty() {
                            self.apply_jdk_path(None);
                        } else {
                            self.apply_jdk_path(Some(PathBuf::from(trimmed)));
                        }
                    }
                    if ui.button("Selecionar pasta…").clicked()
                        && let Some(folder) = rfd::FileDialog::new()
                            .set_title("Selecionar pasta raiz do JDK 21")
                            .pick_folder()
                    {
                        self.exec.jdk_path_input = folder.display().to_string();
                        self.apply_jdk_path(Some(folder));
                    }
                    if ui.button("Automático").clicked() {
                        self.exec.jdk_path_input.clear();
                        self.apply_jdk_path(None);
                    }
                });
                ui.add_space(6.);
                label(
                    ui,
                    "Artefatos .class e o diretório oculto .black-hole permanecem isolados fora do Explorador e do Ctrl+P.",
                    SECONDARY,
                    11.,
                );
                ui.add_space(12.);
                ui.separator();
                ui.add_space(8.);
                label(
                    ui,
                    "F5 executar  ·  Ctrl+O abrir  ·  Ctrl+S salvar  ·  Ctrl+P buscar",
                    SECONDARY,
                    12.,
                );
                label(
                    ui,
                    "Ctrl+B explorador  ·  Ctrl+J console  ·  Ctrl+W fechar aba  ·  Ctrl+\\ dividir",
                    SECONDARY,
                    12.,
                );
            });
        if settings_dirty || !open {
            self.persist_active_workspace();
        }
        self.ui.settings_open = open;
    }

    pub(super) fn pre_run_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(plan) = self.exec.pre_run_modal.clone() else {
            return;
        };
        let mut action = 0;
        egui::Modal::new(egui::Id::unique("pre-run-inv04-modal")).show(ctx, |ui| {
            ui.set_width(470.);
            ui.heading("Alterações não salvas no projeto");
            ui.add_space(8.);
            ui.label(
                RichText::new(plan.dirty_doc_names.join(", "))
                    .color(ACCENT)
                    .strong(),
            );
            ui.add_space(6.);
            ui.label(
                "Existem alterações não salvas antes da execução. Escolha como deseja prosseguir:",
            );
            ui.add_space(16.);
            ui.horizontal_wrapped(|ui| {
                let save_label = if plan.project_key == ProjectKey::InMemorySample {
                    "Salvar no exemplo e executar"
                } else {
                    "Salvar e executar"
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(save_label).strong().color(CANVAS))
                            .fill(ACCENT),
                    )
                    .clicked()
                {
                    action = 1;
                }
                if let Some(snapshot) = &plan.last_valid_snapshot {
                    let snap_label = format!(
                        "Executar última compilação válida (Build #{})",
                        snapshot.build_number
                    );
                    if ui
                        .add(
                            egui::Button::new(RichText::new(snap_label).color(TEXT))
                                .fill(RAISED)
                                .stroke(Stroke::new(1., BORDER)),
                        )
                        .clicked()
                    {
                        action = 2;
                    }
                }
                if ui.button("Cancelar").clicked() {
                    action = 3;
                }
            });
            ui.add_space(10.);
            label(
                ui,
                "Dica: você pode ativar 'Salvar arquivos do projeto antes de executar' em Configurações (Ctrl+,).",
                SECONDARY,
                11.,
            );
        });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            action = 3;
        }
        match action {
            1 => {
                self.exec.pre_run_modal = None;
                if self.commit_dirty_documents_for_run(&plan.dirty_doc_ids)
                    && let Some(active_doc) = self.editor.target_document().cloned()
                {
                    let fresh_preflight = self.exec.runtime.prepare_run_preflight(
                        &active_doc,
                        &self.editor.documents,
                        &self.explorer.projects,
                    );
                    self.begin_build_and_run(fresh_preflight);
                }
            }
            2 => {
                self.exec.pre_run_modal = None;
                if let Some(snapshot) = plan.last_valid_snapshot {
                    self.begin_snapshot_run(snapshot);
                }
            }
            3 => {
                self.exec.pre_run_modal = None;
            }
            _ => (),
        }
    }

    pub(super) fn close_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.ui.pending_close else {
            return;
        };
        let ids: Vec<u64> = match pending {
            PendingClose::Tab(id) => vec![id],
            PendingClose::Window => self
                .editor
                .documents
                .iter()
                .filter(|d| d.is_dirty())
                .map(|d| d.id)
                .collect(),
        };
        let names = ids
            .iter()
            .filter_map(|id| {
                self.editor
                    .documents
                    .iter()
                    .find(|d| d.id == *id)
                    .map(|d| d.name.clone())
            })
            .collect::<Vec<_>>()
            .join(", ");
        let mut action = 0;
        egui::Modal::new(egui::Id::unique("unsaved-modal")).show(ctx, |ui| {
            ui.set_width(430.);
            ui.heading("Salvar suas alterações?");
            ui.add_space(8.);
            ui.label(RichText::new(names).color(ACCENT));
            ui.add_space(5.);
            ui.label("Você tem alterações não salvas. Escolha como continuar.");
            ui.add_space(18.);
            ui.horizontal(|ui| {
                if ui.button("Cancelar").clicked() {
                    action = 1;
                }
                if ui.button("Descartar").clicked() {
                    action = 2;
                }
                if ui
                    .add(egui::Button::new(RichText::new("Salvar").color(CANVAS)).fill(ACCENT))
                    .clicked()
                {
                    action = 3;
                }
            });
        });
        match action {
            1 => self.ui.pending_close = None,
            2 => {
                self.ui.pending_close = None;
                match pending {
                    PendingClose::Tab(id) => self.discard_tab(id),
                    PendingClose::Window => {
                        self.ui.allow_close = true;
                        self.persist_active_workspace();
                        self.exec.runtime.shutdown_all();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            3 => {
                let mut saved = true;
                for id in ids {
                    if !self.save_document(id, false) {
                        saved = false;
                        break;
                    }
                }
                if saved {
                    self.ui.pending_close = None;
                    match pending {
                        PendingClose::Tab(id) => {
                            self.editor.close_tab(id);
                            self.persist_active_workspace();
                        }
                        PendingClose::Window => {
                            self.ui.allow_close = true;
                            self.persist_active_workspace();
                            self.exec.runtime.shutdown_all();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
            }
            _ => (),
        }
    }

    pub(super) fn error_modal_ui(&mut self, ctx: &egui::Context) {
        if let Some(message) = self.ui.error.clone() {
            let has_editable_doc = self
                .editor
                .active_index()
                .and_then(|i| self.editor.documents.get(i))
                .is_some_and(|d| d.is_text());
            egui::Modal::new(egui::Id::unique("error-modal")).show(ctx, |ui| {
                ui.set_width(470.);
                ui.heading("Não foi possível concluir");
                ui.add_space(8.);
                ui.label(RichText::new(message).color(ERROR));
                if has_editable_doc {
                    ui.add_space(8.);
                    ui.label("Seu texto continua preservado no editor.");
                }
                ui.add_space(12.);
                if ui.button("Entendi").clicked() {
                    self.ui.error = None;
                }
            });
        }
    }
}

use super::BlackHoleApp;
use super::explorer::tree::{expand_ancestors_for_file, file_icon_for_name};
use super::markdown::{MarkdownViewMode, markdown_toolbar_ui, render_markdown_preview};
use super::samples::sample_text;
#[cfg(test)]
use super::split::LayoutPreset;
use super::split::{
    DropZone, MAX_EDITOR_PANES, SplitAxis, SplitDragPayload, compute_drop_zone, drop_preview_rect,
};
use super::state::{EditorState, PendingClose, TextFingerprint};
use crate::{
    documents::{Document, DocumentKind, format_project_display_path, same_file_path},
    icons::{self, Icon},
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, GLASS_POPUP_FILL, MUTED, RAISED, SECONDARY, SURFACE, TEXT,
        label,
    },
};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Key, Layout, Pos2, Rect, RichText, Sense, Stroke,
    TextEdit, Vec2,
};
use std::path::PathBuf;

impl BlackHoleApp {
    fn ensure_doc_for_path(&mut self, path: &PathBuf) -> Option<u64> {
        if let Some(id) = self
            .editor
            .documents
            .iter()
            .find(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, path)))
            .map(|d| d.id)
        {
            return Some(id);
        }
        match Document::open(self.editor.next_id, path) {
            Ok(document) => {
                let id = document.id;
                self.editor.next_id += 1;
                self.editor.documents.push(document);
                self.ui.notification = Some(("Arquivo aberto".into(), false));
                Some(id)
            }
            Err(error) => {
                self.failure(error);
                None
            }
        }
    }

    fn ensure_doc_for_sample(&mut self, name: &str) -> u64 {
        if let Some(id) = self
            .editor
            .documents
            .iter()
            .find(|d| d.name == name && d.path.is_none())
            .map(|d| d.id)
        {
            return id;
        }
        let text = sample_text(name);
        let id = self.editor.next_id;
        self.editor.next_id += 1;
        self.editor.documents.push(Document::sample(id, name, text));
        id
    }

    pub(super) fn open_path(&mut self, path: PathBuf) -> bool {
        let already_open = self
            .editor
            .documents
            .iter()
            .any(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, &path)));
        let Some(id) = self.ensure_doc_for_path(&path) else {
            return false;
        };
        let expand_target = self
            .editor
            .documents
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| d.path.clone())
            .or_else(|| already_open.then_some(path));
        self.editor.activate(id);
        if let Some(target_path) = expand_target {
            expand_ancestors_for_file(
                &self.explorer.projects,
                &target_path,
                &mut self.explorer.expanded_nodes,
            );
        }
        self.persist_active_workspace();
        true
    }

    pub(super) fn open_cli_path(&mut self, path: PathBuf) {
        if path.is_dir() {
            self.add_project_path(&path);
        } else {
            self.open_path(path);
        }
    }

    pub(super) fn open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Abrir arquivo na Black Hole")
            .pick_file()
        {
            self.open_path(path);
        }
    }

    pub(super) fn folder_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Importar projeto / pasta ao workspace")
            .pick_folder()
        {
            self.add_project_path(&path);
        }
    }

    pub(super) fn save_document(&mut self, id: u64, save_as: bool) -> bool {
        let Some(index) = self.editor.documents.iter().position(|d| d.id == id) else {
            return false;
        };
        if !self.editor.documents[index].is_text() {
            self.ui.notification = Some((
                "Arquivos de mídia ou binários são somente leitura".into(),
                false,
            ));
            return false;
        }
        let result = if save_as || self.editor.documents[index].path.is_none() {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Salvar arquivo como")
                .set_file_name(&self.editor.documents[index].name);
            if let Some(parent) = self.editor.documents[index]
                .path
                .as_ref()
                .and_then(|p| p.parent())
            {
                dialog = dialog.set_directory(parent);
            }
            let Some(path) = dialog.save_file() else {
                return false;
            };
            if self
                .editor
                .documents
                .iter()
                .any(|d| d.id != id && d.path.as_ref().is_some_and(|p| same_file_path(p, &path)))
            {
                self.failure("Este destino já está aberto em outra aba. Salve o documento por essa aba ou escolha um novo nome.".into());
                return false;
            }
            self.editor.documents[index].save_as(path)
        } else {
            self.editor.documents[index].save()
        };
        match result {
            Ok(()) => {
                self.persist_active_workspace();
                self.ui.notification = Some((
                    format!("{} salvo", self.editor.documents[index].name),
                    false,
                ));
                true
            }
            Err(error) => {
                self.failure(error);
                false
            }
        }
    }

    pub(super) fn request_tab_close(&mut self, id: u64) {
        if self
            .editor
            .documents
            .iter()
            .any(|d| d.id == id && d.is_dirty())
        {
            self.ui.pending_close = Some(PendingClose::Tab(id));
        } else {
            self.editor.close_tab(id);
            self.persist_active_workspace();
        }
    }

    pub(super) fn discard_tab(&mut self, id: u64) {
        // A sample is recreated from its source when explicitly reopened.
        self.editor.close_tab(id);
        self.persist_active_workspace();
    }

    pub(super) fn sample(&mut self, name: &str) {
        let id = self.ensure_doc_for_sample(name);
        self.editor.activate(id);
    }

    pub(super) fn request_tab_close_in_pane(&mut self, pane_id: u64, doc_id: u64) {
        if self.editor.layout.doc_open_in_other_pane(doc_id, pane_id) {
            self.editor.close_tab_in_pane(pane_id, doc_id);
            self.persist_active_workspace();
        } else {
            self.request_tab_close(doc_id);
        }
    }

    pub(super) fn request_focused_close(&mut self) {
        if self.editor.active != 0 {
            let pane_id = self.editor.layout.focused_editor;
            self.request_tab_close_in_pane(pane_id, self.editor.active);
        } else if self.editor.layout.editor_pane_count() > 1 {
            let pane_id = self.editor.layout.focused_editor;
            if self.editor.layout.close_editor_pane(pane_id) {
                self.editor.metrics_cache.evict_pane(pane_id);
                self.editor.sync_from_layout();
                self.persist_active_workspace();
            }
        }
    }

    pub(super) fn split_pane_in_direction(&mut self, pane_id: u64, axis: SplitAxis) {
        if self.editor.layout.split_pane(pane_id, axis, true).is_some() {
            self.editor.sync_from_layout();
            self.persist_active_workspace();
        } else {
            self.ui.notification = Some((
                format!(
                    "Limite máximo de {} divisões simultâneas atingido",
                    MAX_EDITOR_PANES
                ),
                true,
            ));
        }
    }

    pub(super) fn split_focused_pane(&mut self, axis: SplitAxis) {
        self.split_pane_in_direction(self.editor.layout.focused_editor, axis);
    }

    #[cfg(test)]
    pub(super) fn apply_split_preset(&mut self, preset: LayoutPreset) {
        let mut doc_ids = self.editor.tabs.clone();
        for doc in &self.editor.documents {
            if !doc_ids.contains(&doc.id) {
                doc_ids.push(doc.id);
            }
        }
        let want_console = self.editor.layout.apply_preset(
            preset,
            &doc_ids,
            self.editor.active,
            self.ui.console_open,
        );
        self.ui.console_open = want_console;
        self.editor.sync_from_layout();
        self.persist_active_workspace();
    }

    pub(super) fn workspace_area_ui(&mut self, ui: &mut egui::Ui) {
        self.editor
            .media
            .poll_and_sync(ui.ctx(), &mut self.editor.documents);
        self.editor.layout.ensure_console(self.ui.console_open);
        self.editor.sync_from_layout();

        let total_rect = ui.available_rect_before_wrap();
        ui.allocate_rect(total_rect, Sense::hover());
        if total_rect.width() <= 2.0 || total_rect.height() <= 2.0 {
            return;
        }

        let (pane_rects, splitter_rects) = self.editor.layout.compute_geometry(total_rect);
        let editor_pane_count = pane_rects.iter().filter(|p| p.is_editor).count();

        let pointer_pressed = ui.ctx().input(|i| i.pointer.any_pressed());
        let pointer_pos = ui.ctx().input(|i| i.pointer.interact_pos());
        if pointer_pressed
            && let Some(pos) = pointer_pos
            && self.editor.layout.drag.is_none()
            && !splitter_rects
                .iter()
                .any(|s| s.rect.expand(2.0).contains(pos))
        {
            for pr in &pane_rects {
                if pr.is_editor && pr.rect.contains(pos) {
                    self.editor.focus_pane(pr.pane_id);
                    break;
                }
            }
        }

        for pr in &pane_rects {
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(pr.rect)
                    .id_salt(("split-pane", pr.pane_id))
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.set_clip_rect(pr.rect);
                    if pr.is_editor {
                        self.editor_pane_ui(ui, pr.pane_id, pr.rect, editor_pane_count);
                    } else {
                        egui::Frame::new()
                            .fill(SURFACE)
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.set_min_size(Vec2::new(
                                    (pr.rect.width() - 16.0).max(0.0),
                                    (pr.rect.height() - 16.0).max(0.0),
                                ));
                                self.console_ui(ui);
                            });
                    }
                },
            );
        }

        let mut ratio_changed = false;
        let mut persist_after_drag = false;
        for sp in &splitter_rects {
            let hit_rect = sp.rect.expand(1.5);
            let resp = ui
                .interact(
                    hit_rect,
                    ui.scope_id().with(("split-divider", sp.split_id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(match sp.axis {
                    SplitAxis::Horizontal => egui::CursorIcon::ResizeHorizontal,
                    SplitAxis::Vertical => egui::CursorIcon::ResizeVertical,
                })
                .on_hover_text("Arrastar para redimensionar · Duplo clique para 50/50");

            ui.painter().rect_filled(sp.rect, 0.0, CANVAS);
            let line_color = if resp.dragged() {
                ACCENT
            } else if resp.hovered() {
                ACCENT.gamma_multiply(0.7)
            } else {
                BORDER
            };
            let stroke_w = if resp.hovered() || resp.dragged() {
                2.0
            } else {
                1.0
            };
            match sp.axis {
                SplitAxis::Horizontal => {
                    let x = sp.rect.center().x;
                    ui.painter()
                        .vline(x, sp.rect.y_range(), Stroke::new(stroke_w, line_color));
                }
                SplitAxis::Vertical => {
                    let y = sp.rect.center().y;
                    ui.painter()
                        .hline(sp.rect.x_range(), y, Stroke::new(stroke_w, line_color));
                }
            }

            if resp.double_clicked() {
                self.editor.layout.set_split_ratio(sp.split_id, 0.5);
                persist_after_drag = true;
            } else if resp.dragged()
                && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
            {
                let new_ratio = match sp.axis {
                    SplitAxis::Horizontal => {
                        let span = sp.parent_rect.width().max(1.0);
                        (pos.x - sp.parent_rect.left()) / span
                    }
                    SplitAxis::Vertical => {
                        let span = sp.parent_rect.height().max(1.0);
                        (pos.y - sp.parent_rect.top()) / span
                    }
                };
                self.editor.layout.set_split_ratio(sp.split_id, new_ratio);
                ratio_changed = true;
            }
            if resp.drag_stopped() {
                persist_after_drag = true;
            }
        }
        if ratio_changed {
            ui.ctx().request_repaint();
        }
        if persist_after_drag {
            self.persist_active_workspace();
        }

        self.handle_split_drag_overlay(ui, &pane_rects);
        self.editor.layout.ensure_console(self.ui.console_open);
        self.editor.sync_from_layout();
    }

    fn handle_split_drag_overlay(
        &mut self,
        ui: &mut egui::Ui,
        pane_rects: &[super::split::PaneRect],
    ) {
        let Some(payload) = self.editor.layout.drag.clone() else {
            return;
        };

        if ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.editor.layout.clear_drag();
            return;
        }

        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let pointer_pos = ui
            .ctx()
            .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()));

        let mut drop_target: Option<(u64, DropZone, Rect, bool)> = None;
        if let Some(pos) = pointer_pos {
            if let Some(target) = pane_rects.iter().find(|pr| pr.rect.contains(pos))
                && let Some(zone) =
                    resolve_drag_drop_zone(&self.editor.layout, &payload, *target, pos)
            {
                let target_preview = compute_drop_preview_rect(*target, zone, pos);
                let is_tab_bar_drop = target.is_editor
                    && zone == DropZone::Center
                    && pos.y <= target.rect.top() + pane_tab_bar_height(target.rect);
                drop_target = Some((target.pane_id, zone, target_preview, is_tab_bar_drop));
            }

            let animated_preview = if let Some((_, _, target_preview, _)) = drop_target {
                let next = match self.editor.layout.preview_rect {
                    Some(prev) => {
                        let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.0, 0.05);
                        let t = (dt * 20.0).clamp(0.18, 1.0);
                        let lerped = Rect::from_min_max(
                            prev.min.lerp(target_preview.min, t),
                            prev.max.lerp(target_preview.max, t),
                        );
                        if (lerped.min - target_preview.min).length() > 0.5
                            || (lerped.max - target_preview.max).length() > 0.5
                        {
                            ui.ctx().request_repaint();
                            lerped
                        } else {
                            target_preview
                        }
                    }
                    None => target_preview,
                };
                self.editor.layout.preview_rect = Some(next);
                Some(next)
            } else {
                self.editor.layout.preview_rect = None;
                None
            };

            let fg = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("split-drag-overlay"),
            ));

            if let (Some(preview), Some((_, _, _, is_tab_bar_drop))) =
                (animated_preview, drop_target)
            {
                let fill = if is_tab_bar_drop {
                    ACCENT.gamma_multiply(0.16)
                } else {
                    ACCENT.gamma_multiply(0.13)
                };
                let stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.28));
                fg.rect(
                    preview.shrink(1.0),
                    2.0,
                    fill,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                if is_tab_bar_drop {
                    fg.hline(
                        preview.x_range(),
                        preview.bottom() - 1.0,
                        Stroke::new(2.0, ACCENT.gamma_multiply(0.85)),
                    );
                }
            }

            let (ghost_icon, ghost_icon_color) = match &payload {
                SplitDragPayload::Pane { .. } => (Icon::Console, ACCENT),
                SplitDragPayload::Tab { label, .. }
                | SplitDragPayload::ExplorerFile { label, .. } => file_icon_for_name(label),
            };
            let ghost_galley = ui.fonts_mut(|f| {
                f.layout_no_wrap(
                    payload.display_label().to_owned(),
                    FontId::proportional(12.5),
                    TEXT,
                )
            });
            let pad_x = 12.0;
            let pad_y = 8.0;
            let icon_w = 16.0;
            let gap = 8.0;
            let ghost_size = Vec2::new(
                pad_x * 2.0 + icon_w + gap + ghost_galley.size().x,
                ghost_galley.size().y.max(icon_w) + pad_y * 2.0,
            );
            let ghost_pos = pos + Vec2::new(12.0, 12.0);
            let ghost_rect = Rect::from_min_size(ghost_pos, ghost_size);
            fg.add(
                egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(135),
                }
                .as_shape(ghost_rect, 8),
            );
            fg.rect(
                ghost_rect,
                8.0,
                GLASS_POPUP_FILL,
                Stroke::new(1.0, BORDER),
                egui::StrokeKind::Inside,
            );
            let ghost_icon_rect = Rect::from_center_size(
                egui::pos2(
                    ghost_rect.left() + pad_x + icon_w * 0.5,
                    ghost_rect.center().y,
                ),
                Vec2::splat(icon_w),
            );
            icons::draw(&fg, ghost_icon_rect, ghost_icon, ghost_icon_color);
            fg.galley(
                egui::pos2(
                    ghost_icon_rect.right() + gap,
                    ghost_rect.center().y - ghost_galley.size().y * 0.5,
                ),
                ghost_galley,
                TEXT,
            );
        }

        let released = ui
            .ctx()
            .input(|i| i.pointer.any_released() || !i.pointer.primary_down());
        if released {
            if let Some((target_pane_id, zone, _, _)) = drop_target {
                let mutated = match payload {
                    SplitDragPayload::Pane { pane_id, .. } => {
                        self.editor.layout.move_pane(pane_id, target_pane_id, zone)
                    }
                    SplitDragPayload::Tab {
                        source_pane_id,
                        doc_id,
                        ..
                    } => {
                        let moved = self.editor.layout.move_tab(
                            source_pane_id,
                            doc_id,
                            target_pane_id,
                            zone,
                        );
                        if !moved && self.editor.layout.editor_pane_count() >= MAX_EDITOR_PANES {
                            self.ui.notification = Some((
                                format!(
                                    "Limite máximo de {} divisões simultâneas atingido",
                                    MAX_EDITOR_PANES
                                ),
                                true,
                            ));
                        }
                        moved
                    }
                    SplitDragPayload::ExplorerFile {
                        path, sample_name, ..
                    } => {
                        let doc_id = if let Some(path) = path {
                            self.ensure_doc_for_path(&path)
                        } else {
                            sample_name.map(|name| self.ensure_doc_for_sample(name))
                        };
                        if let Some(doc_id) = doc_id {
                            if zone == DropZone::Center {
                                self.editor.activate_in_pane(target_pane_id, doc_id);
                                true
                            } else if self
                                .editor
                                .layout
                                .split_pane_with_doc(target_pane_id, zone, doc_id)
                                .is_some()
                            {
                                true
                            } else {
                                if self.editor.layout.editor_pane_count() >= MAX_EDITOR_PANES {
                                    self.ui.notification = Some((
                                        format!(
                                            "Limite máximo de {} divisões simultâneas atingido",
                                            MAX_EDITOR_PANES
                                        ),
                                        true,
                                    ));
                                }
                                false
                            }
                        } else {
                            false
                        }
                    }
                };
                if mutated {
                    self.editor.sync_from_layout();
                    self.persist_active_workspace();
                }
            }
            self.editor.layout.clear_drag();
        }
    }

    fn pane_tabs_ui(
        &mut self,
        ui: &mut egui::Ui,
        pane_id: u64,
        pane_rect: Rect,
        editor_pane_count: usize,
    ) {
        let mut choose: Option<u64> = None;
        let mut close: Option<u64> = None;
        let mut start_drag: Option<SplitDragPayload> = None;

        let is_focused = pane_id == self.editor.layout.focused_editor;
        let compact = pane_rect.width() < 360.0;
        let bar_height = pane_tab_bar_height(pane_rect);
        let bar_rect =
            Rect::from_min_size(ui.cursor().min, Vec2::new(pane_rect.width(), bar_height));

        ui.painter().rect_filled(bar_rect, 0.0, CANVAS);
        let top_border = if editor_pane_count > 1 && is_focused {
            Stroke::new(2.0, ACCENT.gamma_multiply(0.85))
        } else {
            Stroke::new(1.0, BORDER)
        };
        ui.painter()
            .hline(bar_rect.x_range(), bar_rect.top(), top_border);
        ui.painter().hline(
            bar_rect.x_range(),
            bar_rect.bottom() - 1.0,
            Stroke::new(1.0, BORDER),
        );

        let pane_tabs = self
            .editor
            .layout
            .editor_pane(pane_id)
            .map(|p| p.tabs.clone())
            .unwrap_or_default();
        let pane_active = self
            .editor
            .layout
            .editor_pane(pane_id)
            .map(|p| p.active)
            .unwrap_or(0);

        let tabs_w = bar_rect.width().max(24.0);

        ui.allocate_ui_with_layout(
            Vec2::new(bar_rect.width(), bar_height),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // Abas desta divisão
                ui.allocate_ui_with_layout(
                    Vec2::new(tabs_w, bar_height),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt(("tabs-scroll", pane_id))
                            .max_width(tabs_w)
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| {
                                ui.set_min_height(bar_height);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    for &id in &pane_tabs {
                                        let Some(d) =
                                            self.editor.documents.iter().find(|d| d.id == id)
                                        else {
                                            continue;
                                        };
                                        let active = id == pane_active;
                                        let is_dragged_tab = matches!(
                                            &self.editor.layout.drag,
                                            Some(SplitDragPayload::Tab {
                                                source_pane_id,
                                                doc_id,
                                                ..
                                            }) if *source_pane_id == pane_id && *doc_id == id
                                        );
                                        let (tab_icon, tab_icon_color) =
                                            file_icon_for_name(&d.name);
                                        let tab_icon_color = if is_dragged_tab {
                                            tab_icon_color.gamma_multiply(0.4)
                                        } else {
                                            tab_icon_color
                                        };
                                        let name = format!(
                                            "{}{}",
                                            d.name,
                                            if d.is_dirty() { "  •" } else { "" }
                                        );
                                        let font_size = if compact { 12.0 } else { 13.0 };
                                        let font_id = FontId::proportional(font_size);
                                        let galley = ui.fonts_mut(|f| {
                                            f.layout_no_wrap(
                                                name.clone(),
                                                font_id,
                                                if is_dragged_tab {
                                                    SECONDARY.gamma_multiply(0.45)
                                                } else if active {
                                                    TEXT
                                                } else {
                                                    SECONDARY
                                                },
                                            )
                                        });
                                        let pad_x = if compact { 8.0 } else { 12.0 };
                                        let icon_size = 16.0;
                                        let gap = 8.0;
                                        let min_tab_w = if compact { 96.0 } else { 120.0 };
                                        let tab_w = (pad_x
                                            + icon_size
                                            + gap
                                            + galley.size().x
                                            + gap
                                            + 16.0
                                            + pad_x)
                                            .max(min_tab_w);
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::new(tab_w, bar_height),
                                            Sense::click_and_drag(),
                                        );
                                        let resp =
                                            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                        let hovered = resp.hovered();

                                        let tab_rect = Rect::from_min_max(
                                            Pos2::new(rect.left(), rect.top() + 1.0),
                                            Pos2::new(rect.right(), rect.bottom()),
                                        );
                                        let fill = if active {
                                            EDITOR
                                        } else if hovered {
                                            SURFACE
                                        } else {
                                            CANVAS
                                        };
                                        ui.painter().rect_filled(
                                            tab_rect,
                                            CornerRadius {
                                                nw: 4,
                                                ne: 4,
                                                sw: 0,
                                                se: 0,
                                            },
                                            fill,
                                        );

                                        if active {
                                            let accent_color = if is_focused {
                                                ACCENT
                                            } else {
                                                ACCENT.gamma_multiply(0.45)
                                            };
                                            let bar = Rect::from_min_max(
                                                tab_rect.left_top(),
                                                Pos2::new(tab_rect.right(), tab_rect.top() + 2.0),
                                            );
                                            ui.painter().rect_filled(
                                                bar,
                                                CornerRadius {
                                                    nw: 4,
                                                    ne: 4,
                                                    sw: 0,
                                                    se: 0,
                                                },
                                                accent_color,
                                            );
                                        }

                                        ui.painter().vline(
                                            rect.right() - 1.0,
                                            (rect.top() + 4.0)..=(rect.bottom() - 4.0),
                                            Stroke::new(1.0, BORDER),
                                        );

                                        let icon_rect = Rect::from_center_size(
                                            egui::pos2(
                                                rect.left() + pad_x + icon_size * 0.5,
                                                rect.center().y,
                                            ),
                                            Vec2::splat(icon_size),
                                        );
                                        icons::draw(
                                            ui.painter(),
                                            icon_rect,
                                            tab_icon,
                                            tab_icon_color,
                                        );

                                        let text_pos = egui::pos2(
                                            icon_rect.right() + gap,
                                            rect.center().y - galley.size().y * 0.5,
                                        );
                                        let text_color = if is_dragged_tab {
                                            SECONDARY.gamma_multiply(0.45)
                                        } else if active || hovered {
                                            TEXT
                                        } else {
                                            SECONDARY
                                        };
                                        ui.painter().galley(text_pos, galley, text_color);

                                        let close_rect = Rect::from_center_size(
                                            egui::pos2(rect.right() - pad_x - 8.0, rect.center().y),
                                            Vec2::splat(16.0),
                                        );
                                        let close_key = self
                                            .ui
                                            .preferences
                                            .shortcuts
                                            .get(crate::settings::ShortcutAction::CloseTab)
                                            .format_label();
                                        let close_resp = ui
                                            .interact(
                                                close_rect,
                                                ui.scope_id().with((
                                                    "editor-tab-close",
                                                    pane_id,
                                                    id,
                                                )),
                                                Sense::click(),
                                            )
                                            .on_hover_text(format!("Fechar aba · {close_key}"))
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if close_resp.hovered() {
                                            ui.painter().rect_filled(close_rect, 4.0, RAISED);
                                        }
                                        icons::draw(
                                            ui.painter(),
                                            close_rect.shrink(3.0),
                                            Icon::Close,
                                            if active || close_resp.hovered() {
                                                TEXT
                                            } else {
                                                SECONDARY
                                            },
                                        );

                                        if close_resp.clicked() {
                                            close = Some(id);
                                        } else if resp.drag_started()
                                            && !close_resp.is_pointer_button_down_on()
                                        {
                                            start_drag = Some(SplitDragPayload::Tab {
                                                source_pane_id: pane_id,
                                                doc_id: id,
                                                label: d.name.clone(),
                                            });
                                        } else if resp.clicked() {
                                            choose = Some(id);
                                        }
                                    }
                                });
                            });
                    },
                );
            },
        );

        if let Some(drag) = start_drag {
            self.editor.layout.drag = Some(drag);
        }
        if let Some(id) = choose {
            self.editor.activate_in_pane(pane_id, id);
            self.persist_active_workspace();
        }
        if let Some(id) = close {
            self.request_tab_close_in_pane(pane_id, id);
        }
    }

    fn editor_pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        pane_id: u64,
        pane_rect: Rect,
        editor_pane_count: usize,
    ) {
        self.pane_tabs_ui(ui, pane_id, pane_rect, editor_pane_count);

        let pane_active = self
            .editor
            .layout
            .editor_pane(pane_id)
            .map(|p| p.active)
            .unwrap_or(0);
        let index = self
            .editor
            .documents
            .iter()
            .position(|d| d.id == pane_active);

        let Some(index) = index else {
            if editor_pane_count <= 1 && self.editor.documents.is_empty() {
                let open_key = self
                    .ui
                    .preferences
                    .shortcuts
                    .get(crate::settings::ShortcutAction::OpenFile)
                    .format_label();
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        icons::logo(ui, 56.);
                        ui.add_space(16.);
                        ui.label(RichText::new("Nenhum arquivo aberto").size(20.).color(TEXT));
                        ui.add_space(8.);
                        label(
                            ui,
                            format!("Abra um arquivo com {open_key} ou selecione no Explorador"),
                            SECONDARY,
                            14.,
                        );
                    });
                });
            } else {
                let open_choices: Vec<(u64, String)> = self
                    .editor
                    .documents
                    .iter()
                    .take(6)
                    .map(|d| (d.id, d.name.clone()))
                    .collect();
                let mut pick_doc = None;
                let mut close_empty_pane = false;
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        let compact_h = pane_rect.height() < 190.0;
                        if !compact_h {
                            icons::draw_inline(ui, Icon::LayoutGrid, 24.0, MUTED);
                            ui.add_space(8.0);
                        }
                        label(
                            ui,
                            "Divisão vazia",
                            TEXT,
                            if compact_h { 12.0 } else { 14.0 },
                        );
                        if !compact_h {
                            let palette_key = self
                                .ui
                                .preferences
                                .shortcuts
                                .get(crate::settings::ShortcutAction::OpenPalette)
                                .format_label();
                            ui.add_space(4.0);
                            label(
                                ui,
                                format!("Clique no Explorador, {palette_key} ou arraste uma aba"),
                                SECONDARY,
                                12.0,
                            );
                        }
                        if !open_choices.is_empty() && pane_rect.height() >= 135.0 {
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                for (doc_id, name) in &open_choices {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(name).size(12.0).color(ACCENT),
                                            )
                                            .fill(RAISED)
                                            .stroke(Stroke::new(1.0, BORDER))
                                            .corner_radius(4.0)
                                            .min_size(Vec2::new(0.0, 24.0)),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        pick_doc = Some(*doc_id);
                                    }
                                }
                            });
                        }
                        if editor_pane_count > 1 && pane_rect.height() >= 105.0 {
                            ui.add_space(8.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Fechar divisão").size(12.0).color(SECONDARY),
                                    )
                                    .fill(SURFACE)
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .corner_radius(8.0)
                                    .min_size(Vec2::new(0.0, 24.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                close_empty_pane = true;
                            }
                        }
                    });
                });
                if let Some(doc_id) = pick_doc {
                    self.editor.activate_in_pane(pane_id, doc_id);
                    self.persist_active_workspace();
                } else if close_empty_pane && self.editor.layout.close_editor_pane(pane_id) {
                    self.editor.metrics_cache.evict_pane(pane_id);
                    self.editor.sync_from_layout();
                    self.persist_active_workspace();
                }
            }
            return;
        };

        let font_size = self.ui.font_size;
        let doc_id = self.editor.documents[index].id;
        let doc_path = self.editor.documents[index].path.clone();
        let display_path = doc_path
            .as_deref()
            .map(|p| format_project_display_path(p, &self.explorer.projects))
            .unwrap_or_else(|| self.editor.documents[index].name.clone());

        match self.editor.documents[index].kind.clone() {
            DocumentKind::Image {
                format,
                width,
                height,
                file_size,
            } => {
                if let Some(path) = doc_path.as_deref() {
                    self.editor.media.render_image_pane(
                        ui,
                        pane_id,
                        doc_id,
                        path,
                        &display_path,
                        &format,
                        width,
                        height,
                        file_size,
                    );
                    self.editor
                        .media
                        .sync_resolved_doc_metrics(&mut self.editor.documents);
                }
                return;
            }
            DocumentKind::Binary {
                extension,
                file_size,
            } => {
                if let Some(path) = doc_path.as_deref() {
                    self.editor.media.render_binary_pane(
                        ui,
                        path,
                        &display_path,
                        &extension,
                        file_size,
                    );
                }
                return;
            }
            DocumentKind::Text => {}
        }

        let is_markdown = self.editor.documents[index].is_markdown();
        let mut precomputed_fingerprint = None;
        if is_markdown {
            let mut mode = self
                .editor
                .markdown_modes
                .get(&doc_id)
                .copied()
                .unwrap_or(MarkdownViewMode::Preview);
            let fingerprint = TextFingerprint::of(&self.editor.documents[index].text);
            precomputed_fingerprint = Some(fingerprint);
            let (words, lines) = self.editor.markdown_cache.stats(
                doc_id,
                &self.editor.documents[index].text,
                fingerprint,
            );
            markdown_toolbar_ui(ui, &mut mode, words, lines);
            self.editor.markdown_modes.insert(doc_id, mode);

            match mode {
                MarkdownViewMode::Preview => {
                    let EditorState {
                        documents,
                        markdown_cache,
                        media,
                        ..
                    } = &mut self.editor;
                    render_markdown_preview(
                        ui,
                        pane_id,
                        doc_id,
                        &documents[index].text,
                        fingerprint,
                        doc_path.as_deref(),
                        font_size,
                        markdown_cache,
                        media,
                    );
                    return;
                }
                MarkdownViewMode::Split => {
                    let avail = ui.available_rect_before_wrap();
                    let divider_w = 1.0_f32;
                    let half_w = ((avail.width() - divider_w) * 0.5).max(80.0);
                    let left_rect = Rect::from_min_max(
                        avail.min,
                        Pos2::new(avail.left() + half_w, avail.bottom()),
                    );
                    let right_rect = Rect::from_min_max(
                        Pos2::new(avail.left() + half_w + divider_w, avail.top()),
                        avail.max,
                    );
                    ui.allocate_rect(avail, Sense::hover());
                    ui.painter().vline(
                        left_rect.right(),
                        avail.y_range(),
                        Stroke::new(1.0, BORDER),
                    );
                    let after_fingerprint = ui
                        .scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(left_rect)
                                .id_salt(("md-split-src", pane_id, doc_id))
                                .layout(Layout::top_down(Align::Min)),
                            |ui| {
                                ui.set_clip_rect(left_rect);
                                self.render_text_editor_area(
                                    ui,
                                    pane_id,
                                    index,
                                    left_rect,
                                    font_size,
                                    Some(fingerprint),
                                )
                            },
                        )
                        .inner;
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(right_rect)
                            .id_salt(("md-split-preview", pane_id, doc_id))
                            .layout(Layout::top_down(Align::Min)),
                        |ui| {
                            ui.set_clip_rect(right_rect);
                            let EditorState {
                                documents,
                                markdown_cache,
                                media,
                                ..
                            } = &mut self.editor;
                            render_markdown_preview(
                                ui,
                                pane_id,
                                doc_id,
                                &documents[index].text,
                                after_fingerprint,
                                doc_path.as_deref(),
                                font_size,
                                markdown_cache,
                                media,
                            );
                        },
                    );
                    return;
                }
                MarkdownViewMode::Source => {}
            }
        }

        self.render_text_editor_area(
            ui,
            pane_id,
            index,
            pane_rect,
            font_size,
            precomputed_fingerprint,
        );
    }

    fn render_text_editor_area(
        &mut self,
        ui: &mut egui::Ui,
        pane_id: u64,
        index: usize,
        pane_rect: Rect,
        font_size: f32,
        precomputed_fingerprint: Option<TextFingerprint>,
    ) -> TextFingerprint {
        let lang = self.editor.documents[index].language();
        let theme = egui_extras::syntax_highlighting::CodeTheme::dark(font_size);
        let doc_id = self.editor.documents[index].id;
        let fingerprint_before = precomputed_fingerprint
            .unwrap_or_else(|| TextFingerprint::of(&self.editor.documents[index].text));
        let line_count = self.editor.metrics_cache.line_count(
            doc_id,
            &self.editor.documents[index].text,
            fingerprint_before,
        );
        let narrow_pane = pane_rect.width() < 360.0;
        let gutter_w = if narrow_pane { 36.0 } else { 56.0 };
        let gutter_gap = if narrow_pane { 8.0 } else { 12.0 };

        let mut current_line = self
            .editor
            .layout
            .editor_pane(pane_id)
            .map_or(1, |p| p.line.max(1));
        let mut current_col = self
            .editor
            .layout
            .editor_pane(pane_id)
            .map_or(1, |p| p.column.max(1));
        let mut fingerprint_after = fingerprint_before;

        egui::ScrollArea::both()
            .id_salt(("editor-scroll", pane_id, doc_id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let font = FontId::monospace(font_size);
                    let row_height = ui.fonts_mut(|f| f.row_height(&font));
                    let (gutter, _) = ui.allocate_exact_size(
                        Vec2::new(
                            gutter_w,
                            (line_count as f32 * row_height).max(ui.available_height()),
                        ),
                        Sense::hover(),
                    );
                    ui.add_space(gutter_gap);
                    let mut layouter =
                        |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, _wrap_width: f32| {
                            let mut job = egui_extras::syntax_highlighting::highlight(
                                ui.ctx(),
                                ui.style(),
                                &theme,
                                buffer.as_str(),
                                lang,
                            );
                            job.wrap.max_width = f32::INFINITY;
                            for section in &mut job.sections {
                                section.format.font_id = FontId::monospace(font_size);
                                // Base16 Mocha's comment color is too dim on our editor surface.
                                if section.format.color == Color32::from_rgb(126, 112, 90) {
                                    section.format.color = MUTED;
                                }
                            }
                            ui.fonts_mut(|f| f.layout_job(job))
                        };
                    let mut output = TextEdit::multiline(&mut self.editor.documents[index].text)
                        .id(egui::Id::unique(("document", pane_id, doc_id)))
                        .font(font.clone())
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(line_count.max(12))
                        .frame(egui::Frame::NONE)
                        .layouter(&mut layouter)
                        .show(ui);

                    if output.response.changed()
                        || self.editor.documents[index].text.len() != fingerprint_before.len
                    {
                        fingerprint_after = TextFingerprint::of(&self.editor.documents[index].text);
                        self.editor.metrics_cache.line_count(
                            doc_id,
                            &self.editor.documents[index].text,
                            fingerprint_after,
                        );
                    }

                    if output.response.has_focus() || output.response.clicked() {
                        self.editor.layout.focused_editor = pane_id;
                    }

                    let jump_matches_pane = self
                        .editor
                        .pending_jump_pane
                        .is_none_or(|target_pane| target_pane == pane_id);
                    if jump_matches_pane
                        && let Some((target_id, jump_line, jump_col)) = self.editor.pending_jump
                        && target_id == doc_id
                    {
                        let (char_idx, resolved_line, resolved_col) = char_offset_and_line_col(
                            &self.editor.documents[index].text,
                            jump_line,
                            jump_col,
                        );
                        let ccursor = egui::text::CCursor::new(char_idx);
                        output
                            .state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::one(ccursor)));
                        output.state.store(ui.ctx(), output.response.id);
                        output.response.request_focus();
                        let target_y = output
                            .galley
                            .rows
                            .iter()
                            .scan(1usize, |logical_line, row| {
                                let current = *logical_line;
                                if row.ends_with_newline {
                                    *logical_line += 1;
                                }
                                Some((current, row.rect()))
                            })
                            .find(|(line, _)| *line == resolved_line)
                            .map_or(
                                output.galley_pos.y
                                    + (resolved_line.saturating_sub(1) as f32) * row_height,
                                |(_, rect)| output.galley_pos.y + rect.top(),
                            );
                        ui.scroll_to_rect(
                            Rect::from_min_size(
                                egui::pos2(output.galley_pos.x, target_y),
                                Vec2::new(10., row_height),
                            ),
                            Some(Align::Center),
                        );
                        current_line = resolved_line;
                        current_col = resolved_col;
                        self.editor.metrics_cache.record_cursor_pos(
                            pane_id,
                            doc_id,
                            fingerprint_after,
                            char_idx,
                            resolved_line,
                            resolved_col,
                        );
                        self.editor.pending_jump = None;
                        self.editor.pending_jump_pane = None;
                    } else if let Some(range) = output.cursor_range {
                        let char_index: usize = range.primary.index.into();
                        let (line, col) = self.editor.metrics_cache.cursor_line_col(
                            pane_id,
                            doc_id,
                            &self.editor.documents[index].text,
                            fingerprint_after,
                            char_index,
                        );
                        current_line = line;
                        current_col = col;
                    }

                    let gutter_bottom = gutter.bottom().max(output.response.rect.bottom());
                    ui.painter().vline(
                        gutter.right() - 4.,
                        gutter.top()..=gutter_bottom,
                        Stroke::new(1., BORDER),
                    );
                    let clip_y = ui.clip_rect().y_range();
                    let gutter_text_x = gutter.right() - if narrow_pane { 8. } else { 14. };
                    let mut logical_line = 1usize;
                    let mut is_start_of_logical_line = true;
                    #[cfg(test)]
                    let mut painted_rows = 0usize;
                    for row in &output.galley.rows {
                        let row_rect = row.rect();
                        let row_top = output.galley_pos.y + row_rect.top();
                        if row_top > clip_y.max {
                            break;
                        }
                        if is_start_of_logical_line {
                            let row_bottom = output.galley_pos.y + row_rect.bottom();
                            if row_bottom >= clip_y.min {
                                let y = output.galley_pos.y + row_rect.center().y;
                                ui.painter().text(
                                    egui::pos2(gutter_text_x, y),
                                    egui::Align2::RIGHT_CENTER,
                                    logical_line.to_string(),
                                    font.clone(),
                                    if logical_line == current_line {
                                        ACCENT
                                    } else {
                                        MUTED.gamma_multiply(0.8)
                                    },
                                );
                                #[cfg(test)]
                                {
                                    painted_rows += 1;
                                }
                            }
                        }
                        if row.ends_with_newline {
                            logical_line += 1;
                            is_start_of_logical_line = true;
                        } else {
                            is_start_of_logical_line = false;
                        }
                    }
                    #[cfg(test)]
                    self.editor
                        .metrics_cache
                        .set_last_gutter_painted_rows(painted_rows);
                });
            });

        if let Some(pane) = self.editor.layout.editor_pane_mut(pane_id) {
            pane.line = current_line;
            pane.column = current_col;
        }
        if pane_id == self.editor.layout.focused_editor {
            self.editor.line = current_line;
            self.editor.column = current_col;
        }
        fingerprint_after
    }
}

fn char_offset_and_line_col(
    text: &str,
    target_line: usize,
    target_col: usize,
) -> (usize, usize, usize) {
    let target_line = target_line.max(1);
    let target_col = target_col.max(1);
    let mut line = 1usize;
    let mut col = 1usize;
    let mut total_chars = 0usize;
    for (idx, ch) in text.chars().enumerate() {
        total_chars = idx + 1;
        if line == target_line && col >= target_col {
            return (idx, line, col);
        }
        if ch == '\n' {
            if line == target_line {
                return (idx, line, col);
            }
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (total_chars, line, col)
}

pub(super) fn pane_tab_bar_height(pane_rect: Rect) -> f32 {
    if pane_rect.width() < 360.0 {
        32.0
    } else {
        36.0
    }
}

pub(super) fn compute_drop_preview_rect(
    target: super::split::PaneRect,
    zone: DropZone,
    pos: Pos2,
) -> Rect {
    if !target.is_editor {
        return drop_preview_rect(target.rect, zone);
    }
    let tab_bar_bottom =
        (target.rect.top() + pane_tab_bar_height(target.rect)).min(target.rect.bottom());
    let tab_bar_rect = Rect::from_min_max(
        target.rect.min,
        Pos2::new(target.rect.right(), tab_bar_bottom),
    );
    let body_rect = if tab_bar_bottom < target.rect.bottom() {
        Rect::from_min_max(
            Pos2::new(target.rect.left(), tab_bar_bottom),
            target.rect.max,
        )
    } else {
        target.rect
    };
    if zone == DropZone::Center {
        if pos.y <= tab_bar_bottom {
            tab_bar_rect
        } else {
            body_rect
        }
    } else {
        drop_preview_rect(body_rect, zone)
    }
}

pub(super) fn resolve_drag_drop_zone(
    layout: &super::split::SplitLayout,
    payload: &SplitDragPayload,
    target: super::split::PaneRect,
    pos: Pos2,
) -> Option<DropZone> {
    let tab_bar_bottom =
        (target.rect.top() + pane_tab_bar_height(target.rect)).min(target.rect.bottom());
    let in_tab_bar = target.is_editor && pos.y <= tab_bar_bottom;
    let body_rect = if target.is_editor && tab_bar_bottom < target.rect.bottom() {
        Rect::from_min_max(
            Pos2::new(target.rect.left(), tab_bar_bottom),
            target.rect.max,
        )
    } else {
        target.rect
    };

    match payload {
        SplitDragPayload::Pane { pane_id, .. } => {
            if *pane_id == target.pane_id {
                None
            } else {
                Some(compute_drop_zone(target.rect, pos, true))
            }
        }
        SplitDragPayload::Tab { source_pane_id, .. } => {
            let is_self_pane = *source_pane_id == target.pane_id;
            if is_self_pane {
                let source_tab_count = layout
                    .editor_pane(*source_pane_id)
                    .map_or(0, |p| p.tabs.len());
                if source_tab_count <= 1 || in_tab_bar {
                    return None;
                }
                let zone = compute_drop_zone(body_rect, pos, true);
                (zone != DropZone::Center).then_some(zone)
            } else if target.is_editor {
                if in_tab_bar {
                    Some(DropZone::Center)
                } else {
                    Some(compute_drop_zone(body_rect, pos, true))
                }
            } else {
                Some(compute_drop_zone(target.rect, pos, false))
            }
        }
        SplitDragPayload::ExplorerFile { .. } => {
            if target.is_editor {
                if in_tab_bar {
                    Some(DropZone::Center)
                } else {
                    Some(compute_drop_zone(body_rect, pos, true))
                }
            } else {
                Some(compute_drop_zone(target.rect, pos, false))
            }
        }
    }
}

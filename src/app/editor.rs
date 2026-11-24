use super::BlackHoleApp;
use super::explorer::tree::{expand_ancestors_for_file, file_icon_for_name};
use super::samples::sample_text;
use super::state::PendingClose;
use crate::{
    documents::{Document, same_file_path},
    icons::{self, Icon},
    theme::{ACCENT, BORDER, EDITOR, MUTED, RAISED, SECONDARY, TEXT, label},
};
use eframe::egui::{self, Color32, FontId, Sense, Stroke, TextEdit, Vec2};
use std::path::PathBuf;

impl BlackHoleApp {
    pub(super) fn open_path(&mut self, path: PathBuf) -> bool {
        if let Some(id) = self
            .editor
            .documents
            .iter()
            .find(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, &path)))
            .map(|d| d.id)
        {
            self.editor.activate(id);
            expand_ancestors_for_file(
                &self.explorer.projects,
                &path,
                &mut self.explorer.expanded_nodes,
            );
            self.persist_active_workspace();
            return true;
        }
        match Document::open(self.editor.next_id, &path) {
            Ok(document) => {
                let id = document.id;
                let opened_path = document.path.clone();
                self.editor.next_id += 1;
                self.editor.documents.push(document);
                self.editor.activate(id);
                if let Some(opened_path) = opened_path {
                    expand_ancestors_for_file(
                        &self.explorer.projects,
                        &opened_path,
                        &mut self.explorer.expanded_nodes,
                    );
                }
                self.persist_active_workspace();
                self.ui.notification = Some(("Arquivo aberto".into(), false));
                true
            }
            Err(error) => {
                self.failure(error);
                false
            }
        }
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
        if let Some(id) = self
            .editor
            .documents
            .iter()
            .find(|d| d.name == name && d.path.is_none())
            .map(|d| d.id)
        {
            self.editor.activate(id);
            return;
        }
        let text = sample_text(name);
        let id = self.editor.next_id;
        self.editor.next_id += 1;
        self.editor.documents.push(Document::sample(id, name, text));
        self.editor.activate(id);
    }

    pub(super) fn tabs_ui(&mut self, ui: &mut egui::Ui) {
        let mut choose = None;
        let mut close = None;
        let bar_height = 34.0;
        let slant = 10.0;
        let bar_rect =
            egui::Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), bar_height));
        ui.painter()
            .rect_filled(bar_rect, 0.0, Color32::from_rgb(19, 28, 38));
        ui.painter()
            .hline(bar_rect.x_range(), bar_rect.top(), Stroke::new(1., BORDER));
        ui.painter().hline(
            bar_rect.x_range(),
            bar_rect.bottom() - 1.,
            Stroke::new(1., BORDER),
        );

        egui::ScrollArea::horizontal()
            .id_salt("tabs-scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.set_min_height(bar_height);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let tab_count = self.editor.tabs.len();
                    for (idx, &id) in self.editor.tabs.iter().enumerate() {
                        let Some(d) = self.editor.documents.iter().find(|d| d.id == id) else {
                            continue;
                        };
                        let active = id == self.editor.active;
                        let (tab_icon, tab_icon_color) = file_icon_for_name(&d.name);
                        let name = format!("{}{}", d.name, if d.is_dirty() { "  •" } else { "" });
                        let font_id = FontId::proportional(13.);
                        let galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(
                                name.clone(),
                                font_id,
                                if active { TEXT } else { SECONDARY },
                            )
                        });
                        let left_pad = if idx == 0 { 14. } else { 18. };
                        let tab_w =
                            (left_pad + 14. + 8. + galley.size().x + 10. + 16. + 18.).max(116.);
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(tab_w, bar_height), Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = resp.hovered();

                        let left_top_x = if idx == 0 {
                            rect.left()
                        } else {
                            rect.left() + slant * 0.5
                        };
                        let left_bot_x = if idx == 0 {
                            rect.left()
                        } else {
                            rect.left() - slant * 0.5
                        };
                        let right_top_x = rect.right() + slant * 0.5;
                        let right_bot_x = rect.right() - slant * 0.5;

                        let poly = vec![
                            egui::pos2(left_top_x, rect.top() + 1.),
                            egui::pos2(right_top_x, rect.top() + 1.),
                            egui::pos2(right_bot_x, rect.bottom() - 1.),
                            egui::pos2(left_bot_x, rect.bottom() - 1.),
                        ];
                        let fill = if active {
                            EDITOR
                        } else if hovered {
                            Color32::from_rgb(28, 41, 54)
                        } else {
                            Color32::from_rgb(19, 28, 38)
                        };
                        ui.painter()
                            .add(egui::Shape::convex_polygon(poly, fill, Stroke::NONE));

                        if active {
                            ui.painter().line_segment(
                                [
                                    egui::pos2(left_top_x, rect.top() + 1.),
                                    egui::pos2(right_top_x, rect.top() + 1.),
                                ],
                                Stroke::new(2., ACCENT),
                            );
                        }

                        if idx + 1 < tab_count || active || hovered {
                            ui.painter().line_segment(
                                [
                                    egui::pos2(right_top_x, rect.top() + 1.),
                                    egui::pos2(right_bot_x, rect.bottom() - 1.),
                                ],
                                Stroke::new(
                                    1.2,
                                    if active || hovered {
                                        ACCENT.gamma_multiply(0.55)
                                    } else {
                                        BORDER
                                    },
                                ),
                            );
                        }

                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(rect.left() + left_pad + 7., rect.center().y),
                            Vec2::splat(15.),
                        );
                        icons::draw(ui.painter(), icon_rect, tab_icon, tab_icon_color);

                        let text_pos = egui::pos2(
                            icon_rect.right() + 8.,
                            rect.center().y - galley.size().y * 0.5,
                        );
                        let text_color = if active || hovered { TEXT } else { SECONDARY };
                        ui.painter().galley(text_pos, galley, text_color);

                        let close_rect = egui::Rect::from_center_size(
                            egui::pos2(rect.right() - 16., rect.center().y),
                            Vec2::splat(16.),
                        );
                        let close_resp = ui
                            .interact(
                                close_rect,
                                ui.scope_id().with(("editor-tab-close", id)),
                                Sense::click(),
                            )
                            .on_hover_text("Fechar aba · Ctrl+W")
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if close_resp.hovered() {
                            ui.painter().rect_filled(close_rect, 4.0, RAISED);
                        }
                        icons::draw(
                            ui.painter(),
                            close_rect.shrink(3.),
                            Icon::Close,
                            if active || close_resp.hovered() {
                                TEXT
                            } else {
                                SECONDARY
                            },
                        );

                        if close_resp.clicked() {
                            close = Some(id);
                        } else if resp.clicked() {
                            choose = Some(id);
                        }
                    }
                });
            });
        if let Some(id) = choose {
            self.editor.activate(id);
            self.persist_active_workspace();
        }
        if let Some(id) = close {
            self.request_tab_close(id);
        }
    }

    pub(super) fn editor_ui(&mut self, ui: &mut egui::Ui) {
        self.tabs_ui(ui);
        let Some(index) = self.editor.active_index() else {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    icons::logo(ui, 56.);
                    ui.add_space(12.);
                    ui.heading("Espaço para a próxima ideia");
                    label(
                        ui,
                        "Abra um arquivo com Ctrl+O ou explore os exemplos.",
                        SECONDARY,
                        14.,
                    );
                });
            });
            return;
        };
        let font_size = self.ui.font_size;
        let lang = self.editor.documents[index].language();
        let theme = egui_extras::syntax_highlighting::CodeTheme::dark(font_size);
        let doc_id = self.editor.documents[index].id;
        let line_count = self.editor.documents[index].text.split('\n').count();
        egui::ScrollArea::both()
            .id_salt(("editor-scroll", doc_id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(6.);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let font = FontId::monospace(font_size);
                    let row_height = ui.fonts_mut(|f| f.row_height(&font));
                    let (gutter, _) = ui.allocate_exact_size(
                        Vec2::new(
                            56.,
                            (line_count as f32 * row_height).max(ui.available_height()),
                        ),
                        egui::Sense::hover(),
                    );
                    ui.add_space(12.);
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
                        .id(egui::Id::unique(("document", doc_id)))
                        .font(font.clone())
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(line_count.max(24))
                        .frame(egui::Frame::NONE)
                        .layouter(&mut layouter)
                        .show(ui);
                    if let Some((target_id, jump_line, jump_col)) = self.editor.pending_jump
                        && target_id == doc_id
                    {
                        let char_idx = char_offset_for_line_col(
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
                        let target_y =
                            output.galley_pos.y + (jump_line.saturating_sub(1) as f32) * row_height;
                        ui.scroll_to_rect(
                            egui::Rect::from_min_size(
                                egui::pos2(output.galley_pos.x, target_y),
                                Vec2::new(10., row_height),
                            ),
                            Some(egui::Align::Center),
                        );
                        self.editor.line = jump_line;
                        self.editor.column = jump_col;
                        self.editor.pending_jump = None;
                    } else if let Some(range) = output.cursor_range {
                        let char_index: usize = range.primary.index.into();
                        let preceding: String = self.editor.documents[index]
                            .text
                            .chars()
                            .take(char_index)
                            .collect();
                        self.editor.line = preceding.bytes().filter(|&b| b == b'\n').count() + 1;
                        self.editor.column =
                            preceding.rsplit('\n').next().unwrap_or("").chars().count() + 1;
                    }
                    let gutter_bottom = gutter.bottom().max(output.response.rect.bottom());
                    ui.painter().vline(
                        gutter.right() - 3.,
                        gutter.top()..=gutter_bottom,
                        Stroke::new(1., Color32::from_rgb(28, 40, 52)),
                    );
                    let mut logical_line = 1usize;
                    let mut is_start_of_logical_line = true;
                    for row in &output.galley.rows {
                        if is_start_of_logical_line {
                            let row_rect = row.rect();
                            let y = output.galley_pos.y + row_rect.center().y;
                            ui.painter().text(
                                egui::pos2(gutter.right() - 14., y),
                                egui::Align2::RIGHT_CENTER,
                                logical_line.to_string(),
                                font.clone(),
                                if logical_line == self.editor.line {
                                    ACCENT
                                } else {
                                    MUTED.gamma_multiply(0.8)
                                },
                            );
                        }
                        if row.ends_with_newline {
                            logical_line += 1;
                            is_start_of_logical_line = true;
                        } else {
                            is_start_of_logical_line = false;
                        }
                    }
                });
            });
    }
}

fn char_offset_for_line_col(text: &str, target_line: usize, target_col: usize) -> usize {
    let mut line = 1usize;
    let mut col = 1usize;
    for (idx, ch) in text.chars().enumerate() {
        if line == target_line && col >= target_col {
            return idx;
        }
        if ch == '\n' {
            if line == target_line {
                return idx;
            }
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    text.chars().count()
}

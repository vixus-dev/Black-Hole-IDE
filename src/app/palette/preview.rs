use super::super::BlackHoleApp;
use super::super::samples::sample_text;
use super::types::{
    CachedPreview, PREVIEW_CACHE_CAP, PREVIEW_DEBOUNCE, PREVIEW_MAX_BYTES, PREVIEW_WINDOW_LINES,
    PaletteFileEntry, PaletteFileTarget, PaletteResultItem, PreviewContent, PreviewStatus,
};
use crate::{
    documents::{
        DocumentKind, MAX_FILE_BYTES, decode_text_bytes, is_image_extension,
        is_known_binary_extension,
    },
    icons,
    theme::{ACCENT, BORDER, EDITOR, MUTED, SECONDARY, TEXT, WARNING, label},
};
use eframe::egui::{self, Color32, FontId, Sense, Stroke, Vec2};
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::time::Instant;

impl BlackHoleApp {
    pub(super) fn render_preview_pane(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        height: f32,
        item: Option<&PaletteResultItem>,
    ) {
        let inner_w = (width - 20.).max(160.);
        let inner_h = (height - 20.).max(120.);

        egui::Frame::new()
            .fill(EDITOR)
            .stroke(Stroke::new(1., BORDER))
            .corner_radius(6)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, inner_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let Some(item) = item else {
                            ui.centered_and_justified(|ui| {
                                label(
                                    ui,
                                    "Passe o mouse ou use ↑↓ para pré-visualizar",
                                    MUTED,
                                    12.,
                                );
                            });
                            return;
                        };

                        let file_entry = self
                            .ui
                            .palette
                            .index
                            .as_ref()
                            .and_then(|idx| idx.files.get(item.file_index))
                            .cloned();

                        let Some(file_entry) = file_entry else {
                            label(ui, "Prévia indisponível", MUTED, 12.);
                            return;
                        };

                        // Cabeçalho compacto de 1 linha sem estourar largura
                        let (hdr_rect, _) =
                            ui.allocate_exact_size(Vec2::new(inner_w, 22.), Sense::hover());
                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(hdr_rect.left() + 8., hdr_rect.center().y),
                            Vec2::splat(14.),
                        );
                        icons::draw(ui.painter(), icon_rect, item.icon, item.icon_color);

                        let line_info = match item.line.or(file_entry.primary_class_line) {
                            Some(line) => format!("{} · linha {line}", item.kind_label),
                            None => item.kind_label.to_owned(),
                        };
                        let info_galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(line_info, FontId::proportional(11.), ACCENT)
                        });
                        let info_x = (hdr_rect.right() - info_galley.size().x - 2.)
                            .max(icon_rect.right() + 60.);
                        ui.painter().galley(
                            egui::pos2(info_x, hdr_rect.center().y - info_galley.size().y * 0.5),
                            info_galley,
                            ACCENT,
                        );

                        let title_left = icon_rect.right() + 8.;
                        let title_max_w = (info_x - title_left - 8.).max(40.);
                        let title_galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(item.title.clone(), FontId::proportional(12.5), TEXT)
                        });
                        ui.painter()
                            .with_clip_rect(egui::Rect::from_min_max(
                                egui::pos2(title_left, hdr_rect.top()),
                                egui::pos2(title_left + title_max_w, hdr_rect.bottom()),
                            ))
                            .galley(
                                egui::pos2(
                                    title_left,
                                    hdr_rect.center().y - title_galley.size().y * 0.5,
                                ),
                                title_galley,
                                TEXT,
                            );

                        ui.add_space(4.0);
                        let sep_y = ui.cursor().top();
                        ui.painter().hline(
                            hdr_rect.left()..=hdr_rect.right(),
                            sep_y,
                            Stroke::new(1., BORDER),
                        );
                        ui.add_space(8.0);

                        let content =
                            self.load_preview_content(ui.ctx(), item.file_index, &file_entry);
                        match content {
                            PreviewStatus::Pending(msg) => {
                                ui.add_space(16.);
                                ui.vertical_centered(|ui| {
                                    label(ui, msg, MUTED, 12.);
                                });
                            }
                            PreviewStatus::Ready(PreviewContent::Binary { summary }) => {
                                ui.add_space(16.);
                                ui.vertical_centered(|ui| {
                                    icons::draw_inline(
                                        ui,
                                        file_entry.icon.0,
                                        28.,
                                        file_entry.icon.1,
                                    );
                                    ui.add_space(8.);
                                    label(ui, summary, SECONDARY, 12.);
                                });
                            }
                            PreviewStatus::Ready(PreviewContent::Error(err)) => {
                                label(ui, err, WARNING, 12.);
                            }
                            PreviewStatus::Ready(PreviewContent::Text { text, language }) => {
                                let focus_line = item.line.or(file_entry.primary_class_line);
                                let lines: Vec<&str> = text.lines().collect();
                                let total_lines = lines.len().max(1);
                                let start_idx = match focus_line {
                                    Some(line) if line > 10 => {
                                        line.saturating_sub(7).min(total_lines.saturating_sub(1))
                                    }
                                    _ => 0,
                                };
                                let end_idx = (start_idx + PREVIEW_WINDOW_LINES).min(total_lines);
                                let slice_text = lines[start_idx..end_idx].join("\n");

                                let font_size = 12.0;
                                let theme =
                                    egui_extras::syntax_highlighting::CodeTheme::dark(font_size);
                                let scroll_h = (inner_h - 34.).max(80.);

                                egui::ScrollArea::both()
                                    .id_salt((
                                        "palette-preview-scroll",
                                        item.file_index,
                                        focus_line,
                                    ))
                                    .max_width(inner_w)
                                    .max_height(scroll_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        let code_font = FontId::monospace(font_size);
                                        let line_no_font = FontId::monospace(11.0);
                                        let row_h = ui.fonts_mut(|f| f.row_height(&code_font));
                                        let mut job = egui_extras::syntax_highlighting::highlight(
                                            ui.ctx(),
                                            ui.style(),
                                            &theme,
                                            &slice_text,
                                            language,
                                        );
                                        job.wrap.max_width = f32::INFINITY;
                                        for section in &mut job.sections {
                                            section.format.font_id = code_font.clone();
                                            if section.format.color
                                                == Color32::from_rgb(126, 112, 90)
                                            {
                                                section.format.color = MUTED;
                                            }
                                        }
                                        let galley = ui.fonts_mut(|f| f.layout_job(job));
                                        let gutter_w = 36.0;
                                        let desired_w =
                                            (gutter_w + galley.size().x + 12.).max(inner_w);
                                        let desired_h = galley.size().y.max(row_h);
                                        let (rect, _) = ui.allocate_exact_size(
                                            Vec2::new(desired_w, desired_h),
                                            Sense::hover(),
                                        );

                                        if let Some(target_line) = focus_line
                                            && target_line > start_idx
                                            && target_line <= end_idx
                                        {
                                            let rel = target_line - (start_idx + 1);
                                            let highlight_rect = egui::Rect::from_min_size(
                                                egui::pos2(
                                                    rect.left(),
                                                    rect.top() + rel as f32 * row_h,
                                                ),
                                                Vec2::new(rect.width(), row_h),
                                            );
                                            ui.painter().rect_filled(
                                                highlight_rect,
                                                3.0,
                                                ACCENT.gamma_multiply(0.12),
                                            );
                                            ui.painter().rect_filled(
                                                egui::Rect::from_min_size(
                                                    highlight_rect.left_top(),
                                                    Vec2::new(3.0, row_h),
                                                ),
                                                1.0,
                                                ACCENT,
                                            );
                                        }

                                        let mut logical_line = start_idx + 1;
                                        let mut is_line_start = true;
                                        for row in &galley.rows {
                                            if is_line_start {
                                                let y = rect.top() + row.rect().center().y;
                                                let is_target = focus_line == Some(logical_line);
                                                ui.painter().text(
                                                    egui::pos2(rect.left() + gutter_w - 8., y),
                                                    egui::Align2::RIGHT_CENTER,
                                                    logical_line.to_string(),
                                                    line_no_font.clone(),
                                                    if is_target {
                                                        ACCENT
                                                    } else {
                                                        MUTED.gamma_multiply(0.75)
                                                    },
                                                );
                                            }
                                            if row.ends_with_newline {
                                                logical_line += 1;
                                                is_line_start = true;
                                            } else {
                                                is_line_start = false;
                                            }
                                        }

                                        ui.painter().galley(
                                            egui::pos2(rect.left() + gutter_w, rect.top()),
                                            galley,
                                            TEXT,
                                        );
                                    });
                            }
                        }
                    },
                );
            });
    }

    fn load_preview_content(
        &mut self,
        ctx: &egui::Context,
        file_index: usize,
        file_entry: &PaletteFileEntry,
    ) -> PreviewStatus {
        if let Some(pos) = self
            .ui
            .palette
            .preview_cache
            .iter()
            .position(|c| c.file_index == file_index)
        {
            let entry = self.ui.palette.preview_cache.remove(pos);
            let content = entry.content.clone();
            self.ui.palette.preview_cache.push(entry);
            return PreviewStatus::Ready(content);
        }

        match &file_entry.target {
            PaletteFileTarget::OpenDoc(doc_id) => {
                if let Some(doc) = self.editor.documents.iter().find(|d| d.id == *doc_id) {
                    let content = match &doc.kind {
                        DocumentKind::Text => PreviewContent::Text {
                            text: doc.text.clone(),
                            language: doc.language(),
                        },
                        DocumentKind::Image {
                            format,
                            width,
                            height,
                            file_size,
                        } => {
                            let size_kb = (*file_size as f64 / 1024.0).max(0.1);
                            let summary = if *width > 0 && *height > 0 {
                                format!("Imagem {format} ({width}×{height} px · {size_kb:.1} KiB)")
                            } else {
                                format!("Imagem {format} ({size_kb:.1} KiB)")
                            };
                            PreviewContent::Binary { summary }
                        }
                        DocumentKind::Binary {
                            extension,
                            file_size,
                        } => {
                            let size_kb = (*file_size as f64 / 1024.0).max(0.1);
                            PreviewContent::Binary {
                                summary: format!("Arquivo {extension} ({size_kb:.1} KiB)"),
                            }
                        }
                    };
                    push_preview_cache(
                        &mut self.ui.palette.preview_cache,
                        file_index,
                        content.clone(),
                    );
                    PreviewStatus::Ready(content)
                } else {
                    PreviewStatus::Ready(PreviewContent::Error(
                        "Documento não está mais aberto".to_owned(),
                    ))
                }
            }
            PaletteFileTarget::Sample(name) => {
                let content = PreviewContent::Text {
                    text: sample_text(name).to_owned(),
                    language: file_entry.language,
                };
                push_preview_cache(
                    &mut self.ui.palette.preview_cache,
                    file_index,
                    content.clone(),
                );
                PreviewStatus::Ready(content)
            }
            PaletteFileTarget::Disk(path) => {
                let gen_id = self.ui.palette.generation;
                if self.ui.palette.inflight_preview == Some((gen_id, file_index)) {
                    return PreviewStatus::Pending("Carregando prévia…");
                }
                let now = Instant::now();
                let since = match self.ui.palette.pending_preview_file {
                    Some((pending_idx, t)) if pending_idx == file_index => t,
                    _ => {
                        self.ui.palette.pending_preview_file = Some((file_index, now));
                        ctx.request_repaint_after(PREVIEW_DEBOUNCE);
                        return PreviewStatus::Pending("Aguardando prévia…");
                    }
                };
                let elapsed = now.duration_since(since);
                if elapsed < PREVIEW_DEBOUNCE {
                    ctx.request_repaint_after(PREVIEW_DEBOUNCE - elapsed);
                    return PreviewStatus::Pending("Aguardando prévia…");
                }

                let (tx, rx) = mpsc::channel();
                self.ui.palette.preview_rx = Some(rx);
                self.ui.palette.inflight_preview = Some((gen_id, file_index));
                let path = path.clone();
                let language = file_entry.language;
                let repaint_ctx = ctx.clone();
                std::thread::spawn(move || {
                    let content = read_disk_preview(&path, language);
                    let _ = tx.send((gen_id, file_index, content));
                    repaint_ctx.request_repaint();
                });
                PreviewStatus::Pending("Carregando prévia…")
            }
        }
    }

    pub(super) fn activate_palette_item(&mut self, item: &PaletteResultItem) {
        let Some(file_entry) = self
            .ui
            .palette
            .index
            .as_ref()
            .and_then(|idx| idx.files.get(item.file_index))
            .cloned()
        else {
            return;
        };

        let target_line = item.line;
        match file_entry.target {
            PaletteFileTarget::OpenDoc(doc_id) => {
                if let Some(line) = target_line {
                    self.editor.jump_to(doc_id, line, 1);
                } else {
                    self.editor.activate(doc_id);
                }
            }
            PaletteFileTarget::Sample(name) => {
                self.sample(name);
                if let Some(line) = target_line {
                    let id = self.editor.active;
                    self.editor.jump_to(id, line, 1);
                }
            }
            PaletteFileTarget::Disk(path) => {
                if self.open_path(path)
                    && let Some(line) = target_line
                {
                    let id = self.editor.active;
                    self.editor.jump_to(id, line, 1);
                }
            }
        }
    }
}

pub(super) fn push_preview_cache(
    cache: &mut Vec<CachedPreview>,
    file_index: usize,
    content: PreviewContent,
) {
    if let Some(pos) = cache.iter().position(|c| c.file_index == file_index) {
        cache.remove(pos);
    } else if cache.len() >= PREVIEW_CACHE_CAP {
        cache.remove(0);
    }
    cache.push(CachedPreview {
        file_index,
        content,
    });
}

fn read_disk_preview(path: &Path, language: &'static str) -> PreviewContent {
    let Ok(meta) = fs::metadata(path) else {
        return PreviewContent::Error("Não foi possível acessar o arquivo no disco".to_owned());
    };
    if is_image_extension(path) {
        let size_kb = (meta.len() as f64 / 1024.0).max(0.1);
        let dims = image::image_dimensions(path)
            .map(|(w, h)| format!(" · {w}×{h} px"))
            .unwrap_or_default();
        let format = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_uppercase())
            .unwrap_or_else(|| "IMG".to_owned());
        return PreviewContent::Binary {
            summary: format!("Imagem {format} ({size_kb:.1} KiB{dims})"),
        };
    }
    if is_known_binary_extension(path) {
        let size_kb = (meta.len() as f64 / 1024.0).max(0.1);
        return PreviewContent::Binary {
            summary: format!("Arquivo binário/mídia ({size_kb:.1} KiB)"),
        };
    }
    if meta.len() > MAX_FILE_BYTES {
        return PreviewContent::Binary {
            summary: format!(
                "Arquivo grande ({:.1} MiB) — abra para visualizar",
                meta.len() as f64 / (1024.0 * 1024.0)
            ),
        };
    }
    let Ok(file) = fs::File::open(path) else {
        return PreviewContent::Error("Não foi possível abrir o arquivo".to_owned());
    };
    use std::io::Read;
    let mut bytes = Vec::with_capacity(meta.len().min(PREVIEW_MAX_BYTES) as usize);
    if file
        .take(PREVIEW_MAX_BYTES)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return PreviewContent::Error("Erro ao ler conteúdo para prévia".to_owned());
    }
    match decode_text_bytes(&bytes) {
        Ok((text, _)) => PreviewContent::Text { text, language },
        Err(()) => PreviewContent::Binary {
            summary: "Arquivo binário — abra para visualizar informações".to_owned(),
        },
    }
}

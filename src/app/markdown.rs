use super::media::{InlineImageStatus, MediaViewerState, open_url_safely};
use super::state::TextFingerprint;
use crate::{
    icons::{self, Icon},
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING,
    },
};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MarkdownViewMode {
    #[default]
    Preview,
    Split,
    Source,
}

impl MarkdownViewMode {
    pub(super) const ALL: [(Self, &'static str); 3] = [
        (Self::Preview, "Visualizar"),
        (Self::Split, "Dividido"),
        (Self::Source, "Editar"),
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ListMarker {
    Bullet,
    Ordered(usize),
    Task(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TableAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MdBlock {
    Heading {
        level: u8,
        content: String,
    },
    Paragraph(String),
    CodeBlock {
        language: String,
        code: String,
    },
    Quote(Vec<MdBlock>),
    ListItem {
        indent: usize,
        marker: ListMarker,
        content: String,
    },
    Table {
        headers: Vec<String>,
        alignments: Vec<TableAlign>,
        rows: Vec<Vec<String>>,
    },
    Image {
        alt: String,
        url: String,
    },
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    BoldItalic(String),
    Strike(String),
    Code(String),
    Link { label: String, url: String },
    Image { alt: String, url: String },
}

#[derive(Clone, Debug)]
struct CachedMarkdownDoc {
    stats_fingerprint: Option<TextFingerprint>,
    word_count: usize,
    line_count: usize,
    ast_fingerprint: Option<TextFingerprint>,
    blocks: Arc<Vec<MdBlock>>,
    highlight_font_size_bits: u32,
    highlight_ppp_bits: u32,
    code_highlights: HashMap<usize, Arc<egui::Galley>>,
}

impl Default for CachedMarkdownDoc {
    fn default() -> Self {
        Self {
            stats_fingerprint: None,
            word_count: 0,
            line_count: 1,
            ast_fingerprint: None,
            blocks: Arc::new(Vec::new()),
            highlight_font_size_bits: 0,
            highlight_ppp_bits: 0,
            code_highlights: HashMap::new(),
        }
    }
}

/// Per-document cache for Markdown stats, parsed block AST, and highlighted code-block galleys.
#[derive(Clone, Debug, Default)]
pub(super) struct MarkdownCache {
    entries: HashMap<u64, CachedMarkdownDoc>,
    #[cfg(test)]
    parse_count: u64,
    #[cfg(test)]
    highlight_count: u64,
}

impl MarkdownCache {
    pub(super) fn stats(
        &mut self,
        doc_id: u64,
        text: &str,
        fingerprint: TextFingerprint,
    ) -> (usize, usize) {
        let entry = self.entries.entry(doc_id).or_default();
        if entry.stats_fingerprint != Some(fingerprint) {
            entry.word_count = text.split_whitespace().count();
            entry.line_count = text.as_bytes().iter().filter(|&&b| b == b'\n').count() + 1;
            entry.stats_fingerprint = Some(fingerprint);
        }
        (entry.word_count, entry.line_count)
    }

    fn blocks(
        &mut self,
        doc_id: u64,
        text: &str,
        fingerprint: TextFingerprint,
    ) -> Arc<Vec<MdBlock>> {
        let entry = self.entries.entry(doc_id).or_default();
        if entry.ast_fingerprint != Some(fingerprint) {
            entry.blocks = Arc::new(parse_markdown(text));
            entry.ast_fingerprint = Some(fingerprint);
            entry.code_highlights.clear();
            #[cfg(test)]
            {
                self.parse_count += 1;
            }
        }
        Arc::clone(&entry.blocks)
    }

    fn code_block_galley(
        &mut self,
        ui: &egui::Ui,
        doc_id: u64,
        code_slot: usize,
        language: &str,
        code: &str,
        font_size: f32,
    ) -> Arc<egui::Galley> {
        let font_bits = font_size.to_bits();
        let ppp_bits = ui.ctx().pixels_per_point().to_bits();
        let entry = self.entries.entry(doc_id).or_default();
        if entry.highlight_font_size_bits != font_bits || entry.highlight_ppp_bits != ppp_bits {
            entry.code_highlights.clear();
            entry.highlight_font_size_bits = font_bits;
            entry.highlight_ppp_bits = ppp_bits;
        }
        if let Some(galley) = entry.code_highlights.get(&code_slot) {
            return Arc::clone(galley);
        }

        let code_lang = if language.is_empty() { "txt" } else { language };
        let theme = egui_extras::syntax_highlighting::CodeTheme::dark(font_size.max(12.0));
        let mut job = egui_extras::syntax_highlighting::highlight(
            ui.ctx(),
            ui.style(),
            &theme,
            code,
            code_lang,
        );
        job.wrap.max_width = f32::INFINITY;
        for section in &mut job.sections {
            section.format.font_id = FontId::monospace((font_size * 0.92).max(11.5));
            if section.format.color == Color32::from_rgb(126, 112, 90) {
                section.format.color = MUTED;
            }
        }
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        entry.code_highlights.insert(code_slot, Arc::clone(&galley));
        #[cfg(test)]
        {
            self.highlight_count += 1;
        }
        galley
    }

    pub(super) fn evict_doc(&mut self, doc_id: u64) {
        self.entries.remove(&doc_id);
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub(super) fn parse_count(&self) -> u64 {
        self.parse_count
    }

    #[cfg(test)]
    pub(super) fn highlight_count(&self) -> u64 {
        self.highlight_count
    }

    #[cfg(test)]
    pub(super) fn has_doc(&self, doc_id: u64) -> bool {
        self.entries.contains_key(&doc_id)
    }

    #[cfg(test)]
    pub(super) fn cached_code_highlight_count(&self, doc_id: u64) -> usize {
        self.entries
            .get(&doc_id)
            .map_or(0, |entry| entry.code_highlights.len())
    }
}

pub(super) fn markdown_toolbar_ui(
    ui: &mut egui::Ui,
    mode: &mut MarkdownViewMode,
    words: usize,
    lines: usize,
) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(egui::Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                icons::draw_inline(ui, Icon::FileMarkdown, 16.0, ACCENT);
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Markdown")
                        .size(12.0)
                        .strong()
                        .color(SECONDARY),
                );
                ui.add_space(8.0);
                for (candidate, label) in MarkdownViewMode::ALL {
                    let active = *mode == candidate;
                    let btn = egui::Button::new(RichText::new(label).size(12.0).color(if active {
                        ACCENT
                    } else {
                        SECONDARY
                    }))
                    .fill(if active { RAISED } else { SURFACE })
                    .stroke(Stroke::new(
                        1.0,
                        if active {
                            ACCENT.gamma_multiply(0.6)
                        } else {
                            BORDER
                        },
                    ))
                    .corner_radius(4.0)
                    .min_size(Vec2::new(0.0, 24.0));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        *mode = candidate;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{words} palavras · {lines} linhas"))
                            .size(12.0)
                            .color(MUTED),
                    );
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_markdown_preview(
    ui: &mut egui::Ui,
    pane_id: u64,
    doc_id: u64,
    text: &str,
    fingerprint: TextFingerprint,
    doc_path: Option<&Path>,
    font_size: f32,
    cache: &mut MarkdownCache,
    media: &mut MediaViewerState,
) {
    let blocks = cache.blocks(doc_id, text, fingerprint);
    let scale = (font_size / 14.0).clamp(0.85, 1.5);
    let base_dir = doc_path.and_then(Path::parent);

    egui::ScrollArea::vertical()
        .id_salt(("md-preview-scroll", pane_id, doc_id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let pad_x = if avail_w < 460.0 { 16.0 } else { 32.0 };
            let max_content_w = (avail_w - pad_x * 2.0).clamp(160.0, 920.0);

            egui::Frame::new()
                .fill(EDITOR)
                .inner_margin(egui::Margin {
                    left: pad_x as i8,
                    right: pad_x as i8,
                    top: 20,
                    bottom: 32,
                })
                .show(ui, |ui| {
                    ui.set_max_width(max_content_w);
                    ui.set_min_width(max_content_w.min(avail_w - pad_x * 2.0).max(100.0));
                    if blocks.is_empty() {
                        ui.label(
                            RichText::new("Documento Markdown vazio")
                                .size(14.0 * scale)
                                .color(MUTED),
                        );
                        return;
                    }
                    ui.spacing_mut().item_spacing.y = 8.0 * scale;
                    let mut code_slot = 0usize;
                    for (idx, block) in blocks.iter().enumerate() {
                        render_block(
                            ui,
                            doc_id,
                            block,
                            idx,
                            &mut code_slot,
                            scale,
                            font_size,
                            max_content_w,
                            base_dir,
                            cache,
                            media,
                        );
                    }
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn render_block(
    ui: &mut egui::Ui,
    doc_id: u64,
    block: &MdBlock,
    block_idx: usize,
    code_slot: &mut usize,
    scale: f32,
    font_size: f32,
    max_width: f32,
    base_dir: Option<&Path>,
    cache: &mut MarkdownCache,
    media: &mut MediaViewerState,
) {
    match block {
        MdBlock::Heading { level, content } => {
            let (size, color, space_top, divider) = match level {
                1 => (24.0 * scale, TEXT, 12.0, Some(ACCENT.gamma_multiply(0.45))),
                2 => (20.0 * scale, TEXT, 12.0, Some(BORDER)),
                3 => (16.5 * scale, TEXT, 8.0, None),
                4 => (14.5 * scale, SECONDARY, 8.0, None),
                5 => (13.0 * scale, SECONDARY, 4.0, None),
                _ => (12.0 * scale, MUTED, 4.0, None),
            };
            if block_idx > 0 {
                ui.add_space(space_top);
            }
            render_inline_text(ui, content, size, color, true, false);
            if let Some(div_color) = divider {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(max_width.max(60.0), 4.0), Sense::hover());
                ui.painter().hline(
                    rect.x_range(),
                    rect.top() + 1.0,
                    Stroke::new(if *level == 1 { 1.5 } else { 1.0 }, div_color),
                );
            }
        }
        MdBlock::Paragraph(content) => {
            render_inline_text(
                ui,
                content,
                13.5 * scale,
                TEXT.gamma_multiply(0.95),
                false,
                false,
            );
        }
        MdBlock::CodeBlock { language, code } => {
            let slot = *code_slot;
            *code_slot += 1;
            egui::Frame::new()
                .fill(CANVAS)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width((max_width - 24.0).max(80.0));
                    if !language.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(language.as_str())
                                    .monospace()
                                    .size(12.0)
                                    .color(SECONDARY),
                            );
                        });
                        ui.add_space(4.0);
                    }
                    let galley =
                        cache.code_block_galley(ui, doc_id, slot, language, code, font_size);
                    egui::ScrollArea::horizontal()
                        .id_salt(("md-code", slot, code.len()))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(galley).selectable(true));
                        });
                });
        }
        MdBlock::Quote(inner) => {
            let frame_resp = egui::Frame::new()
                .fill(SURFACE)
                .corner_radius(4.0)
                .inner_margin(egui::Margin {
                    left: 16,
                    right: 12,
                    top: 8,
                    bottom: 8,
                })
                .show(ui, |ui| {
                    ui.set_min_width((max_width - 28.0).max(80.0));
                    ui.spacing_mut().item_spacing.y = 4.0 * scale;
                    for (sub_idx, sub) in inner.iter().enumerate() {
                        render_block(
                            ui,
                            doc_id,
                            sub,
                            block_idx * 100 + sub_idx,
                            code_slot,
                            scale,
                            font_size,
                            (max_width - 28.0).max(80.0),
                            base_dir,
                            cache,
                            media,
                        );
                    }
                });
            let r = frame_resp.response.rect;
            ui.painter().rect_filled(
                egui::Rect::from_min_max(r.left_top(), egui::pos2(r.left() + 4.0, r.bottom())),
                2.0,
                ACCENT.gamma_multiply(0.85),
            );
        }
        MdBlock::ListItem {
            indent,
            marker,
            content,
        } => {
            let indent_px = (*indent as f32 * 16.0).min(80.0);
            ui.horizontal_top(|ui| {
                if indent_px > 0.0 {
                    ui.add_space(indent_px);
                }
                match marker {
                    ListMarker::Bullet => {
                        ui.label(RichText::new("•").size(14.0 * scale).strong().color(ACCENT));
                    }
                    ListMarker::Ordered(n) => {
                        ui.label(
                            RichText::new(format!("{n}."))
                                .size(13.0 * scale)
                                .strong()
                                .color(ACCENT),
                        );
                    }
                    ListMarker::Task(done) => {
                        let (cb_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(16.0 * scale), Sense::hover());
                        let shifted = cb_rect.translate(Vec2::new(0.0, 2.0));
                        ui.painter().rect(
                            shifted,
                            4.0,
                            if *done {
                                SUCCESS.gamma_multiply(0.22)
                            } else {
                                CANVAS
                            },
                            Stroke::new(1.0, if *done { SUCCESS } else { SECONDARY }),
                            egui::StrokeKind::Inside,
                        );
                        if *done {
                            icons::draw(ui.painter(), shifted.shrink(2.0), Icon::Check, SUCCESS);
                        }
                    }
                }
                ui.vertical(|ui| {
                    render_inline_text(
                        ui,
                        content,
                        13.5 * scale,
                        if matches!(marker, ListMarker::Task(true)) {
                            SECONDARY
                        } else {
                            TEXT.gamma_multiply(0.95)
                        },
                        false,
                        matches!(marker, ListMarker::Task(true)),
                    );
                });
            });
        }
        MdBlock::Table {
            headers,
            alignments,
            rows,
        } => {
            egui::Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    egui::ScrollArea::horizontal()
                        .id_salt(("md-table", block_idx, headers.len()))
                        .show(ui, |ui| {
                            egui::Grid::new(("md-grid", block_idx))
                                .striped(true)
                                .spacing(Vec2::new(16.0, 8.0))
                                .show(ui, |ui| {
                                    for (col, h) in headers.iter().enumerate() {
                                        let align = alignments
                                            .get(col)
                                            .copied()
                                            .unwrap_or(TableAlign::Left);
                                        render_table_cell(ui, h, align, 12.5 * scale, ACCENT, true);
                                    }
                                    ui.end_row();
                                    for row in rows {
                                        for col in 0..headers.len() {
                                            let cell =
                                                row.get(col).map(String::as_str).unwrap_or("");
                                            let align = alignments
                                                .get(col)
                                                .copied()
                                                .unwrap_or(TableAlign::Left);
                                            render_table_cell(
                                                ui,
                                                cell,
                                                align,
                                                12.5 * scale,
                                                TEXT,
                                                false,
                                            );
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                });
        }
        MdBlock::Image { alt, url } => {
            render_markdown_image(ui, alt, url, base_dir, max_width, media);
        }
        MdBlock::Rule => {
            ui.add_space(4.0);
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(max_width.max(60.0), 4.0), Sense::hover());
            ui.painter()
                .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, BORDER));
            ui.add_space(4.0);
        }
    }
}

fn render_table_cell(
    ui: &mut egui::Ui,
    text: &str,
    align: TableAlign,
    size: f32,
    color: Color32,
    bold: bool,
) {
    let layout = match align {
        TableAlign::Left => Layout::left_to_right(Align::Center),
        TableAlign::Center => Layout::centered_and_justified(egui::Direction::LeftToRight),
        TableAlign::Right => Layout::right_to_left(Align::Center),
    };
    ui.with_layout(layout, |ui| {
        render_inline_text(ui, text, size, color, bold, false);
    });
}

fn render_markdown_image(
    ui: &mut egui::Ui,
    alt: &str,
    url: &str,
    base_dir: Option<&Path>,
    max_width: f32,
    media: &mut MediaViewerState,
) {
    let resolved = if url.starts_with("http://") || url.starts_with("https://") {
        None
    } else {
        base_dir.map(|base| base.join(url))
    };

    if let Some(path) = resolved {
        let clip = ui.clip_rect().expand(400.0);
        let cursor_y = ui.cursor().top();
        let near_viewport = cursor_y <= clip.bottom() && cursor_y + 200.0 >= clip.top();
        let status = if let Some(cached) = media.peek_inline_image(ui.ctx(), &path, near_viewport) {
            cached
        } else if near_viewport {
            media.load_inline_image(ui.ctx(), &path)
        } else {
            InlineImageStatus::Loading
        };

        match status {
            InlineImageStatus::Ready(tex) => {
                let native = tex.size_vec2();
                let target_w = native.x.min(max_width.max(120.0));
                let scale = if native.x > 0.0 {
                    target_w / native.x
                } else {
                    1.0
                };
                let display_size = Vec2::new(target_w, (native.y * scale).min(420.0));
                ui.vertical(|ui| {
                    ui.image((tex.id(), display_size));
                    if !alt.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(alt).size(12.0).color(MUTED));
                    }
                });
                return;
            }
            InlineImageStatus::Loading => {
                egui::Frame::new()
                    .fill(RAISED.gamma_multiply(0.5))
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0).color(ACCENT));
                            let caption = if alt.is_empty() { url } else { alt };
                            ui.label(
                                RichText::new(format!("Carregando imagem: {caption}"))
                                    .size(12.0)
                                    .color(SECONDARY),
                            )
                            .on_hover_text(url);
                        });
                    });
                return;
            }
            InlineImageStatus::Unavailable => {}
        }
    }

    egui::Frame::new()
        .fill(RAISED.gamma_multiply(0.5))
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                icons::draw_inline(ui, Icon::FileImage, 16.0, WARNING);
                let caption = if alt.is_empty() { url } else { alt };
                ui.label(RichText::new(caption).size(12.0).color(SECONDARY))
                    .on_hover_text(url);
            });
        });
}

fn render_inline_text(
    ui: &mut egui::Ui,
    text: &str,
    size: f32,
    base_color: Color32,
    force_bold: bool,
    force_strike: bool,
) {
    let spans = parse_inline(text);
    let has_interactive_link = spans.iter().any(|s| matches!(s, InlineSpan::Link { .. }));

    if !has_interactive_link {
        let mut job = egui::text::LayoutJob::default();
        for span in spans {
            append_span_to_job(&mut job, &span, size, base_color, force_bold, force_strike);
        }
        ui.add(egui::Label::new(job).wrap().selectable(true));
        return;
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.spacing_mut().item_spacing.y = 2.0;
        for span in spans {
            match span {
                InlineSpan::Link { label, url } => {
                    let resp = ui
                        .add(
                            egui::Label::new(
                                RichText::new(&label).size(size).color(ACCENT).underline(),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(&url);
                    if resp.clicked() {
                        let _ = open_url_safely(&url);
                    }
                }
                InlineSpan::Image { alt, url } => {
                    let caption = if alt.is_empty() {
                        format!("[imagem: {url}]")
                    } else {
                        format!("[imagem: {alt}]")
                    };
                    ui.label(RichText::new(caption).size(size * 0.92).color(WARNING))
                        .on_hover_text(url);
                }
                other => {
                    let mut job = egui::text::LayoutJob::default();
                    append_span_to_job(
                        &mut job,
                        &other,
                        size,
                        base_color,
                        force_bold,
                        force_strike,
                    );
                    ui.add(egui::Label::new(job).selectable(true));
                }
            }
        }
    });
}

fn append_span_to_job(
    job: &mut egui::text::LayoutJob,
    span: &InlineSpan,
    size: f32,
    base_color: Color32,
    force_bold: bool,
    force_strike: bool,
) {
    let mut fmt = egui::TextFormat {
        font_id: FontId::proportional(size),
        color: base_color,
        strikethrough: if force_strike {
            Stroke::new(1.0, base_color)
        } else {
            Stroke::NONE
        },
        ..Default::default()
    };
    let _ = force_bold;
    match span {
        InlineSpan::Text(s) => job.append(s, 0.0, fmt),
        InlineSpan::Bold(s) => {
            fmt.color = TEXT;
            fmt.underline = Stroke::NONE;
            job.append(s, 0.0, fmt);
        }
        InlineSpan::Italic(s) => {
            fmt.italics = true;
            job.append(s, 0.0, fmt);
        }
        InlineSpan::BoldItalic(s) => {
            fmt.italics = true;
            fmt.color = TEXT;
            job.append(s, 0.0, fmt);
        }
        InlineSpan::Strike(s) => {
            fmt.color = MUTED;
            fmt.strikethrough = Stroke::new(1.0, MUTED);
            job.append(s, 0.0, fmt);
        }
        InlineSpan::Code(s) => {
            let code_fmt = egui::TextFormat {
                font_id: FontId::monospace((size * 0.9).max(12.0)),
                color: ACCENT,
                background: RAISED,
                ..Default::default()
            };
            job.append(&format!(" {s} "), 0.0, code_fmt);
        }
        InlineSpan::Link { label, .. } => {
            fmt.color = ACCENT;
            fmt.underline = Stroke::new(1.0, ACCENT);
            job.append(label, 0.0, fmt);
        }
        InlineSpan::Image { alt, url } => {
            fmt.color = WARNING;
            let text = if alt.is_empty() {
                url.as_str()
            } else {
                alt.as_str()
            };
            job.append(&format!("[{text}]"), 0.0, fmt);
        }
    }
}

fn parse_markdown(text: &str) -> Vec<MdBlock> {
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    parse_markdown_lines(&lines)
}

fn parse_markdown_lines(lines: &[&str]) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let fence = &trimmed[..3];
            let language = trimmed[3..].trim().to_owned();
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(MdBlock::CodeBlock {
                language,
                code: code_lines.join("\n"),
            });
            continue;
        }

        // Heading
        if let Some((level, content)) = parse_heading(trimmed) {
            blocks.push(MdBlock::Heading {
                level,
                content: content.to_owned(),
            });
            i += 1;
            continue;
        }

        // Horizontal rule
        if is_horizontal_rule(trimmed) {
            blocks.push(MdBlock::Rule);
            i += 1;
            continue;
        }

        // Block image on its own line
        if let Some((alt, url)) = parse_standalone_image(trimmed) {
            blocks.push(MdBlock::Image { alt, url });
            i += 1;
            continue;
        }

        // Blockquote
        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while i < lines.len() {
                let qt = lines[i].trim_start();
                if let Some(rest) = qt.strip_prefix('>') {
                    quote_lines.push(rest.strip_prefix(' ').unwrap_or(rest));
                    i += 1;
                } else {
                    break;
                }
            }
            let inner = parse_markdown_lines(&quote_lines);
            blocks.push(MdBlock::Quote(inner));
            continue;
        }

        // Table
        if i + 1 < lines.len() && trimmed.contains('|') && is_table_separator(lines[i + 1].trim()) {
            let headers = split_table_row(trimmed);
            let alignments = parse_table_alignments(lines[i + 1].trim());
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() {
                let rt = lines[i].trim();
                if rt.is_empty() || !rt.contains('|') {
                    break;
                }
                rows.push(split_table_row(rt));
                i += 1;
            }
            blocks.push(MdBlock::Table {
                headers,
                alignments,
                rows,
            });
            continue;
        }

        // List item
        if let Some((indent, marker, content)) = parse_list_item(line) {
            blocks.push(MdBlock::ListItem {
                indent,
                marker,
                content,
            });
            i += 1;
            continue;
        }

        // Paragraph (group consecutive plain lines)
        let mut para = Vec::new();
        while i < lines.len() {
            let cur = lines[i];
            let ct = cur.trim();
            if ct.is_empty()
                || ct.starts_with("```")
                || ct.starts_with("~~~")
                || ct.starts_with('>')
                || parse_heading(ct).is_some()
                || is_horizontal_rule(ct)
                || parse_standalone_image(ct).is_some()
                || parse_list_item(cur).is_some()
                || (i + 1 < lines.len()
                    && ct.contains('|')
                    && is_table_separator(lines[i + 1].trim()))
            {
                break;
            }
            para.push(ct);
            i += 1;
        }
        if !para.is_empty() {
            blocks.push(MdBlock::Paragraph(para.join(" ")));
        }
    }

    blocks
}

fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.is_empty() {
            return Some((hashes as u8, ""));
        }
        if let Some(after_space) = rest.strip_prefix(' ') {
            return Some((hashes as u8, after_space.trim_end_matches('#').trim()));
        }
    }
    None
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() < 3 {
        return false;
    }
    let first = compact.chars().next().unwrap_or(' ');
    matches!(first, '-' | '*' | '_') && compact.chars().all(|c| c == first)
}

fn parse_standalone_image(trimmed: &str) -> Option<(String, String)> {
    let rest = trimmed.strip_prefix("![")?;
    let mid = rest.find("](")?;
    let alt = rest[..mid].to_owned();
    let after = &rest[mid + 2..];
    let url = after.strip_suffix(')')?;
    (!url.is_empty()).then(|| (alt, url.trim().to_owned()))
}

fn parse_list_item(line: &str) -> Option<(usize, ListMarker, String)> {
    let leading_spaces = line
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let indent = leading_spaces / 2;
    let trimmed = line.trim_start();

    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(bullet) {
            if let Some(task) = rest.strip_prefix("[ ] ") {
                return Some((indent, ListMarker::Task(false), task.to_owned()));
            }
            if let Some(task) = rest
                .strip_prefix("[x] ")
                .or_else(|| rest.strip_prefix("[X] "))
            {
                return Some((indent, ListMarker::Task(true), task.to_owned()));
            }
            return Some((indent, ListMarker::Bullet, rest.to_owned()));
        }
    }

    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0
        && let Some(rest) = trimmed[digits..].strip_prefix(". ")
        && let Ok(num) = trimmed[..digits].parse::<usize>()
    {
        return Some((indent, ListMarker::Ordered(num), rest.to_owned()));
    }
    None
}

fn is_table_separator(line: &str) -> bool {
    if !line.contains('-') {
        return false;
    }
    let cells = split_table_row(line);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let t = c.trim();
            !t.is_empty() && t.chars().all(|ch| matches!(ch, '-' | ':' | ' '))
        })
}

fn split_table_row(line: &str) -> Vec<String> {
    let inner = line.trim().trim_matches('|');
    inner.split('|').map(|c| c.trim().to_owned()).collect()
}

fn parse_table_alignments(line: &str) -> Vec<TableAlign> {
    split_table_row(line)
        .into_iter()
        .map(|cell| {
            let t = cell.trim();
            let left = t.starts_with(':');
            let right = t.ends_with(':');
            match (left, right) {
                (true, true) => TableAlign::Center,
                (false, true) => TableAlign::Right,
                _ => TableAlign::Left,
            }
        })
        .collect()
}

fn parse_inline(text: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let mut buf = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;

    let flush = |buf: &mut String, spans: &mut Vec<InlineSpan>| {
        if !buf.is_empty() {
            spans.push(InlineSpan::Text(std::mem::take(buf)));
        }
    };

    while i < bytes.len() {
        let rest = &text[i..];

        // Inline code
        if rest.starts_with('`')
            && let Some(end) = rest[1..].find('`')
        {
            flush(&mut buf, &mut spans);
            spans.push(InlineSpan::Code(rest[1..1 + end].to_owned()));
            i += end + 2;
            continue;
        }

        // Inline image ![alt](url)
        if rest.starts_with("![")
            && let Some((alt, url, consumed)) = parse_link_at(&rest[1..])
        {
            flush(&mut buf, &mut spans);
            spans.push(InlineSpan::Image { alt, url });
            i += 1 + consumed;
            continue;
        }

        // Link [label](url)
        if rest.starts_with('[')
            && let Some((label, url, consumed)) = parse_link_at(rest)
        {
            flush(&mut buf, &mut spans);
            spans.push(InlineSpan::Link { label, url });
            i += consumed;
            continue;
        }

        // Bold + italic ***...***
        if rest.starts_with("***")
            && let Some(end) = rest[3..].find("***")
            && end > 0
        {
            flush(&mut buf, &mut spans);
            spans.push(InlineSpan::BoldItalic(rest[3..3 + end].to_owned()));
            i += end + 6;
            continue;
        }

        // Bold **...** or __...__
        let mut matched_bold = false;
        for delim in ["**", "__"] {
            if rest.starts_with(delim)
                && let Some(end) = rest[2..].find(delim)
                && end > 0
            {
                flush(&mut buf, &mut spans);
                spans.push(InlineSpan::Bold(rest[2..2 + end].to_owned()));
                i += end + 4;
                matched_bold = true;
                break;
            }
        }
        if matched_bold {
            continue;
        }

        // Strikethrough ~~...~~
        if rest.starts_with("~~")
            && let Some(end) = rest[2..].find("~~")
            && end > 0
        {
            flush(&mut buf, &mut spans);
            spans.push(InlineSpan::Strike(rest[2..2 + end].to_owned()));
            i += end + 4;
            continue;
        }

        // Italic *...* or _..._
        if (rest.starts_with('*') || rest.starts_with('_')) && !rest.starts_with("**") {
            let marker = rest.as_bytes()[0] as char;
            if let Some(end) = rest[1..].find(marker)
                && end > 0
            {
                flush(&mut buf, &mut spans);
                spans.push(InlineSpan::Italic(rest[1..1 + end].to_owned()));
                i += end + 2;
                continue;
            }
        }

        let ch = rest.chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut buf, &mut spans);
    spans
}

fn parse_link_at(s: &str) -> Option<(String, String, usize)> {
    let rest = s.strip_prefix('[')?;
    let label_end = rest.find("](")?;
    let label = rest[..label_end].to_owned();
    let after = &rest[label_end + 2..];
    let url_end = after.find(')')?;
    let url = after[..url_end].to_owned();
    let consumed = 1 + label_end + 2 + url_end + 1;
    Some((label, url, consumed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_lists_tasks_code_quotes_and_tables() {
        let md = "\
# Título Principal

Parágrafo com **negrito**, *itálico*, `código` e [link](https://example.com).

> Citação importante

- Item A
- [x] Concluído
- [ ] Pendente
1. Primeiro

```rust
fn main() {}
```

| Nome | Tipo |
| :--- | ---: |
| Armadura | PNG |

---
";
        let blocks = parse_markdown(md);
        assert!(matches!(
            &blocks[0],
            MdBlock::Heading { level: 1, content } if content == "Título Principal"
        ));
        assert!(matches!(&blocks[1], MdBlock::Paragraph(_)));
        assert!(matches!(&blocks[2], MdBlock::Quote(_)));
        assert!(matches!(
            &blocks[3],
            MdBlock::ListItem {
                marker: ListMarker::Bullet,
                ..
            }
        ));
        assert!(matches!(
            &blocks[4],
            MdBlock::ListItem {
                marker: ListMarker::Task(true),
                ..
            }
        ));
        assert!(matches!(
            &blocks[5],
            MdBlock::ListItem {
                marker: ListMarker::Task(false),
                ..
            }
        ));
        assert!(matches!(
            &blocks[6],
            MdBlock::ListItem {
                marker: ListMarker::Ordered(1),
                ..
            }
        ));
        assert!(matches!(
            &blocks[7],
            MdBlock::CodeBlock { language, .. } if language == "rust"
        ));
        assert!(matches!(
            &blocks[8],
            MdBlock::Table { headers, alignments, rows }
                if headers == &["Nome", "Tipo"]
                    && alignments == &[TableAlign::Left, TableAlign::Right]
                    && rows == &[vec!["Armadura", "PNG"]]
        ));
        assert!(matches!(&blocks[9], MdBlock::Rule));

        let inline = parse_inline("a **b** *c* `d` ~~e~~ [f](https://x.io)");
        assert!(inline.contains(&InlineSpan::Bold("b".to_owned())));
        assert!(inline.contains(&InlineSpan::Italic("c".to_owned())));
        assert!(inline.contains(&InlineSpan::Code("d".to_owned())));
        assert!(inline.contains(&InlineSpan::Strike("e".to_owned())));
        assert!(inline.contains(&InlineSpan::Link {
            label: "f".to_owned(),
            url: "https://x.io".to_owned(),
        }));
    }
}

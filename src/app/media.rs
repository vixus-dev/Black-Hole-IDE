use crate::{
    documents::{Document, DocumentKind, MAX_IMAGE_BYTES, clean_display_path, normalized_path_key},
    icons::{self, Icon},
    theme::{ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SURFACE, TEXT},
};
use eframe::egui::{
    self, Align, Layout, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, Vec2,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

const DEFAULT_MAX_INLINE_MD_IMAGES: usize = 64;
const CHECKERBOARD_CELL_SIZE: f32 = 8.0;

#[derive(Clone, Debug)]
struct MediaViewPrefs {
    /// `None` fits the image to the available pane size.
    zoom: Option<f32>,
    pixelated: bool,
    pixelated_user_override: bool,
    checkerboard: bool,
}

impl MediaViewPrefs {
    fn default_for_dimensions(width: u32, height: u32) -> Self {
        Self {
            zoom: None,
            pixelated: width > 0 && height > 0 && width.max(height) <= 256,
            pixelated_user_override: false,
            checkerboard: true,
        }
    }
}

enum PaneMediaStatus {
    Loading {
        fallback_w: u32,
        fallback_h: u32,
        file_size: u64,
    },
    Loaded {
        color_image: Arc<egui::ColorImage>,
        texture: TextureHandle,
        pixelated_loaded: bool,
        width: u32,
        height: u32,
        file_size: u64,
    },
    Error {
        file_size: u64,
        message: String,
    },
}

struct PaneMediaEntry {
    epoch: u64,
    status: PaneMediaStatus,
}

#[derive(Clone)]
pub(super) enum InlineImageStatus {
    Loading,
    Ready(TextureHandle),
    Unavailable,
}

enum InlineMdEntryStatus {
    Loading,
    Ready(TextureHandle),
    Failed,
}

struct InlineMdCacheEntry {
    epoch: u64,
    status: InlineMdEntryStatus,
    last_used_tick: u64,
}

enum DecodeRequest {
    Pane {
        doc_id: u64,
        epoch: u64,
        path: PathBuf,
        ctx: egui::Context,
    },
    InlineMd {
        key: String,
        epoch: u64,
        path: PathBuf,
        ctx: egui::Context,
    },
}

struct DecodedImagePayload {
    color_image: egui::ColorImage,
    width: u32,
    height: u32,
    file_size: u64,
}

enum DecodeResponse {
    Pane {
        doc_id: u64,
        epoch: u64,
        file_size: u64,
        result: Result<DecodedImagePayload, String>,
    },
    InlineMd {
        key: String,
        epoch: u64,
        result: Result<DecodedImagePayload, String>,
    },
}

struct MediaDecodeWorker {
    tx: Sender<DecodeRequest>,
    rx: Receiver<DecodeResponse>,
}

impl MediaDecodeWorker {
    fn spawn(pane_decodes: Arc<AtomicU64>, inline_decodes: Arc<AtomicU64>) -> Result<Self, String> {
        let (req_tx, req_rx) = mpsc::channel::<DecodeRequest>();
        let (res_tx, res_rx) = mpsc::channel::<DecodeResponse>();
        std::thread::Builder::new()
            .name("black-hole-media-decode".to_owned())
            .spawn(move || {
                while let Ok(request) = req_rx.recv() {
                    match request {
                        DecodeRequest::Pane {
                            doc_id,
                            epoch,
                            path,
                            ctx,
                        } => {
                            let (file_size, result) = decode_path_bounded(&path, &pane_decodes);
                            let _ = res_tx.send(DecodeResponse::Pane {
                                doc_id,
                                epoch,
                                file_size,
                                result,
                            });
                            ctx.request_repaint();
                        }
                        DecodeRequest::InlineMd {
                            key,
                            epoch,
                            path,
                            ctx,
                        } => {
                            let (_, result) = decode_path_bounded(&path, &inline_decodes);
                            let _ = res_tx.send(DecodeResponse::InlineMd { key, epoch, result });
                            ctx.request_repaint();
                        }
                    }
                }
            })
            .map_err(|e| format!("Falha ao iniciar worker de mídia: {e}"))?;
        Ok(Self {
            tx: req_tx,
            rx: res_rx,
        })
    }
}

pub(super) struct MediaViewerState {
    textures: HashMap<u64, PaneMediaEntry>,
    prefs: HashMap<u64, MediaViewPrefs>,
    inline_md_images: HashMap<String, InlineMdCacheEntry>,
    max_inline_md_images: usize,
    next_epoch: u64,
    access_tick: u64,
    worker: Option<MediaDecodeWorker>,
    pending_doc_metrics: Vec<(u64, u32, u32, u64)>,
    pane_decode_count: Arc<AtomicU64>,
    inline_decode_count: Arc<AtomicU64>,
    checkerboard_tex: Option<TextureHandle>,
}

impl Default for MediaViewerState {
    fn default() -> Self {
        Self::with_inline_capacity(DEFAULT_MAX_INLINE_MD_IMAGES)
    }
}

impl MediaViewerState {
    pub(super) fn with_inline_capacity(max_inline_md_images: usize) -> Self {
        Self {
            textures: HashMap::new(),
            prefs: HashMap::new(),
            inline_md_images: HashMap::new(),
            max_inline_md_images: max_inline_md_images.max(1),
            next_epoch: 0,
            access_tick: 0,
            worker: None,
            pending_doc_metrics: Vec::new(),
            pane_decode_count: Arc::new(AtomicU64::new(0)),
            inline_decode_count: Arc::new(AtomicU64::new(0)),
            checkerboard_tex: None,
        }
    }

    fn checkerboard_texture_id(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let tex = self.checkerboard_tex.get_or_insert_with(|| {
            let image = egui::ColorImage::new([2, 2], vec![RAISED, SURFACE, SURFACE, RAISED]);
            ctx.load_texture("media:checkerboard", image, TextureOptions::NEAREST_REPEAT)
        });
        tex.id()
    }

    fn alloc_epoch(&mut self) -> u64 {
        self.next_epoch = self.next_epoch.wrapping_add(1).max(1);
        self.next_epoch
    }

    fn next_access_tick(&mut self) -> u64 {
        self.access_tick = self.access_tick.wrapping_add(1).max(1);
        self.access_tick
    }

    fn ensure_worker(&mut self) -> Result<&MediaDecodeWorker, String> {
        if self.worker.is_none() {
            let worker = MediaDecodeWorker::spawn(
                Arc::clone(&self.pane_decode_count),
                Arc::clone(&self.inline_decode_count),
            )?;
            self.worker = Some(worker);
        }
        Ok(self.worker.as_ref().expect("worker initialized"))
    }

    pub(super) fn evict_doc(&mut self, doc_id: u64) {
        self.textures.remove(&doc_id);
        self.prefs.remove(&doc_id);
        self.pending_doc_metrics
            .retain(|(id, _, _, _)| *id != doc_id);
    }

    pub(super) fn clear_panes(&mut self) {
        self.textures.clear();
        self.prefs.clear();
        self.pending_doc_metrics.clear();
    }

    pub(super) fn poll_and_sync(&mut self, ctx: &egui::Context, documents: &mut [Document]) {
        self.poll_results(ctx);
        self.sync_resolved_doc_metrics(documents);
    }

    pub(super) fn sync_resolved_doc_metrics(&mut self, documents: &mut [Document]) {
        for (doc_id, width, height, file_size) in self.pending_doc_metrics.drain(..) {
            if let Some(doc) = documents.iter_mut().find(|d| d.id == doc_id)
                && let DocumentKind::Image {
                    width: doc_w,
                    height: doc_h,
                    file_size: doc_size,
                    ..
                } = &mut doc.kind
            {
                *doc_w = width;
                *doc_h = height;
                *doc_size = file_size;
            }
        }
    }

    fn poll_results(&mut self, ctx: &egui::Context) {
        let mut responses = Vec::new();
        if let Some(worker) = &self.worker {
            while let Ok(resp) = worker.rx.try_recv() {
                responses.push(resp);
            }
        }
        for resp in responses {
            match resp {
                DecodeResponse::Pane {
                    doc_id,
                    epoch,
                    file_size,
                    result,
                } => {
                    let Some(entry) = self.textures.get_mut(&doc_id) else {
                        continue;
                    };
                    if entry.epoch != epoch {
                        continue;
                    }
                    match result {
                        Ok(payload) => {
                            let prefs = self.prefs.entry(doc_id).or_insert_with(|| {
                                MediaViewPrefs::default_for_dimensions(
                                    payload.width,
                                    payload.height,
                                )
                            });
                            if !prefs.pixelated_user_override
                                && payload.width > 0
                                && payload.height > 0
                            {
                                prefs.pixelated = payload.width.max(payload.height) <= 256;
                            }
                            let want_pixelated = prefs.pixelated;
                            let color_image = Arc::new(payload.color_image);
                            let texture = ctx.load_texture(
                                format!("media:{doc_id}"),
                                egui::ImageData::Color(Arc::clone(&color_image)),
                                texture_options(want_pixelated),
                            );
                            let width = payload.width;
                            let height = payload.height;
                            let resolved_size = payload.file_size;
                            entry.status = PaneMediaStatus::Loaded {
                                color_image,
                                texture,
                                pixelated_loaded: want_pixelated,
                                width,
                                height,
                                file_size: resolved_size,
                            };
                            self.pending_doc_metrics
                                .push((doc_id, width, height, resolved_size));
                        }
                        Err(message) => {
                            entry.status = PaneMediaStatus::Error { file_size, message };
                            self.pending_doc_metrics.push((doc_id, 0, 0, file_size));
                        }
                    }
                }
                DecodeResponse::InlineMd { key, epoch, result } => {
                    let Some(entry) = self.inline_md_images.get_mut(&key) else {
                        continue;
                    };
                    if entry.epoch != epoch {
                        continue;
                    }
                    entry.status = match result {
                        Ok(payload) => {
                            let options = texture_options(payload.width.max(payload.height) <= 256);
                            let texture = ctx.load_texture(
                                format!("md-img:{key}"),
                                payload.color_image,
                                options,
                            );
                            InlineMdEntryStatus::Ready(texture)
                        }
                        Err(_) => InlineMdEntryStatus::Failed,
                    };
                }
            }
        }
    }

    fn request_pane_load(
        &mut self,
        ctx: &egui::Context,
        doc_id: u64,
        path: &Path,
        fallback_w: u32,
        fallback_h: u32,
        fallback_size: u64,
    ) {
        let epoch = self.alloc_epoch();
        self.textures.insert(
            doc_id,
            PaneMediaEntry {
                epoch,
                status: PaneMediaStatus::Loading {
                    fallback_w,
                    fallback_h,
                    file_size: fallback_size,
                },
            },
        );
        let send_result = match self.ensure_worker() {
            Ok(worker) => worker
                .tx
                .send(DecodeRequest::Pane {
                    doc_id,
                    epoch,
                    path: path.to_path_buf(),
                    ctx: ctx.clone(),
                })
                .map_err(|_| "Worker de decodificação indisponível.".to_owned()),
            Err(message) => Err(message),
        };
        if let Err(message) = send_result {
            self.worker = None;
            if let Some(entry) = self.textures.get_mut(&doc_id) {
                entry.status = PaneMediaStatus::Error {
                    file_size: fallback_size,
                    message,
                };
            }
        }
    }

    fn evict_one_lru_inline(&mut self) {
        if let Some(lru_key) = self
            .inline_md_images
            .iter()
            .min_by_key(|(_, entry)| entry.last_used_tick)
            .map(|(k, _)| k.clone())
        {
            self.inline_md_images.remove(&lru_key);
        }
    }

    pub(super) fn peek_inline_image(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        touch_lru: bool,
    ) -> Option<InlineImageStatus> {
        self.poll_results(ctx);
        let key = normalized_path_key(path);
        let tick = touch_lru.then(|| self.next_access_tick());
        let entry = self.inline_md_images.get_mut(&key)?;
        if let Some(tick) = tick {
            entry.last_used_tick = tick;
        }
        Some(match &entry.status {
            InlineMdEntryStatus::Loading => InlineImageStatus::Loading,
            InlineMdEntryStatus::Ready(tex) => InlineImageStatus::Ready(tex.clone()),
            InlineMdEntryStatus::Failed => InlineImageStatus::Unavailable,
        })
    }

    pub(super) fn load_inline_image(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
    ) -> InlineImageStatus {
        self.poll_results(ctx);
        let key = normalized_path_key(path);
        let tick = self.next_access_tick();
        if let Some(entry) = self.inline_md_images.get_mut(&key) {
            entry.last_used_tick = tick;
            return match &entry.status {
                InlineMdEntryStatus::Loading => InlineImageStatus::Loading,
                InlineMdEntryStatus::Ready(tex) => InlineImageStatus::Ready(tex.clone()),
                InlineMdEntryStatus::Failed => InlineImageStatus::Unavailable,
            };
        }

        if self.inline_md_images.len() >= self.max_inline_md_images {
            self.evict_one_lru_inline();
        }

        let epoch = self.alloc_epoch();
        self.inline_md_images.insert(
            key.clone(),
            InlineMdCacheEntry {
                epoch,
                status: InlineMdEntryStatus::Loading,
                last_used_tick: tick,
            },
        );

        let send_ok = match self.ensure_worker() {
            Ok(worker) => worker
                .tx
                .send(DecodeRequest::InlineMd {
                    key: key.clone(),
                    epoch,
                    path: path.to_path_buf(),
                    ctx: ctx.clone(),
                })
                .is_ok(),
            Err(_) => false,
        };
        if !send_ok {
            self.worker = None;
            if let Some(entry) = self.inline_md_images.get_mut(&key) {
                entry.status = InlineMdEntryStatus::Failed;
            }
            return InlineImageStatus::Unavailable;
        }
        InlineImageStatus::Loading
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_image_pane(
        &mut self,
        ui: &mut egui::Ui,
        pane_id: u64,
        doc_id: u64,
        path: &Path,
        display_path: &str,
        format: &str,
        fallback_w: u32,
        fallback_h: u32,
        fallback_size: u64,
    ) {
        self.poll_results(ui.ctx());

        self.prefs
            .entry(doc_id)
            .or_insert_with(|| MediaViewPrefs::default_for_dimensions(fallback_w, fallback_h));

        if !self.textures.contains_key(&doc_id) {
            self.request_pane_load(
                ui.ctx(),
                doc_id,
                path,
                fallback_w,
                fallback_h,
                fallback_size,
            );
        }

        let (w, h, file_size, is_loading) = match self.textures.get(&doc_id).map(|e| &e.status) {
            Some(PaneMediaStatus::Loaded {
                width,
                height,
                file_size,
                ..
            }) => (*width, *height, *file_size, false),
            Some(PaneMediaStatus::Loading {
                fallback_w: lw,
                fallback_h: lh,
                file_size,
            }) => (
                if *lw > 0 { *lw } else { fallback_w },
                if *lh > 0 { *lh } else { fallback_h },
                if *file_size > 0 {
                    *file_size
                } else {
                    fallback_size
                },
                true,
            ),
            Some(PaneMediaStatus::Error { file_size, .. }) => (0, 0, *file_size, false),
            None => (fallback_w, fallback_h, fallback_size, true),
        };

        let mut reload_clicked = false;
        let mut open_sys_clicked = false;
        let mut reveal_clicked = false;

        let prefs = self
            .prefs
            .get_mut(&doc_id)
            .expect("media prefs initialized");

        // Top toolbar
        egui::Frame::new()
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .inner_margin(egui::Margin::symmetric(12, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    icons::draw_inline(ui, Icon::FileImage, 16.0, SECONDARY);
                    let meta_text = if w > 0 && h > 0 {
                        format!("{format} · {w}×{h} px · {}", format_file_size(file_size))
                    } else if is_loading {
                        format!("{format} · Carregando... · {}", format_file_size(file_size))
                    } else {
                        format!("{format} · {}", format_file_size(file_size))
                    };
                    ui.label(RichText::new(meta_text).size(12.0).color(SECONDARY));
                    ui.separator();

                    let zoom_label = match prefs.zoom {
                        None => "Ajustar".to_owned(),
                        Some(z) => format!("{:.0}%", z * 100.0),
                    };
                    if toolbar_btn(ui, "−", false, "Diminuir zoom").clicked() {
                        let cur = prefs.zoom.unwrap_or(1.0);
                        prefs.zoom = Some((cur / 1.25).clamp(0.1, 16.0));
                    }
                    ui.label(RichText::new(zoom_label).monospace().size(12.0).color(TEXT));
                    if toolbar_btn(ui, "+", false, "Aumentar zoom").clicked() {
                        let cur = prefs.zoom.unwrap_or(1.0);
                        prefs.zoom = Some((cur * 1.25).clamp(0.1, 16.0));
                    }
                    if toolbar_btn(ui, "Ajustar", prefs.zoom.is_none(), "Ajustar à janela")
                        .clicked()
                    {
                        prefs.zoom = None;
                    }
                    if toolbar_btn(
                        ui,
                        "100%",
                        prefs.zoom.is_some_and(|z| (z - 1.0).abs() < 0.01),
                        "Tamanho real (1:1)",
                    )
                    .clicked()
                    {
                        prefs.zoom = Some(1.0);
                    }
                    ui.separator();
                    if toolbar_btn(
                        ui,
                        if prefs.pixelated { "Pixelado" } else { "Suave" },
                        prefs.pixelated,
                        "Alternar filtro nítido (pixel art) / suave",
                    )
                    .clicked()
                    {
                        prefs.pixelated = !prefs.pixelated;
                        prefs.pixelated_user_override = true;
                    }
                    if toolbar_btn(
                        ui,
                        "Fundo",
                        prefs.checkerboard,
                        "Mostrar/ocultar grade de transparência",
                    )
                    .clicked()
                    {
                        prefs.checkerboard = !prefs.checkerboard;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if toolbar_btn(
                            ui,
                            "Abrir no sistema",
                            false,
                            "Abrir com o visualizador padrão",
                        )
                        .clicked()
                        {
                            open_sys_clicked = true;
                        }
                        if toolbar_btn(ui, "Pasta", false, "Mostrar no Explorador de Arquivos")
                            .clicked()
                        {
                            reveal_clicked = true;
                        }
                        if toolbar_btn(ui, "Recarregar", false, "Recarregar imagem do disco")
                            .clicked()
                        {
                            reload_clicked = true;
                        }
                    });
                });
            });

        // Subtle relative path strip
        egui::Frame::new()
            .fill(CANVAS)
            .inner_margin(egui::Margin::symmetric(12, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(display_path)
                        .monospace()
                        .size(12.0)
                        .color(MUTED),
                );
            });

        // Apply filter change directly from the cached in-memory ColorImage without touching disk.
        let want_pixelated = self.prefs.get(&doc_id).is_some_and(|p| p.pixelated);
        if let Some(entry) = self.textures.get_mut(&doc_id)
            && let PaneMediaStatus::Loaded {
                color_image,
                texture,
                pixelated_loaded,
                ..
            } = &mut entry.status
            && *pixelated_loaded != want_pixelated
        {
            texture.set(
                egui::ImageData::Color(Arc::clone(color_image)),
                texture_options(want_pixelated),
            );
            *pixelated_loaded = want_pixelated;
        }

        let zoom_opt = self.prefs.get(&doc_id).and_then(|p| p.zoom);
        let checkerboard = self.prefs.get(&doc_id).is_none_or(|p| p.checkerboard);
        let canvas_avail = ui.available_size();

        let render_state = match self.textures.get(&doc_id).map(|e| &e.status) {
            Some(PaneMediaStatus::Loaded { texture, .. }) => Ok(Some(texture.clone())),
            Some(PaneMediaStatus::Error { message, .. }) => Err(message.clone()),
            Some(PaneMediaStatus::Loading { .. }) | None => Ok(None),
        };

        match render_state {
            Err(err) => {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        icons::draw_inline(ui, Icon::StatusError, 28.0, ERROR);
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Não foi possível decodificar a imagem")
                                .size(14.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(4.0);
                        ui.label(RichText::new(err).size(12.0).color(SECONDARY));
                    });
                });
            }
            Ok(None) => {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Spinner::new().size(24.0).color(ACCENT));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Carregando imagem...")
                                .size(14.0)
                                .strong()
                                .color(TEXT),
                        );
                        if file_size > 0 {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "{format} · {}",
                                    format_file_size(file_size)
                                ))
                                .size(12.0)
                                .color(SECONDARY),
                            );
                        }
                    });
                });
            }
            Ok(Some(tex)) => {
                let native = tex.size_vec2();
                let draw_size = match zoom_opt {
                    Some(z) => native * z,
                    None => {
                        let max_w = (canvas_avail.x - 40.0).max(40.0);
                        let max_h = (canvas_avail.y - 40.0).max(40.0);
                        if native.x > 0.0 && native.y > 0.0 {
                            let fit = (max_w / native.x).min(max_h / native.y);
                            // Upscale tiny pixel art slightly up to 8x when fitting, avoid blurring huge images
                            let clamped_fit = if native.x.max(native.y) <= 128.0 {
                                fit.min(8.0)
                            } else {
                                fit.min(1.0)
                            };
                            native * clamped_fit.max(0.05)
                        } else {
                            Vec2::splat(100.0)
                        }
                    }
                };

                let checker_tex_id = checkerboard.then(|| self.checkerboard_texture_id(ui.ctx()));

                egui::ScrollArea::both()
                    .id_salt(("media-scroll", pane_id, doc_id))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let min_w = ui.available_width().max(draw_size.x + 32.0);
                        let min_h = ui.available_height().max(draw_size.y + 32.0);
                        let (bg_rect, _) =
                            ui.allocate_exact_size(Vec2::new(min_w, min_h), Sense::hover());
                        ui.painter().rect_filled(bg_rect, 0.0, EDITOR);
                        let img_rect = Rect::from_center_size(bg_rect.center(), draw_size);
                        if let Some(tex_id) = checker_tex_id {
                            draw_checkerboard(ui.painter(), img_rect, tex_id);
                        }
                        ui.painter().rect_stroke(
                            img_rect.expand(1.0),
                            0.0,
                            Stroke::new(1.0, BORDER),
                            egui::StrokeKind::Outside,
                        );
                        ui.put(img_rect, egui::Image::new((tex.id(), draw_size)));
                    });
            }
        }

        if reload_clicked {
            self.request_pane_load(ui.ctx(), doc_id, path, w, h, file_size);
            ui.ctx().request_repaint();
        }
        if open_sys_clicked {
            let _ = open_with_system(path);
        }
        if reveal_clicked {
            let _ = reveal_in_explorer(path);
        }
    }

    #[cfg(test)]
    pub(super) fn trigger_reload_for_test(
        &mut self,
        ctx: &egui::Context,
        doc_id: u64,
        path: &Path,
    ) {
        let (w, h, size) = match self.textures.get(&doc_id).map(|e| &e.status) {
            Some(PaneMediaStatus::Loaded {
                width,
                height,
                file_size,
                ..
            }) => (*width, *height, *file_size),
            Some(PaneMediaStatus::Loading {
                fallback_w,
                fallback_h,
                file_size,
            }) => (*fallback_w, *fallback_h, *file_size),
            Some(PaneMediaStatus::Error { file_size, .. }) => (0, 0, *file_size),
            None => (0, 0, 0),
        };
        self.request_pane_load(ctx, doc_id, path, w, h, size);
    }

    #[cfg(test)]
    pub(super) fn toggle_pixelated_for_test(&mut self, doc_id: u64) {
        if let Some(prefs) = self.prefs.get_mut(&doc_id) {
            prefs.pixelated = !prefs.pixelated;
            prefs.pixelated_user_override = true;
        }
    }

    #[cfg(test)]
    pub(super) fn set_zoom_for_test(&mut self, doc_id: u64, zoom: Option<f32>) {
        if let Some(prefs) = self.prefs.get_mut(&doc_id) {
            prefs.zoom = zoom.map(|z| z.clamp(0.1, 16.0));
        }
    }

    #[cfg(test)]
    pub(super) fn toggle_checkerboard_for_test(&mut self, doc_id: u64) {
        if let Some(prefs) = self.prefs.get_mut(&doc_id) {
            prefs.checkerboard = !prefs.checkerboard;
        }
    }

    #[cfg(test)]
    pub(super) fn checkerboard_texture_id_for_test(&self) -> Option<egui::TextureId> {
        self.checkerboard_tex.as_ref().map(TextureHandle::id)
    }

    #[cfg(test)]
    pub(super) fn pane_decode_count(&self) -> u64 {
        self.pane_decode_count.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(super) fn inline_decode_count(&self) -> u64 {
        self.inline_decode_count.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(super) fn inline_cache_len(&self) -> usize {
        self.inline_md_images.len()
    }

    #[cfg(test)]
    pub(super) fn inline_cache_contains(&self, path: &Path) -> bool {
        self.inline_md_images
            .contains_key(&normalized_path_key(path))
    }

    #[cfg(test)]
    pub(super) fn pane_loaded_state(&self, doc_id: u64) -> Option<(u32, u32, bool)> {
        match self.textures.get(&doc_id).map(|e| &e.status) {
            Some(PaneMediaStatus::Loaded {
                width,
                height,
                pixelated_loaded,
                ..
            }) => Some((*width, *height, *pixelated_loaded)),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn pane_is_loading(&self, doc_id: u64) -> bool {
        matches!(
            self.textures.get(&doc_id).map(|e| &e.status),
            Some(PaneMediaStatus::Loading { .. })
        )
    }

    #[cfg(test)]
    pub(super) fn pane_error(&self, doc_id: u64) -> Option<&str> {
        match self.textures.get(&doc_id).map(|e| &e.status) {
            Some(PaneMediaStatus::Error { message, .. }) => Some(message.as_str()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn has_pane_entry(&self, doc_id: u64) -> bool {
        self.textures.contains_key(&doc_id)
    }

    pub(super) fn render_binary_pane(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        display_path: &str,
        extension: &str,
        file_size: u64,
    ) {
        let mut open_sys = false;
        let mut reveal = false;
        ui.centered_and_justified(|ui| {
            egui::Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(12.0)
                .inner_margin(egui::Margin::symmetric(24, 24))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        let icon = match extension.to_ascii_lowercase().as_str() {
                            "zip" | "jar" | "7z" | "rar" | "tar" | "gz" => Icon::Archive,
                            _ => Icon::File,
                        };
                        icons::draw_inline(ui, icon, 36.0, ACCENT);
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(format!("Arquivo {extension}"))
                                .size(16.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(display_path)
                                .monospace()
                                .size(12.0)
                                .color(SECONDARY),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("Tamanho: {}", format_file_size(file_size)))
                                .size(12.0)
                                .color(MUTED),
                        );
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Abrir no sistema").strong().color(CANVAS),
                                    )
                                    .fill(ACCENT)
                                    .corner_radius(8.0)
                                    .min_size(Vec2::new(0.0, 32.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                open_sys = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Mostrar na pasta").color(TEXT),
                                    )
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .corner_radius(8.0)
                                    .min_size(Vec2::new(0.0, 32.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                reveal = true;
                            }
                        });
                    });
                });
        });

        if open_sys {
            let _ = open_with_system(path);
        }
        if reveal {
            let _ = reveal_in_explorer(path);
        }
    }
}

fn toolbar_btn(ui: &mut egui::Ui, label: &str, active: bool, tooltip: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).color(if active {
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
        .min_size(Vec2::new(0.0, 24.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(tooltip)
}

pub(super) fn draw_checkerboard(painter: &egui::Painter, rect: Rect, tex_id: egui::TextureId) {
    if !rect.is_finite() {
        return;
    }
    let vis = rect.intersect(painter.clip_rect());
    if !vis.is_finite() || !vis.is_positive() {
        return;
    }
    let period = CHECKERBOARD_CELL_SIZE * 2.0;
    let u0_raw = (vis.left() - rect.left()) / period;
    let u_shift = u0_raw.floor();
    let v0_raw = (vis.top() - rect.top()) / period;
    let v_shift = v0_raw.floor();
    let uv = Rect::from_min_max(
        egui::pos2(u0_raw - u_shift, v0_raw - v_shift),
        egui::pos2(
            (vis.right() - rect.left()) / period - u_shift,
            (vis.bottom() - rect.top()) / period - v_shift,
        ),
    );
    painter.image(tex_id, vis, uv, egui::Color32::WHITE);
}

fn texture_options(pixelated: bool) -> TextureOptions {
    if pixelated {
        TextureOptions::NEAREST
    } else {
        TextureOptions::LINEAR
    }
}

fn decode_path_bounded(
    path: &Path,
    decode_counter: &AtomicU64,
) -> (u64, Result<DecodedImagePayload, String>) {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) => return (0, Err(format!("Falha ao ler imagem: {err}"))),
    };
    if !meta.is_file() {
        return (0, Err("O caminho não é um arquivo de imagem.".to_owned()));
    }
    let file_size = meta.len();
    if file_size > MAX_IMAGE_BYTES {
        return (
            file_size,
            Err(format!(
                "A imagem excede o limite de prévia ({}).",
                format_file_size(MAX_IMAGE_BYTES)
            )),
        );
    }
    decode_counter.fetch_add(1, Ordering::Relaxed);
    match decode_image_to_color_image(path) {
        Ok((color_image, width, height)) => (
            file_size,
            Ok(DecodedImagePayload {
                color_image,
                width,
                height,
                file_size,
            }),
        ),
        Err(err) => (file_size, Err(err)),
    }
}

fn decode_image_to_color_image(path: &Path) -> Result<(egui::ColorImage, u32, u32), String> {
    let img = image::open(path).map_err(|e| format!("Falha ao ler imagem: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let pixels = rgba.into_raw();
    Ok((
        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
        w,
        h,
    ))
}

pub(super) fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(windows)]
fn shell_execute_open(target: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: isize,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> isize;
    }
    let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
    let file: Vec<u16> = OsStr::new(target).encode_wide().chain(Some(0)).collect();
    // SAFETY: NUL-terminated UTF-16 buffers remain alive for the synchronous ShellExecuteW call.
    let result = unsafe {
        ShellExecuteW(
            0,
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        )
    };
    if result <= 32 {
        Err(format!("Falha ao abrir no sistema (código {result})."))
    } else {
        Ok(())
    }
}

pub(super) fn open_with_system(path: &Path) -> Result<(), String> {
    let clean = clean_display_path(path);
    #[cfg(windows)]
    {
        shell_execute_open(&clean)
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(&clean)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Falha ao abrir no sistema: {e}"))
    }
}

pub(super) fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let clean = clean_display_path(path);
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(format!("/select,{clean}"))
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Falha ao abrir pasta: {e}"))
    }
    #[cfg(not(windows))]
    {
        let target = Path::new(&clean).parent().unwrap_or(Path::new(&clean));
        std::process::Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Falha ao abrir pasta: {e}"))
    }
}

pub(super) fn open_url_safely(url: &str) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Apenas links http:// ou https:// são abertos externamente.".to_owned());
    }
    #[cfg(windows)]
    {
        shell_execute_open(url)
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Falha ao abrir link: {e}"))
    }
}

use crate::{
    documents::{MAX_IMAGE_BYTES, clean_display_path},
    icons::{self, Icon},
    theme::{ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SURFACE, TEXT},
};
use eframe::egui::{
    self, Align, Color32, Layout, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions,
    Vec2,
};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

const MAX_INLINE_MD_IMAGES: usize = 24;

#[derive(Clone, Debug)]
struct MediaViewPrefs {
    /// `None` fits the image to the available pane size.
    zoom: Option<f32>,
    pixelated: bool,
    checkerboard: bool,
}

impl MediaViewPrefs {
    fn default_for_dimensions(width: u32, height: u32) -> Self {
        Self {
            zoom: None,
            pixelated: width > 0 && height > 0 && width.max(height) <= 256,
            checkerboard: true,
        }
    }
}

struct CachedMediaTexture {
    texture: Option<TextureHandle>,
    pixelated_loaded: bool,
    width: u32,
    height: u32,
    file_size: u64,
    modified_at: Option<SystemTime>,
    error: Option<String>,
}

#[derive(Default)]
pub(super) struct MediaViewerState {
    textures: HashMap<u64, CachedMediaTexture>,
    prefs: HashMap<u64, MediaViewPrefs>,
    inline_md_images: HashMap<String, Option<TextureHandle>>,
}

impl MediaViewerState {
    pub(super) fn evict_doc(&mut self, doc_id: u64) {
        self.textures.remove(&doc_id);
        self.prefs.remove(&doc_id);
    }

    pub(super) fn load_inline_image(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
    ) -> Option<TextureHandle> {
        let key = clean_display_path(path);
        if let Some(cached) = self.inline_md_images.get(&key) {
            return cached.clone();
        }
        if self.inline_md_images.len() >= MAX_INLINE_MD_IMAGES {
            self.inline_md_images.clear();
        }
        let loaded = decode_image_to_color_image(path)
            .ok()
            .map(|(color_img, w, h)| {
                let options = if w.max(h) <= 256 {
                    TextureOptions::NEAREST
                } else {
                    TextureOptions::LINEAR
                };
                ctx.load_texture(format!("md-img:{key}"), color_img, options)
            });
        self.inline_md_images.insert(key, loaded.clone());
        loaded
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
        let disk_mtime = fs::metadata(path).ok().and_then(|m| m.modified().ok());
        let needs_load = match self.textures.get(&doc_id) {
            None => true,
            Some(cached) => cached.modified_at != disk_mtime,
        };

        let prefs = self
            .prefs
            .entry(doc_id)
            .or_insert_with(|| MediaViewPrefs::default_for_dimensions(fallback_w, fallback_h));
        let want_pixelated = prefs.pixelated;

        let needs_reload = needs_load
            || self
                .textures
                .get(&doc_id)
                .is_some_and(|c| c.texture.is_some() && c.pixelated_loaded != want_pixelated);

        if needs_reload {
            let entry = load_media_texture(ui.ctx(), doc_id, path, want_pixelated, disk_mtime);
            if entry.width > 0 && entry.height > 0 && needs_load {
                prefs.pixelated = entry.width.max(entry.height) <= 256;
            }
            self.textures.insert(doc_id, entry);
        }

        let cached = self.textures.get(&doc_id).expect("media texture cached");
        let w = if cached.width > 0 {
            cached.width
        } else {
            fallback_w
        };
        let h = if cached.height > 0 {
            cached.height
        } else {
            fallback_h
        };
        let file_size = if cached.file_size > 0 {
            cached.file_size
        } else {
            fallback_size
        };

        let mut reload_clicked = false;
        let mut open_sys_clicked = false;
        let mut reveal_clicked = false;

        // Top toolbar
        egui::Frame::new()
            .fill(Color32::from_rgb(18, 26, 36))
            .stroke(Stroke::new(1.0, BORDER.gamma_multiply(0.75)))
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    icons::draw_inline(ui, Icon::FileImage, 14.0, Color32::from_rgb(138, 212, 184));
                    ui.label(
                        RichText::new(format!(
                            "{format} · {w}×{h} px · {}",
                            format_file_size(file_size)
                        ))
                        .size(11.5)
                        .color(SECONDARY),
                    );
                    ui.separator();

                    let zoom_label = match prefs.zoom {
                        None => "Ajustar".to_owned(),
                        Some(z) => format!("{:.0}%", z * 100.0),
                    };
                    if toolbar_btn(ui, "−", false, "Diminuir zoom").clicked() {
                        let cur = prefs.zoom.unwrap_or(1.0);
                        prefs.zoom = Some((cur / 1.25).clamp(0.1, 16.0));
                    }
                    ui.label(RichText::new(zoom_label).monospace().size(11.0).color(TEXT));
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
            .fill(Color32::from_rgb(15, 22, 30))
            .inner_margin(egui::Margin::symmetric(10, 3))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(display_path)
                        .monospace()
                        .size(10.5)
                        .color(MUTED),
                );
            });

        let texture_opt = self.textures.get(&doc_id).and_then(|c| c.texture.clone());
        let error_opt = self.textures.get(&doc_id).and_then(|c| c.error.clone());
        let zoom_opt = self.prefs.get(&doc_id).and_then(|p| p.zoom);
        let checkerboard = self.prefs.get(&doc_id).is_none_or(|p| p.checkerboard);

        let canvas_avail = ui.available_size();
        if let Some(err) = error_opt {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    icons::draw_inline(ui, Icon::StatusError, 28.0, ERROR);
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Não foi possível decodificar a imagem.")
                            .size(14.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).size(12.0).color(SECONDARY));
                });
            });
        } else if let Some(tex) = texture_opt {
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
                    if checkerboard {
                        draw_checkerboard(ui.painter(), img_rect);
                    }
                    ui.painter().rect_stroke(
                        img_rect.expand(1.0),
                        2.0,
                        Stroke::new(1.0, BORDER),
                        egui::StrokeKind::Outside,
                    );
                    ui.put(img_rect, egui::Image::new((tex.id(), draw_size)));
                });
        }

        if reload_clicked {
            self.textures.remove(&doc_id);
        }
        if open_sys_clicked {
            let _ = open_with_system(path);
        }
        if reveal_clicked {
            let _ = reveal_in_explorer(path);
        }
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
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(28, 24))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        let icon = match extension.to_ascii_lowercase().as_str() {
                            "zip" | "jar" | "7z" | "rar" | "tar" | "gz" => Icon::Archive,
                            _ => Icon::File,
                        };
                        icons::draw_inline(ui, icon, 36.0, ACCENT);
                        ui.add_space(10.0);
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
                                .size(11.5)
                                .color(SECONDARY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("Tamanho: {}", format_file_size(file_size)))
                                .size(12.0)
                                .color(MUTED),
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Abrir no sistema").strong().color(CANVAS),
                                    )
                                    .fill(ACCENT)
                                    .corner_radius(6.0),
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
                                    .corner_radius(6.0),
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
        egui::Button::new(RichText::new(label).size(11.0).color(if active {
            ACCENT
        } else {
            SECONDARY
        }))
        .fill(if active {
            Color32::from_rgb(31, 61, 76)
        } else {
            SURFACE
        })
        .stroke(Stroke::new(
            1.0,
            if active {
                ACCENT.gamma_multiply(0.8)
            } else {
                BORDER.gamma_multiply(0.75)
            },
        ))
        .corner_radius(4.0)
        .min_size(Vec2::new(0.0, 21.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(tooltip)
}

fn draw_checkerboard(painter: &egui::Painter, rect: Rect) {
    let cell = 10.0_f32;
    let light = Color32::from_rgb(48, 60, 72);
    let dark = Color32::from_rgb(31, 41, 51);
    painter.rect_filled(rect, 0.0, dark);
    let cols = (rect.width() / cell).ceil() as i32;
    let rows = (rect.height() / cell).ceil() as i32;
    for r in 0..rows {
        for c in 0..cols {
            if (r + c) % 2 == 0 {
                let x0 = rect.left() + c as f32 * cell;
                let y0 = rect.top() + r as f32 * cell;
                let x1 = (x0 + cell).min(rect.right());
                let y1 = (y0 + cell).min(rect.bottom());
                painter.rect_filled(
                    Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1)),
                    0.0,
                    light,
                );
            }
        }
    }
}

fn load_media_texture(
    ctx: &egui::Context,
    doc_id: u64,
    path: &Path,
    pixelated: bool,
    modified_at: Option<SystemTime>,
) -> CachedMediaTexture {
    let file_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if file_size > MAX_IMAGE_BYTES {
        return CachedMediaTexture {
            texture: None,
            pixelated_loaded: pixelated,
            width: 0,
            height: 0,
            file_size,
            modified_at,
            error: Some(format!(
                "A imagem excede o limite de prévia ({}).",
                format_file_size(MAX_IMAGE_BYTES)
            )),
        };
    }
    match decode_image_to_color_image(path) {
        Ok((color_img, width, height)) => {
            let options = if pixelated {
                TextureOptions::NEAREST
            } else {
                TextureOptions::LINEAR
            };
            let texture = ctx.load_texture(format!("media:{doc_id}"), color_img, options);
            CachedMediaTexture {
                texture: Some(texture),
                pixelated_loaded: pixelated,
                width,
                height,
                file_size,
                modified_at,
                error: None,
            }
        }
        Err(err) => CachedMediaTexture {
            texture: None,
            pixelated_loaded: pixelated,
            width: 0,
            height: 0,
            file_size,
            modified_at,
            error: Some(err),
        },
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

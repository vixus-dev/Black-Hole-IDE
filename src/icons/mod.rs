mod files;
mod java;
mod nav;
mod status;
#[cfg(test)]
mod tests;

use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

const BASE_ICON_BOX: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Files,
    Search,
    Console,
    Settings,
    Plus,
    Close,
    #[allow(dead_code)]
    Save,
    Folder,
    Project,
    Workspace,
    Cluster,
    Package,
    File,
    Code,
    Play,
    Stop,
    StatusActive,
    StatusStopped,
    StatusError,
    Copy,
    Paste,
    Import,
    Refresh,
    Export,
    Archive,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    JavaClass,
    JavaAbstractClass,
    JavaInterface,
    JavaRecord,
    JavaEnum,
    Trash,
    RemoveFromWorkspace,
    Check,
    FileJava,
    FileXml,
    FileJson,
    FileMarkdown,
    FileConfig,
    FileImage,
    SymbolMethod,
    SymbolField,
    SymbolVariable,
    SymbolParameter,
    SymbolKeyword,
    SymbolConstant,
    TemplatePrefix,
    TemplatePostfix,
    LayoutGrid,
    #[allow(dead_code)]
    Grip,
}

pub(super) struct IconDrawCtx<'a> {
    pub(super) painter: &'a egui::Painter,
    pub(super) c: Pos2,
    pub(super) scale: f32,
    pub(super) color: Color32,
    pub(super) stroke: Stroke,
}

impl IconDrawCtx<'_> {
    pub(super) fn p(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.c.x + x * self.scale, self.c.y + y * self.scale)
    }

    pub(super) fn line(&self, points: &[(f32, f32)]) {
        self.painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| self.p(x, y)).collect(),
            self.stroke,
        ));
    }
}

/// Paints a crisp vector icon scaled proportionally to `rect`'s smallest side.
pub fn draw(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    let scale = side / BASE_ICON_BOX;
    let stroke_w = (1.5 * scale.sqrt()).clamp(1.2, 2.0);
    let ctx = IconDrawCtx {
        painter,
        c: rect.center(),
        scale,
        color,
        stroke: Stroke::new(stroke_w, color),
    };

    if nav::draw(&ctx, icon)
        || files::draw(&ctx, icon)
        || java::draw(&ctx, icon)
        || status::draw(&ctx, icon)
    {
        return;
    }
    let _ = icon;
}

/// Allocates a `size`x`size` hover box and paints the scaled vector icon inside it.
pub fn draw_inline(ui: &mut Ui, icon: Icon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    draw(ui.painter(), rect, icon, color);
}

/// Allocates a compact square button with a subtle hover pill and centered icon.
pub fn small_button(
    ui: &mut Ui,
    icon: Icon,
    tooltip: &str,
    button_size: f32,
    icon_color: Color32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(button_size), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip));
    if response.is_pointer_button_down_on() || response.hovered() {
        let radius = (button_size * 0.25).round().clamp(2.0, 6.0) as u8;
        let fill = if response.is_pointer_button_down_on() {
            Color32::from_white_alpha(38)
        } else {
            Color32::from_white_alpha(24)
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(radius), fill);
    }
    draw(ui.painter(), rect, icon, icon_color);
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

pub fn button(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    let response = ui.add(
        egui::Button::new("")
            .min_size(Vec2::splat(32.))
            .selected(selected),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let icon_rect = Rect::from_center_size(response.rect.center(), Vec2::splat(BASE_ICON_BOX));
    draw(
        ui.painter(),
        icon_rect,
        icon,
        if selected {
            theme::ACCENT
        } else {
            theme::SECONDARY
        },
    );
    response.on_hover_text(label)
}

pub fn window_icon() -> egui::IconData {
    let (width, height, rgba) = decode_logo_rgba();
    egui::IconData {
        rgba,
        width,
        height,
    }
}

const LOGO_PNG: &[u8] = include_bytes!("../../assets/logo.png");
#[cfg(test)]
const LOGO_SVG: &str = include_str!("../../assets/logo.svg");

fn decode_logo_rgba() -> (u32, u32, Vec<u8>) {
    let image = image::load_from_memory_with_format(LOGO_PNG, image::ImageFormat::Png)
        .expect("assets/logo.png deve ser um PNG válido")
        .into_rgba8();
    let (width, height) = image.dimensions();
    (width, height, image.into_raw())
}

fn logo_color_image() -> egui::ColorImage {
    static CACHE: std::sync::OnceLock<(u32, u32, Vec<u8>)> = std::sync::OnceLock::new();
    let (width, height, rgba) = CACHE.get_or_init(decode_logo_rgba);
    egui::ColorImage::from_rgba_unmultiplied([*width as usize, *height as usize], rgba)
}

pub fn logo(ui: &mut Ui, size: f32) -> Response {
    let (r, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let key = egui::Id::unique("black_hole_logo_texture");
    let texture = ui
        .ctx()
        .data(|d| d.get_temp::<egui::TextureHandle>(key))
        .unwrap_or_else(|| {
            let tex = ui.ctx().load_texture(
                "black-hole-logo",
                logo_color_image(),
                egui::TextureOptions::LINEAR,
            );
            ui.ctx().data_mut(|d| d.insert_temp(key, tex.clone()));
            tex
        });
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    ui.painter().image(texture.id(), r, uv, Color32::WHITE);
    response
}

use crate::theme;
use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};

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
    JavaClass,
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
    SymbolVariable,
    LayoutGrid,
    #[allow(dead_code)]
    Grip,
}

/// Paints a crisp vector icon scaled proportionally to `rect`'s smallest side.
pub fn draw(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    let scale = side / BASE_ICON_BOX;
    let stroke_w = (1.4 * scale.sqrt()).clamp(1.15, 2.0);
    let stroke = Stroke::new(stroke_w, color);
    let c = rect.center();
    let p = |x: f32, y: f32| Pos2::new(c.x + x * scale, c.y + y * scale);
    let line = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| p(x, y)).collect(),
            stroke,
        ));
    };
    match icon {
        Icon::Files => {
            line(&[
                (-3.5, -8.0),
                (4.5, -8.0),
                (7.5, -5.0),
                (7.5, 5.5),
                (-3.5, 5.5),
                (-3.5, -8.0),
            ]);
            line(&[(-7.5, -4.0), (-7.5, 8.0), (3.5, 8.0)]);
        }
        Icon::Search => {
            let search_stroke = Stroke::new((1.5 * scale.sqrt()).clamp(1.15, 2.1), color);
            painter.circle_stroke(p(-2.0, -2.0), 5.0 * scale, search_stroke);
            line(&[(1.5, 1.5), (7.0, 7.0)]);
        }
        Icon::Console => {
            line(&[
                (-8.0, -6.5),
                (8.0, -6.5),
                (8.0, 6.5),
                (-8.0, 6.5),
                (-8.0, -6.5),
            ]);
            line(&[(-5.0, -2.5), (-2.0, 0.5), (-5.0, 3.5)]);
            line(&[(1.0, 3.5), (5.0, 3.5)]);
        }
        Icon::Settings => {
            painter.circle_stroke(c, 5.0 * scale, stroke);
            painter.circle_stroke(c, 2.0 * scale, stroke);
            for a in 0..8 {
                let a = a as f32 * std::f32::consts::TAU / 8.0;
                line(&[
                    (a.cos() * 6.0, a.sin() * 6.0),
                    (a.cos() * 8.0, a.sin() * 8.0),
                ]);
            }
        }
        Icon::Plus => {
            line(&[(-5.0, 0.0), (5.0, 0.0)]);
            line(&[(0.0, -5.0), (0.0, 5.0)]);
        }
        Icon::Close => {
            line(&[(-4.5, -4.5), (4.5, 4.5)]);
            line(&[(-4.5, 4.5), (4.5, -4.5)]);
        }
        Icon::Save => {
            line(&[
                (-7.0, -7.0),
                (5.0, -7.0),
                (7.0, -5.0),
                (7.0, 7.0),
                (-7.0, 7.0),
                (-7.0, -7.0),
            ]);
            line(&[(-3.0, -7.0), (-3.0, -1.0), (3.0, -1.0), (3.0, -7.0)]);
            line(&[(-3.0, 7.0), (-3.0, 3.0), (3.0, 3.0), (3.0, 7.0)]);
        }
        Icon::Folder => {
            line(&[
                (-8.0, -6.0),
                (-2.0, -6.0),
                (0.0, -4.0),
                (8.0, -4.0),
                (8.0, 6.0),
                (-8.0, 6.0),
                (-8.0, -6.0),
            ]);
        }
        Icon::Project => {
            line(&[
                (0.0, -7.5),
                (6.5, -3.75),
                (6.5, 3.75),
                (0.0, 7.5),
                (-6.5, 3.75),
                (-6.5, -3.75),
                (0.0, -7.5),
            ]);
            line(&[(-6.5, -3.75), (0.0, 0.0), (6.5, -3.75)]);
            line(&[(0.0, 0.0), (0.0, 7.5)]);
        }
        Icon::Workspace => {
            // Galáxia espiral: núcleo luminoso + dois braços espirais inclinados + estrelas sutis
            let arm_stroke = Stroke::new((1.35 * scale.sqrt()).clamp(1.05, 1.95), color);
            let tilt: f32 = -0.38;
            let (sin_t, cos_t) = tilt.sin_cos();
            for arm in 0..2 {
                let base_angle = arm as f32 * std::f32::consts::PI;
                let pts: Vec<Pos2> = (0..=14)
                    .map(|step| {
                        let t = step as f32 / 14.0;
                        let theta = base_angle + t * 2.75;
                        let r = 1.6 + t * 6.2;
                        let lx = r * theta.cos();
                        let ly = r * theta.sin() * 0.72;
                        let rx = lx * cos_t - ly * sin_t;
                        let ry = lx * sin_t + ly * cos_t;
                        p(rx, ry)
                    })
                    .collect();
                painter.add(egui::Shape::line(pts, arm_stroke));
            }
            painter.circle_filled(c, (1.85 * scale).max(1.1), color);
            let star_r = (0.85 * scale).max(0.6);
            painter.circle_filled(p(-6.4, -4.6), star_r, color);
            painter.circle_filled(p(6.4, 4.6), star_r, color);
        }
        Icon::Cluster => {
            // Três cubos isométricos agrupados bem próximos entre si
            let cube_stroke = Stroke::new((1.15 * scale.sqrt()).clamp(0.95, 1.65), color);
            let draw_cube = |cx: f32, cy: f32, r: f32| {
                let dx = r * 0.866;
                let dy = r * 0.5;
                let hex = [
                    (cx, cy - r),
                    (cx + dx, cy - dy),
                    (cx + dx, cy + dy),
                    (cx, cy + r),
                    (cx - dx, cy + dy),
                    (cx - dx, cy - dy),
                    (cx, cy - r),
                ];
                painter.add(egui::Shape::line(
                    hex.iter().map(|&(x, y)| p(x, y)).collect(),
                    cube_stroke,
                ));
                painter.add(egui::Shape::line(
                    vec![p(cx - dx, cy - dy), p(cx, cy), p(cx + dx, cy - dy)],
                    cube_stroke,
                ));
                painter.add(egui::Shape::line(
                    vec![p(cx, cy), p(cx, cy + r)],
                    cube_stroke,
                ));
            };
            draw_cube(0.0, -3.55, 3.45);
            draw_cube(-3.55, 2.55, 3.45);
            draw_cube(3.55, 2.55, 3.45);
        }
        Icon::Package => {
            let radius = (1.5 * scale).round().max(1.0) as u8;
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(13.0 * scale)),
                CornerRadius::same(radius),
                stroke,
                StrokeKind::Middle,
            );
            line(&[(-6.5, 0.0), (6.5, 0.0)]);
            line(&[(0.0, -6.5), (0.0, 6.5)]);
        }
        Icon::File => {
            line(&[
                (-5.5, -7.5),
                (2.0, -7.5),
                (5.5, -4.0),
                (5.5, 7.5),
                (-5.5, 7.5),
                (-5.5, -7.5),
            ]);
            line(&[(2.0, -7.5), (2.0, -4.0), (5.5, -4.0)]);
        }
        Icon::Code => {
            line(&[(-3.0, -5.0), (-8.0, 0.0), (-3.0, 5.0)]);
            line(&[(3.0, -5.0), (8.0, 0.0), (3.0, 5.0)]);
        }
        Icon::Play => {
            line(&[(-3.5, -5.5), (5.5, 0.0), (-3.5, 5.5), (-3.5, -5.5)]);
        }
        Icon::Stop => {
            line(&[
                (-4.5, -4.5),
                (4.5, -4.5),
                (4.5, 4.5),
                (-4.5, 4.5),
                (-4.5, -4.5),
            ]);
        }
        Icon::StatusActive => {
            painter.circle_stroke(c, 6.5 * scale, stroke);
            painter.circle_filled(c, 2.7 * scale, color);
        }
        Icon::StatusStopped => {
            painter.circle_stroke(c, 6.5 * scale, stroke);
            painter.rect_filled(
                Rect::from_center_size(c, Vec2::splat(4.8 * scale)),
                CornerRadius::same(1),
                color,
            );
        }
        Icon::StatusError => {
            line(&[(0.0, -7.2), (7.5, 6.0), (-7.5, 6.0), (0.0, -7.2)]);
            line(&[(0.0, -1.8), (0.0, 1.8)]);
            painter.circle_filled(p(0.0, 3.9), (0.95 * scale).max(0.8), color);
        }
        Icon::Copy => {
            line(&[
                (-2.5, -3.5),
                (6.5, -3.5),
                (6.5, 7.0),
                (-2.5, 7.0),
                (-2.5, -3.5),
            ]);
            line(&[(-6.5, 3.5), (-6.5, -7.0), (2.5, -7.0)]);
        }
        Icon::Paste => {
            line(&[
                (-3.0, -6.5),
                (3.0, -6.5),
                (3.0, -4.0),
                (-3.0, -4.0),
                (-3.0, -6.5),
            ]);
            line(&[
                (-3.0, -5.2),
                (-6.5, -5.2),
                (-6.5, 7.0),
                (6.5, 7.0),
                (6.5, -5.2),
                (3.0, -5.2),
            ]);
            line(&[(-3.0, 0.0), (3.0, 0.0)]);
            line(&[(-3.0, 3.2), (2.0, 3.2)]);
        }
        Icon::Import => {
            line(&[(-7.0, 1.5), (-7.0, 6.5), (7.0, 6.5), (7.0, 1.5)]);
            line(&[(0.0, -7.0), (0.0, 2.5)]);
            line(&[(-3.5, -0.8), (0.0, 2.7), (3.5, -0.8)]);
        }
        Icon::Refresh => {
            let r = 6.2_f32;
            let start_deg = 25.0_f32;
            let end_deg = 320.0_f32;
            let steps = 18;
            let arc: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let deg = start_deg + (end_deg - start_deg) * (i as f32 / steps as f32);
                    let a = deg.to_radians();
                    p(a.cos() * r, a.sin() * r)
                })
                .collect();
            painter.add(egui::Shape::line(arc, stroke));
            line(&[(1.8, -4.0), (4.9, -3.7), (4.6, -6.8)]);
        }
        Icon::Export => {
            line(&[(-7.0, 1.5), (-7.0, 6.5), (7.0, 6.5), (7.0, 1.5)]);
            line(&[(0.0, 2.5), (0.0, -7.0)]);
            line(&[(-3.5, -3.5), (0.0, -7.0), (3.5, -3.5)]);
        }
        Icon::Archive => {
            line(&[
                (-7.0, -6.5),
                (7.0, -6.5),
                (7.0, -3.0),
                (-7.0, -3.0),
                (-7.0, -6.5),
            ]);
            line(&[(-5.8, -3.0), (-5.8, 6.5), (5.8, 6.5), (5.8, -3.0)]);
            line(&[(-2.2, 1.0), (2.2, 1.0)]);
        }
        Icon::ChevronRight => {
            line(&[(-2.0, -4.5), (2.5, 0.0), (-2.0, 4.5)]);
        }
        Icon::JavaClass => {
            painter.circle_stroke(c, 6.8 * scale, stroke);
            line(&[
                (2.4, -2.5),
                (-0.8, -2.5),
                (-2.4, -0.8),
                (-2.4, 0.8),
                (-0.8, 2.5),
                (2.4, 2.5),
            ]);
        }
        Icon::JavaInterface => {
            painter.circle_stroke(c, 6.8 * scale, stroke);
            line(&[(-2.0, -2.8), (2.0, -2.8)]);
            line(&[(0.0, -2.8), (0.0, 2.8)]);
            line(&[(-2.0, 2.8), (2.0, 2.8)]);
        }
        Icon::JavaRecord => {
            painter.circle_stroke(c, 6.8 * scale, stroke);
            line(&[
                (-2.2, 2.8),
                (-2.2, -2.8),
                (1.2, -2.8),
                (2.2, -1.6),
                (1.2, -0.2),
                (-2.2, -0.2),
            ]);
            line(&[(0.2, -0.2), (2.4, 2.8)]);
        }
        Icon::JavaEnum => {
            painter.circle_stroke(c, 6.8 * scale, stroke);
            line(&[(2.2, -2.8), (-2.0, -2.8), (-2.0, 2.8), (2.2, 2.8)]);
            line(&[(-2.0, 0.0), (1.4, 0.0)]);
        }
        Icon::Trash => {
            line(&[(-6.5, -4.5), (6.5, -4.5)]);
            line(&[(-2.5, -4.5), (-2.0, -7.0), (2.0, -7.0), (2.5, -4.5)]);
            line(&[(-5.2, -4.5), (-4.4, 6.8), (4.4, 6.8), (5.2, -4.5)]);
            line(&[(-1.8, -1.8), (-1.5, 4.2)]);
            line(&[(1.8, -1.8), (1.5, 4.2)]);
        }
        Icon::RemoveFromWorkspace => {
            line(&[
                (-7.5, -5.5),
                (-2.0, -5.5),
                (0.0, -3.5),
                (7.5, -3.5),
                (7.5, 5.8),
                (-7.5, 5.8),
                (-7.5, -5.5),
            ]);
            line(&[(-3.2, 1.2), (3.2, 1.2)]);
        }
        Icon::Check => {
            line(&[(-5.5, 0.5), (-1.5, 4.5), (6.0, -4.2)]);
        }
        Icon::FileJava => {
            // Vapor laranja-avermelhado inspirado na logo clássica do Java
            let steam_stroke = Stroke::new(
                (1.5 * scale.sqrt()).clamp(1.15, 2.1),
                Color32::from_rgb(232, 93, 53),
            );
            let cup_stroke = Stroke::new((1.45 * scale.sqrt()).clamp(1.15, 2.0), color);
            let steam_line = |points: &[(f32, f32)]| {
                painter.add(egui::Shape::line(
                    points.iter().map(|&(x, y)| p(x, y)).collect(),
                    steam_stroke,
                ));
            };
            let cup_line = |points: &[(f32, f32)]| {
                painter.add(egui::Shape::line(
                    points.iter().map(|&(x, y)| p(x, y)).collect(),
                    cup_stroke,
                ));
            };
            // Duas ondas de vapor acima da xícara
            steam_line(&[(-0.8, -1.2), (-2.2, -3.6), (-0.4, -5.6), (-1.0, -7.8)]);
            steam_line(&[(2.0, -1.4), (0.8, -3.4), (2.6, -5.4)]);
            // Corpo da xícara + alça + pires em azul/ciano
            cup_line(&[
                (-5.0, 0.8),
                (3.2, 0.8),
                (2.2, 4.8),
                (-4.0, 4.8),
                (-5.0, 0.8),
            ]);
            cup_line(&[(3.2, 1.3), (5.8, 1.5), (5.5, 3.6), (2.6, 4.0)]);
            cup_line(&[(-6.6, 7.0), (-2.0, 7.6), (2.8, 7.6), (6.2, 6.8)]);
        }
        Icon::FileXml => {
            // Símbolo </> em destaque (inspirado no ícone XML laranja)
            let xml_stroke = Stroke::new((1.55 * scale.sqrt()).clamp(1.2, 2.1), color);
            let xml_line = |points: &[(f32, f32)]| {
                painter.add(egui::Shape::line(
                    points.iter().map(|&(x, y)| p(x, y)).collect(),
                    xml_stroke,
                ));
            };
            xml_line(&[(-3.6, -3.5), (-7.2, 0.0), (-3.6, 3.5)]);
            xml_line(&[(1.6, -5.2), (-1.6, 5.2)]);
            xml_line(&[(3.6, -3.5), (7.2, 0.0), (3.6, 3.5)]);
        }
        Icon::FileJson => {
            // Chaves { }
            line(&[
                (-2.2, -6.0),
                (-4.5, -4.8),
                (-4.5, -1.2),
                (-6.2, 0.0),
                (-4.5, 1.2),
                (-4.5, 4.8),
                (-2.2, 6.0),
            ]);
            line(&[
                (2.2, -6.0),
                (4.5, -4.8),
                (4.5, -1.2),
                (6.2, 0.0),
                (4.5, 1.2),
                (4.5, 4.8),
                (2.2, 6.0),
            ]);
        }
        Icon::FileMarkdown => {
            // M estilizado com seta para baixo
            line(&[
                (-6.8, 4.8),
                (-6.8, -4.8),
                (-3.2, 0.5),
                (0.4, -4.8),
                (0.4, 4.8),
            ]);
            line(&[(4.8, -4.2), (4.8, 4.5)]);
            line(&[(2.6, 2.0), (4.8, 4.6), (7.0, 2.0)]);
        }
        Icon::FileConfig => {
            // Sliders minimalistas para arquivos de configuração (.toml, .yml, .properties)
            line(&[(-6.8, -4.0), (6.8, -4.0)]);
            painter.circle_filled(p(-2.5, -4.0), (1.7 * scale).max(1.2), color);
            line(&[(-6.8, 0.0), (6.8, 0.0)]);
            painter.circle_filled(p(2.5, 0.0), (1.7 * scale).max(1.2), color);
            line(&[(-6.8, 4.0), (6.8, 4.0)]);
            painter.circle_filled(p(-1.0, 4.0), (1.7 * scale).max(1.2), color);
        }
        Icon::FileImage => {
            line(&[
                (-7.0, -5.5),
                (7.0, -5.5),
                (7.0, 5.5),
                (-7.0, 5.5),
                (-7.0, -5.5),
            ]);
            line(&[
                (-6.0, 4.2),
                (-2.0, -0.5),
                (1.2, 2.8),
                (3.6, 0.5),
                (6.2, 4.2),
            ]);
            painter.circle_filled(p(3.5, -2.5), (1.35 * scale).max(0.9), color);
        }
        Icon::SymbolMethod => {
            // Parênteses () para métodos/funções
            line(&[(-1.8, -5.8), (-4.6, -2.8), (-4.6, 2.8), (-1.8, 5.8)]);
            line(&[(1.8, -5.8), (4.6, -2.8), (4.6, 2.8), (1.8, 5.8)]);
        }
        Icon::SymbolVariable => {
            // Caractere único 'v' para variáveis
            line(&[(-3.8, -3.8), (0.0, 4.6), (3.8, -3.8)]);
            line(&[(-4.8, -3.8), (-2.8, -3.8)]);
        }
        Icon::LayoutGrid => {
            line(&[
                (-7.0, -6.0),
                (7.0, -6.0),
                (7.0, 6.0),
                (-7.0, 6.0),
                (-7.0, -6.0),
            ]);
            line(&[(0.0, -6.0), (0.0, 6.0)]);
            line(&[(-7.0, 0.0), (7.0, 0.0)]);
        }
        Icon::Grip => {
            let dot_r = (1.15 * scale).max(0.8);
            for y in [-4.5_f32, 0.0, 4.5] {
                painter.circle_filled(p(-2.5, y), dot_r, color);
                painter.circle_filled(p(2.5, y), dot_r, color);
            }
        }
    }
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

const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
#[cfg(test)]
const LOGO_SVG: &str = include_str!("../assets/logo.svg");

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

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ICONS: [Icon; 43] = [
        Icon::Files,
        Icon::Search,
        Icon::Console,
        Icon::Settings,
        Icon::Plus,
        Icon::Close,
        Icon::Save,
        Icon::Folder,
        Icon::Project,
        Icon::Workspace,
        Icon::Cluster,
        Icon::Package,
        Icon::File,
        Icon::Code,
        Icon::Play,
        Icon::Stop,
        Icon::StatusActive,
        Icon::StatusStopped,
        Icon::StatusError,
        Icon::Copy,
        Icon::Paste,
        Icon::Import,
        Icon::Refresh,
        Icon::Export,
        Icon::Archive,
        Icon::ChevronRight,
        Icon::JavaClass,
        Icon::JavaInterface,
        Icon::JavaRecord,
        Icon::JavaEnum,
        Icon::Trash,
        Icon::RemoveFromWorkspace,
        Icon::Check,
        Icon::FileJava,
        Icon::FileXml,
        Icon::FileJson,
        Icon::FileMarkdown,
        Icon::FileConfig,
        Icon::FileImage,
        Icon::SymbolMethod,
        Icon::SymbolVariable,
        Icon::LayoutGrid,
        Icon::Grip,
    ];

    fn run_test_ui(
        ctx: &egui::Context,
        body: impl FnMut(&mut Ui),
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut output = ctx.run_ui(egui::RawInput::default(), body);
        output.textures_delta.clear();
        output.shapes
    }

    #[test]
    fn all_icons_fit_within_draw_rect_across_sizes() {
        let ctx = egui::Context::default();
        for size in [12.0_f32, 14.0, 16.0, 20.0, 32.0] {
            let mut rects = Vec::new();
            let shapes = run_test_ui(&ctx, |ui| {
                for icon in ALL_ICONS {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
                    draw(ui.painter(), rect, icon, theme::TEXT);
                    rects.push(rect);
                }
            });
            assert!(!shapes.is_empty(), "expected shapes for icon size {size}");
            for clipped in &shapes {
                match &clipped.shape {
                    egui::Shape::Path(path) => {
                        for pt in &path.points {
                            assert!(
                                rects.iter().any(|r| r.contains(*pt)),
                                "path point {pt:?} outside icon rects at size {size}"
                            );
                        }
                    }
                    egui::Shape::Circle(circle) => {
                        assert!(circle.radius > 0.0 && circle.radius <= size * 0.45);
                    }
                    egui::Shape::Rect(rect_shape) => {
                        assert!(
                            rect_shape.rect.width() <= size * 0.8
                                && rect_shape.rect.height() <= size * 0.8
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn helpers_allocate_expected_sizes_and_return_responses() {
        let ctx = egui::Context::default();
        let shapes = run_test_ui(&ctx, |ui| {
            draw_inline(ui, Icon::Project, 14.0, theme::ACCENT);
            let close_resp = small_button(ui, Icon::Close, "Fechar", 16.0, theme::SECONDARY);
            assert_eq!(close_resp.rect.size(), Vec2::splat(16.0));
            let btn_resp = button(ui, Icon::Files, "Explorador", true);
            assert!(btn_resp.rect.width() >= 32.0 && btn_resp.rect.height() >= 32.0);
            let logo_resp = logo(ui, 32.0);
            assert_eq!(logo_resp.rect.size(), Vec2::splat(32.0));
        });
        assert!(!shapes.is_empty());
    }

    #[test]
    fn logo_assets_are_valid_and_decode_to_square_rgba_icon() {
        let trimmed = LOGO_SVG.trim();
        assert!(
            trimmed.starts_with("<svg"),
            "LOGO_SVG deve começar com <svg"
        );
        assert!(
            trimmed.ends_with("</svg>"),
            "LOGO_SVG deve terminar com </svg>"
        );
        let icon = window_icon();
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}

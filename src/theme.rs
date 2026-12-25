use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};

pub const CANVAS: Color32 = Color32::from_rgb(13, 16, 21);
pub const EDITOR: Color32 = Color32::from_rgb(17, 21, 27);
pub const SURFACE: Color32 = Color32::from_rgb(24, 29, 37);
pub const RAISED: Color32 = Color32::from_rgb(35, 42, 52);
pub const TEXT: Color32 = Color32::from_rgb(235, 240, 245);
pub const SECONDARY: Color32 = Color32::from_rgb(164, 174, 188);
pub const MUTED: Color32 = Color32::from_rgb(122, 134, 150);
pub const ACCENT: Color32 = Color32::from_rgb(102, 221, 232);
pub const SUCCESS: Color32 = Color32::from_rgb(148, 215, 176);
pub const WARNING: Color32 = Color32::from_rgb(233, 186, 124);
pub const ERROR: Color32 = Color32::from_rgb(245, 141, 155);
pub const BORDER: Color32 = Color32::from_rgba_premultiplied(22, 23, 23, 24);

/// Superfície translúcida (glassmorphism) para menus de contexto e pop-ups flutuantes.
pub const GLASS_POPUP_FILL: Color32 = Color32::from_rgba_premultiplied(17, 21, 27, 236);
pub const GLASS_POPUP_BORDER: Color32 = Color32::from_rgba_premultiplied(36, 38, 40, 42);
pub const GLASS_POPUP_HIGHLIGHT: Color32 = Color32::from_rgba_premultiplied(35, 42, 52, 96);
pub const GLASS_POPUP_HOVER: Color32 = Color32::from_rgba_premultiplied(35, 42, 52, 140);
pub const GLASS_POPUP_SEPARATOR: Color32 = Color32::from_rgba_premultiplied(22, 23, 23, 24);

pub fn setup(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, candidates, family) in [
        (
            "interface",
            vec!["C:/Windows/Fonts/segoeui.ttf"],
            FontFamily::Proportional,
        ),
        (
            "code",
            vec![
                "C:/Windows/Fonts/CascadiaCode.ttf",
                "C:/Windows/Fonts/consola.ttf",
            ],
            FontFamily::Monospace,
        ),
    ] {
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert(name.to_owned(), FontData::from_owned(bytes).into());
                fonts
                    .families
                    .entry(family.clone())
                    .or_default()
                    .insert(0, name.to_owned());
                break;
            }
        }
    }
    ctx.set_fonts(fonts);
    let mut style = egui::Style {
        visuals: egui::Visuals::dark(),
        ..Default::default()
    };
    style.visuals.panel_fill = CANVAS;
    style.visuals.window_fill = SURFACE;
    style.visuals.extreme_bg_color = EDITOR;
    style.visuals.faint_bg_color = SURFACE;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.24);
    style.visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    style.visuals.widgets.inactive.bg_fill = RAISED;
    style.visuals.widgets.inactive.weak_bg_fill = SURFACE;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, SECONDARY);
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(44, 53, 66);
    style.visuals.widgets.hovered.weak_bg_fill = RAISED;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.55));
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, TEXT);
    style.visuals.widgets.active.bg_fill = ACCENT.gamma_multiply(0.2);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.5, ACCENT);
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, ACCENT);
    style.spacing.item_spacing = egui::vec2(8.0, 4.0);
    style.spacing.button_padding = egui::vec2(12.0, 4.0);
    style.spacing.interact_size.y = 32.0;
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.0));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(15.0));
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);
}

pub fn glass_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .inner_margin(egui::Margin::same(12))
}

pub fn context_menu_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(GLASS_POPUP_FILL)
        .stroke(Stroke::new(1.0, GLASS_POPUP_BORDER))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(4, 4))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 20,
            spread: 1,
            color: Color32::from_black_alpha(150),
        })
}

pub fn label(ui: &mut egui::Ui, text: impl Into<String>, color: Color32, size: f32) {
    ui.label(egui::RichText::new(text).color(color).size(size));
}

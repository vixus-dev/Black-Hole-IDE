use crate::{
    icons::{self, Icon},
    theme::{ACCENT, GLASS_POPUP_HOVER, GLASS_POPUP_SEPARATOR, MUTED, SECONDARY, TEXT},
};
use eframe::egui::{self, Color32, FontId, Sense, Stroke, Vec2};

/// Linha de item mock (sem submenu); retorna `true` quando clicada.
pub(super) fn draw_mock_row(
    ui: &mut egui::Ui,
    icon: Icon,
    color: Color32,
    label_text: &str,
) -> bool {
    draw_context_menu_row(
        ui,
        icon,
        color,
        label_text,
        Some("mock"),
        false,
        true,
        false,
    )
    .clicked()
}

pub(super) fn draw_context_menu_separator(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 7.0), Sense::hover());
    ui.painter().hline(
        (rect.left() + 6.0)..=(rect.right() - 6.0),
        rect.center().y,
        Stroke::new(1.0, GLASS_POPUP_SEPARATOR),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_context_menu_row(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_color: Color32,
    label_text: &str,
    hint: Option<&str>,
    has_submenu: bool,
    enabled: bool,
    active_submenu: bool,
) -> egui::Response {
    let row_h = 28.0;
    let width = ui.available_width().max(120.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, row_h), sense);
    if enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    let highlighted = enabled && (resp.hovered() || active_submenu);
    if highlighted {
        ui.painter().rect_filled(rect, 6.0, GLASS_POPUP_HOVER);
        ui.painter().rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0, ACCENT.gamma_multiply(0.32)),
            egui::StrokeKind::Inside,
        );
    }

    let effective_icon_color = if enabled {
        icon_color
    } else {
        MUTED.gamma_multiply(0.55)
    };
    let effective_text_color = if !enabled {
        MUTED.gamma_multiply(0.6)
    } else if highlighted {
        TEXT
    } else {
        SECONDARY
    };

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 16.0, rect.center().y),
        Vec2::splat(15.0),
    );
    icons::draw(ui.painter(), icon_rect, icon, effective_icon_color);

    let text_galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            label_text.to_owned(),
            FontId::proportional(13.0),
            effective_text_color,
        )
    });
    ui.painter().galley(
        egui::pos2(
            icon_rect.right() + 9.0,
            rect.center().y - text_galley.size().y * 0.5,
        ),
        text_galley,
        effective_text_color,
    );

    if has_submenu {
        let chev_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            Vec2::splat(12.0),
        );
        icons::draw(
            ui.painter(),
            chev_rect,
            Icon::ChevronRight,
            if highlighted { ACCENT } else { MUTED },
        );
    } else if let Some(hint_text) = hint {
        let hint_color = if !enabled {
            MUTED.gamma_multiply(0.5)
        } else if hint_text == "mock" {
            MUTED.gamma_multiply(0.85)
        } else {
            MUTED
        };
        let hint_galley = ui.fonts_mut(|f| {
            f.layout_no_wrap(hint_text.to_owned(), FontId::proportional(11.0), hint_color)
        });
        ui.painter().galley(
            egui::pos2(
                rect.right() - hint_galley.size().x - 8.0,
                rect.center().y - hint_galley.size().y * 0.5,
            ),
            hint_galley,
            hint_color,
        );
    }

    resp
}

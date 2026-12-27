use super::super::BlackHoleApp;
use crate::theme::{ACCENT, BORDER, CANVAS, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, TEXT};
use crate::workspace;
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use std::path::Path;

pub(in crate::app) fn rgba_to_color32(rgba: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
}

pub(super) fn color32_to_rgba(color: Color32) -> [u8; 4] {
    color.to_srgba_unmultiplied()
}

pub(in crate::app) fn draw_cluster_swatch(
    ui: &mut egui::Ui,
    bg: [u8; 4],
    accent: [u8; 4],
    size: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        rgba_to_color32(bg),
        Stroke::new(1.5, rgba_to_color32(accent)),
        egui::StrokeKind::Inside,
    );
}

pub(super) fn draw_id_status_icon(ui: &mut egui::Ui, valid: bool, tooltip: &str) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    let color = if valid { SUCCESS } else { ERROR };
    let center = rect.center();
    let radius = 7.0;
    ui.painter()
        .circle_filled(center, radius, color.gamma_multiply(0.18));
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(1.25, color));
    let stroke = Stroke::new(1.4, color);
    if valid {
        ui.painter().add(egui::Shape::line(
            vec![
                egui::pos2(center.x - 3.2, center.y + 0.2),
                egui::pos2(center.x - 0.8, center.y + 2.6),
                egui::pos2(center.x + 3.5, center.y - 2.3),
            ],
            stroke,
        ));
    } else {
        ui.painter().line_segment(
            [
                egui::pos2(center.x, center.y - 3.4),
                egui::pos2(center.x, center.y + 0.8),
            ],
            stroke,
        );
        ui.painter()
            .circle_filled(egui::pos2(center.x, center.y + 3.0), 1.0, color);
    }
    response.on_hover_text(tooltip);
}

pub(in crate::app) fn ide_secondary_button(
    ui: &mut egui::Ui,
    label_text: &str,
    min_size: Vec2,
) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label_text).size(12.0).color(TEXT))
            .fill(RAISED)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(6))
            .min_size(min_size),
    )
}

pub(in crate::app) fn ide_primary_button(
    ui: &mut egui::Ui,
    label_text: &str,
    enabled: bool,
    min_size: Vec2,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(
            RichText::new(label_text)
                .size(12.0)
                .strong()
                .color(if enabled { CANVAS } else { SECONDARY }),
        )
        .fill(if enabled { ACCENT } else { RAISED })
        .stroke(Stroke::new(1.0, if enabled { ACCENT } else { BORDER }))
        .corner_radius(CornerRadius::same(6))
        .min_size(min_size),
    )
}

pub(super) fn ide_danger_button(
    ui: &mut egui::Ui,
    label_text: &str,
    enabled: bool,
    min_size: Vec2,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label_text).size(12.0).color(if enabled {
            ERROR
        } else {
            MUTED
        }))
        .fill(if enabled {
            ERROR.gamma_multiply(0.16)
        } else {
            RAISED
        })
        .stroke(Stroke::new(
            1.0,
            if enabled {
                ERROR.gamma_multiply(0.55)
            } else {
                BORDER
            },
        ))
        .corner_radius(CornerRadius::same(6))
        .min_size(min_size),
    )
}

pub(super) fn ide_restore_button(
    ui: &mut egui::Ui,
    label_text: &str,
    min_size: Vec2,
) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label_text).size(12.0).color(SUCCESS))
            .fill(SUCCESS.gamma_multiply(0.16))
            .stroke(Stroke::new(1.0, SUCCESS.gamma_multiply(0.55)))
            .corner_radius(CornerRadius::same(6))
            .min_size(min_size),
    )
}

impl BlackHoleApp {
    pub(super) fn unique_draft_project_id(&self, folder: &Path) -> String {
        let base = workspace::default_project_id(folder);
        let exists = |candidate: &str| {
            self.workspace
                .edit_modal
                .projects
                .iter()
                .any(|p| !p.removed && p.id_input.trim() == candidate)
        };
        if !exists(&base) {
            return base;
        }
        for suffix in 2..10_000u32 {
            let candidate = format!("{base}-{suffix}");
            if !exists(&candidate) {
                return candidate;
            }
        }
        format!("{base}-extra")
    }
}

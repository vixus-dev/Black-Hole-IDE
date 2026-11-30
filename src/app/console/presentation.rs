use crate::{
    runtime::RunState,
    theme::{ACCENT, BORDER, ERROR, SECONDARY, SUCCESS, TEXT, WARNING},
};
use eframe::egui::{self, Color32, FontId, Sense, Stroke, Vec2};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum TerminalTabStatusKind {
    Active,
    Stopped,
    Error,
}

pub(in crate::app) struct TerminalTabPresentation {
    pub(in crate::app) kind: TerminalTabStatusKind,
    pub(in crate::app) status_label: String,
    pub(in crate::app) status_color: Color32,
    pub(in crate::app) is_error: bool,
}

pub(in crate::app) fn classify_terminal_tab(state: &RunState) -> TerminalTabPresentation {
    match state {
        RunState::Preparing => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Active,
            status_label: "Compilando".to_owned(),
            status_color: WARNING,
            is_error: false,
        },
        RunState::Running { .. } => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Active,
            status_label: "Rodando".to_owned(),
            status_color: SUCCESS,
            is_error: false,
        },
        RunState::Exited { code: 0 } => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Stopped,
            status_label: "Concluído (0)".to_owned(),
            status_color: SECONDARY,
            is_error: false,
        },
        RunState::StoppedByUser => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Stopped,
            status_label: "Interrompido".to_owned(),
            status_color: WARNING,
            is_error: false,
        },
        RunState::Exited { code } => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Error,
            status_label: format!("Falhou ({code})"),
            status_color: ERROR,
            is_error: true,
        },
        RunState::Failed { .. } => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Error,
            status_label: "Erro".to_owned(),
            status_color: ERROR,
            is_error: true,
        },
    }
}

pub(in crate::app) fn format_elapsed(duration: Duration) -> String {
    if duration < Duration::from_secs(60) {
        let total_secs = duration.as_secs_f64();
        format!("{total_secs:.2}s")
    } else {
        let total_secs = duration.as_secs();
        let mins = total_secs / 60;
        let secs = total_secs % 60;
        format!("{mins}m {secs:02}s")
    }
}

pub(super) fn draw_slanted_guide_tab(
    ui: &mut egui::Ui,
    title: &str,
    active: bool,
    is_first: bool,
    height: f32,
    slant: f32,
    text_color: Color32,
) -> egui::Response {
    let font_id = FontId::proportional(12.5);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(title.to_owned(), font_id, text_color));
    let left_pad = if is_first { 14.0 } else { 18.0 };
    let right_pad = 18.0;
    let width = (left_pad + galley.size().x + right_pad).max(94.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();

    let left_top_x = if is_first {
        rect.left()
    } else {
        rect.left() + slant * 0.5
    };
    let left_bot_x = if is_first {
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
        Color32::from_rgb(31, 51, 66)
    } else if hovered {
        Color32::from_rgb(26, 40, 52)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .add(egui::Shape::convex_polygon(poly, fill, Stroke::NONE));
    }

    if active {
        ui.painter().line_segment(
            [
                egui::pos2(left_bot_x, rect.bottom() - 1.),
                egui::pos2(right_bot_x, rect.bottom() - 1.),
            ],
            Stroke::new(2.0, ACCENT),
        );
    }

    // Diagonal '/' guide separating tabs (matching the slanted guide design).
    ui.painter().line_segment(
        [
            egui::pos2(right_top_x, rect.top() + 1.),
            egui::pos2(right_bot_x, rect.bottom() - 1.),
        ],
        Stroke::new(
            1.3,
            if active || hovered {
                ACCENT.gamma_multiply(0.75)
            } else {
                BORDER
            },
        ),
    );

    let effective_color = if active || hovered {
        if text_color == SECONDARY {
            TEXT
        } else {
            text_color
        }
    } else {
        text_color
    };
    let text_x =
        rect.left() + left_pad + (rect.width() - left_pad - right_pad - galley.size().x) * 0.5;
    let text_pos = egui::pos2(text_x, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(text_pos, galley, effective_color);

    resp
}

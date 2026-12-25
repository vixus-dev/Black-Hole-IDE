use crate::{
    runtime::RunState,
    theme::{ACCENT, BORDER, EDITOR, ERROR, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING},
};
use eframe::egui::{self, Color32, CornerRadius, FontId, Sense, Stroke, StrokeKind, Vec2};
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

pub(super) fn draw_console_tab(
    ui: &mut egui::Ui,
    title: &str,
    active: bool,
    height: f32,
    text_color: Color32,
) -> egui::Response {
    let font_id = FontId::proportional(12.5);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(title.to_owned(), font_id, text_color));
    let pad_x = 16.0;
    let width = (pad_x * 2.0 + galley.size().x).max(96.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();

    let fill = if active {
        EDITOR
    } else if hovered {
        SURFACE
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        let tab_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.top() + 1.0),
            egui::pos2(rect.right(), rect.bottom() - 1.0),
        );
        ui.painter().rect(
            tab_rect,
            CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            },
            fill,
            Stroke::NONE,
            StrokeKind::Inside,
        );
    }

    if active {
        ui.painter().hline(
            (rect.left() + 1.0)..=(rect.right() - 1.0),
            rect.bottom() - 1.0,
            Stroke::new(2.0, ACCENT),
        );
    }

    let div_x = rect.right().floor() + 0.5;
    ui.painter().vline(
        div_x,
        (rect.top() + 1.0)..=(rect.bottom() - 1.0),
        Stroke::new(1.0, BORDER),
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
    let text_pos = egui::pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, effective_color);

    resp
}

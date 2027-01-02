use super::BlackHoleApp;
use super::lsp_bridge::ToolInstallFeedback;
use crate::{
    icons::{self, Icon},
    lsp::LspServerStatus,
    theme::{ACCENT, BORDER, ERROR, RAISED, SECONDARY, SUCCESS, TEXT, WARNING},
};
use eframe::egui::{self, Color32, CornerRadius, FontId, Sense, Stroke, StrokeKind, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstallHudAction {
    Cancel,
    Retry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ToolInstallHudView {
    label: String,
    tooltip: String,
    color: Color32,
    action: InstallHudAction,
    action_label: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LspStatusHudView {
    label: String,
    tooltip: String,
    color: Color32,
    can_restart: bool,
}

fn build_tool_install_hud_view(feedback: &ToolInstallFeedback) -> Option<ToolInstallHudView> {
    match feedback {
        ToolInstallFeedback::Idle | ToolInstallFeedback::Installed => None,
        ToolInstallFeedback::InProgress {
            progress, message, ..
        } => {
            let label = match progress.map(|f| (f.clamp(0.0, 1.0) * 100.0).round() as u32) {
                Some(pct) => {
                    format!("Instalando dependências: Eclipse JDT LS ({pct}%) — aguarde...")
                }
                None => "Instalando dependências: Eclipse JDT LS — aguarde...".to_owned(),
            };
            Some(ToolInstallHudView {
                label,
                tooltip: format!(
                    "{message}\nEdição de código, templates e execução F5 continuam disponíveis."
                ),
                color: ACCENT,
                action: InstallHudAction::Cancel,
                action_label: "Cancelar",
            })
        }
        ToolInstallFeedback::Cancelled => Some(ToolInstallHudView {
            label: "Instalação JDT LS cancelada".to_owned(),
            tooltip: "A instalação em segundo plano do Eclipse JDT LS foi cancelada.\nEdição, templates e execução F5 continuam disponíveis.".to_owned(),
            color: WARNING,
            action: InstallHudAction::Retry,
            action_label: "Tentar novamente",
        }),
        ToolInstallFeedback::Failed { reason } => Some(ToolInstallHudView {
            label: "Falha ao instalar JDT LS".to_owned(),
            tooltip: format!(
                "{reason}\n\nEdição, templates e execução F5 continuam disponíveis."
            ),
            color: ERROR,
            action: InstallHudAction::Retry,
            action_label: "Tentar novamente",
        }),
    }
}

fn build_lsp_status_hud_view(
    status: &LspServerStatus,
    install_in_progress: bool,
) -> LspStatusHudView {
    let base_label = status.label();
    let (label, tooltip, color) = match status {
        LspServerStatus::Installing { message, fraction } => {
            let label = match fraction.map(|f| (f.clamp(0.0, 1.0) * 100.0).round() as u32) {
                Some(pct) => format!("JDT LS: {base_label} ({pct}%)"),
                None => format!("JDT LS: {base_label}"),
            };
            let detail = message
                .as_deref()
                .unwrap_or("Instalando dependências do Eclipse JDT LS em segundo plano.");
            (label, detail.to_owned(), ACCENT)
        }
        LspServerStatus::Initializing => (
            format!("JDT LS: {base_label}"),
            "Inicializando servidor Eclipse JDT LS...".to_owned(),
            ACCENT,
        ),
        LspServerStatus::Indexing {
            message,
            percentage,
        } => {
            let label = match percentage {
                Some(pct) => format!("JDT LS: {base_label} ({pct}%)"),
                None => format!("JDT LS: {base_label}"),
            };
            let tooltip = match (message.as_deref(), percentage) {
                (Some(msg), Some(pct)) => format!("Eclipse JDT LS indexando ({pct}%): {msg}"),
                (Some(msg), None) => format!("Eclipse JDT LS indexando: {msg}"),
                (None, Some(pct)) => format!("Eclipse JDT LS indexando workspace ({pct}%)..."),
                (None, None) => "Eclipse JDT LS indexando workspace...".to_owned(),
            };
            (label, tooltip, ACCENT)
        }
        LspServerStatus::Ready => (
            format!("JDT LS: {base_label}"),
            "Servidor Eclipse JDT LS pronto.".to_owned(),
            SUCCESS,
        ),
        LspServerStatus::Unavailable { reason } => (
            format!("JDT LS: {base_label}"),
            format!(
                "Eclipse JDT LS indisponível: {reason}\nEdição, templates e execução F5 continuam disponíveis."
            ),
            WARNING,
        ),
    };

    LspStatusHudView {
        label,
        tooltip,
        color,
        can_restart: !install_in_progress,
    }
}

fn format_missing_jdk21_tooltip(reason: &str) -> String {
    format!(
        "{reason}\n\nEdição, templates e execução F5 continuam disponíveis.\nClique para abrir Configurações."
    )
}

fn draw_status_divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(6.0, 14.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.top()..=rect.bottom(),
        Stroke::new(1.0, BORDER),
    );
}

fn status_chip_button(
    ui: &mut egui::Ui,
    text: &str,
    text_color: Color32,
    border_color: Color32,
    tooltip: &str,
) -> egui::Response {
    let font = FontId::proportional(11.0);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, text_color));
    let width = galley.size().x + 12.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    let fill = if resp.is_pointer_button_down_on() {
        border_color.gamma_multiply(0.24)
    } else if resp.hovered() {
        RAISED
    } else {
        border_color.gamma_multiply(0.10)
    };
    let stroke = Stroke::new(
        1.0,
        if resp.hovered() {
            border_color.gamma_multiply(0.85)
        } else {
            border_color.gamma_multiply(0.45)
        },
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        text_color,
    );
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

impl BlackHoleApp {
    pub(super) fn tools_hud_status_ui(&mut self, ui: &mut egui::Ui) {
        let missing_jdk21 = self.lsp.missing_jdk21_message().map(str::to_owned);
        let install_view = build_tool_install_hud_view(self.lsp.tool_install_feedback());
        let install_in_progress = matches!(
            self.lsp.tool_install_feedback(),
            ToolInstallFeedback::InProgress { .. }
        );
        let show_server_badge = !install_in_progress;
        let server_view = show_server_badge
            .then(|| build_lsp_status_hud_view(self.lsp.status(), install_in_progress));

        if let Some(reason) = missing_jdk21 {
            draw_status_divider(ui);
            let badge = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                icons::draw_inline(ui, Icon::StatusError, 12.0, WARNING);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("JDK 21+ ausente")
                            .size(12.0)
                            .color(WARNING),
                    )
                    .selectable(false),
                );
            });
            if ui
                .interact(
                    badge.response.rect,
                    ui.scope_id().with("status-missing-jdk21"),
                    Sense::click(),
                )
                .on_hover_text(format_missing_jdk21_tooltip(&reason))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.open_settings();
            }
        }

        if let Some(view) = install_view {
            draw_status_divider(ui);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.0, view.color);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&view.label)
                            .size(12.0)
                            .color(view.color),
                    )
                    .selectable(false),
                )
                .on_hover_text(&view.tooltip);
                let action_resp = status_chip_button(
                    ui,
                    view.action_label,
                    TEXT,
                    view.color,
                    match view.action {
                        InstallHudAction::Cancel => {
                            "Cancelar download/instalação em segundo plano do Eclipse JDT LS"
                        }
                        InstallHudAction::Retry => {
                            "Tentar instalar o Eclipse JDT LS novamente em segundo plano"
                        }
                    },
                );
                if action_resp.clicked() {
                    match view.action {
                        InstallHudAction::Cancel => self.lsp.cancel_tool_install(),
                        InstallHudAction::Retry => self.lsp.retry_tool_install(),
                    }
                }
            });
        }

        if let Some(view) = server_view {
            draw_status_divider(ui);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.0, view.color);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&view.label)
                            .size(12.0)
                            .color(view.color),
                    )
                    .selectable(false),
                )
                .on_hover_text(&view.tooltip);
                if view.can_restart
                    && status_chip_button(
                        ui,
                        "Reiniciar",
                        SECONDARY,
                        BORDER,
                        "Reiniciar servidor Eclipse JDT LS",
                    )
                    .clicked()
                {
                    self.lsp.restart_server();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolInstallStage;

    #[test]
    fn install_feedback_formats_progress_and_indeterminate_states() {
        let with_pct = build_tool_install_hud_view(&ToolInstallFeedback::InProgress {
            stage: ToolInstallStage::Downloading {
                downloaded_bytes: 50,
                total_bytes: Some(100),
                fraction: Some(0.5),
            },
            progress: Some(0.5),
            message: "Baixando...".to_owned(),
        })
        .expect("in progress should render");
        assert_eq!(
            with_pct.label,
            "Instalando dependências: Eclipse JDT LS (50%) — aguarde..."
        );
        assert_eq!(with_pct.action, InstallHudAction::Cancel);
        assert_eq!(with_pct.action_label, "Cancelar");

        let indeterminate = build_tool_install_hud_view(&ToolInstallFeedback::InProgress {
            stage: ToolInstallStage::Extracting {
                total_entries: Some(10),
            },
            progress: None,
            message: "Extraindo...".to_owned(),
        })
        .expect("indeterminate should render");
        assert_eq!(
            indeterminate.label,
            "Instalando dependências: Eclipse JDT LS — aguarde..."
        );
        assert_eq!(indeterminate.action, InstallHudAction::Cancel);
    }

    #[test]
    fn install_feedback_cancelled_and_failed_offer_retry_without_blocking() {
        let cancelled = build_tool_install_hud_view(&ToolInstallFeedback::Cancelled)
            .expect("cancelled should render");
        assert_eq!(cancelled.action, InstallHudAction::Retry);
        assert_eq!(cancelled.action_label, "Tentar novamente");
        assert!(cancelled.tooltip.contains("F5"));

        let failed = build_tool_install_hud_view(&ToolInstallFeedback::Failed {
            reason: "Falha de rede".to_owned(),
        })
        .expect("failed should render");
        assert_eq!(failed.action, InstallHudAction::Retry);
        assert_eq!(failed.action_label, "Tentar novamente");
        assert!(failed.tooltip.contains("Falha de rede"));
        assert!(failed.tooltip.contains("F5"));

        assert!(build_tool_install_hud_view(&ToolInstallFeedback::Idle).is_none());
        assert!(build_tool_install_hud_view(&ToolInstallFeedback::Installed).is_none());
    }

    #[test]
    fn lsp_server_status_hud_covers_all_five_states_with_details() {
        let installing = build_lsp_status_hud_view(
            &LspServerStatus::Installing {
                message: Some("Baixando pacote".to_owned()),
                fraction: Some(0.25),
            },
            false,
        );
        assert_eq!(installing.label, "JDT LS: Instalando (25%)");
        assert!(installing.tooltip.contains("Baixando pacote"));

        let init = build_lsp_status_hud_view(&LspServerStatus::Initializing, false);
        assert_eq!(init.label, "JDT LS: Inicializando");
        assert!(init.can_restart);

        let indexing = build_lsp_status_hud_view(
            &LspServerStatus::Indexing {
                message: Some("Indexando projeto".to_owned()),
                percentage: Some(68),
            },
            false,
        );
        assert_eq!(indexing.label, "JDT LS: Indexando (68%)");
        assert!(indexing.tooltip.contains("68%"));
        assert!(indexing.tooltip.contains("Indexando projeto"));

        let ready = build_lsp_status_hud_view(&LspServerStatus::Ready, false);
        assert_eq!(ready.label, "JDT LS: Pronto");
        assert_eq!(ready.color, SUCCESS);

        let unavailable = build_lsp_status_hud_view(
            &LspServerStatus::Unavailable {
                reason: "JDK 21+ não encontrado".to_owned(),
            },
            false,
        );
        assert_eq!(unavailable.label, "JDT LS: Indisponível");
        assert!(unavailable.tooltip.contains("JDK 21+ não encontrado"));
    }

    #[test]
    fn missing_jdk21_tooltip_keeps_f5_and_settings_hint() {
        let tip = format_missing_jdk21_tooltip("Nenhum JDK 21+ encontrado.");
        assert!(tip.contains("Nenhum JDK 21+ encontrado."));
        assert!(tip.contains("F5"));
        assert!(tip.contains("Configurações"));
    }
}

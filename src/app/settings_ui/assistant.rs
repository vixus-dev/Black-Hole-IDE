use super::super::lsp_bridge::{LspBridge, ToolInstallFeedback};
use super::SettingsDraft;
use crate::{
    lsp::LspServerStatus,
    settings::{AssistConfirmKey, AssistInsertMode, AssistMethodArgMode, AssistSortOrder},
    theme::{
        ACCENT, BORDER, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING, label,
    },
    tools::JdtlsInstallSource,
};
use eframe::egui::{self, Color32, RichText, Stroke, TextEdit};
use std::path::Path;

/// Ações disparadas pela aba `Assistente` que exigem diálogo nativo ou mutação em `LspBridge`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AssistantTabActions {
    pub(super) pick_jdtls_folder: bool,
    pub(super) pick_jdtls_jdk_folder: bool,
    pub(super) install_or_verify: bool,
    pub(super) restart: bool,
    pub(super) cancel_install: bool,
    pub(super) retry_install: bool,
}

pub(super) fn settings_tab_assistant(
    ui: &mut egui::Ui,
    lsp: &LspBridge,
    draft: &mut SettingsDraft,
    actions: &mut AssistantTabActions,
) {
    draw_jdtls_section(ui, lsp, draft, actions);
    section_divider(ui);
    draw_activation_section(ui, draft);
    section_divider(ui);
    draw_insertion_section(ui, draft);
    section_divider(ui);
    draw_sorting_and_filters_section(ui, draft);
}

fn draw_jdtls_section(
    ui: &mut egui::Ui,
    lsp: &LspBridge,
    draft: &mut SettingsDraft,
    actions: &mut AssistantTabActions,
) {
    section_heading(ui, "Eclipse JDT LS");

    let (status_text, status_color, status_detail) = describe_server_status(lsp.status());
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, status_color.gamma_multiply(0.55)))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("● Status do servidor: {status_text}"))
                    .size(12.5)
                    .strong()
                    .color(status_color),
            );
            if let Some(detail) = status_detail {
                wrapped_label(ui, detail, SECONDARY, 12.0);
            }

            draw_install_feedback(ui, lsp.tool_install_feedback(), actions);
            ui.add_space(4.0);
            draw_active_install_and_jdk_info(ui, lsp);
        });

    ui.add_space(6.0);
    let install_in_progress = matches!(
        lsp.tool_install_feedback(),
        ToolInstallFeedback::InProgress { .. }
    );
    ui.horizontal_wrapped(|ui| {
        let install_btn = ui
            .add_enabled(!install_in_progress, egui::Button::new("Instalar / Verificar"))
            .on_hover_text(
                "Verifica a instalação do Eclipse JDT LS ou inicia o download oficial em segundo plano",
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if install_btn.clicked() {
            actions.install_or_verify = true;
        }
        if hand_button(ui, "Reiniciar servidor") {
            actions.restart = true;
        }
    });

    ui.add_space(10.0);
    label(ui, "JDK 21+ para o servidor", TEXT, 13.0);
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let auto_selected = draft.jdtls_server_jdk_input.trim().is_empty();
        if selectable_pill(ui, "Detecção automática (JDK 21+)", auto_selected, None) {
            draft.jdtls_server_jdk_input.clear();
        }
        for jdk in lsp
            .available_jdks()
            .iter()
            .filter(|jdk| jdk.major_version >= 21)
        {
            let home_text = jdk.home.display().to_string();
            let selected = same_path_input(&draft.jdtls_server_jdk_input, &jdk.home);
            let chip_label = format!("{} (JDK {})", jdk.vendor_label(), jdk.version);
            if selectable_pill(ui, &chip_label, selected, Some(&home_text)) {
                draft.jdtls_server_jdk_input = home_text;
            }
        }
    });
    ui.add_space(4.0);
    draw_path_input_controls(
        ui,
        "assistant-jdk-path-actions",
        &mut draft.jdtls_server_jdk_input,
        "Detecção automática (JDK 21+)",
        &mut actions.pick_jdtls_jdk_folder,
    );

    ui.add_space(10.0);
    label(
        ui,
        "Caminho manual do Eclipse JDT LS (opcional)",
        TEXT,
        13.0,
    );
    ui.add_space(4.0);
    draw_path_input_controls(
        ui,
        "assistant-jdtls-path-actions",
        &mut draft.jdtls_manual_path_input,
        "Detecção / instalação automática gerenciada pela IDE",
        &mut actions.pick_jdtls_folder,
    );
}

fn draw_install_feedback(
    ui: &mut egui::Ui,
    feedback: &ToolInstallFeedback,
    actions: &mut AssistantTabActions,
) {
    match feedback {
        ToolInstallFeedback::Idle => {}
        ToolInstallFeedback::InProgress {
            progress, message, ..
        } => {
            ui.add_space(4.0);
            wrapped_label(ui, message, ACCENT, 12.0);
            ui.add_space(3.0);
            let bar_w = ui.available_width().max(120.0);
            let bar = match progress {
                Some(frac) => egui::ProgressBar::new(frac.clamp(0.0, 1.0))
                    .show_percentage()
                    .desired_width(bar_w),
                None => egui::ProgressBar::new(0.0)
                    .text("Em andamento...")
                    .animate(true)
                    .desired_width(bar_w),
            };
            ui.add(bar);
            ui.add_space(4.0);
            if hand_button(ui, "Cancelar") {
                actions.cancel_install = true;
            }
        }
        ToolInstallFeedback::Cancelled => {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                label(ui, "Instalação do Eclipse JDT LS cancelada.", WARNING, 12.0);
                if hand_button(ui, "Tentar novamente") {
                    actions.retry_install = true;
                }
            });
        }
        ToolInstallFeedback::Failed { reason } => {
            ui.add_space(4.0);
            wrapped_label(ui, format!("Falha na instalação: {reason}"), ERROR, 12.0);
            ui.add_space(3.0);
            if hand_button(ui, "Tentar novamente") {
                actions.retry_install = true;
            }
        }
        ToolInstallFeedback::Installed => {
            ui.add_space(4.0);
            label(ui, "✓ Eclipse JDT LS instalado.", SUCCESS, 12.0);
        }
    }
}

fn draw_active_install_and_jdk_info(ui: &mut egui::Ui, lsp: &LspBridge) {
    if let Some(install) = lsp.jdtls_install() {
        let source_label = match install.source {
            JdtlsInstallSource::Manual => "Manual",
            JdtlsInstallSource::Managed => "Gerenciada pela IDE",
            JdtlsInstallSource::Portable => "Portátil",
            JdtlsInstallSource::Standalone => "Detectada no sistema",
        };
        let version_suffix = install
            .manifest
            .as_ref()
            .map(|m| format!(" · v{}", m.version))
            .unwrap_or_default();
        wrapped_label(
            ui,
            format!(
                "Instalação ativa ({source_label}{version_suffix}): {}",
                install.home.display()
            ),
            SECONDARY,
            12.0,
        );
        if install.update_available {
            wrapped_label(
                ui,
                "⚠ Atualização disponível para a versão oficial do Eclipse JDT LS.",
                WARNING,
                12.0,
            );
        }
    } else {
        label(
            ui,
            "Instalação ativa: nenhuma instalação do Eclipse JDT LS detectada.",
            MUTED,
            12.0,
        );
    }

    if let Some(jdk) = lsp.server_jdk() {
        wrapped_label(
            ui,
            format!(
                "JDK 21+ em uso: {} (JDK {}) — {}",
                jdk.vendor_label(),
                jdk.version,
                jdk.home.display()
            ),
            SUCCESS,
            12.0,
        );
    } else if let Some(missing) = lsp.missing_jdk21_message() {
        wrapped_label(ui, format!("⚠ {missing}"), WARNING, 12.0);
    } else {
        label(ui, "JDK 21+ do servidor: aguardando detecção.", MUTED, 12.0);
    }
}

fn draw_activation_section(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    section_heading(ui, "Ativação");

    ui.checkbox(
        &mut draft.preferences.assist_auto_activate,
        "Ativar auto-ativação",
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Intervalo de auto-ativação (ms):");
        ui.add(
            egui::DragValue::new(&mut draft.preferences.assist_auto_activate_delay_ms)
                .range(0..=5000)
                .suffix(" ms"),
        );
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Teclas de ativação:");
        ui.add(
            TextEdit::singleline(&mut draft.preferences.assist_trigger_chars)
                .hint_text(".")
                .desired_width(140.0),
        );
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Tecla de confirmação:");
        for (mode, text) in [
            (AssistConfirmKey::Tab, "Tab"),
            (AssistConfirmKey::Enter, "Enter"),
            (AssistConfirmKey::TabOrEnter, "Tab ou Enter"),
        ] {
            if selectable_pill(ui, text, draft.preferences.assist_confirm_key == mode, None) {
                draft.preferences.assist_confirm_key = mode;
            }
        }
    });
    ui.add_space(4.0);
    ui.checkbox(
        &mut draft.preferences.expand_prefix_with_tab,
        "Expandir template prefix diretamente com Tab",
    );
}

fn draw_insertion_section(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    section_heading(ui, "Inserção");

    ui.horizontal_wrapped(|ui| {
        ui.label("Modo padrão:");
        ui.radio_value(
            &mut draft.preferences.assist_insert_mode,
            AssistInsertMode::Insert,
            "Inserir",
        );
        ui.radio_value(
            &mut draft.preferences.assist_insert_mode,
            AssistInsertMode::Overwrite,
            "Sobrescrever",
        );
    });
    wrapped_label(
        ui,
        "Segure Ctrl enquanto o popup está aberto para alternar momentaneamente entre Inserir e Sobrescrever.",
        SECONDARY,
        12.0,
    );
    ui.add_space(4.0);
    ui.checkbox(
        &mut draft.preferences.assist_auto_import,
        "Adicionar import automaticamente em vez de nome qualificado",
    );
    ui.checkbox(
        &mut draft.preferences.assist_fill_method_args,
        "Preencher argumentos de método",
    );
    ui.indent("assist-method-arg-mode", |ui| {
        ui.add_enabled_ui(draft.preferences.assist_fill_method_args, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(
                    &mut draft.preferences.assist_method_arg_mode,
                    AssistMethodArgMode::ParameterNames,
                    "Nomes dos parâmetros",
                );
                ui.radio_value(
                    &mut draft.preferences.assist_method_arg_mode,
                    AssistMethodArgMode::BestGuess,
                    "Melhores argumentos sugeridos",
                );
            });
        });
    });
}

fn draw_sorting_and_filters_section(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    section_heading(ui, "Ordenação e Filtros");

    ui.horizontal_wrapped(|ui| {
        ui.label("Ordenar propostas:");
        for (order, text) in [
            (AssistSortOrder::Relevance, "Por relevância"),
            (AssistSortOrder::Alphabetical, "Alfabética"),
        ] {
            if selectable_pill(ui, text, draft.preferences.assist_sort_order == order, None) {
                draft.preferences.assist_sort_order = order;
            }
        }
    });
    ui.add_space(4.0);
    ui.checkbox(
        &mut draft.preferences.assist_match_camel_case,
        "Mostrar correspondências camelCase",
    );
    ui.checkbox(
        &mut draft.preferences.assist_match_subword,
        "Mostrar correspondências subword",
    );
    ui.checkbox(
        &mut draft.preferences.assist_hide_not_visible,
        "Ocultar propostas não visíveis no contexto",
    );
    ui.checkbox(
        &mut draft.preferences.assist_hide_deprecated,
        "Ocultar referências depreciadas (@Deprecated)",
    );
}

fn describe_server_status(status: &LspServerStatus) -> (String, Color32, Option<String>) {
    match status {
        LspServerStatus::Ready => (
            "Pronto".to_owned(),
            SUCCESS,
            Some("Servidor Eclipse JDT LS pronto para autocompletar e diagnósticos.".to_owned()),
        ),
        LspServerStatus::Initializing => (
            "Inicializando".to_owned(),
            ACCENT,
            Some("Inicializando servidor Eclipse JDT LS...".to_owned()),
        ),
        LspServerStatus::Indexing {
            message,
            percentage,
        } => {
            let label = match percentage {
                Some(pct) => format!("Indexando ({pct}%)"),
                None => "Indexando".to_owned(),
            };
            let detail = message
                .clone()
                .or_else(|| Some("Indexando workspace Java...".to_owned()));
            (label, ACCENT, detail)
        }
        LspServerStatus::Installing { message, fraction } => {
            let label = match fraction.map(|f| (f.clamp(0.0, 1.0) * 100.0).round() as u32) {
                Some(pct) => format!("Instalando ({pct}%)"),
                None => "Instalando".to_owned(),
            };
            (label, ACCENT, message.clone())
        }
        LspServerStatus::Unavailable { reason } => {
            ("Indisponível".to_owned(), WARNING, Some(reason.clone()))
        }
    }
}

fn draw_path_input_controls(
    ui: &mut egui::Ui,
    id_salt: &str,
    input: &mut String,
    hint: &str,
    pick_clicked: &mut bool,
) {
    ui.add(
        TextEdit::singleline(input)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    ui.add_space(4.0);
    ui.push_id(id_salt, |ui| {
        ui.horizontal_wrapped(|ui| {
            if hand_button(ui, "Selecionar pasta...") {
                *pick_clicked = true;
            }
            if hand_button(ui, "Usar automático") {
                input.clear();
            }
        });
    });
}

fn hand_button(ui: &mut egui::Ui, text: &str) -> bool {
    ui.button(text)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn section_heading(ui: &mut egui::Ui, title: &str) {
    label(ui, title, MUTED, 12.0);
    ui.add_space(6.0);
}

fn section_divider(ui: &mut egui::Ui) {
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);
}

fn wrapped_label(ui: &mut egui::Ui, text: impl Into<String>, color: Color32, size: f32) {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(color)).wrap());
}

fn selectable_pill(ui: &mut egui::Ui, text: &str, selected: bool, tooltip: Option<&str>) -> bool {
    let btn = egui::Button::new(RichText::new(text).size(12.0).strong().color(if selected {
        ACCENT
    } else {
        SECONDARY
    }))
    .fill(if selected {
        ACCENT.gamma_multiply(0.18)
    } else {
        RAISED
    })
    .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
    .corner_radius(5.0);
    let mut resp = ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(tip) = tooltip {
        resp = resp.on_hover_text(tip);
    }
    resp.clicked()
}

fn same_path_input(raw: &str, target: &Path) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let target_str = target.to_string_lossy();
    #[cfg(windows)]
    {
        trimmed.eq_ignore_ascii_case(&target_str)
    }
    #[cfg(not(windows))]
    {
        trimmed == target_str
    }
}

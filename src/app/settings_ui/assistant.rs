use super::super::lsp_bridge::LspBridge;
use super::SettingsDraft;
use crate::theme::{MUTED, SECONDARY, label};
use eframe::egui;

/// Ações disparadas pela aba `Assistente` que exigem diálogo nativo ou mutação em `LspBridge`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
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
    let _ = (lsp, draft, actions);
    label(ui, "Code Assistant e Eclipse JDT LS", MUTED, 12.0);
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new("Configurações de auto-ativação, inserção, filtros e Eclipse JDT LS.")
            .size(12.5)
            .color(SECONDARY),
    );
}

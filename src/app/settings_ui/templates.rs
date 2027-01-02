use crate::templates::TemplateCatalog;
use crate::theme::{MUTED, SECONDARY, label};
use eframe::egui;

/// Estado transiente de edição e filtro da aba `Templates` (não marca o rascunho como sujo).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::app) struct TemplatesTabDraft {}

pub(super) fn settings_tab_templates(
    ui: &mut egui::Ui,
    catalog: &mut TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
) {
    let _ = (catalog, tab_draft);
    label(ui, "Templates de Código (Prefix e Postfix)", MUTED, 12.0);
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(
            "Gerencie templates Prefix e Postfix, variáveis vinculadas e visualização ao vivo.",
        )
        .size(12.5)
        .color(SECONDARY),
    );
}

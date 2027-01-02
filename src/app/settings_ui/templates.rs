#[path = "templates_preview.rs"]
mod templates_preview;

use crate::templates::{
    PostfixContext, TemplateCatalog, TemplateCatalogEntry, TemplateMode, TemplateOrigin,
};
use crate::theme::{
    ACCENT, BORDER, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke, TextEdit};

/// Filtro de listagem exibido na barra superior da aba `Templates`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum TemplateFilter {
    #[default]
    All,
    Prefix,
    Postfix,
    Custom,
}

impl TemplateFilter {
    const ALL: [Self; 4] = [Self::All, Self::Prefix, Self::Postfix, Self::Custom];

    fn label(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::Prefix => "Prefix",
            Self::Postfix => "Postfix",
            Self::Custom => "Personalizados",
        }
    }

    fn matches(self, entry: &TemplateCatalogEntry) -> bool {
        match self {
            Self::All => true,
            Self::Prefix => entry.template.mode == TemplateMode::Prefix,
            Self::Postfix => entry.template.mode == TemplateMode::Postfix,
            Self::Custom => entry.origin == TemplateOrigin::Custom,
        }
    }
}

/// Representação com `Default` para o seletor de modo no formulário do editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum TemplateModeChoice {
    #[default]
    Prefix,
    Postfix,
}

impl TemplateModeChoice {
    pub(super) fn from_mode(mode: TemplateMode) -> Self {
        match mode {
            TemplateMode::Prefix => Self::Prefix,
            TemplateMode::Postfix => Self::Postfix,
        }
    }

    pub(super) fn into_mode(self) -> TemplateMode {
        match self {
            Self::Prefix => TemplateMode::Prefix,
            Self::Postfix => TemplateMode::Postfix,
        }
    }
}

/// Estado transiente de edição e filtro da aba `Templates` (não marca o rascunho como sujo).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::app) struct TemplatesTabDraft {
    pub(in crate::app) search: String,
    pub(in crate::app) filter: TemplateFilter,
    pub(in crate::app) selected_id: Option<String>,
    pub(in crate::app) creating_new: bool,
    pub(in crate::app) form_shortcut: String,
    pub(in crate::app) form_description: String,
    pub(in crate::app) form_mode: TemplateModeChoice,
    pub(in crate::app) form_postfix_context: PostfixContext,
    pub(in crate::app) form_body: String,
    pub(in crate::app) form_disabled: bool,
    pub(in crate::app) validation_error: Option<String>,
    pub(in crate::app) status_message: Option<String>,
    pub(in crate::app) variable_menu_open: bool,
    pub(in crate::app) body_cursor_char_idx: Option<usize>,
}

/// Renderiza a aba `Templates` das Configurações (`CA-IS-02`, `CA-IS-03`).
pub(super) fn settings_tab_templates(
    ui: &mut egui::Ui,
    catalog: &mut TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
) {
    ensure_selection_synced(catalog, tab_draft);

    render_header_and_catalog_actions(ui, catalog, tab_draft);
    ui.add_space(6.0);
    render_search_and_filters(ui, tab_draft);
    ui.add_space(6.0);
    render_crud_toolbar(ui, catalog, tab_draft);
    ui.add_space(6.0);
    render_template_list(ui, catalog, tab_draft);
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    templates_preview::render_template_editor(ui, catalog, tab_draft);
}

pub(super) fn ensure_selection_synced(
    catalog: &TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
) {
    if tab_draft.creating_new {
        return;
    }
    if let Some(id) = tab_draft.selected_id.as_deref()
        && catalog.find_by_id(id).is_some()
    {
        return;
    }
    if let Some(first) = catalog.list_entries().into_iter().next() {
        load_entry_into_form(tab_draft, &first);
    } else {
        tab_draft.selected_id = None;
    }
}

pub(super) fn load_entry_into_form(
    tab_draft: &mut TemplatesTabDraft,
    entry: &TemplateCatalogEntry,
) {
    tab_draft.creating_new = false;
    tab_draft.selected_id = Some(entry.template.id.clone());
    tab_draft.form_shortcut = entry.template.shortcut.clone();
    tab_draft.form_description = entry.template.description.clone();
    tab_draft.form_mode = TemplateModeChoice::from_mode(entry.template.mode);
    tab_draft.form_postfix_context = entry.template.postfix_context;
    tab_draft.form_body = entry.template.body.clone();
    tab_draft.form_disabled = !entry.template.enabled;
    tab_draft.validation_error = None;
    tab_draft.variable_menu_open = false;
    tab_draft.body_cursor_char_idx = None;
}

fn enter_new_template_mode(tab_draft: &mut TemplatesTabDraft) {
    tab_draft.creating_new = true;
    tab_draft.selected_id = None;
    tab_draft.form_shortcut.clear();
    tab_draft.form_description.clear();
    tab_draft.form_mode = TemplateModeChoice::Prefix;
    tab_draft.form_postfix_context = PostfixContext::Any;
    tab_draft.form_body.clear();
    tab_draft.form_disabled = false;
    tab_draft.validation_error = None;
    tab_draft.status_message = None;
    tab_draft.variable_menu_open = false;
    tab_draft.body_cursor_char_idx = None;
}

fn render_header_and_catalog_actions(
    ui: &mut egui::Ui,
    catalog: &mut TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
) {
    ui.horizontal_wrapped(|ui| {
        label(ui, "Templates de Código (Prefix e Postfix)", MUTED, 12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Restaurar tudo (remover personalizados)")
                            .size(11.5)
                            .color(WARNING),
                    )
                    .fill(RAISED)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(5.0),
                )
                .on_hover_text(
                    "Restaura todos os templates embutidos e remove todos os personalizados",
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                catalog.reset_to_defaults(true);
                tab_draft.creating_new = false;
                tab_draft.selected_id = None;
                ensure_selection_synced(catalog, tab_draft);
                tab_draft.status_message = Some(
                    "Catálogo restaurado aos padrões de fábrica (personalizados removidos)."
                        .to_owned(),
                );
            }

            if ui
                .add(
                    egui::Button::new(RichText::new("Restaurar padrões").size(11.5).color(TEXT))
                        .fill(RAISED)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(5.0),
                )
                .on_hover_text(
                    "Restaura todos os templates embutidos modificados, preservando os personalizados",
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                catalog.restore_all_builtins();
                if let Some(id) = tab_draft.selected_id.as_deref()
                    && let Some(entry) = catalog.find_by_id(id)
                {
                    load_entry_into_form(tab_draft, &entry);
                }
                tab_draft.status_message =
                    Some("Templates embutidos restaurados aos padrões originais.".to_owned());
            }
        });
    });
}

fn render_search_and_filters(ui: &mut egui::Ui, tab_draft: &mut TemplatesTabDraft) {
    ui.horizontal(|ui| {
        let search_w = (ui.available_width() - 72.0).max(140.0);
        ui.add_sized(
            [search_w, 24.0],
            TextEdit::singleline(&mut tab_draft.search)
                .hint_text("Buscar por atalho ou descrição..."),
        );
        if ui
            .add_enabled(
                !tab_draft.search.is_empty(),
                egui::Button::new(RichText::new("Limpar").size(12.0).color(SECONDARY))
                    .fill(RAISED)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(5.0),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            tab_draft.search.clear();
        }
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for filter in TemplateFilter::ALL {
            let selected = tab_draft.filter == filter;
            let btn = egui::Button::new(
                RichText::new(filter.label())
                    .size(12.0)
                    .strong()
                    .color(if selected { ACCENT } else { SECONDARY }),
            )
            .fill(if selected {
                ACCENT.gamma_multiply(0.18)
            } else {
                RAISED
            })
            .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
            .corner_radius(5.0);
            if ui
                .add(btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                tab_draft.filter = filter;
            }
        }
    });
}

fn render_crud_toolbar(
    ui: &mut egui::Ui,
    catalog: &mut TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
) {
    let selected_entry = tab_draft
        .selected_id
        .as_deref()
        .and_then(|id| catalog.find_by_id(id));
    let can_duplicate = selected_entry.is_some();
    let can_delete = selected_entry
        .as_ref()
        .is_some_and(|e| e.origin == TemplateOrigin::Custom);
    let can_restore_one = selected_entry
        .as_ref()
        .is_some_and(|e| e.origin == TemplateOrigin::BuiltinOverridden);

    ui.horizontal_wrapped(|ui| {
        if action_button(ui, "Novo", true, false).clicked() {
            enter_new_template_mode(tab_draft);
        }

        if action_button(
            ui,
            "Editar",
            selected_entry.is_some() || tab_draft.creating_new,
            false,
        )
        .clicked()
        {
            if tab_draft.creating_new {
                tab_draft.creating_new = false;
                ensure_selection_synced(catalog, tab_draft);
            } else if let Some(entry) = selected_entry.as_ref() {
                load_entry_into_form(tab_draft, entry);
            }
            ui.ctx()
                .memory_mut(|m| m.request_focus(egui::Id::unique("templates-editor-shortcut")));
        }

        if action_button(ui, "Duplicar", can_duplicate, false).clicked()
            && let Some(entry) = selected_entry.as_ref()
        {
            match catalog.duplicate_template(&entry.template.id, None) {
                Ok(copy) => {
                    if let Some(created_entry) = catalog.find_by_id(&copy.id) {
                        load_entry_into_form(tab_draft, &created_entry);
                    }
                    tab_draft.status_message = Some(format!(
                        "Template '{}' duplicado como '{}'.",
                        entry.template.display_shortcut(),
                        copy.display_shortcut()
                    ));
                }
                Err(err) => tab_draft.validation_error = Some(err),
            }
        }

        if action_button(ui, "Excluir", can_delete, true).clicked()
            && let Some(entry) = selected_entry.as_ref()
        {
            let shortcut = entry.template.display_shortcut();
            match catalog.delete_custom(&entry.template.id) {
                Ok(()) => {
                    tab_draft.selected_id = None;
                    ensure_selection_synced(catalog, tab_draft);
                    tab_draft.status_message =
                        Some(format!("Template personalizado '{shortcut}' excluído."));
                }
                Err(err) => tab_draft.validation_error = Some(err),
            }
        }

        if action_button(ui, "Restaurar padrão", can_restore_one, false).clicked()
            && let Some(entry) = selected_entry.as_ref()
        {
            let id = entry.template.id.clone();
            match catalog.restore_builtin(&id) {
                Ok(()) => {
                    if let Some(restored) = catalog.find_by_id(&id) {
                        load_entry_into_form(tab_draft, &restored);
                    }
                    tab_draft.status_message =
                        Some("Template embutido restaurado ao padrão original.".to_owned());
                }
                Err(err) => tab_draft.validation_error = Some(err),
            }
        }
    });
}

fn action_button(ui: &mut egui::Ui, text: &str, enabled: bool, danger: bool) -> egui::Response {
    let fg = if !enabled {
        MUTED
    } else if danger {
        ERROR
    } else {
        TEXT
    };
    let btn = egui::Button::new(RichText::new(text).size(12.0).color(fg))
        .fill(RAISED)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(5.0);
    ui.add_enabled(enabled, btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn render_template_list(
    ui: &mut egui::Ui,
    catalog: &mut TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
) {
    let needle = tab_draft.search.trim().to_ascii_lowercase();
    let entries: Vec<TemplateCatalogEntry> = catalog
        .list_entries()
        .into_iter()
        .filter(|entry| {
            tab_draft.filter.matches(entry)
                && (needle.is_empty()
                    || entry
                        .template
                        .shortcut
                        .to_ascii_lowercase()
                        .contains(&needle)
                    || entry
                        .template
                        .display_shortcut()
                        .to_ascii_lowercase()
                        .contains(&needle)
                    || entry
                        .template
                        .description
                        .to_ascii_lowercase()
                        .contains(&needle))
        })
        .collect();

    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical()
                .id_salt("templates-catalog-list")
                .max_height(165.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if entries.is_empty() {
                        label(
                            ui,
                            "Nenhum template encontrado para o filtro atual.",
                            MUTED,
                            12.0,
                        );
                        return;
                    }
                    for entry in &entries {
                        render_template_row(ui, catalog, tab_draft, entry);
                        ui.add_space(3.0);
                    }
                });
        });
}

fn render_template_row(
    ui: &mut egui::Ui,
    catalog: &mut TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
    entry: &TemplateCatalogEntry,
) {
    let is_selected =
        !tab_draft.creating_new && tab_draft.selected_id.as_deref() == Some(&entry.template.id);
    let bg = if is_selected {
        ACCENT.gamma_multiply(0.14)
    } else {
        EDITOR
    };
    let border_color = if is_selected { ACCENT } else { BORDER };

    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border_color))
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(7, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let mut enabled = entry.template.enabled;
                if ui
                    .checkbox(&mut enabled, "")
                    .on_hover_text("Ativar ou desativar este template")
                    .changed()
                {
                    if let Err(err) = catalog.set_enabled(&entry.template.id, enabled) {
                        tab_draft.validation_error = Some(err);
                    } else if is_selected {
                        tab_draft.form_disabled = !enabled;
                    }
                }

                let inner_resp = ui
                    .scope(|ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(entry.template.display_shortcut())
                                    .monospace()
                                    .size(12.5)
                                    .strong()
                                    .color(if entry.template.enabled {
                                        ACCENT
                                    } else {
                                        MUTED
                                    }),
                            );
                            badge_pill(ui, entry.template.mode.label_pt(), RAISED, SECONDARY);
                            let (origin_label, origin_color) = match entry.origin {
                                TemplateOrigin::Builtin => ("Padrão", MUTED),
                                TemplateOrigin::BuiltinOverridden => ("Editado", WARNING),
                                TemplateOrigin::Custom => ("Personalizado", SUCCESS),
                            };
                            badge_pill(ui, origin_label, RAISED, origin_color);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&entry.template.description)
                                        .size(12.0)
                                        .color(if entry.template.enabled { TEXT } else { MUTED }),
                                )
                                .truncate(),
                            );
                        });
                    })
                    .response;

                let row_resp = ui
                    .interact(
                        inner_resp.rect,
                        ui.scope_id().with(("template-row", &entry.template.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);

                if row_resp.clicked() {
                    load_entry_into_form(tab_draft, entry);
                    tab_draft.status_message = None;
                }
            });
        });
}

fn badge_pill(ui: &mut egui::Ui, text: &str, fill: egui::Color32, fg: egui::Color32) {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).color(fg));
        });
}

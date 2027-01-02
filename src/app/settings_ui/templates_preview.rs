use super::{TemplateModeChoice, TemplatesTabDraft, ensure_selection_synced, load_entry_into_form};
use crate::templates::{
    CodeTemplate, PostfixContext, TemplateCatalog, TemplateExpandContext, TemplateMode,
    expand_template, is_builtin_template_id, normalize_shortcut, validate_code_template,
    validate_template_syntax,
};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, GLASS_POPUP_BORDER, GLASS_POPUP_FILL, MUTED, RAISED,
    SECONDARY, SUCCESS, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, CornerRadius, FontId, Layout, RichText, Stroke, TextEdit, Vec2};

/// Snippet Java representativo usado para o preview ao vivo dos templates.
const SAMPLE_JAVA_SOURCE: &str = "\
public class Demo {
    void exemplo() {
        int total = 10;
        List<String> itens = List.of(\"a\", \"b\");
        Map<String, Integer> mapa = Map.of(\"k\", 1);
        boolean ativo = true;
        
    }
}";

/// Catálogo completo de variáveis suportadas: `(snippet, descrição, postfix_only)`.
const TEMPLATE_VARIABLES: &[(&str, &str, bool)] = &[
    (
        "${cursor}",
        "Posição final do cursor após concluir os campos navegáveis",
        false,
    ),
    (
        "${expr}",
        "Expressão capturada antes do ponto (exclusivo de Postfix)",
        true,
    ),
    (
        "${index}",
        "Campo livre espelhado (ex.: índice em laços for)",
        false,
    ),
    (
        "${var:localVar}",
        "Última variável local compatível citada/declarada no escopo",
        false,
    ),
    (
        "${limit:var(int,long)}",
        "Variável inteira (int ou long) sugerida pelo escopo",
        false,
    ),
    (
        "${iterable:var(Iterable,array)}",
        "Variável Iterable ou array sugerida pelo escopo",
        false,
    ),
    (
        "${element_type}",
        "Tipo inferido do elemento em iterações (foreach / .for)",
        false,
    ),
    (
        "${iterable_element}",
        "Nome sugerido para a variável do elemento iterado",
        false,
    ),
    (
        "${key_type}",
        "Tipo inferido da chave ao iterar um Map",
        false,
    ),
    (
        "${value_type}",
        "Tipo inferido do valor ao iterar um Map",
        false,
    ),
    ("$$", "Caractere literal '$' escapado", false),
];

/// Renderiza o formulário de edição/criação do template e seu preview ao vivo.
pub(super) fn render_template_editor(
    ui: &mut egui::Ui,
    catalog: &mut TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
) {
    let title = if tab_draft.creating_new {
        "Novo template personalizado"
    } else {
        "Editor de template"
    };
    ui.horizontal(|ui| {
        label(ui, title, MUTED, 12.0);
        if !tab_draft.creating_new
            && let Some(id) = tab_draft.selected_id.as_deref()
        {
            ui.label(RichText::new(format!("({id})")).size(11.0).color(MUTED));
        }
    });
    ui.add_space(4.0);

    let mut form_changed = false;
    ui.horizontal(|ui| {
        label(ui, "Atalho:", SECONDARY, 12.0);
        let shortcut_resp = ui.add_sized(
            [130.0, 22.0],
            TextEdit::singleline(&mut tab_draft.form_shortcut)
                .id(egui::Id::unique("templates-editor-shortcut"))
                .hint_text("ex.: logi"),
        );
        form_changed |= shortcut_resp.changed();

        label(ui, "Modo:", SECONDARY, 12.0);
        for (choice, text) in [
            (TemplateModeChoice::Prefix, "Prefix"),
            (TemplateModeChoice::Postfix, "Postfix"),
        ] {
            let selected = tab_draft.form_mode == choice;
            let btn = egui::Button::new(RichText::new(text).size(12.0).color(if selected {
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
            if ui
                .add(btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
                && tab_draft.form_mode != choice
            {
                tab_draft.form_mode = choice;
                form_changed = true;
            }
        }
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        label(ui, "Descrição:", SECONDARY, 12.0);
        let desc_resp = ui.add(
            TextEdit::singleline(&mut tab_draft.form_description)
                .id(egui::Id::unique("templates-editor-description"))
                .hint_text("Descrição exibida no assistente e na lista")
                .desired_width(f32::INFINITY),
        );
        form_changed |= desc_resp.changed();
    });

    if tab_draft.form_mode == TemplateModeChoice::Postfix {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            label(ui, "Contexto Postfix:", SECONDARY, 12.0);
            let before = tab_draft.form_postfix_context;
            egui::ComboBox::from_id_salt("templates-postfix-context-combo")
                .selected_text(tab_draft.form_postfix_context.label_pt())
                .width(230.0)
                .show_ui(ui, |ui| {
                    for ctx in PostfixContext::ALL {
                        ui.selectable_value(
                            &mut tab_draft.form_postfix_context,
                            ctx,
                            ctx.label_pt(),
                        );
                    }
                });
            if tab_draft.form_postfix_context != before {
                form_changed = true;
            }
        });
    }

    ui.add_space(6.0);
    let body_edit_id = egui::Id::unique("templates-editor-body");
    ui.horizontal(|ui| {
        label(ui, "Corpo do template:", SECONDARY, 12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if render_variable_picker_button(
                ui,
                &mut tab_draft.form_body,
                &mut tab_draft.body_cursor_char_idx,
                &mut tab_draft.variable_menu_open,
                body_edit_id,
                tab_draft.form_mode.into_mode(),
            ) {
                form_changed = true;
            }
        });
    });

    ui.add_space(3.0);
    let body_out = TextEdit::multiline(&mut tab_draft.form_body)
        .id(body_edit_id)
        .font(FontId::monospace(13.0))
        .desired_rows(5)
        .desired_width(f32::INFINITY)
        .hint_text("Digite o código do template usando ${cursor}, ${index}, ${var:localVar}...")
        .show(ui);
    if let Some(range) = body_out.cursor_range {
        tab_draft.body_cursor_char_idx = Some(range.primary.index.into());
    }
    form_changed |= body_out.response.changed();

    let candidate = build_candidate_from_draft(tab_draft);
    handle_editor_validation_and_actions(ui, catalog, tab_draft, &candidate, form_changed);

    if let Some(err) = &tab_draft.validation_error {
        ui.add_space(4.0);
        ui.label(RichText::new(format!("⚠ {err}")).size(12.0).color(ERROR));
    } else if let Some(msg) = &tab_draft.status_message {
        ui.add_space(4.0);
        ui.label(RichText::new(msg).size(12.0).color(SUCCESS));
    }

    render_live_preview(ui, &candidate, tab_draft.validation_error.as_deref());
}

fn handle_editor_validation_and_actions(
    ui: &mut egui::Ui,
    catalog: &mut TemplateCatalog,
    tab_draft: &mut TemplatesTabDraft,
    candidate: &CodeTemplate,
    form_changed: bool,
) {
    if tab_draft.creating_new {
        if form_changed {
            tab_draft.status_message = None;
            tab_draft.validation_error = if candidate.body.is_empty() {
                None
            } else if candidate.shortcut.is_empty() || candidate.description.trim().is_empty() {
                validate_template_syntax(&candidate.body, candidate.mode).err()
            } else {
                validate_code_template(candidate).err()
            };
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let add_btn = egui::Button::new(
                RichText::new("Adicionar template")
                    .size(12.0)
                    .strong()
                    .color(CANVAS),
            )
            .fill(ACCENT)
            .stroke(Stroke::new(1.0, ACCENT))
            .corner_radius(5.0);
            if ui
                .add(add_btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                match validate_code_template(candidate)
                    .and_then(|()| catalog.upsert_template(candidate.clone()))
                {
                    Ok(created) => {
                        if let Some(entry) = catalog.find_by_id(&created.id) {
                            load_entry_into_form(tab_draft, &entry);
                        } else {
                            tab_draft.creating_new = false;
                            tab_draft.selected_id = Some(created.id.clone());
                        }
                        tab_draft.status_message = Some(format!(
                            "Template '{}' adicionado ao catálogo.",
                            created.display_shortcut()
                        ));
                    }
                    Err(err) => tab_draft.validation_error = Some(err),
                }
            }

            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Cancelar criação")
                            .size(12.0)
                            .color(SECONDARY),
                    )
                    .fill(RAISED)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(5.0),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                tab_draft.creating_new = false;
                tab_draft.validation_error = None;
                ensure_selection_synced(catalog, tab_draft);
            }
        });
    } else if form_changed && tab_draft.selected_id.is_some() {
        tab_draft.status_message = None;
        match validate_code_template(candidate)
            .and_then(|()| catalog.upsert_template(candidate.clone()))
        {
            Ok(_) => tab_draft.validation_error = None,
            Err(err) => tab_draft.validation_error = Some(err),
        }
    }
}

fn build_candidate_from_draft(tab_draft: &TemplatesTabDraft) -> CodeTemplate {
    let mode = tab_draft.form_mode.into_mode();
    let id = if tab_draft.creating_new {
        String::new()
    } else {
        tab_draft.selected_id.clone().unwrap_or_default()
    };
    CodeTemplate {
        id: id.clone(),
        shortcut: normalize_shortcut(&tab_draft.form_shortcut),
        description: tab_draft.form_description.clone(),
        mode,
        postfix_context: if mode == TemplateMode::Prefix {
            PostfixContext::Any
        } else {
            tab_draft.form_postfix_context
        },
        body: tab_draft.form_body.clone(),
        enabled: !tab_draft.form_disabled,
        is_builtin: !id.is_empty() && is_builtin_template_id(&id),
    }
}

/// Renderiza o botão "Inserir variável..." e seu popover com explicação inline das variáveis.
fn render_variable_picker_button(
    ui: &mut egui::Ui,
    body: &mut String,
    cursor_char_idx: &mut Option<usize>,
    menu_open: &mut bool,
    body_edit_id: egui::Id,
    mode: TemplateMode,
) -> bool {
    let was_open = *menu_open;
    let btn = egui::Button::new(
        RichText::new("Inserir variável...")
            .size(12.0)
            .color(ACCENT),
    )
    .fill(RAISED)
    .stroke(Stroke::new(
        1.0,
        if was_open {
            ACCENT
        } else {
            ACCENT.gamma_multiply(0.55)
        },
    ))
    .corner_radius(5.0);
    let btn_resp = ui
        .add(btn)
        .on_hover_text("Lista as variáveis suportadas para inserir no corpo do template")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if btn_resp.clicked() {
        *menu_open = !*menu_open;
    }

    if !*menu_open {
        return false;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *menu_open = false;
        return false;
    }

    let mut inserted = false;
    let anchor = btn_resp.rect.left_bottom() + Vec2::new(0.0, 4.0);
    let area_resp = egui::Area::new(egui::Id::unique("templates-variable-picker-popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .constrain_to(ui.ctx().content_rect())
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(GLASS_POPUP_FILL)
                .stroke(Stroke::new(1.0, GLASS_POPUP_BORDER))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(390.0);
                    label(
                        ui,
                        "Clique em uma variável para inserir no corpo:",
                        MUTED,
                        11.5,
                    );
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("templates-variable-picker-scroll")
                        .max_height(210.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for &(snippet, description, postfix_only) in TEMPLATE_VARIABLES {
                                let clicked = ui
                                    .horizontal(|ui| {
                                        let chip = egui::Button::new(
                                            RichText::new(snippet)
                                                .monospace()
                                                .size(11.5)
                                                .strong()
                                                .color(
                                                    if postfix_only && mode == TemplateMode::Prefix
                                                    {
                                                        WARNING
                                                    } else {
                                                        ACCENT
                                                    },
                                                ),
                                        )
                                        .fill(EDITOR)
                                        .stroke(Stroke::new(1.0, BORDER))
                                        .corner_radius(4.0);
                                        let clicked_btn = ui
                                            .add(chip)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked();
                                        ui.label(
                                            RichText::new(description).size(11.5).color(SECONDARY),
                                        );
                                        clicked_btn
                                    })
                                    .inner;
                                if clicked {
                                    insert_snippet_at_cursor(
                                        ui.ctx(),
                                        body_edit_id,
                                        body,
                                        cursor_char_idx,
                                        snippet,
                                    );
                                    inserted = true;
                                    *menu_open = false;
                                }
                            }
                        });
                });
        });

    if was_open && area_resp.response.clicked_elsewhere() && !btn_resp.clicked() {
        *menu_open = false;
    }

    inserted
}

/// Insere `snippet` no corpo do template na posição atual do cursor (ou ao final).
fn insert_snippet_at_cursor(
    ctx: &egui::Context,
    body_edit_id: egui::Id,
    body: &mut String,
    cursor_char_idx: &mut Option<usize>,
    snippet: &str,
) {
    let total_chars = body.chars().count();
    let char_idx = cursor_char_idx.unwrap_or(total_chars).min(total_chars);
    let byte_idx = body
        .char_indices()
        .nth(char_idx)
        .map_or(body.len(), |(idx, _)| idx);
    body.insert_str(byte_idx, snippet);

    let next_char_idx = char_idx + snippet.chars().count();
    *cursor_char_idx = Some(next_char_idx);
    if let Some(mut state) = egui::TextEdit::load_state(ctx, body_edit_id) {
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(next_char_idx),
            )));
        egui::TextEdit::store_state(ctx, body_edit_id, state);
    }
}

/// Renderiza a pré-visualização ao vivo do template usando `expand_template`.
fn render_live_preview(
    ui: &mut egui::Ui,
    candidate: &CodeTemplate,
    validation_error: Option<&str>,
) {
    ui.add_space(6.0);
    label(ui, "Preview ao vivo", MUTED, 12.0);
    ui.add_space(3.0);

    let postfix_expr =
        (candidate.mode == TemplateMode::Postfix).then_some(match candidate.postfix_context {
            PostfixContext::Numeric | PostfixContext::Any => "total",
            PostfixContext::Boolean => "ativo",
            PostfixContext::IterableOrArray | PostfixContext::Reference => "itens",
        });

    let ctx_summary = if let Some(expr) = postfix_expr {
        format!(
            "Contexto Java de exemplo: int total = 10; List<String> itens = ...; boolean ativo = true; | Expressão: {expr}"
        )
    } else {
        "Contexto Java de exemplo: int total = 10; List<String> itens = List.of(\"a\", \"b\"); boolean ativo = true;".to_owned()
    };
    ui.label(RichText::new(ctx_summary).size(11.5).color(SECONDARY));
    ui.add_space(4.0);

    egui::Frame::new()
        .fill(EDITOR)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(err) = validation_error {
                ui.label(RichText::new(err).size(12.0).color(ERROR));
                return;
            }
            if candidate.body.is_empty() {
                ui.label(
                    RichText::new("Digite o corpo do template para visualizar a expansão ao vivo.")
                        .size(12.0)
                        .color(MUTED),
                );
                return;
            }
            let syntax_check = if candidate.id.is_empty() && candidate.shortcut.is_empty() {
                validate_template_syntax(&candidate.body, candidate.mode)
            } else {
                validate_code_template(candidate)
            };
            if let Err(err) = syntax_check {
                ui.label(RichText::new(err).size(12.0).color(ERROR));
                return;
            }

            let cursor_byte = SAMPLE_JAVA_SOURCE
                .find("        \n")
                .map_or(SAMPLE_JAVA_SOURCE.len(), |pos| pos + 8);
            let ctx = TemplateExpandContext {
                source: SAMPLE_JAVA_SOURCE,
                cursor_byte,
                base_indent: "",
                postfix_expr,
                line_ending: Some("\n"),
            };
            match expand_template(candidate, ctx) {
                Ok(expansion) => {
                    ui.label(
                        RichText::new(&expansion.text)
                            .font(FontId::monospace(12.5))
                            .color(TEXT),
                    );
                    if !expansion.tabstops.is_empty() {
                        ui.add_space(4.0);
                        let names: Vec<&str> =
                            expansion.tabstops.iter().map(|g| g.id.as_str()).collect();
                        ui.label(
                            RichText::new(format!("Campos navegáveis (Tab): {}", names.join(", ")))
                                .size(11.0)
                                .color(MUTED),
                        );
                    }
                }
                Err(err) => {
                    ui.label(RichText::new(err).size(12.0).color(WARNING));
                }
            }
        });
}

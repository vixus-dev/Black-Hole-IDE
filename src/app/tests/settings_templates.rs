use super::code_editor::cursor::{CursorSelection, EditorViewKey};
use super::state::SettingsTab;
use super::*;
use crate::templates::{CodeTemplate, PostfixContext, TemplateMode, TemplateOrigin};
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Vec2};

fn render_settings(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    events: Vec<Event>,
) -> egui::FullOutput {
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            let ctx = ui.ctx().clone();
            app.settings_ui(&ctx);
        },
    );
    out.textures_delta.clear();
    out
}

fn click_settings_at(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    pos: Pos2,
) -> egui::FullOutput {
    render_settings(
        app,
        ctx,
        screen,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    render_settings(
        app,
        ctx,
        screen,
        vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    render_settings(app, ctx, screen, vec![])
}

fn click_button_text(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    label: &str,
) -> egui::FullOutput {
    let out = render_settings(app, ctx, screen, vec![]);
    let pos = find_text_pos(&out.shapes, label).unwrap_or_else(|| {
        panic!(
            "texto '{label}' não encontrado: {:?}",
            collect_all_texts(&out.shapes)
        )
    });
    click_settings_at(app, ctx, screen, pos + Vec2::new(6.0, 5.0))
}

fn find_pos_below(shapes: &[egui::epaint::ClippedShape], target: &str, min_y: f32) -> Option<Pos2> {
    fn visit(shape: &egui::Shape, target: &str, min_y: f32) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == target && t.pos.y >= min_y => Some(t.pos),
            egui::Shape::Vec(vec) => vec.iter().find_map(|inner| visit(inner, target, min_y)),
            _ => None,
        }
    }
    shapes.iter().find_map(|c| visit(&c.shape, target, min_y))
}

fn open_templates_tab(app: &mut BlackHoleApp, ctx: &egui::Context) -> egui::Rect {
    theme::setup(ctx);
    app.mark_changelog_seen();
    app.open_settings();
    app.ui.settings_tab = SettingsTab::Templates;
    app.ui.settings_maximized = true;
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 960.0));
    render_settings(app, ctx, screen, vec![]);
    render_settings(app, ctx, screen, vec![]);
    screen
}

fn draft_ref(app: &BlackHoleApp) -> &super::super::state::SettingsDraft {
    app.ui.settings_draft.as_ref().unwrap()
}

fn type_into_hint(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    hint_or_text: &str,
    text: &str,
) -> egui::FullOutput {
    let out = render_settings(app, ctx, screen, vec![]);
    let pos = find_text_pos(&out.shapes, hint_or_text).unwrap_or_else(|| {
        panic!(
            "campo '{hint_or_text}' não encontrado: {:?}",
            collect_all_texts(&out.shapes)
        )
    });
    click_settings_at(app, ctx, screen, pos + Vec2::new(8.0, 5.0));
    render_settings(app, ctx, screen, vec![Event::Text(text.to_owned())]);
    render_settings(app, ctx, screen, vec![])
}

#[test]
fn template_catalog_saves_via_store_and_updates_editor_immediately() {
    let store = temp_workspace_store("settings-templates-store");
    let mut app = new_headless_app_with_store(store.clone());

    app.open_settings();
    let live = super::super::state::SettingsDraft::from_app(&app);
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        assert!(!draft.has_unsaved_changes(&live));
        let custom = CodeTemplate::new_custom(
            String::new(),
            "loginfo",
            "Imprime log informativo",
            TemplateMode::Prefix,
            PostfixContext::Any,
            "System.out.println(\"[INFO] ${cursor}\");".to_owned(),
        );
        draft.template_catalog.upsert_template(custom).unwrap();
        assert!(draft.has_unsaved_changes(&live));
    }

    let draft_to_save = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_to_save, true);

    assert!(
        app.editor
            .code_editor
            .template_catalog()
            .matching_prefix("loginfo")
            .iter()
            .any(|t| t.shortcut == "loginfo")
    );
    assert!(app.template_store().catalog_file_path().is_file());
    let loaded = app.template_store().load_catalog().unwrap();
    assert!(
        loaded
            .matching_prefix("loginfo")
            .iter()
            .any(|t| t.shortcut == "loginfo")
    );

    let reopened = new_headless_app_with_store(store);
    assert!(
        reopened
            .editor
            .code_editor
            .template_catalog()
            .matching_prefix("loginfo")
            .iter()
            .any(|t| t.shortcut == "loginfo")
    );
}

#[test]
fn templates_tab_search_filters_and_enable_toggle() {
    let store = temp_workspace_store("settings-templates-search-filter");
    let mut app = new_headless_app_with_store(store);
    let ctx = egui::Context::default();
    let screen = open_templates_tab(&mut app, &ctx);

    // Filtro Postfix exibe '.fori' e oculta 'psvm'.
    let out = click_button_text(&mut app, &ctx, screen, "Postfix");
    let texts = collect_all_texts(&out.shapes);
    assert!(texts.iter().any(|t| t == ".fori"));
    assert!(!texts.iter().any(|t| t == "psvm"));
    assert_eq!(
        format!("{:?}", draft_ref(&app).templates_editor.filter),
        "Postfix"
    );

    // Volta para Todos e busca por "System.err".
    click_button_text(&mut app, &ctx, screen, "Todos");
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        draft.templates_editor.search = "System.err".to_owned();
    }
    let search_out = render_settings(&mut app, &ctx, screen, vec![]);
    let search_texts = collect_all_texts(&search_out.shapes);
    assert!(search_texts.iter().any(|t| t == "syserr"));
    assert!(search_texts.iter().any(|t| t == ".syserr"));
    assert!(!search_texts.iter().any(|t| t == "psvm"));

    // Botão Limpar zera a busca.
    let cleared_out = click_button_text(&mut app, &ctx, screen, "Limpar");
    assert!(draft_ref(&app).templates_editor.search.is_empty());
    assert!(
        collect_all_texts(&cleared_out.shapes)
            .iter()
            .any(|t| t == "psvm")
    );

    // Toggle rápido via checkbox na linha de 'main' desativa o template no catálogo.
    let before_out = render_settings(&mut app, &ctx, screen, vec![]);
    let main_pos = find_text_pos(&before_out.shapes, "main").unwrap();
    click_settings_at(&mut app, &ctx, screen, main_pos + Vec2::new(-16.0, 6.0));
    let entry = draft_ref(&app)
        .template_catalog
        .find_by_id("builtin-prefix-main")
        .unwrap();
    assert!(!entry.template.enabled);

    // Filtro Personalizados exibe mensagem vazia inicialmente.
    let custom_out = click_button_text(&mut app, &ctx, screen, "Personalizados");
    assert!(
        collect_all_texts(&custom_out.shapes)
            .iter()
            .any(|t| t.contains("Nenhum template encontrado"))
    );
}

#[test]
fn templates_tab_crud_variable_picker_validation_and_live_preview() {
    let store = temp_workspace_store("settings-templates-crud");
    let mut app = new_headless_app_with_store(store);
    let ctx = egui::Context::default();
    let screen = open_templates_tab(&mut app, &ctx);

    // 1. Rejeita exclusão de template embutido selecionado ('main').
    click_button_text(&mut app, &ctx, screen, "Excluir");
    assert!(
        draft_ref(&app)
            .template_catalog
            .find_by_id("builtin-prefix-main")
            .is_some()
    );
    assert!(
        app.ui
            .settings_draft
            .as_mut()
            .unwrap()
            .template_catalog
            .delete_custom("builtin-prefix-main")
            .is_err()
    );

    // 2. Criar novo template via botão "Novo" + "Inserir variável..." + validação + "Adicionar template".
    click_button_text(&mut app, &ctx, screen, "Novo");
    assert!(draft_ref(&app).templates_editor.creating_new);

    type_into_hint(&mut app, &ctx, screen, "ex.: logi", "sauda");
    type_into_hint(
        &mut app,
        &ctx,
        screen,
        "Descrição exibida no assistente e na lista",
        "Imprime saudação com índice",
    );
    type_into_hint(
        &mut app,
        &ctx,
        screen,
        "Digite o código do template usando ${cursor}, ${index}, ${var:localVar}...",
        "int v = ",
    );

    // Abre menu "Inserir variável..." e verifica explicações inline.
    let picker_out = click_button_text(&mut app, &ctx, screen, "Inserir variável...");
    let picker_texts = collect_all_texts(&picker_out.shapes);
    assert!(picker_texts.iter().any(|t| t == "${index}"));
    assert!(
        picker_texts
            .iter()
            .any(|t| t.contains("Expressão capturada antes do ponto"))
    );
    assert!(picker_texts.iter().any(|t| t == "${limit:var(int,long)}"));

    // Insere ${limit:var(int,long)} no corpo e confirma atualização do preview ao vivo (total).
    let inserted_out = click_button_text(&mut app, &ctx, screen, "${limit:var(int,long)}");
    let draft = app.ui.settings_draft.as_ref().unwrap();
    assert_eq!(
        draft.templates_editor.form_body,
        "int v = ${limit:var(int,long)}"
    );
    let preview_texts = collect_all_texts(&inserted_out.shapes);
    assert!(
        preview_texts.iter().any(|t| t.contains("int v = total")),
        "preview ao vivo deve expandir variável do escopo: {preview_texts:?}"
    );

    // Clica em "Adicionar template" e verifica criação no catálogo.
    click_button_text(&mut app, &ctx, screen, "Adicionar template");
    let created_entry = draft_ref(&app)
        .template_catalog
        .list_entries()
        .into_iter()
        .find(|e| e.template.shortcut == "sauda")
        .expect("template personalizado 'sauda' deve ter sido adicionado");
    assert_eq!(created_entry.origin, TemplateOrigin::Custom);

    // 3. Testar validação inline de sintaxe inválida (${expr} em modo Prefix).
    type_into_hint(
        &mut app,
        &ctx,
        screen,
        "int v = ${limit:var(int,long)}",
        "${expr}",
    );
    let err_out = render_settings(&mut app, &ctx, screen, vec![]);
    assert!(
        collect_all_texts(&err_out.shapes)
            .iter()
            .any(|t| t.contains("exclusiva de templates Postfix")),
        "erro inline deve aparecer ao usar ${{expr}} em Prefix"
    );

    // Alterna modo para Postfix no editor (abaixo de "Modo:") e verifica preview válido.
    let modo_pos = find_text_pos(&err_out.shapes, "Modo:").unwrap();
    let postfix_btn_pos = find_pos_below(&err_out.shapes, "Postfix", modo_pos.y - 6.0).unwrap();
    let valid_out = click_settings_at(
        &mut app,
        &ctx,
        screen,
        postfix_btn_pos + Vec2::new(6.0, 5.0),
    );
    assert!(draft_ref(&app).templates_editor.validation_error.is_none());
    assert!(
        collect_all_texts(&valid_out.shapes)
            .iter()
            .any(|t| t.contains("Contexto Postfix:"))
    );

    // 4. Duplicar e Excluir o personalizado.
    click_button_text(&mut app, &ctx, screen, "Duplicar");
    let sauda_copy = draft_ref(&app)
        .template_catalog
        .list_entries()
        .into_iter()
        .find(|e| e.template.shortcut == "sauda_copy")
        .expect("duplicação deve criar 'sauda_copy'");
    assert_eq!(sauda_copy.origin, TemplateOrigin::Custom);

    click_button_text(&mut app, &ctx, screen, "Excluir");
    assert!(
        draft_ref(&app)
            .template_catalog
            .find_by_id(&sauda_copy.template.id)
            .is_none()
    );

    // 5. Editar um embutido ('sysout') e restaurar individualmente via "Restaurar padrão".
    let list_out = render_settings(&mut app, &ctx, screen, vec![]);
    let sysout_pos = find_text_pos(&list_out.shapes, "sysout").unwrap();
    click_settings_at(&mut app, &ctx, screen, sysout_pos + Vec2::new(8.0, 5.0));
    assert_eq!(
        draft_ref(&app).templates_editor.selected_id.as_deref(),
        Some("builtin-prefix-sysout")
    );
    click_button_text(&mut app, &ctx, screen, "Editar");
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        draft.templates_editor.form_description = "Descrição customizada".to_owned();
        let mut updated = draft
            .template_catalog
            .find_by_id("builtin-prefix-sysout")
            .unwrap()
            .template;
        updated.description = "Descrição customizada".to_owned();
        draft.template_catalog.upsert_template(updated).unwrap();
    }
    assert_eq!(
        draft_ref(&app)
            .template_catalog
            .find_by_id("builtin-prefix-sysout")
            .unwrap()
            .origin,
        TemplateOrigin::BuiltinOverridden
    );
    click_button_text(&mut app, &ctx, screen, "Restaurar padrão");
    assert_eq!(
        draft_ref(&app)
            .template_catalog
            .find_by_id("builtin-prefix-sysout")
            .unwrap()
            .origin,
        TemplateOrigin::Builtin
    );

    // 6. Restaurar catálogo completo remove personalizados.
    click_button_text(
        &mut app,
        &ctx,
        screen,
        "Restaurar tudo (remover personalizados)",
    );
    assert!(
        draft_ref(&app)
            .template_catalog
            .list_entries()
            .iter()
            .all(|e| e.origin == TemplateOrigin::Builtin)
    );
}

#[test]
fn templates_tab_changes_apply_immediately_to_tab_expansion_without_restart() {
    let dir = temp_project_dir("settings-templates-live-apply");
    let java_path = dir.join("Demo.java");
    let initial_code = "public class Demo {\n    void run() {\n        greet\n    }\n}\n";
    fs::write(&java_path, initial_code).unwrap();

    let store = temp_workspace_store("settings-templates-live-apply-store");
    let mut app = new_headless_app_with_store(store);
    assert!(app.open_path(java_path));
    let doc_id = app.editor.active;
    let view_key = EditorViewKey::new(app.editor.layout.focused_editor, doc_id);

    // 1. Cria novo template 'greet' via aba Templates e desativa 'sysout'.
    let ctx = egui::Context::default();
    let screen = open_templates_tab(&mut app, &ctx);

    click_button_text(&mut app, &ctx, screen, "Novo");
    type_into_hint(&mut app, &ctx, screen, "ex.: logi", "greet");
    type_into_hint(
        &mut app,
        &ctx,
        screen,
        "Descrição exibida no assistente e na lista",
        "Saudação rápida",
    );
    type_into_hint(
        &mut app,
        &ctx,
        screen,
        "Digite o código do template usando ${cursor}, ${index}, ${var:localVar}...",
        "System.out.println(\"Ola ${cursor}\");",
    );
    click_button_text(&mut app, &ctx, screen, "Adicionar template");

    let list_out = render_settings(&mut app, &ctx, screen, vec![]);
    let sysout_pos = find_text_pos(&list_out.shapes, "sysout").unwrap();
    click_settings_at(&mut app, &ctx, screen, sysout_pos + Vec2::new(-16.0, 6.0));

    // Aplica via botão "Salvar e aplicar" sem reiniciar a IDE.
    click_button_text(&mut app, &ctx, screen, "Salvar e aplicar");
    assert!(!app.ui.settings_open);

    // 2. No editor, Tab após 'greet' expande o template personalizado imediatamente.
    let doc = app
        .editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap();
    let greet_end = doc.text.find("greet").unwrap() + "greet".len();
    app.editor
        .code_editor
        .set_cursor(view_key, doc, CursorSelection::collapsed(greet_end));
    let expanded = app.editor.code_editor.try_expand_prefix_with_tab(
        view_key,
        doc,
        true,
        std::time::Instant::now(),
    );
    assert!(
        expanded,
        "novo template 'greet' deve expandir via Tab após Salvar e aplicar"
    );
    assert!(doc.text.contains("System.out.println(\"Ola \");"));

    // 3. 'sysout' desativado NÃO expande via Tab.
    let idx = doc.text.find("System.out.println(\"Ola \");").unwrap();
    doc.text.replace_range(idx.., "sysout\n    }\n}\n");
    doc.bump_revision();
    let sysout_end = doc.text.find("sysout").unwrap() + "sysout".len();
    app.editor
        .code_editor
        .set_cursor(view_key, doc, CursorSelection::collapsed(sysout_end));
    let expanded_sysout = app.editor.code_editor.try_expand_prefix_with_tab(
        view_key,
        doc,
        true,
        std::time::Instant::now(),
    );
    assert!(
        !expanded_sysout,
        "'sysout' desativado não deve expandir via Tab"
    );
}

use super::code_editor::{
    CodeEditorEngine,
    cursor::{CursorSelection, EditorViewKey},
};
use super::*;
use crate::documents::Document;
use crate::settings::IdePreferences;
use crate::templates::{
    PostfixExprKind, TemplateExpandContext, TemplateMode, expand_template, extract_postfix_trigger,
};
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use std::time::Instant;

fn key_ev(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn run_ide(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    time: Option<f64>,
    modifiers: Modifiers,
    mut events: Vec<Event>,
) -> egui::FullOutput {
    events.insert(0, Event::ModifiersChanged(modifiers));
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            focused: true,
            time,
            events,
            ..Default::default()
        },
        |ui| {
            app.shortcuts(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        },
    );
    out.textures_delta.clear();
    out
}

fn click_ide(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    time: f64,
    pos: Pos2,
) {
    run_ide(
        app,
        ctx,
        screen,
        Some(time),
        Modifiers::NONE,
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
    run_ide(
        app,
        ctx,
        screen,
        Some(time + 0.02),
        Modifiers::NONE,
        vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
}

fn setup_java_app(label: &str, code: &str) -> (BlackHoleApp, u64, EditorViewKey) {
    let dir = temp_project_dir(label);
    let file_path = dir.join("Demo.java");
    fs::write(&file_path, code).unwrap();
    let mut app = new_headless_app_with_store(temp_workspace_store(&format!("{label}-store")));
    assert!(app.open_path(file_path));
    let doc_id = app.editor.active;
    let pane_id = app.editor.layout.focused_editor;
    (app, doc_id, EditorViewKey::new(pane_id, doc_id))
}

fn doc_text(app: &BlackHoleApp, doc_id: u64) -> String {
    app.editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text
        .clone()
}

fn set_collapsed(engine: &mut CodeEditorEngine, key: EditorViewKey, doc: &Document, offset: usize) {
    engine.set_cursor(key, doc, CursorSelection::collapsed(offset));
}

#[test]
fn expand_prefix_with_tab_preference_roundtrip_and_guards() {
    assert!(IdePreferences::default().expand_prefix_with_tab);

    let store = temp_workspace_store("prefs-expand-tab");
    let prefs = IdePreferences {
        expand_prefix_with_tab: false,
        ..IdePreferences::default()
    };
    store.save_preferences(&prefs).unwrap();
    let reloaded = store.load_preferences().unwrap();
    assert!(!reloaded.expand_prefix_with_tab);

    let mut engine = CodeEditorEngine::new();
    let now = Instant::now();

    // Com expand_prefix_with_tab = false, Tab apenas indenta.
    let mut java_doc = Document::sample(10, "Demo.java", "    sysout");
    let java_key = EditorViewKey::new(1, java_doc.id);
    engine.set_cursor(
        java_key,
        &java_doc,
        super::code_editor::cursor::CursorSelection::collapsed(java_doc.text.len()),
    );
    assert!(!engine.try_expand_prefix_with_tab(java_key, &mut java_doc, false, now));
    assert_eq!(java_doc.text, "    sysout");

    // Em arquivo não-Java, Tab não expande template Java mesmo com preferência true.
    let mut txt_doc = Document::sample(11, "notes.txt", "    sysout");
    let txt_key = EditorViewKey::new(1, txt_doc.id);
    engine.set_cursor(
        txt_key,
        &txt_doc,
        super::code_editor::cursor::CursorSelection::collapsed(txt_doc.text.len()),
    );
    assert!(!engine.try_expand_prefix_with_tab(txt_key, &mut txt_doc, true, now));
    assert_eq!(txt_doc.text, "    sysout");
}

#[test]
fn prefix_expansion_without_tabstops_and_utf8_mirroring_bounds() {
    let (mut app, doc_id, view_key) = setup_java_app(
        "linked-utf8-mirror",
        "public class Demo {\n    void run() {\n        sysout\n    }\n}\n",
    );
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 620.0));

    run_ide(&mut app, &ctx, screen, Some(0.05), Modifiers::NONE, vec![]);
    click_ide(&mut app, &ctx, screen, 0.1, Pos2::new(160.0, 90.0));
    app.editor.jump_to(doc_id, 3, 15);
    run_ide(&mut app, &ctx, screen, Some(0.2), Modifiers::NONE, vec![]);
    run_ide(&mut app, &ctx, screen, Some(0.25), Modifiers::NONE, vec![]);

    // sysout expande sem entrar em Linked Edit e posiciona cursor dentro de println().
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.3),
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    assert!(!app.editor.code_editor.has_linked_edit(view_key));
    let after_sysout = doc_text(&app, doc_id);
    assert!(after_sysout.contains("        System.out.println();"));
    let doc_ref = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap();
    let head = app
        .editor
        .code_editor
        .view(view_key)
        .unwrap()
        .selection
        .head;
    assert_eq!(&doc_ref.text[head - 1..head + 2], "();");

    // Agora expande `fori` e testa espelhamento UTF-8 (acentos PT-BR + emoji 4-bytes) e limites.
    let mut engine = CodeEditorEngine::new();
    let mut doc = Document::sample(
        20,
        "Mirror.java",
        "public class Mirror {\n    void m() {\n        int total = 5;\n        fori\n    }\n}\n",
    );
    let key = EditorViewKey::new(1, doc.id);
    let trigger_pos = doc.text.find("fori").unwrap() + 4;
    engine.set_cursor(
        key,
        &doc,
        super::code_editor::cursor::CursorSelection::collapsed(trigger_pos),
    );
    let now = Instant::now();
    assert!(engine.try_expand_prefix_with_tab(key, &mut doc, true, now));
    assert!(engine.has_linked_edit(key));
    assert!(
        doc.text
            .contains("for (int index = 0; index < total; index++)")
    );

    // Digitação UTF-8 (PT-BR + emoji) espelha em todas as 3 ocorrências de `index`.
    assert!(engine.insert_text(key, &mut doc, "ação🚀", now));
    assert!(
        doc.text
            .contains("for (int ação🚀 = 0; ação🚀 < total; ação🚀++)")
    );

    // Backspace remove o emoji de 4 bytes nas 3 ocorrências sem corromper fronteiras UTF-8.
    assert!(engine.backspace(key, &mut doc, now));
    assert!(
        doc.text
            .contains("for (int ação = 0; ação < total; ação++)")
    );

    // Limpa todo o placeholder e garante que Backspace/Delete não apagam fora de [occ.start..occ.end].
    for _ in 0..4 {
        assert!(engine.backspace(key, &mut doc, now));
    }
    assert!(doc.text.contains("for (int  = 0;  < total; ++)"));
    assert!(!engine.backspace(key, &mut doc, now));
    assert!(!engine.delete(key, &mut doc, now));
    assert!(doc.text.contains("for (int  = 0;  < total; ++)"));
}

#[test]
fn linked_edit_navigation_esc_and_grouped_undo_redo() {
    let (mut app, doc_id, view_key) = setup_java_app(
        "linked-nav-esc",
        "public class Demo {\n    void run() {\n        int limit = 10;\n        fori\n    }\n}\n",
    );
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 620.0));

    run_ide(&mut app, &ctx, screen, Some(0.05), Modifiers::NONE, vec![]);
    click_ide(&mut app, &ctx, screen, 0.1, Pos2::new(160.0, 90.0));
    app.editor.jump_to(doc_id, 4, 13);
    run_ide(&mut app, &ctx, screen, Some(0.2), Modifiers::NONE, vec![]);
    run_ide(&mut app, &ctx, screen, Some(0.25), Modifiers::NONE, vec![]);

    // Tab expande `fori` entrando no grupo 0 (`index`).
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.3),
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    assert!(app.editor.code_editor.has_linked_edit(view_key));
    assert_eq!(
        app.editor
            .code_editor
            .linked_edit(view_key)
            .unwrap()
            .active_group_idx,
        0
    );

    // Digita `idx` espelhado.
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.4),
        Modifiers::NONE,
        vec![Event::Text("idx".to_owned())],
    );
    assert!(doc_text(&app, doc_id).contains("for (int idx = 0; idx < limit; idx++)"));

    // Tab avança ao grupo 1 (`limit`), Shift+Tab volta ao grupo 0 (`idx`).
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.5),
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    assert_eq!(
        app.editor
            .code_editor
            .linked_edit(view_key)
            .unwrap()
            .active_group_idx,
        1
    );
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.6),
        Modifiers::SHIFT,
        vec![key_ev(Key::Tab, Modifiers::SHIFT)],
    );
    assert_eq!(
        app.editor
            .code_editor
            .linked_edit(view_key)
            .unwrap()
            .active_group_idx,
        0
    );

    // Esc no fluxo completo (`app.shortcuts` + editor) NÃO é engolido e sai para `${cursor}`.
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.7),
        Modifiers::NONE,
        vec![key_ev(Key::Escape, Modifiers::NONE)],
    );
    assert!(!app.editor.code_editor.has_linked_edit(view_key));
    let expected_exit = doc_text(&app, doc_id)
        .find("{\n            \n        }")
        .map(|pos| pos + "{\n            ".len())
        .unwrap();
    assert_eq!(
        app.editor
            .code_editor
            .view(view_key)
            .unwrap()
            .selection
            .head,
        expected_exit
    );

    // Um único Ctrl+Z reverte integralmente a expansão + edição `idx`.
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.8),
        Modifiers::CTRL,
        vec![key_ev(Key::Z, Modifiers::CTRL)],
    );
    assert_eq!(
        doc_text(&app, doc_id),
        "public class Demo {\n    void run() {\n        int limit = 10;\n        fori\n    }\n}\n"
    );

    // Ctrl+Y reaplica tudo integralmente.
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.9),
        Modifiers::CTRL,
        vec![key_ev(Key::Y, Modifiers::CTRL)],
    );
    assert!(doc_text(&app, doc_id).contains("for (int idx = 0; idx < limit; idx++)"));
}

#[test]
fn linked_edit_undo_during_session_and_eviction_cleanup() {
    let mut engine = CodeEditorEngine::new();
    let original = "void m() {\n    int maxItems = 5;\n    fori\n}\n";
    let mut doc = Document::sample(30, "UndoActive.java", original);
    let key = EditorViewKey::new(1, doc.id);
    let pos = doc.text.find("fori").unwrap() + 4;
    let now = Instant::now();

    engine.set_cursor(
        key,
        &doc,
        super::code_editor::cursor::CursorSelection::collapsed(pos),
    );
    assert!(engine.try_expand_prefix_with_tab(key, &mut doc, true, now));
    assert!(engine.insert_text(key, &mut doc, "k", now));
    assert!(engine.has_linked_edit(key));

    // Ctrl+Z durante a sessão encerra e desfaz tudo em um passo.
    assert!(engine.undo(key, &mut doc));
    assert!(!engine.has_linked_edit(key));
    assert_eq!(doc.text, original);

    // Eviction limpa sessões ativas.
    assert!(engine.try_expand_prefix_with_tab(key, &mut doc, true, now));
    assert!(engine.has_linked_edit(key));
    engine.evict_view(key);
    assert!(!engine.has_linked_edit(key));

    assert!(engine.undo(key, &mut doc));
    engine.set_cursor(
        key,
        &doc,
        super::code_editor::cursor::CursorSelection::collapsed(pos),
    );
    assert!(engine.try_expand_prefix_with_tab(key, &mut doc, true, now));
    assert!(engine.has_linked_edit(key));
    engine.evict_pane(1);
    assert!(!engine.has_linked_edit(key));

    assert!(engine.undo(key, &mut doc));
    engine.set_cursor(
        key,
        &doc,
        super::code_editor::cursor::CursorSelection::collapsed(pos),
    );
    assert!(engine.try_expand_prefix_with_tab(key, &mut doc, true, now));
    assert!(engine.has_linked_edit(key));
    engine.evict_doc(doc.id);
    assert!(!engine.has_linked_edit(key));
}

#[test]
fn linked_edit_dropdown_suggestions_keyboard_click_and_postfix_expansion() {
    let (mut app, doc_id, view_key) = setup_java_app(
        "linked-dropdown",
        "public class Demo {\n    void run() {\n        int firstLimit = 5;\n        int secondLimit = 10;\n        fori\n    }\n}\n",
    );
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 620.0));

    run_ide(&mut app, &ctx, screen, Some(0.05), Modifiers::NONE, vec![]);
    click_ide(&mut app, &ctx, screen, 0.1, Pos2::new(160.0, 90.0));
    app.editor.jump_to(doc_id, 5, 13);
    run_ide(&mut app, &ctx, screen, Some(0.2), Modifiers::NONE, vec![]);
    run_ide(&mut app, &ctx, screen, Some(0.25), Modifiers::NONE, vec![]);

    // Expande `fori` e avança para o grupo `limit` (com sugestões [secondLimit, firstLimit]).
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.3),
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    let _ = run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.4),
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    assert!(
        app.editor
            .code_editor
            .linked_edit_has_open_dropdown(view_key),
        "dropdown should be open: {:?}",
        app.editor.code_editor.linked_edit(view_key)
    );
    let dropdown_out = run_ide(&mut app, &ctx, screen, Some(0.45), Modifiers::NONE, vec![]);
    let texts = collect_all_texts(&dropdown_out.shapes);
    assert!(
        texts.iter().any(|t| t == "Sugestões do escopo"),
        "dropdown texts missing header: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "secondLimit"));
    assert!(texts.iter().any(|t| t == "firstLimit"));

    // Clique em `firstLimit` no dropdown aplica a sugestão sem cancelar a sessão!
    let first_pos = find_text_pos(&dropdown_out.shapes, "firstLimit").unwrap();
    click_ide(&mut app, &ctx, screen, 0.5, first_pos);
    assert!(app.editor.code_editor.has_linked_edit(view_key));
    assert!(doc_text(&app, doc_id).contains("for (int index = 0; index < firstLimit; index++)"));

    // Tab finaliza no ${cursor}.
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(0.6),
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    assert!(!app.editor.code_editor.has_linked_edit(view_key));

    // Testa também filtro por digitação + navegação ArrowDown + Enter na segunda expansão.
    let mut engine = CodeEditorEngine::new();
    let mut doc = Document::sample(
        40,
        "Filter.java",
        "void m() {\n    int firstLimit = 1;\n    int secondLimit = 2;\n    fori\n}\n",
    );
    let key = EditorViewKey::new(1, doc.id);
    let pos = doc.text.find("fori").unwrap() + 4;
    let now = Instant::now();
    engine.set_cursor(
        key,
        &doc,
        super::code_editor::cursor::CursorSelection::collapsed(pos),
    );
    assert!(engine.try_expand_prefix_with_tab(key, &mut doc, true, now));
    let _ = engine.linked_edit_next_group(key, &mut doc, now);
    assert!(engine.linked_edit_has_open_dropdown(key));
    assert!(engine.linked_edit_dropdown_move(key, 1));
    let out = engine.linked_edit_confirm_enter(key, &mut doc, now);
    assert!(out.text_changed);
    assert!(!engine.has_linked_edit(key));
    assert!(doc.text.contains("index < firstLimit;"));

    // Postfix `.for` usando `apply_template_expansion`.
    let mut pdoc = Document::sample(
        41,
        "Postfix.java",
        "void m(List<String> names) {\n    names.for\n}\n",
    );
    let pkey = EditorViewKey::new(1, pdoc.id);
    let cursor = pdoc.text.find("names.for").unwrap() + "names.for".len();
    let trigger = extract_postfix_trigger(&pdoc.text, cursor).unwrap();
    let tpl = engine
        .template_catalog()
        .matching_postfix(&trigger.shortcut_prefix, PostfixExprKind::IterableOrArray)
        .into_iter()
        .find(|t| t.mode == TemplateMode::Postfix && t.shortcut == "for")
        .unwrap();
    let expansion = expand_template(
        &tpl,
        TemplateExpandContext {
            source: &pdoc.text,
            cursor_byte: trigger.replace_range.start,
            base_indent: &trigger.base_indent,
            postfix_expr: Some(&trigger.expr),
            line_ending: None,
        },
    )
    .unwrap();
    assert!(engine.apply_template_expansion(
        pkey,
        &mut pdoc,
        trigger.replace_range,
        expansion,
        now
    ));
    assert!(engine.has_linked_edit(pkey));
    assert!(pdoc.text.contains("for (String name : names)"));

    // Filtro por digitação no dropdown e fechamento quando não há correspondência.
    let mut fdoc = Document::sample(
        42,
        "TypingFilter.java",
        "void m() {\n    int firstLimit = 1;\n    int secondLimit = 2;\n    fori\n}\n",
    );
    let fkey = EditorViewKey::new(1, fdoc.id);
    let fpos = fdoc.text.find("fori").unwrap() + 4;
    set_collapsed(&mut engine, fkey, &fdoc, fpos);
    assert!(engine.try_expand_prefix_with_tab(fkey, &mut fdoc, true, now));
    let _ = engine.linked_edit_next_group(fkey, &mut fdoc, now);
    assert!(engine.linked_edit_has_open_dropdown(fkey));
    assert!(engine.insert_text(fkey, &mut fdoc, "first", now));
    assert!(engine.linked_edit_has_open_dropdown(fkey));
    assert_eq!(
        engine.linked_edit(fkey).unwrap().filtered_suggestions(),
        vec!["firstLimit"]
    );
    assert!(engine.insert_text(fkey, &mut fdoc, "zzz", now));
    assert!(!engine.linked_edit_has_open_dropdown(fkey));
}

#[test]
fn linked_edit_pointer_click_inside_occurrence_and_outside_cancels() {
    let mut engine = CodeEditorEngine::new();
    let mut doc = Document::sample(
        50,
        "Mouse.java",
        "void m() {\n    int limit = 10;\n    fori\n}\n",
    );
    let key = EditorViewKey::new(1, doc.id);
    let pos = doc.text.find("fori").unwrap() + 4;
    let now = Instant::now();
    set_collapsed(&mut engine, key, &doc, pos);
    assert!(engine.try_expand_prefix_with_tab(key, &mut doc, true, now));
    assert!(engine.has_linked_edit(key));

    // Clicar na segunda ocorrência do mesmo grupo mantém sessão ativa e atualiza primary_occ_idx.
    let second_occ = engine.linked_edit(key).unwrap().groups[0].occurrences[1].clone();
    set_collapsed(&mut engine, key, &doc, second_occ.start + 1);
    assert!(engine.has_linked_edit(key));
    assert_eq!(engine.linked_edit(key).unwrap().primary_occ_idx, 1);

    // Clicar fora de todos os placeholders encerra a sessão mantendo o cursor no ponto clicado.
    set_collapsed(&mut engine, key, &doc, 2);
    assert!(!engine.has_linked_edit(key));
    assert_eq!(engine.view(key).unwrap().selection.head, 2);
}

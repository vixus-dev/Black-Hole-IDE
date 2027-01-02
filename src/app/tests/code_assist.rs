use super::super::code_assist::{
    lsp_convert::proposal_from_lsp,
    matching::filter_and_sort_proposals,
    model::{AssistProposal, ProposalKind},
};
use super::super::code_editor::cursor::{CursorSelection, EditorViewKey};
use super::*;
use crate::lsp::CompletionItem;
use crate::settings::{
    AssistConfirmKey, AssistInsertMode, AssistMethodArgMode, AssistSortOrder, IdePreferences,
    ShortcutAction,
};
use eframe::egui::{self, Event, Key, Modifiers, Pos2};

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

fn focus_editor(app: &mut BlackHoleApp, ctx: &egui::Context, screen: egui::Rect, time: f64) {
    crate::theme::setup(ctx);
    run_ide(app, ctx, screen, Some(time), Modifiers::NONE, vec![]);
    let pos = Pos2::new(220.0, 90.0);
    run_ide(
        app,
        ctx,
        screen,
        Some(time + 0.02),
        Modifiers::NONE,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    run_ide(
        app,
        ctx,
        screen,
        Some(time + 0.04),
        Modifiers::NONE,
        vec![Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    run_ide(app, ctx, screen, Some(time + 0.06), Modifiers::NONE, vec![]);
}

fn ctrl_cmd() -> Modifiers {
    Modifiers::CTRL | Modifiers::COMMAND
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

fn place_cursor(app: &mut BlackHoleApp, key: EditorViewKey, doc_id: u64, offset: usize) {
    let doc = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .clone();
    app.editor
        .code_editor
        .set_cursor(key, &doc, CursorSelection::collapsed(offset));
}

#[test]
fn preferences_and_shortcut_roundtrip_code_assist() {
    let store = temp_workspace_store("assist-prefs-roundtrip");
    let mut prefs = IdePreferences::default();
    assert_eq!(
        prefs
            .shortcuts
            .get(ShortcutAction::CodeAssist)
            .format_label(),
        "Ctrl+Espaço"
    );
    assert!(prefs.assist_auto_activate);
    assert_eq!(prefs.assist_trigger_chars, ".");
    assert_eq!(prefs.assist_confirm_key, AssistConfirmKey::TabOrEnter);
    assert_eq!(prefs.assist_insert_mode, AssistInsertMode::Insert);

    prefs.assist_auto_activate = false;
    prefs.assist_auto_activate_delay_ms = 240;
    prefs.assist_trigger_chars = "._a".to_owned();
    prefs.assist_confirm_key = AssistConfirmKey::Enter;
    prefs.assist_insert_mode = AssistInsertMode::Overwrite;
    prefs.assist_auto_import = false;
    prefs.assist_fill_method_args = false;
    prefs.assist_method_arg_mode = AssistMethodArgMode::BestGuess;
    prefs.assist_sort_order = AssistSortOrder::Alphabetical;
    prefs.assist_match_camel_case = false;
    prefs.assist_match_subword = false;
    prefs.assist_hide_deprecated = true;
    prefs.assist_hide_not_visible = false;
    store.save_preferences(&prefs).unwrap();

    let reloaded = store.load_preferences().unwrap();
    assert!(!reloaded.assist_auto_activate);
    assert_eq!(reloaded.assist_auto_activate_delay_ms, 240);
    assert_eq!(reloaded.assist_trigger_chars, "._a");
    assert_eq!(reloaded.assist_confirm_key, AssistConfirmKey::Enter);
    assert_eq!(reloaded.assist_insert_mode, AssistInsertMode::Overwrite);
    assert!(!reloaded.assist_auto_import);
    assert!(!reloaded.assist_fill_method_args);
    assert_eq!(
        reloaded.assist_method_arg_mode,
        AssistMethodArgMode::BestGuess
    );
    assert_eq!(reloaded.assist_sort_order, AssistSortOrder::Alphabetical);
    assert!(!reloaded.assist_match_camel_case);
    assert!(!reloaded.assist_match_subword);
    assert!(reloaded.assist_hide_deprecated);
    assert!(!reloaded.assist_hide_not_visible);
}

#[test]
fn regular_letters_do_not_open_popup_but_dot_and_ctrl_space_do() {
    let code =
        "public class Demo {\n    void run() {\n        int total = 5;\n        \n    }\n}\n";
    let (mut app, doc_id, key) = setup_java_app("assist-trigger-rules", code);
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));

    focus_editor(&mut app, &ctx, screen, 1.0);
    let cursor_offset = code.find("        \n").unwrap() + 8;
    place_cursor(&mut app, key, doc_id, cursor_offset);

    // Digitar letras comuns ("tot") NÃO abre o popup no padrão.
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.1),
        Modifiers::NONE,
        vec![Event::Text("tot".to_owned())],
    );
    run_ide(&mut app, &ctx, screen, Some(1.5), Modifiers::NONE, vec![]);
    assert!(!app.code_assist.has_open_popup(key));
    assert!(app.code_assist.pending_auto.is_none());

    // Digitar "." após "tot" agenda abertura após delay (120 ms).
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.6),
        Modifiers::NONE,
        vec![Event::Text(".".to_owned())],
    );
    assert!(!app.code_assist.has_open_popup(key));
    run_ide(&mut app, &ctx, screen, Some(1.8), Modifiers::NONE, vec![]);
    assert!(
        app.code_assist.has_open_popup(key),
        "digitar '.' deve abrir popup automaticamente após o delay"
    );

    // Esc fecha o popup.
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.9),
        Modifiers::NONE,
        vec![key_ev(Key::Escape, Modifiers::NONE)],
    );
    assert!(!app.code_assist.has_open_popup(key));

    // Ctrl+Space abre manualmente o popup ancorado.
    let out = run_ide(
        &mut app,
        &ctx,
        screen,
        Some(2.0),
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    assert!(app.code_assist.has_open_popup(key));
    let texts = collect_all_texts(&out.shapes);
    assert!(
        texts.iter().any(|t| t.contains("Code Assistant")),
        "popup deve ser renderizado no frame de Ctrl+Space: {texts:?}"
    );
}

#[test]
fn custom_trigger_chars_and_disabled_auto_activate() {
    let code = "public class Demo {\n    void run() {\n        int a = 1;\n        \n    }\n}\n";
    let (mut app, doc_id, key) = setup_java_app("assist-custom-trigger", code);
    app.ui.preferences.assist_trigger_chars = ".x".to_owned();
    app.ui.preferences.assist_auto_activate_delay_ms = 0;

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    focus_editor(&mut app, &ctx, screen, 1.0);
    let cursor_offset = code.find("        \n").unwrap() + 8;
    place_cursor(&mut app, key, doc_id, cursor_offset);

    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.1),
        Modifiers::NONE,
        vec![Event::Text("x".to_owned())],
    );
    assert!(app.code_assist.has_open_popup(key));

    app.code_assist.close(&app.lsp);
    app.ui.preferences.assist_auto_activate = false;
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.2),
        Modifiers::NONE,
        vec![Event::Text(".".to_owned())],
    );
    assert!(!app.code_assist.has_open_popup(key));
}

#[test]
fn filters_camel_case_subword_deprecated_visible_and_sorting() {
    let mut npe = CompletionItem {
        label: "NullPointerException".to_owned(),
        kind: Some(7),
        detail: Some("java.lang".to_owned()),
        ..Default::default()
    };
    npe.sort_text = Some("02".to_owned());

    let mut legacy = CompletionItem {
        label: "OldLegacyClass".to_owned(),
        kind: Some(7),
        deprecated: Some(true),
        ..Default::default()
    };
    legacy.sort_text = Some("01".to_owned());

    let hidden = CompletionItem {
        label: "PackagePrivateHelper".to_owned(),
        kind: Some(7),
        data: Some(serde_json::json!({ "accessible": false })),
        ..Default::default()
    };

    let alpha = CompletionItem {
        label: "AlphaPointer".to_owned(),
        kind: Some(7),
        preselect: Some(false),
        sort_text: Some("03".to_owned()),
        ..Default::default()
    };

    let proposals: Vec<AssistProposal> = [npe, legacy, hidden, alpha]
        .into_iter()
        .enumerate()
        .map(|(i, item)| proposal_from_lsp(item, i))
        .collect();

    // 1. CamelCase: "NPE" encontra NullPointerException quando ativado, não quando desativado
    let mut prefs = IdePreferences::default();
    let camel_hits = filter_and_sort_proposals(&proposals, "NPE", &prefs);
    assert_eq!(camel_hits.len(), 1);
    assert_eq!(camel_hits[0].label, "NullPointerException");

    prefs.assist_match_camel_case = false;
    prefs.assist_match_subword = false;
    assert!(filter_and_sort_proposals(&proposals, "NPE", &prefs).is_empty());

    // 2. Subword: "Pointer" encontra AlphaPointer e NullPointerException
    prefs.assist_match_subword = true;
    let sub_hits = filter_and_sort_proposals(&proposals, "Pointer", &prefs);
    let labels: Vec<&str> = sub_hits.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, vec!["NullPointerException", "AlphaPointer"]);

    // 3. Ordenação alfabética
    prefs.assist_sort_order = AssistSortOrder::Alphabetical;
    let alpha_sorted = filter_and_sort_proposals(&proposals, "Pointer", &prefs);
    let alpha_labels: Vec<&str> = alpha_sorted.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(alpha_labels, vec!["AlphaPointer", "NullPointerException"]);

    // 4. Ocultar deprecated e ocultos por visibilidade
    prefs.assist_hide_not_visible = true;
    prefs.assist_hide_deprecated = true;
    let clean = filter_and_sort_proposals(&proposals, "", &prefs);
    assert_eq!(clean.len(), 2);

    prefs.assist_hide_not_visible = false;
    prefs.assist_hide_deprecated = false;
    let all = filter_and_sort_proposals(&proposals, "", &prefs);
    assert_eq!(all.len(), 4);
}

#[test]
fn postfix_templates_rewrite_expr_and_start_linked_edit() {
    let code = "public class Demo {\n    void run(int total) {\n        total.\n    }\n}\n";
    let (mut app, doc_id, key) = setup_java_app("assist-postfix", code);
    app.ui.preferences.assist_auto_activate_delay_ms = 0;

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    focus_editor(&mut app, &ctx, screen, 1.0);
    let cursor_offset = code.find("total.").unwrap() + "total.".len();
    place_cursor(&mut app, key, doc_id, cursor_offset);

    // Abre via Ctrl+Space em "total." e filtra digitando "fori"
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.1),
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    assert!(app.code_assist.has_open_popup(key));

    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.2),
        Modifiers::NONE,
        vec![Event::Text("fori".to_owned())],
    );
    let popup = app.code_assist.popup.as_ref().unwrap();
    assert_eq!(
        popup.selected_proposal().map(|p| p.kind),
        Some(ProposalKind::PostfixTemplate)
    );

    // Confirma com Enter -> reescreve "total.fori" para "for (int i = 0; i < total; i++)" com Linked Edit
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.3),
        Modifiers::NONE,
        vec![key_ev(Key::Enter, Modifiers::NONE)],
    );
    assert!(!app.code_assist.has_open_popup(key));
    let updated = doc_text(&app, doc_id);
    assert!(
        updated.contains("        for (int index = 0; index < total; index++) {"),
        "esperado laço fori com indentação preservada e expr 'total':\n{updated}"
    );
    assert!(
        app.editor.code_editor.has_linked_edit(key),
        "template Postfix .fori deve iniciar sessão Linked Edit para o índice"
    );
}

#[test]
fn prefix_template_from_ctrl_space_and_confirm_keys_tab_enter() {
    let code = "public class Demo {\n    void run() {\n        sout\n    }\n}\n";
    let (mut app, doc_id, key) = setup_java_app("assist-confirm-keys", code);
    app.ui.preferences.assist_confirm_key = AssistConfirmKey::Tab;

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    focus_editor(&mut app, &ctx, screen, 1.0);
    let cursor_offset = code.find("sout").unwrap() + 4;
    place_cursor(&mut app, key, doc_id, cursor_offset);

    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.1),
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    assert!(app.code_assist.has_open_popup(key));

    // Com AssistConfirmKey::Tab, pressionar Enter NÃO aceita o template — fecha popup e quebra linha
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.2),
        Modifiers::NONE,
        vec![key_ev(Key::Enter, Modifiers::NONE)],
    );
    assert!(!app.code_assist.has_open_popup(key));
    assert!(doc_text(&app, doc_id).contains("sout\n"));

    // Agora testa AssistConfirmKey::Tab aceitando com Tab
    place_cursor(&mut app, key, doc_id, cursor_offset);
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.3),
        ctrl_cmd(),
        vec![key_ev(Key::Space, ctrl_cmd())],
    );
    assert!(app.code_assist.has_open_popup(key));
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(1.4),
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    assert!(!app.code_assist.has_open_popup(key));
    assert!(doc_text(&app, doc_id).contains("System.out.println();"));
}

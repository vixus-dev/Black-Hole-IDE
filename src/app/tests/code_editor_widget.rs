use super::code_editor::cursor::EditorViewKey;
use super::*;
use eframe::egui::{
    self, Event, ImeEvent, Key, Modifiers, OutputCommand, PointerButton, Pos2, Vec2,
};

fn make_large_java_content(lines: usize) -> String {
    let mut out = String::with_capacity(lines * 42);
    for line in 1..=lines {
        if line == 1 {
            out.push_str("package demo;\n");
        } else if line == 2 {
            out.push_str("public class VirtualEditorTest {\n");
        } else if line == 1500 {
            out.push_str(
                "    // linha ação 🚀 1500 coluna extra muito longa para testar barra horizontal estável na IDE\n",
            );
        } else if line == lines {
            out.push_str("}\n");
        } else {
            out.push_str(&format!("    int item_{line:04} = {line};\n"));
        }
    }
    out
}

fn key_ev(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn run_ws(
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
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        },
    );
    out.textures_delta.clear();
    out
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
            egui::Panel::bottom("test-status")
                .exact_size(24.0)
                .show(ui, |ui| app.status_ui(ui));
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        },
    );
    out.textures_delta.clear();
    out
}

fn click_at(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    time: f64,
    pos: Pos2,
    modifiers: Modifiers,
) {
    run_ws(
        app,
        ctx,
        screen,
        Some(time),
        modifiers,
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers,
            },
        ],
    );
    run_ws(
        app,
        ctx,
        screen,
        Some(time + 0.02),
        modifiers,
        vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers,
        }],
    );
}

#[test]
fn large_tabs_virtualized_rendering_and_tab_switch_preserves_cursor_and_scroll() {
    let dir = temp_project_dir("virtual-editor-tabs");
    let path_a = dir.join("AlphaBig.java");
    let path_b = dir.join("BetaBig.java");
    fs::write(&path_a, make_large_java_content(3_200)).unwrap();
    fs::write(&path_b, make_large_java_content(3_400)).unwrap();

    let mut app = new_headless_app_with_store(temp_workspace_store("virtual-editor-tabs-store"));
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    assert!(app.open_path(path_a));
    let doc_a = app.editor.active;
    assert!(app.open_path(path_b));
    let doc_b = app.editor.active;
    let pane_id = app.editor.layout.focused_editor;
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 620.0));

    // Tab B: salta para linha 2200, col 5.
    app.editor.jump_to(doc_b, 2200, 5);
    for step in 1..=6 {
        run_ws(
            &mut app,
            &ctx,
            screen,
            Some(step as f64 * 0.25),
            Modifiers::NONE,
            vec![],
        );
    }
    let painted_b = app.editor.metrics_cache.last_gutter_painted_rows();
    assert!((10..80).contains(&painted_b));
    assert_eq!((app.editor.line, app.editor.column), (2200, 5));
    let scroll_b = app
        .editor
        .code_editor
        .view(EditorViewKey::new(pane_id, doc_b))
        .unwrap()
        .scroll;
    assert!(scroll_b.first_visible_line > 2150);

    // Alterna para Tab A, salta para linha 1500, col 10 e seleciona 3 caracteres.
    app.editor.activate(doc_a);
    app.editor.jump_to(doc_a, 1500, 10);
    for step in 7..=12 {
        run_ws(
            &mut app,
            &ctx,
            screen,
            Some(step as f64 * 0.25),
            Modifiers::NONE,
            vec![],
        );
    }
    let out_a = run_ws(
        &mut app,
        &ctx,
        screen,
        Some(3.25),
        Modifiers::SHIFT,
        vec![
            key_ev(Key::ArrowRight, Modifiers::SHIFT),
            key_ev(Key::ArrowRight, Modifiers::SHIFT),
            key_ev(Key::ArrowRight, Modifiers::SHIFT),
        ],
    );
    assert!(out_a.shapes.len() < 300);
    assert_eq!((app.editor.line, app.editor.column), (1500, 13));
    let doc_a_ref = app.editor.documents.iter().find(|d| d.id == doc_a).unwrap();
    let sel_a = app
        .editor
        .code_editor
        .selected_text(EditorViewKey::new(pane_id, doc_a), doc_a_ref)
        .unwrap()
        .to_owned();
    assert!(!sel_a.is_empty());
    let scroll_a = app
        .editor
        .code_editor
        .view(EditorViewKey::new(pane_id, doc_a))
        .unwrap()
        .scroll;
    assert!(scroll_a.first_visible_line > 1450);

    // Alterna para Tab B e volta para Tab A: cursor, seleção e scroll permanecem preservados.
    app.editor.activate(doc_b);
    assert_eq!((app.editor.line, app.editor.column), (2200, 5));
    run_ws(&mut app, &ctx, screen, Some(3.5), Modifiers::NONE, vec![]);
    assert_eq!(
        app.editor
            .code_editor
            .view(EditorViewKey::new(pane_id, doc_b))
            .unwrap()
            .scroll
            .first_visible_line,
        scroll_b.first_visible_line
    );

    app.editor.activate(doc_a);
    assert_eq!((app.editor.line, app.editor.column), (1500, 13));
    run_ws(&mut app, &ctx, screen, Some(3.75), Modifiers::NONE, vec![]);
    let doc_a_ref = app.editor.documents.iter().find(|d| d.id == doc_a).unwrap();
    assert_eq!(
        app.editor
            .code_editor
            .selected_text(EditorViewKey::new(pane_id, doc_a), doc_a_ref),
        Some(sel_a.as_str())
    );
    assert_eq!(
        app.editor
            .code_editor
            .view(EditorViewKey::new(pane_id, doc_a))
            .unwrap()
            .scroll
            .first_visible_line,
        scroll_a.first_visible_line
    );
}

#[test]
fn keyboard_ime_clipboard_and_undo_redo_parity() {
    let dir = temp_project_dir("virtual-editor-input");
    let file_path = dir.join("Sample.java");
    fs::write(&file_path, "    alpha beta\n    gamma delta\n").unwrap();

    let mut app = new_headless_app_with_store(temp_workspace_store("virtual-editor-input-store"));
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    assert!(app.open_path(file_path));
    let doc_id = app.editor.active;
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 500.0));

    click_at(
        &mut app,
        &ctx,
        screen,
        0.1,
        Pos2::new(90.0, 52.0),
        Modifiers::NONE,
    );
    app.editor.jump_to(doc_id, 1, 15);
    run_ws(&mut app, &ctx, screen, Some(0.2), Modifiers::NONE, vec![]);

    // Preedit IME (dead key) exibe composição sem sujar buffer e cancelar mantém texto intacto.
    let preedit_out = run_ws(
        &mut app,
        &ctx,
        screen,
        Some(0.3),
        Modifiers::NONE,
        vec![Event::Ime(ImeEvent::Preedit {
            text: "^".to_owned(),
            active_range_chars: Some(0..1),
        })],
    );
    assert!(
        collect_all_texts(&preedit_out.shapes)
            .iter()
            .any(|t| t.contains("alpha beta^"))
    );
    assert!(
        !app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty()
    );

    run_ws(
        &mut app,
        &ctx,
        screen,
        Some(0.4),
        Modifiers::NONE,
        vec![Event::Ime(ImeEvent::Preedit {
            text: String::new(),
            active_range_chars: None,
        })],
    );
    assert!(
        !app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty()
    );

    // Commit IME de acentuação PT-BR + Enter + Tab + Shift+Tab + Undo/Redo.
    run_ws(
        &mut app,
        &ctx,
        screen,
        Some(0.5),
        Modifiers::NONE,
        vec![
            Event::Ime(ImeEvent::Preedit {
                text: "~".to_owned(),
                active_range_chars: Some(0..1),
            }),
            Event::Ime(ImeEvent::Commit(" çãéô".to_owned())),
            key_ev(Key::Enter, Modifiers::NONE),
            key_ev(Key::Tab, Modifiers::NONE),
            Event::Text("novo".to_owned()),
        ],
    );
    let doc_text = &app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text;
    assert!(doc_text.starts_with("    alpha beta çãéô\n    novo"));

    run_ws(
        &mut app,
        &ctx,
        screen,
        Some(0.6),
        Modifiers::SHIFT,
        vec![key_ev(Key::Tab, Modifiers::SHIFT)],
    );
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text
            .contains("\nnovo")
    );

    let ctrl_cmd = Modifiers::CTRL | Modifiers::COMMAND;
    run_ws(
        &mut app,
        &ctx,
        screen,
        Some(0.7),
        ctrl_cmd,
        vec![key_ev(Key::Z, ctrl_cmd)],
    );
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text
            .contains("\n    novo")
    );

    run_ws(
        &mut app,
        &ctx,
        screen,
        Some(0.8),
        ctrl_cmd,
        vec![key_ev(Key::Y, ctrl_cmd)],
    );
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text
            .contains("\nnovo")
    );

    // Ctrl+A + Copy + Cut + Paste.
    let copy_out = run_ws(
        &mut app,
        &ctx,
        screen,
        Some(0.9),
        ctrl_cmd,
        vec![key_ev(Key::A, ctrl_cmd), Event::Copy],
    );
    let copied = copy_out
        .platform_output
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            OutputCommand::CopyText(s) => Some(s.clone()),
            _ => None,
        });
    assert!(copied.as_deref().is_some_and(|s| s.contains("çãéô")));

    run_ws(
        &mut app,
        &ctx,
        screen,
        Some(1.0),
        Modifiers::NONE,
        vec![Event::Cut, Event::Paste("colado\n".to_owned())],
    );
    assert_eq!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text,
        "colado\n"
    );
}

#[test]
fn mouse_click_double_triple_shift_click_and_drag_autoscroll() {
    let dir = temp_project_dir("virtual-editor-mouse");
    let file_path = dir.join("Mouse.java");
    let mut content = String::from("alpha_word beta_word gamma_word\n");
    for i in 2..=180 {
        content.push_str(&format!("linha_{i:03} valor_{i:03}\n"));
    }
    fs::write(&file_path, &content).unwrap();

    let mut app = new_headless_app_with_store(temp_workspace_store("virtual-editor-mouse-store"));
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    assert!(app.open_path(file_path));
    let doc_id = app.editor.active;
    let pane_id = app.editor.layout.focused_editor;
    let view_key = EditorViewKey::new(pane_id, doc_id);
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 420.0));

    let warm = run_ws(&mut app, &ctx, screen, Some(0.0), Modifiers::NONE, vec![]);
    let line0_pos = find_text_pos(&warm.shapes, "alpha_word beta_word gamma_word").unwrap();

    // Duplo clique sobre "alpha_word" e triplo clique na linha.
    let word_pos = Pos2::new(line0_pos.x + 18.0, line0_pos.y + 8.0);
    click_at(&mut app, &ctx, screen, 0.05, word_pos, Modifiers::NONE);
    click_at(&mut app, &ctx, screen, 0.15, word_pos, Modifiers::NONE);
    let doc_ref = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap();
    assert_eq!(
        app.editor.code_editor.selected_text(view_key, doc_ref),
        Some("alpha_word")
    );

    click_at(&mut app, &ctx, screen, 0.25, word_pos, Modifiers::NONE);
    let doc_ref = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap();
    assert_eq!(
        app.editor.code_editor.selected_text(view_key, doc_ref),
        Some("alpha_word beta_word gamma_word\n")
    );

    // Clique simples + Shift+clique estende seleção.
    let start_pos = Pos2::new(line0_pos.x + 2.0, line0_pos.y + 8.0);
    click_at(&mut app, &ctx, screen, 1.0, start_pos, Modifiers::NONE);
    let end_pos = Pos2::new(line0_pos.x + 60.0, line0_pos.y + 8.0);
    click_at(&mut app, &ctx, screen, 1.5, end_pos, Modifiers::SHIFT);
    let doc_ref = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap();
    assert!(
        app.editor
            .code_editor
            .selected_text(view_key, doc_ref)
            .is_some_and(|s| s.starts_with("alpha"))
    );

    // Arraste abaixo da borda inferior do viewport aciona auto-scroll e estende seleção.
    run_ws(
        &mut app,
        &ctx,
        screen,
        Some(2.0),
        Modifiers::NONE,
        vec![
            Event::PointerMoved(start_pos),
            Event::PointerButton {
                pos: start_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    let outside_bottom = Pos2::new(line0_pos.x + 40.0, screen.bottom() + 28.0);
    for step in 1..=8 {
        run_ws(
            &mut app,
            &ctx,
            screen,
            Some(2.0 + step as f64 * 0.05),
            Modifiers::NONE,
            vec![Event::PointerMoved(outside_bottom)],
        );
    }
    let scroll_after_drag = app
        .editor
        .code_editor
        .view(view_key)
        .unwrap()
        .scroll
        .offset_y;
    assert!(scroll_after_drag > 0.0);
    let doc_ref = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap();
    assert!(
        app.editor
            .code_editor
            .selected_text(view_key, doc_ref)
            .is_some_and(|s| s.lines().count() > 5)
    );
}

#[test]
fn jump_to_utf8_multi_split_editing_and_global_shortcuts_work_together() {
    let dir = temp_project_dir("virtual-editor-split-shortcuts");
    let file_path = dir.join("SplitDemo.java");
    fs::write(&file_path, make_large_java_content(2_500)).unwrap();

    let mut app = new_headless_app_with_store(temp_workspace_store("virtual-editor-split-store"));
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    assert!(app.open_path(file_path));
    let doc_id = app.editor.active;
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 620.0));

    app.editor.jump_to(doc_id, 1500, 14);
    let mut last_out = run_ide(&mut app, &ctx, screen, Some(0.25), Modifiers::NONE, vec![]);
    for step in 2..=6 {
        last_out = run_ide(
            &mut app,
            &ctx,
            screen,
            Some(step as f64 * 0.25),
            Modifiers::NONE,
            vec![],
        );
    }
    assert!(
        collect_all_texts(&last_out.shapes)
            .iter()
            .any(|t| t == "Ln 1500, Col 14")
    );

    // Divide horizontalmente com o mesmo documento nos 2 painéis.
    app.split_focused_pane(super::super::split::SplitAxis::Horizontal);
    let (panes, _) = app.editor.layout.compute_geometry(screen);
    let editor_panes: Vec<u64> = panes
        .iter()
        .filter(|p| p.is_editor)
        .map(|p| p.pane_id)
        .collect();
    assert_eq!(editor_panes.len(), 2);
    let left_pane = editor_panes[0];
    let right_pane = editor_panes[1];

    app.editor.activate_in_pane(right_pane, doc_id);
    app.editor.jump_to(doc_id, 100, 5);
    run_ws(&mut app, &ctx, screen, Some(2.0), Modifiers::NONE, vec![]);

    app.editor.focus_pane(left_pane);
    app.editor.jump_to(doc_id, 10, 1);
    run_ws(&mut app, &ctx, screen, Some(2.25), Modifiers::NONE, vec![]);
    run_ws(
        &mut app,
        &ctx,
        screen,
        Some(2.5),
        Modifiers::NONE,
        vec![
            Event::Text("/*EDIT_SPLIT*/".to_owned()),
            key_ev(Key::Enter, Modifiers::NONE),
        ],
    );
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty()
    );
    let right_view = *app
        .editor
        .code_editor
        .view(EditorViewKey::new(right_pane, doc_id))
        .unwrap();
    let doc_ref = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap();
    let right_lc = app
        .editor
        .code_editor
        .ensure_doc_index(doc_ref)
        .byte_to_line_col(&doc_ref.text, right_view.selection.head);
    assert_eq!(right_lc.to_one_based(), (101, 5));

    // Atalhos globais (Ctrl+P e Ctrl+W) não são bloqueados pelo editor focado.
    let ctrl_cmd = Modifiers::CTRL | Modifiers::COMMAND;
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(2.75),
        ctrl_cmd,
        vec![key_ev(Key::P, ctrl_cmd)],
    );
    assert!(
        app.ui.palette_open,
        "Ctrl+P deve abrir a Paleta mesmo com editor focado"
    );

    app.ui.palette_open = false;
    run_ide(
        &mut app,
        &ctx,
        screen,
        Some(3.0),
        ctrl_cmd,
        vec![key_ev(Key::W, ctrl_cmd)],
    );
    assert!(
        !app.editor
            .layout
            .editor_pane(left_pane)
            .is_some_and(|p| p.tabs.contains(&doc_id))
    );
}

use super::*;

#[test]
fn split_screen_supports_up_to_16_editor_panes_and_layout_presets() {
    let mut app = new_headless_app();
    let dir = temp_project_dir("split-16-panes");
    let mut paths = Vec::new();
    for i in 0..16 {
        let p = dir.join(format!("File{i:02}.java"));
        fs::write(&p, format!("public class File{i:02} {{}}\n")).unwrap();
        assert!(app.open_path(p.clone()));
        paths.push(p);
    }
    assert_eq!(app.editor.tabs.len(), 18);

    for (preset, expected_panes) in [
        (super::super::split::LayoutPreset::Split2Horizontal, 2),
        (super::super::split::LayoutPreset::Grid4, 4),
        (super::super::split::LayoutPreset::Grid8, 8),
        (super::super::split::LayoutPreset::Grid16, 16),
    ] {
        app.apply_split_preset(preset);
        assert_eq!(app.editor.layout.editor_pane_count(), expected_panes);
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200., 800.));
        let (pane_rects, _) = app.editor.layout.compute_geometry(bounds);
        let editor_rects: Vec<_> = pane_rects.iter().filter(|p| p.is_editor).collect();
        assert_eq!(editor_rects.len(), expected_panes);
        for pr in &editor_rects {
            assert!(pr.rect.width() > 40.0 && pr.rect.height() > 40.0);
        }
    }

    // 17ª divisão deve ser recusada (limite de 16 editores simultâneos)
    app.split_focused_pane(super::super::split::SplitAxis::Horizontal);
    assert_eq!(app.editor.layout.editor_pane_count(), 16);
    assert!(app.ui.notification.as_ref().is_some_and(|(_, err)| *err));
}

#[test]
fn split_screen_quarter_terminal_half_file_quarter_files_and_drag_swap_reorder() {
    let mut app = new_headless_app();
    let dir = temp_project_dir("split-drag-reorder");
    for name in ["One.java", "Two.java", "Three.java"] {
        let p = dir.join(name);
        fs::write(
            &p,
            format!("class {} {{}}\n", name.trim_end_matches(".java")),
        )
        .unwrap();
        assert!(app.open_path(p));
    }

    app.apply_split_preset(super::super::split::LayoutPreset::HalfTerminalHalfEditorHorizontal);
    assert!(app.ui.console_open);
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1205., 800.));
    let (panes_half, _) = app.editor.layout.compute_geometry(bounds);
    let console_half = panes_half.iter().find(|p| !p.is_editor).unwrap();
    let editor_half = panes_half.iter().find(|p| p.is_editor).unwrap();
    assert!((console_half.rect.width() - editor_half.rect.width()).abs() <= 2.0);

    // 1/4 Terminal · 1/2 Arquivo · 1/4 Arquivos
    app.apply_split_preset(super::super::split::LayoutPreset::QuarterTerminalHalfFileQuarterFiles);
    let (panes_q, _) = app.editor.layout.compute_geometry(bounds);
    let console_q = panes_q.iter().find(|p| !p.is_editor).unwrap();
    let editors_q: Vec<_> = panes_q.iter().filter(|p| p.is_editor).collect();
    assert_eq!(editors_q.len(), 3);
    assert!(
        (console_q.rect.width() - 300.0).abs() <= 4.0,
        "terminal deve ocupar ~1/4 (~300px), obteve {}",
        console_q.rect.width()
    );
    assert!(
        (editors_q[0].rect.width() - 600.0).abs() <= 4.0,
        "arquivo principal deve ocupar ~1/2 (~600px), obteve {}",
        editors_q[0].rect.width()
    );
    assert!(
        (editors_q[1].rect.width() - 300.0).abs() <= 4.0
            && (editors_q[2].rect.width() - 300.0).abs() <= 4.0,
        "arquivos da direita devem ocupar ~1/4 (~300px)"
    );

    // Trocar posição (swap) entre o Terminal (esquerda 1/4) e o Arquivo principal (meio 1/2)
    let console_id = console_q.pane_id;
    let middle_editor_id = editors_q[0].pane_id;
    assert!(app.editor.layout.move_pane(
        console_id,
        middle_editor_id,
        super::super::split::DropZone::Center
    ));
    let (panes_swapped, _) = app.editor.layout.compute_geometry(bounds);
    let swapped_console = panes_swapped.iter().find(|p| !p.is_editor).unwrap();
    let swapped_middle_editor = panes_swapped
        .iter()
        .find(|p| p.pane_id == middle_editor_id)
        .unwrap();
    assert!((swapped_middle_editor.rect.left() - 0.0).abs() <= 1.0);
    assert!((swapped_console.rect.width() - 600.0).abs() <= 4.0);

    // Mover aba de um painel para outro
    let target_pane = editors_q[1].pane_id;
    let doc_to_move = app
        .editor
        .layout
        .editor_pane(middle_editor_id)
        .unwrap()
        .active;
    assert!(app.editor.layout.move_tab(
        middle_editor_id,
        doc_to_move,
        target_pane,
        super::super::split::DropZone::Center
    ));
    assert!(
        app.editor
            .layout
            .editor_pane(target_pane)
            .unwrap()
            .tabs
            .contains(&doc_to_move)
    );
}

#[test]
fn split_screen_persists_and_restores_across_workspace_reopen() {
    let store = temp_workspace_store("split-persist-store");
    let proj_dir = temp_project_dir("split-persist-proj");
    let a = proj_dir.join("A.java");
    let b = proj_dir.join("B.java");
    let c = proj_dir.join("C.java");
    fs::write(&a, "class A {}").unwrap();
    fs::write(&b, "class B {}").unwrap();
    fs::write(&c, "class C {}").unwrap();

    {
        let mut app = new_headless_app_with_store(store.clone());
        app.create_and_activate_workspace("SplitWS", false).unwrap();
        app.add_project_path(&proj_dir);
        assert!(app.open_path(a.clone()));
        assert!(app.open_path(b.clone()));
        assert!(app.open_path(c.clone()));
        app.apply_split_preset(
            super::super::split::LayoutPreset::QuarterTerminalHalfFileQuarterFiles,
        );
        assert_eq!(app.editor.layout.editor_pane_count(), 3);
        assert!(app.ui.console_open);
    }

    let reopened = new_headless_app_with_store(store);
    assert_eq!(reopened.editor.layout.editor_pane_count(), 3);
    assert!(reopened.ui.console_open);
    assert!(reopened.editor.layout.has_console());
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1205., 800.));
    let (panes, _) = reopened.editor.layout.compute_geometry(bounds);
    let console = panes.iter().find(|p| !p.is_editor).unwrap();
    assert!((console.rect.width() - 300.0).abs() <= 4.0);
}

#[test]
fn split_screen_16_panes_and_terminal_render_cleanly_in_egui() {
    let mut app = new_headless_app();
    let dir = temp_project_dir("split-render-16");
    for i in 0..16 {
        let p = dir.join(format!("Class{i}.java"));
        fs::write(
            &p,
            format!("public class Class{i} {{\n    int x = {i};\n}}\n"),
        )
        .unwrap();
        assert!(app.open_path(p));
    }
    app.apply_split_preset(super::super::split::LayoutPreset::Grid16);
    app.ui.console_open = true;

    for (w, h) in [(1440., 900.), (960., 640.)] {
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(w, h),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                app.workspace_area_ui(ui);
            });
        });
        out.textures_delta.clear();
        assert!(!out.shapes.is_empty());
    }
}

#[test]
fn split_screen_auto_closes_division_when_it_becomes_empty() {
    let mut app = new_headless_app();
    let dir = temp_project_dir("split-auto-close");
    let a = dir.join("A.java");
    let b = dir.join("B.java");
    fs::write(&a, "class A {}").unwrap();
    fs::write(&b, "class B {}").unwrap();
    assert!(app.open_path(a));
    assert!(app.open_path(b));

    // 1. Dividir em 2 painéis e fechar a única aba do 2º painel -> 2º painel fecha automaticamente
    app.split_focused_pane(super::super::split::SplitAxis::Horizontal);
    assert_eq!(app.editor.layout.editor_pane_count(), 2);
    let second_pane = app.editor.layout.focused_editor;
    let second_doc = app.editor.layout.editor_pane(second_pane).unwrap().active;
    app.request_tab_close_in_pane(second_pane, second_doc);
    assert_eq!(
        app.editor.layout.editor_pane_count(),
        1,
        "fechar a última aba da divisão deve fechar a divisão automaticamente"
    );

    // 2. Dividir novamente com aba única por painel e fechar o documento globalmente -> divisão vazia fecha
    app.apply_split_preset(super::super::split::LayoutPreset::Split2Horizontal);
    assert_eq!(app.editor.layout.editor_pane_count(), 2);
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000., 600.));
    let (panes, _) = app.editor.layout.compute_geometry(bounds);
    let right_pane = panes.iter().filter(|p| p.is_editor).nth(1).unwrap().pane_id;
    let right_doc = app.editor.layout.editor_pane(right_pane).unwrap().active;
    app.editor.close_tab(right_doc);
    assert_eq!(
        app.editor.layout.editor_pane_count(),
        1,
        "remover o único documento de uma divisão deve fechá-la automaticamente"
    );

    // 3. Mover a única aba de uma divisão para outra divisão fecha a divisão de origem vazia
    app.apply_split_preset(super::super::split::LayoutPreset::Split2Horizontal);
    assert_eq!(app.editor.layout.editor_pane_count(), 2);
    let (panes2, _) = app.editor.layout.compute_geometry(bounds);
    let editors2: Vec<_> = panes2.iter().filter(|p| p.is_editor).collect();
    let src_pane = editors2[1].pane_id;
    let dst_pane = editors2[0].pane_id;
    let src_doc = app.editor.layout.editor_pane(src_pane).unwrap().active;
    assert!(app.editor.layout.move_tab(
        src_pane,
        src_doc,
        dst_pane,
        super::super::split::DropZone::Center
    ));
    assert_eq!(app.editor.layout.editor_pane_count(), 1);

    // 4. Fechar todas as abas do último painel restante ainda mantém 1 painel de editor ativo
    let remaining_tabs = app.editor.tabs.clone();
    for doc_id in remaining_tabs {
        app.editor.close_tab(doc_id);
    }
    assert_eq!(app.editor.layout.editor_pane_count(), 1);
}

#[test]
fn split_drop_zone_uses_20_percent_edge_margin_and_tab_bar_adds_to_split() {
    use super::super::editor::{pane_tab_bar_height, resolve_drag_drop_zone};
    use super::super::split::{DropZone, PaneRect, SplitDragPayload, compute_drop_zone};

    let body = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(500.0, 500.0));
    // Dentro da margem de 20% (< 100px): cria split na borda correspondente
    assert_eq!(
        compute_drop_zone(body, egui::pos2(95.0, 250.0), true),
        DropZone::Left
    );
    assert_eq!(
        compute_drop_zone(body, egui::pos2(405.0, 250.0), true),
        DropZone::Right
    );
    assert_eq!(
        compute_drop_zone(body, egui::pos2(250.0, 95.0), true),
        DropZone::Top
    );
    assert_eq!(
        compute_drop_zone(body, egui::pos2(250.0, 405.0), true),
        DropZone::Bottom
    );
    // Além da margem de 20% (>= 100px de todas as bordas): centro (adiciona às abas)
    assert_eq!(
        compute_drop_zone(body, egui::pos2(105.0, 250.0), true),
        DropZone::Center
    );
    assert_eq!(
        compute_drop_zone(body, egui::pos2(250.0, 105.0), true),
        DropZone::Center
    );

    let mut app = new_headless_app();
    let dir = temp_project_dir("split-20-percent");
    let a = dir.join("A.java");
    let b = dir.join("B.java");
    let c = dir.join("C.java");
    fs::write(&a, "class A {}").unwrap();
    fs::write(&b, "class B {}").unwrap();
    fs::write(&c, "class C {}").unwrap();
    assert!(app.open_path(a));
    assert!(app.open_path(b));
    assert!(app.open_path(c.clone()));
    app.apply_split_preset(super::super::split::LayoutPreset::Split2Horizontal);

    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000.0, 600.0));
    let (panes, _) = app.editor.layout.compute_geometry(bounds);
    let editors: Vec<PaneRect> = panes.into_iter().filter(|p| p.is_editor).collect();
    assert_eq!(editors.len(), 2);
    let left_pane = editors[0];
    let right_pane = editors[1];

    let doc_to_move = app
        .editor
        .layout
        .editor_pane(left_pane.pane_id)
        .unwrap()
        .tabs[0];
    let tab_drag = SplitDragPayload::Tab {
        source_pane_id: left_pane.pane_id,
        doc_id: doc_to_move,
        label: "A.java".to_owned(),
    };

    // Soltar na barra de abas do split de destino deve adicionar às abas (Center), nunca dividir acima
    let tab_bar_y = right_pane.rect.top() + pane_tab_bar_height(right_pane.rect) * 0.5;
    assert_eq!(
        resolve_drag_drop_zone(
            &app.editor.layout,
            &tab_drag,
            right_pane,
            egui::pos2(right_pane.rect.center().x, tab_bar_y),
        ),
        Some(DropZone::Center)
    );

    // Soltar no centro do split de destino (ex: 25% da borda esquerda) também adiciona às abas
    let center_near_left = egui::pos2(
        right_pane.rect.left() + right_pane.rect.width() * 0.25,
        right_pane.rect.center().y,
    );
    assert_eq!(
        resolve_drag_drop_zone(&app.editor.layout, &tab_drag, right_pane, center_near_left),
        Some(DropZone::Center)
    );

    // Soltar a <= 20% da borda direita cria novo split à direita
    let edge_right = egui::pos2(
        right_pane.rect.right() - right_pane.rect.width() * 0.10,
        right_pane.rect.center().y,
    );
    assert_eq!(
        resolve_drag_drop_zone(&app.editor.layout, &tab_drag, right_pane, edge_right),
        Some(DropZone::Right)
    );

    // Arrastar sobre a própria barra de abas ou centro do mesmo painel não cria split acidental
    let own_tab_bar_pos = egui::pos2(
        left_pane.rect.center().x,
        left_pane.rect.top() + pane_tab_bar_height(left_pane.rect) * 0.5,
    );
    assert_eq!(
        resolve_drag_drop_zone(&app.editor.layout, &tab_drag, left_pane, own_tab_bar_pos),
        None
    );
    assert_eq!(
        resolve_drag_drop_zone(
            &app.editor.layout,
            &tab_drag,
            left_pane,
            left_pane.rect.center(),
        ),
        None
    );

    // Arrastar arquivo do Explorador para o centro adiciona às abas do split alvo
    let explorer_drag = SplitDragPayload::ExplorerFile {
        path: Some(c),
        sample_name: None,
        label: "C.java".to_owned(),
    };
    assert_eq!(
        resolve_drag_drop_zone(
            &app.editor.layout,
            &explorer_drag,
            right_pane,
            right_pane.rect.center(),
        ),
        Some(DropZone::Center)
    );
    assert_eq!(
        resolve_drag_drop_zone(&app.editor.layout, &explorer_drag, right_pane, edge_right),
        Some(DropZone::Right)
    );
}

#[test]
fn toolbar_has_no_split_button_and_split_renders_cleanly() {
    let mut app = new_headless_app();
    app.apply_split_preset(super::super::split::LayoutPreset::Split2Horizontal);

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 720.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw_input, |ui| {
        egui::Panel::top("toolbar")
            .exact_size(64.0)
            .show(ui, |ui| app.toolbar(ui));
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out.textures_delta.clear();

    let mut rendered_texts = Vec::new();
    for clipped in &out.shapes {
        if let egui::Shape::Text(text_shape) = &clipped.shape {
            rendered_texts.push(text_shape.galley.text().to_owned());
        }
    }
    assert!(
        !rendered_texts.iter().any(|t| t.contains("Split")),
        "botão superior 'Split' não deve mais aparecer na toolbar: {rendered_texts:?}"
    );
}

#[test]
fn vscode_drag_overlay_highlights_tab_bar_and_renders_clean_ghost_without_movendo_pill() {
    use super::super::editor::{compute_drop_preview_rect, pane_tab_bar_height};
    use super::super::split::{DropZone, PaneRect, SplitDragPayload};

    let pane = PaneRect {
        pane_id: 2,
        is_editor: true,
        rect: egui::Rect::from_min_size(egui::pos2(500.0, 0.0), egui::vec2(500.0, 600.0)),
    };
    let bar_h = pane_tab_bar_height(pane.rect);
    let tab_bar_preview =
        compute_drop_preview_rect(pane, DropZone::Center, egui::pos2(650.0, bar_h * 0.5));
    assert!((tab_bar_preview.height() - bar_h).abs() <= 0.5);
    assert!((tab_bar_preview.top() - 0.0).abs() <= 0.5);

    let body_preview = compute_drop_preview_rect(pane, DropZone::Center, egui::pos2(650.0, 300.0));
    assert!((body_preview.top() - bar_h).abs() <= 0.5);
    assert!((body_preview.bottom() - 600.0).abs() <= 0.5);

    let mut app = new_headless_app();
    app.apply_split_preset(super::super::split::LayoutPreset::Split2Horizontal);
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000.0, 600.0));
    let (panes, _) = app.editor.layout.compute_geometry(bounds);
    let editors: Vec<_> = panes.into_iter().filter(|p| p.is_editor).collect();
    let src_pane = editors[0].pane_id;
    let dst_pane = editors[1];
    let doc_id = app.editor.layout.editor_pane(src_pane).unwrap().tabs[0];
    app.editor.layout.drag = Some(SplitDragPayload::Tab {
        source_pane_id: src_pane,
        doc_id,
        label: "Main.java".to_owned(),
    });

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(bounds),
        events: vec![
            egui::Event::PointerMoved(dst_pane.rect.center()),
            egui::Event::PointerButton {
                pos: dst_pane.rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw_input, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| app.workspace_area_ui(ui));
    });
    out.textures_delta.clear();

    let mut rendered_texts = Vec::new();
    for clipped in &out.shapes {
        if let egui::Shape::Text(text_shape) = &clipped.shape {
            rendered_texts.push(text_shape.galley.text().to_owned());
        }
    }
    assert!(
        rendered_texts.iter().any(|t| t == "Main.java"),
        "ghost limpo deve exibir apenas o nome do arquivo: {rendered_texts:?}"
    );
    assert!(
        !rendered_texts
            .iter()
            .any(|t| t.contains("Movendo:") || t.contains("Adicionar às abas")),
        "overlay clean estilo VS Code não deve exibir prefixo 'Movendo:' nem pill central: {rendered_texts:?}"
    );
}

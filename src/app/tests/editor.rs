use super::*;

#[test]
fn editor_gutter_culls_offscreen_lines_and_caches_cursor_line_col() {
    let dir = temp_project_dir("editor-gutter-cursor-issue-06");
    let java_path = dir.join("Large.java");
    let total_lines = 2_500usize;
    let mut content = String::with_capacity(total_lines * 36);
    for line in 1..=total_lines {
        if line == 1500 {
            content.push_str("// linha ação 🚀 1500 coluna extra\n");
        } else if line == total_lines {
            content.push_str(&format!("int ultimo_{line} = {line};"));
        } else {
            content.push_str(&format!("int linha_{line:04} = {line};\n"));
        }
    }
    fs::write(&java_path, &content).unwrap();

    let store = temp_workspace_store("editor-gutter-cursor-issue-06-store");
    let mut app = new_headless_app_with_store(store);
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    assert!(app.open_path(java_path));
    let doc_id = app.editor.active;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000.0, 600.0));
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };

    let collect_gutter_numbers =
        |shapes: &[egui::epaint::ClippedShape]| -> Vec<(usize, egui::Color32)> {
            let mut nums = Vec::new();
            for clipped in shapes {
                if let egui::Shape::Text(t) = &clipped.shape
                    && t.pos.x < 80.0
                    && let Ok(n) = t.galley.text().trim().parse::<usize>()
                {
                    let color = t
                        .galley
                        .job
                        .sections
                        .first()
                        .map_or(egui::Color32::TRANSPARENT, |s| s.format.color);
                    nums.push((n, color));
                }
            }
            nums
        };

    // Frames iniciais no topo: apenas linhas visíveis no topo são pintadas e line_count é cacheado.
    let mut top_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    top_out.textures_delta.clear();
    for _ in 0..4 {
        top_out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        top_out.textures_delta.clear();
    }
    assert_eq!(app.editor.metrics_cache.line_count_recompute_count(), 1);
    let top_painted = app.editor.metrics_cache.last_gutter_painted_rows();
    assert!(
        (1..120).contains(&top_painted),
        "gutter no topo deve pintar apenas linhas visíveis, pintou {top_painted}"
    );
    let top_nums = collect_gutter_numbers(&top_out.shapes);
    assert!(top_nums.iter().any(|(n, _)| *n == 1));
    assert!(!top_nums.iter().any(|(n, _)| *n == 1500 || *n == 2500));

    // Salta para o meio do arquivo (linha 1500, coluna 14 após 'ação' UTF-8) e avança o tempo
    // para concluir a animação de scroll da ScrollArea.
    app.editor.jump_to(doc_id, 1500, 14);
    for step in 1..=6 {
        let mut timed_raw = raw.clone();
        timed_raw.time = Some(step as f64 * 0.25);
        let mut out = ctx.run_ui(timed_raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.line, 1500);
    assert_eq!(app.editor.column, 14);

    // 10 frames estáticos no meio do arquivo: 0 recálculos extras de Ln/Col e gutter apenas visível.
    let recomputes_after_jump = app.editor.metrics_cache.cursor_recompute_count();
    let mut mid_out = ctx.run_ui(
        egui::RawInput {
            time: Some(2.0),
            ..raw.clone()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        },
    );
    mid_out.textures_delta.clear();
    for step in 1..=9 {
        mid_out = ctx.run_ui(
            egui::RawInput {
                time: Some(2.0 + step as f64 * 0.016),
                ..raw.clone()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
            },
        );
        mid_out.textures_delta.clear();
    }
    assert_eq!(
        app.editor.metrics_cache.cursor_recompute_count(),
        recomputes_after_jump,
        "frames estáticos não devem recalcular Ln/Col"
    );
    assert_eq!(app.editor.line, 1500);
    assert_eq!(app.editor.column, 14);

    let mid_painted = app.editor.metrics_cache.last_gutter_painted_rows();
    assert!(
        (1..120).contains(&mid_painted),
        "gutter no meio do arquivo deve pintar apenas linhas visíveis, pintou {mid_painted}"
    );
    let mid_nums = collect_gutter_numbers(&mid_out.shapes);
    assert_eq!(mid_nums.len(), mid_painted);
    assert!(
        mid_nums
            .iter()
            .any(|(n, color)| *n == 1500 && *color == crate::theme::ACCENT),
        "linha ativa 1500 deve estar visível e destacada na gutter: {mid_nums:?}"
    );
    assert!(
        !mid_nums.iter().any(|(n, _)| *n == 1 || *n == 2500),
        "linhas fora da viewport não devem ser pintadas: {mid_nums:?}"
    );
    // Verifica que os números lógicos pintados são estritamente contíguos.
    for pair in mid_nums.windows(2) {
        assert_eq!(
            pair[1].0,
            pair[0].0 + 1,
            "números de linha visíveis na gutter devem ser contíguos: {mid_nums:?}"
        );
    }

    // Mover o cursor via teclado invalida o cache e atualiza Ln/Col imediatamente.
    let move_raw = egui::RawInput {
        events: vec![
            egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..raw.clone()
    };
    let mut move_out = ctx.run_ui(move_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    move_out.textures_delta.clear();
    assert_eq!(app.editor.line, 1501);
    assert_eq!(app.editor.column, 15);
    let recomputes_after_move = app.editor.metrics_cache.cursor_recompute_count();
    assert!(recomputes_after_move > recomputes_after_jump);

    // Frames estáticos após movimento não recalculam Ln/Col novamente.
    for _ in 0..5 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(
        app.editor.metrics_cache.cursor_recompute_count(),
        recomputes_after_move
    );

    // Editar inserindo quebra de linha + texto atualiza line_count e Ln/Col corretamente.
    let edit_raw = egui::RawInput {
        events: vec![
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Text("abc".to_owned()),
        ],
        ..raw.clone()
    };
    let mut edit_out = ctx.run_ui(edit_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    edit_out.textures_delta.clear();
    assert_eq!(app.editor.line, 1502);
    assert_eq!(app.editor.column, 4);
    assert!(app.editor.metrics_cache.line_count_recompute_count() >= 2);

    // Frames estáticos após edição mantêm cache estável.
    let recomputes_after_edit = app.editor.metrics_cache.cursor_recompute_count();
    for _ in 0..4 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(
        app.editor.metrics_cache.cursor_recompute_count(),
        recomputes_after_edit
    );
}

use super::*;

#[test]
fn console_empty_terminal_and_problems_tab_render_without_history() {
    let mut app = new_headless_app();
    app.exec
        .history
        .push(super::super::state::ExecutionHistoryEntry {
            instance_id: 1,
            project_name: "demo".to_owned(),
            main_class: "Main".to_owned(),
            build_number: Some(1),
            pid: Some(1234),
            state: RunState::Exited { code: 0 },
            timing: Default::default(),
            diagnostics: Vec::new(),
        });

    for problems_open in [false, true] {
        app.ui.problems_open = problems_open;
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1024., 300.),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw_input, |ui| {
            app.console_ui(ui);
        });
        output.textures_delta.clear();
    }
}

#[test]
fn terminal_tab_status_classification() {
    let prep = classify_terminal_tab(&RunState::Preparing);
    assert_eq!(prep.kind, TerminalTabStatusKind::Active);
    assert!(!prep.is_error);

    let running = classify_terminal_tab(&RunState::Running { pid: 42 });
    assert_eq!(running.kind, TerminalTabStatusKind::Active);
    assert!(!running.is_error);

    let ok = classify_terminal_tab(&RunState::Exited { code: 0 });
    assert_eq!(ok.kind, TerminalTabStatusKind::Stopped);
    assert!(!ok.is_error);

    let stopped = classify_terminal_tab(&RunState::StoppedByUser);
    assert_eq!(stopped.kind, TerminalTabStatusKind::Stopped);
    assert!(!stopped.is_error);

    let exit_err = classify_terminal_tab(&RunState::Exited { code: 1 });
    assert_eq!(exit_err.kind, TerminalTabStatusKind::Error);
    assert!(exit_err.is_error);
    assert_eq!(exit_err.status_color, ERROR);

    let failed = classify_terminal_tab(&RunState::Failed {
        reason: "Erro de compilação".into(),
    });
    assert_eq!(failed.kind, TerminalTabStatusKind::Error);
    assert!(failed.is_error);
    assert_eq!(failed.status_color, ERROR);
}

#[test]
fn elapsed_timer_omits_milliseconds_at_one_minute_or_more() {
    use super::super::console::presentation::format_elapsed;
    use std::time::Duration;

    assert_eq!(format_elapsed(Duration::from_millis(450)), "0.45s");
    assert_eq!(format_elapsed(Duration::from_millis(59_990)), "59.99s");
    assert_eq!(format_elapsed(Duration::from_secs(60)), "1m 00s");
    assert_eq!(format_elapsed(Duration::from_millis(65_750)), "1m 05s");
    assert_eq!(format_elapsed(Duration::from_millis(150_999)), "2m 30s");
}

#[test]
fn terminal_console_avoids_per_frame_output_clones_and_updates_clear_button() {
    let mut app = new_headless_app();
    let inst_id = app.exec.runtime.register_test_instance();
    app.register_instance_session(
        inst_id,
        "demo".to_owned(),
        "com.demo.Main".to_owned(),
        Some(1),
    );
    app.exec.instances[0].state = RunState::Running { pid: 4242 };
    app.exec.instances[0].pid = Some(4242);
    app.exec.instances[0].refresh_labels();
    assert_eq!(app.exec.instances[0].tab_label, format!("#{inst_id} Main"));

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1024., 360.));

    let run_console_frame = |app: &mut BlackHoleApp, events: Vec<egui::Event>| {
        let raw_input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            app.console_ui(ui);
        });
        out.textures_delta.clear();
        out
    };

    let find_text_rect =
        |shapes: &[egui::epaint::ClippedShape], label: &str| -> Option<egui::Rect> {
            for clipped in shapes {
                if let egui::Shape::Text(text_shape) = &clipped.shape
                    && text_shape.galley.text() == label
                {
                    return Some(egui::Rect::from_min_size(
                        text_shape.pos,
                        text_shape.galley.size(),
                    ));
                }
            }
            None
        };

    // 1. Frame inicial sem saída: sincroniza rev 0 uma única vez; botão Limpar desabilitado
    let out_empty = run_console_frame(&mut app, Vec::new());
    let clones_after_first = app.exec.runtime.output_clone_count();
    assert_eq!(clones_after_first, 1);
    assert!(app.exec.instances[0].cached_output.is_empty());

    // 20 frames consecutivos sem mudança de revisão -> zero clones adicionais
    for _ in 0..20 {
        let _ = run_console_frame(&mut app, Vec::new());
    }
    assert_eq!(
        app.exec.runtime.output_clone_count(),
        clones_after_first,
        "frames ociosos não devem clonar InstanceOutputBuffer"
    );

    // Clicar em Limpar enquanto vazio não deve alterar nem clonar
    let clear_rect = find_text_rect(&out_empty.shapes, "Limpar")
        .expect("botão Limpar deve ser renderizado no cabeçalho do terminal");
    let _ = run_console_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(clear_rect.center()),
            egui::Event::PointerButton {
                pos: clear_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: clear_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert_eq!(app.exec.runtime.output_clone_count(), clones_after_first);

    // 2. Inserir 2.000 linhas de saída -> exatamente 1 clone para atualizar cached_output
    for i in 0..2_000 {
        app.exec.runtime.push_test_output_line(
            inst_id,
            crate::runtime::StreamKind::Stdout,
            &format!("linha-terminal-{i}"),
        );
    }
    let out_populated = run_console_frame(&mut app, Vec::new());
    assert_eq!(
        app.exec.runtime.output_clone_count(),
        clones_after_first + 1,
        "deve clonar apenas uma vez ao detectar nova revisão"
    );
    assert!(!app.exec.instances[0].cached_output.is_empty());
    assert_eq!(app.exec.instances[0].cached_output.row_count(), 2_000);
    assert!(
        !app.exec.instances[0].row_galleys.galleys.is_empty(),
        "linhas visíveis devem popular o cache de galleys"
    );

    let cached_buf_ptr = Arc::clone(&app.exec.instances[0].cached_output);
    let first_cached_galley_entry = app.exec.instances[0]
        .row_galleys
        .galleys
        .iter()
        .next()
        .map(|(&idx, g)| (idx, Arc::clone(g)))
        .expect("ao menos uma linha visível deve estar em cache");

    // 20 frames consecutivos em execução com 2.000 linhas e revisão estável -> zero clones e reuso de Arc/Galleys
    for _ in 0..20 {
        let _ = run_console_frame(&mut app, Vec::new());
    }
    assert_eq!(
        app.exec.runtime.output_clone_count(),
        clones_after_first + 1,
        "20 frames sem nova saída não devem clonar InstanceOutputBuffer"
    );
    assert!(Arc::ptr_eq(
        &cached_buf_ptr,
        &app.exec.instances[0].cached_output
    ));
    let reused_galley = app.exec.instances[0]
        .row_galleys
        .galleys
        .get(&first_cached_galley_entry.0)
        .expect("galley em cache deve permanecer disponível sem nova revisão");
    assert!(
        Arc::ptr_eq(&first_cached_galley_entry.1, reused_galley),
        "galley da linha visível deve ser reutilizado sem realocação"
    );

    // 3. Clicar no botão Limpar habilitado limpa imediatamente o buffer em cache e desabilita o botão
    let clear_rect = find_text_rect(&out_populated.shapes, "Limpar")
        .expect("botão Limpar deve estar presente com saída");
    let _ = run_console_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(clear_rect.center()),
            egui::Event::PointerButton {
                pos: clear_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: clear_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        app.exec.instances[0].cached_output.is_empty(),
        "clicar em Limpar deve limpar cached_output imediatamente"
    );
    let clones_after_clear = app.exec.runtime.output_clone_count();
    let _ = run_console_frame(&mut app, Vec::new());
    assert_eq!(app.exec.runtime.output_clone_count(), clones_after_clear);
    assert!(app.exec.instances[0].cached_output.is_empty());
}

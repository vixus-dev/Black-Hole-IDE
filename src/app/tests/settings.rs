use super::*;

#[test]
fn settings_tabs_changelog_rail_and_save_buttons_behave_as_expected() {
    let store = temp_workspace_store("settings-069-store");
    let mut app = new_headless_app_with_store(store.clone());
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };

    let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
        let mut texts = Vec::new();
        for clipped in shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.text().to_owned());
            }
        }
        texts
    };

    // 1. Rail não exibe mais o marcador "06"
    let mut out_rail = ctx.run_ui(raw.clone(), |ui| {
        egui::Panel::left("test-rail").show(ui, |ui| app.rail(ui));
    });
    out_rail.textures_delta.clear();
    let rail_texts = collect_texts(&out_rail.shapes);
    assert!(
        !rail_texts.iter().any(|t| t.trim() == "06"),
        "marcador '06' deve ter sido removido da barra lateral: {rail_texts:?}"
    );
    assert!(app.has_unseen_changelog());

    // 2. Abre Configurações e renderiza todas as abas + banner de changelog
    app.open_settings();
    for tab in super::super::state::SettingsTab::ALL {
        app.ui.settings_tab = tab;
        let mut warm = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.settings_ui(&ctx);
        });
        warm.textures_delta.clear();
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.settings_ui(&ctx);
        });
        out.textures_delta.clear();
        let texts = collect_texts(&out.shapes);
        assert!(
            texts.iter().any(|t| t.contains("Nova versão")),
            "banner verde de nova versão deve aparecer na aba {tab:?}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Salvar") && texts.iter().any(|t| t == "Salvar e aplicar"),
            "botões Salvar e Salvar e aplicar devem estar visíveis na aba {tab:?}: {texts:?}"
        );
    }

    // 3. Abrir pop-up de Changelog marca versão atual como vista e renderiza histórico
    app.open_changelog_modal();
    assert!(!app.has_unseen_changelog());
    let mut warm_cl = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.changelog_modal_ui(&ctx);
    });
    warm_cl.textures_delta.clear();
    let mut out_cl = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.changelog_modal_ui(&ctx);
    });
    out_cl.textures_delta.clear();
    let cl_texts = collect_texts(&out_cl.shapes);
    assert!(cl_texts.iter().any(|t| t.contains("Changelog")));
    assert!(
        cl_texts
            .iter()
            .any(|t| t.contains(crate::changelog::APP_VERSION))
    );
    assert!(
        crate::changelog::CHANGELOG_RELEASES
            .iter()
            .any(|r| r.version == "0.6.11")
    );
    assert!(
        crate::changelog::CHANGELOG_RELEASES
            .iter()
            .any(|r| r.version == "0.6.10")
    );
    app.ui.changelog_open = false;

    // Após ver o changelog, o banner some da janela de Configurações e fica apenas o card de versão
    let mut after_cl = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    after_cl.textures_delta.clear();
    let after_texts = collect_texts(&after_cl.shapes);
    assert!(
        !after_texts
            .iter()
            .any(|t| t.contains("Nova versão") || t.contains("VERSÃO ATUAL")),
        "banner de changelog deve sumir após abrir o changelog: {after_texts:?}"
    );
    let expected_version_card = format!("Black Hole IDE v{}", crate::changelog::APP_VERSION);
    assert!(
        after_texts
            .iter()
            .any(|t| t.contains(&expected_version_card)),
        "card da versão deve permanecer na barra lateral: {after_texts:?}"
    );

    // 4. Alteração no draft + "Salvar" mantém janela aberta e persiste; "Cancelar" descarta
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        draft.auto_save_run = true;
        draft.font_size = 19.0;
        draft.preferences.shortcuts.set(
            crate::settings::ShortcutAction::Run,
            crate::settings::ShortcutBinding::new(false, false, false, egui::Key::F11),
        );
    }
    let draft_for_save = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_for_save, false);
    assert!(app.ui.settings_open, "'Salvar' deve manter a janela aberta");
    assert!(app.ui.auto_save_run);
    assert!((app.ui.font_size - 19.0).abs() < f32::EPSILON);

    // Edição descartada por cancelamento não altera estado salvo
    app.ui.settings_draft.as_mut().unwrap().font_size = 13.0;
    app.close_settings();
    assert!(!app.ui.settings_open);
    assert!((app.ui.font_size - 19.0).abs() < f32::EPSILON);

    // 5. "Salvar e aplicar" salva e fecha a janela; reabrir restaura preferences.dat
    app.open_settings();
    app.ui.settings_draft.as_mut().unwrap().font_size = 17.5;
    let draft_for_apply = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_for_apply, true);
    assert!(
        !app.ui.settings_open,
        "'Salvar e aplicar' deve fechar a janela"
    );

    let mut reopened = new_headless_app_with_store(store);
    assert!(!reopened.has_unseen_changelog());
    assert_eq!(
        reopened
            .ui
            .preferences
            .shortcuts
            .get(crate::settings::ShortcutAction::Run)
            .format_label(),
        "F11"
    );
    assert!((reopened.ui.font_size - 17.5).abs() < f32::EPSILON);

    // 6. Atalho customizado (ex: ToggleExplorer alterado para F9) funciona na IDE
    reopened.ui.preferences.shortcuts.set(
        crate::settings::ShortcutAction::ToggleExplorer,
        crate::settings::ShortcutBinding::new(false, false, false, egui::Key::F9),
    );
    let was_explorer_open = reopened.ui.explorer_open;
    let f9_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![egui::Event::Key {
            key: egui::Key::F9,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut out_key = ctx.run_ui(f9_input, |ui| {
        let ctx = ui.ctx().clone();
        reopened.shortcuts(&ctx);
    });
    out_key.textures_delta.clear();
    assert_eq!(reopened.ui.explorer_open, !was_explorer_open);
}

#[test]
fn settings_window_maximize_sidebar_collapse_and_banner_dismiss_x() {
    let store = temp_workspace_store("settings-0610-controls");
    let mut app = new_headless_app_with_store(store.clone());
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };

    let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
        let mut texts = Vec::new();
        for clipped in shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.text().to_owned());
            }
        }
        texts
    };

    // 1. Aviso aparece na nova versão e desaparece ao dispensar pelo "X" sem sujar o rascunho
    app.open_settings();
    assert!(app.has_unseen_changelog());
    let mut warm = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    warm.textures_delta.clear();
    let mut first = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    first.textures_delta.clear();
    assert!(
        collect_texts(&first.shapes)
            .iter()
            .any(|t| t.contains("Nova versão"))
    );
    let initial_size = ctx
        .memory(|m| m.area_rect(egui::Id::unique("settings-window")))
        .expect("settings-window inicial deve registrar area_rect")
        .size();
    for frame_idx in 0..15 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.settings_ui(&ctx);
        });
        out.textures_delta.clear();
        let rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("settings-window")))
            .unwrap();
        assert!(
            (rect.size() - initial_size).length() < 0.01,
            "janela expandiu com banner visível no quadro {frame_idx}: inicial={initial_size:?}, atual={:?}",
            rect.size()
        );
    }

    app.dismiss_changelog_banner();
    assert!(!app.has_unseen_changelog());
    let mut after_dismiss = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    after_dismiss.textures_delta.clear();
    let dismissed_texts = collect_texts(&after_dismiss.shapes);
    assert!(
        !dismissed_texts
            .iter()
            .any(|t| t.contains("Nova versão") || t.contains("Ver changelog")),
        "aviso dispensado pelo X deve sumir da janela: {dismissed_texts:?}"
    );
    assert!(
        !dismissed_texts
            .iter()
            .any(|t| t.contains("Alterações não salvas")),
        "dispensar o aviso não deve marcar alterações não salvas"
    );

    // Persistência: reabrir a IDE mantém o aviso oculto para a mesma versão
    let reopened = new_headless_app_with_store(store);
    assert!(!reopened.has_unseen_changelog());

    // 2. Retrair e expandir categorias
    app.ui.settings_sidebar_collapsed = true;
    let mut collapsed_out = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    collapsed_out.textures_delta.clear();
    let collapsed_texts = collect_texts(&collapsed_out.shapes);
    assert!(
        !collapsed_texts.iter().any(|t| t == "Categorias"),
        "com categorias retraídas, título 'Categorias' deve ocultar-se: {collapsed_texts:?}"
    );
    assert!(
        collapsed_texts
            .iter()
            .any(|t| t == crate::changelog::APP_VERSION)
    );

    app.ui.settings_sidebar_collapsed = false;
    let mut expanded_out = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    expanded_out.textures_delta.clear();
    let expanded_texts = collect_texts(&expanded_out.shapes);
    assert!(expanded_texts.iter().any(|t| t == "Categorias"));
    assert!(expanded_texts.iter().any(|t| t == "Atalhos"));

    // 3. Maximizar e restaurar a janela de Configurações
    app.ui.settings_maximized = true;
    let mut max_out = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    max_out.textures_delta.clear();
    let max_rect = ctx
        .memory(|m| m.area_rect(egui::Id::unique("settings-window-max")))
        .expect("janela maximizada deve registrar area_rect");
    assert!(
        (max_rect.width() - 1280.0).abs() < 1.0 && (max_rect.height() - 800.0).abs() < 1.0,
        "janela maximizada deve preencher toda a tela (1280x800): {max_rect:?}"
    );

    app.ui.settings_maximized = false;
    let mut norm_out = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    norm_out.textures_delta.clear();
    let norm_rect = ctx
        .memory(|m| m.area_rect(egui::Id::unique("settings-window")))
        .expect("janela normal deve registrar area_rect");
    assert!(norm_rect.width() < 900.0 && norm_rect.height() < 600.0);

    // 4. Regressão do bug recorrente: janela redimensionável não pode expandir ao longo de múltiplos quadros
    let settings_win_id = egui::Id::unique("settings-window");
    for tab in super::super::state::SettingsTab::ALL {
        app.ui.settings_tab = tab;
        for collapsed in [false, true] {
            app.ui.settings_sidebar_collapsed = collapsed;
            let mut prev_size = None;
            for frame_idx in 0..25 {
                let mut out = ctx.run_ui(raw.clone(), |ui| {
                    let ctx = ui.ctx().clone();
                    app.settings_ui(&ctx);
                });
                out.textures_delta.clear();
                let rect = ctx
                    .memory(|m| m.area_rect(settings_win_id))
                    .expect("settings-window deve manter area_rect");
                assert!(
                    rect.width() < 800.0 && rect.height() < 560.0,
                    "janela expandiu indevidamente na aba {tab:?} (collapsed={collapsed}, frame={frame_idx}): {rect:?}"
                );
                if frame_idx >= 2 {
                    if let Some(expected) = prev_size {
                        assert!(
                            (rect.size() - expected).length() < 0.01,
                            "tamanho deve ficar estático entre quadros na aba {tab:?} (collapsed={collapsed}, frame={frame_idx}): esperado={expected:?}, atual={:?}",
                            rect.size()
                        );
                    } else {
                        prev_size = Some(rect.size());
                    }
                }
            }
        }
    }
}

#[test]
fn settings_multikey_shortcuts_ctrl_enter_and_visibility_filters_work() {
    let store = temp_workspace_store("settings-0611-shortcuts-filters");
    let proj_dir = store.root().join("proj-filters");
    fs::create_dir_all(proj_dir.join(".black-hole/build")).unwrap();
    fs::write(proj_dir.join(".black-hole/build/Cached.class"), b"bytecode").unwrap();
    fs::write(proj_dir.join("Main.java"), "public class Main {}").unwrap();
    fs::write(proj_dir.join("Main.class"), b"bytecode").unwrap();

    let mut app = new_headless_app_with_store(store);
    app.add_project_path(&proj_dir);
    app.wait_for_tree_scan();
    assert!(
        !app.explorer.projects[0]
            .children
            .iter()
            .any(|c| c.name == ".black-hole" || c.name == "Main.class"),
        "por padrão .black-hole e .class ficam ocultos no Explorador"
    );

    // 1. Alterar opções hide_class_files e hide_black_hole_dir atualiza Explorador imediatamente
    app.open_settings();
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        draft.preferences.hide_class_files = false;
        draft.preferences.hide_black_hole_dir = false;
    }
    let draft_show = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_show, false);
    app.wait_for_tree_scan();
    let visible_names: Vec<&str> = app.explorer.projects[0]
        .children
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert!(visible_names.contains(&".black-hole"));
    assert!(visible_names.contains(&"Main.class"));

    // 2. Gravação de atalho multi-tecla: Ctrl (ControlLeft) + Enter -> Ctrl+Enter
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    app.ui.settings_tab = super::super::state::SettingsTab::Shortcuts;
    app.ui.recording_shortcut = Some(crate::settings::ShortcutAction::Run);
    app.ui.shortcut_recorder = super::super::state::ShortcutRecorder::default();

    // Frame 1: usuário pressiona ControlLeft primeiro (como egui-winit 0.37 emite)
    let ctrl_down = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![
            egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
            egui::Event::Key {
                key: egui::Key::ControlLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            },
        ],
        ..Default::default()
    };
    let mut out1 = ctx.run_ui(ctrl_down, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out1.textures_delta.clear();
    assert_eq!(
        app.ui.recording_shortcut,
        Some(crate::settings::ShortcutAction::Run),
        "pressionar Ctrl sozinho não deve encerrar a gravação do atalho"
    );

    // Frame 2: usuário pressiona Enter mantendo Ctrl
    let enter_down = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        }],
        ..Default::default()
    };
    let mut out2 = ctx.run_ui(enter_down, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out2.textures_delta.clear();

    // Frame 3: usuário solta Enter -> grava Ctrl+Enter
    let enter_up = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        }],
        ..Default::default()
    };
    let mut out3 = ctx.run_ui(enter_up, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out3.textures_delta.clear();
    assert_eq!(app.ui.recording_shortcut, None);
    assert_eq!(
        app.ui
            .settings_draft
            .as_ref()
            .unwrap()
            .preferences
            .shortcuts
            .get(crate::settings::ShortcutAction::Run)
            .format_label(),
        "Ctrl+Enter"
    );

    // 3. Acorde com múltiplas teclas não-modificadoras (Ctrl+K+S)
    app.ui.recording_shortcut = Some(crate::settings::ShortcutAction::Save);
    app.ui.shortcut_recorder = super::super::state::ShortcutRecorder::default();
    let chord_down = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![
            egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
            egui::Event::Key {
                key: egui::Key::K,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            },
            egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            },
        ],
        ..Default::default()
    };
    let mut out4 = ctx.run_ui(chord_down, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out4.textures_delta.clear();
    let chord_up = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    let mut out5 = ctx.run_ui(chord_up, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out5.textures_delta.clear();
    assert_eq!(
        app.ui
            .settings_draft
            .as_ref()
            .unwrap()
            .preferences
            .shortcuts
            .get(crate::settings::ShortcutAction::Save)
            .format_label(),
        "Ctrl+K+S"
    );
}

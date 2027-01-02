use super::super::code_assist::model::ProposalKind;
use super::super::code_editor::cursor::{CursorSelection, EditorViewKey};
use super::super::lsp_bridge::ToolInstallFeedback;
use super::super::settings_ui::SettingsTab;
use super::*;
use crate::lsp::{
    CompletionItem, CompletionList, JdtlsLaunchSpec, LspServerStatus, LspSpawner, SpawnedLspProcess,
};
use crate::runtime::JdkInfo;
use crate::settings::{
    AssistConfirmKey, AssistInsertMode, AssistMethodArgMode, AssistSortOrder, IdePreferences,
};
use crate::tools::{JdtlsInstallSource, JdtlsInstallation, ToolInstallStage};
use eframe::egui::{self, Event, Key, Modifiers, Pos2};

struct UnusedSpawner;

impl LspSpawner for UnusedSpawner {
    fn spawn(&self, _spec: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
        Err("unused in UI test".to_owned())
    }
}

fn fake_jdk(home: &str, version: &str, major: u16, vendor: &str) -> JdkInfo {
    let base = PathBuf::from(home);
    JdkInfo {
        java_bin: base.join("bin").join("java"),
        javac_bin: base.join("bin").join("javac"),
        home: base,
        version: version.to_owned(),
        major_version: major,
        vendor: Some(vendor.to_owned()),
    }
}

fn fake_jdtls_install(home: &str, update_available: bool) -> JdtlsInstallation {
    let base = PathBuf::from(home);
    JdtlsInstallation {
        launcher_jar: base.join("plugins/org.eclipse.equinox.launcher.jar"),
        config_dir: base.join("config_win"),
        config_ini: base.join("config_win/config.ini"),
        home: base,
        source: JdtlsInstallSource::Managed,
        manifest: None,
        update_available,
    }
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

fn run_ide_frame(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    screen: egui::Rect,
    time: f64,
    modifiers: Modifiers,
    mut events: Vec<Event>,
) -> egui::FullOutput {
    events.insert(0, Event::ModifiersChanged(modifiers));
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            focused: true,
            time: Some(time),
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

fn focus_editor_at(app: &mut BlackHoleApp, ctx: &egui::Context, screen: egui::Rect, time: f64) {
    run_ide_frame(app, ctx, screen, time, Modifiers::NONE, vec![]);
    let pos = Pos2::new(220.0, 90.0);
    for (dt, pressed) in [(0.02, true), (0.04, false)] {
        run_ide_frame(
            app,
            ctx,
            screen,
            time + dt,
            Modifiers::NONE,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    run_ide_frame(app, ctx, screen, time + 0.06, Modifiers::NONE, vec![]);
}

fn setup_java_app(label: &str, code: &str) -> (BlackHoleApp, u64, EditorViewKey) {
    let dir = temp_project_dir(label);
    let file_path = dir.join("Demo.java");
    fs::write(&file_path, code).unwrap();
    let mut app = new_headless_app_with_store(temp_workspace_store(&format!("{label}-store")));
    assert!(app.open_path(file_path));
    let doc_id = app.editor.active;
    let key = EditorViewKey::new(app.editor.layout.focused_editor, doc_id);
    (app, doc_id, key)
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
fn assistant_settings_draft_persists_jdtls_paths_and_restores_on_cancel() {
    let store = temp_workspace_store("settings-assistant-paths");
    let mut app = new_headless_app_with_store(store.clone());

    app.open_settings();
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        assert_eq!(draft.jdtls_manual_path_input, "");
        assert_eq!(draft.jdtls_server_jdk_input, "");
        draft.jdtls_manual_path_input = r"  C:\Tools\jdtls  ".to_owned();
        draft.jdtls_server_jdk_input = r"  C:\Java\jdk-21  ".to_owned();
    }

    let draft_to_save = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_to_save, true);

    assert_eq!(
        app.ui.preferences.jdtls_manual_path.as_deref(),
        Some(std::path::Path::new(r"C:\Tools\jdtls"))
    );
    assert_eq!(
        app.ui.preferences.jdtls_server_jdk_home.as_deref(),
        Some(std::path::Path::new(r"C:\Java\jdk-21"))
    );
    assert_eq!(
        app.lsp.manual_jdtls_path(),
        Some(std::path::Path::new(r"C:\Tools\jdtls"))
    );
    assert_eq!(
        app.lsp.manual_jdk_home(),
        Some(std::path::Path::new(r"C:\Java\jdk-21"))
    );

    // Testa simulação temporária em LspBridge e restauração ao cancelar Configurações.
    app.open_settings();
    app.lsp.apply_tool_preferences(
        Some(PathBuf::from(r"C:\Temp\other-jdtls")),
        Some(PathBuf::from(r"C:\Temp\other-jdk")),
    );
    app.close_settings();
    assert_eq!(
        app.lsp.manual_jdtls_path(),
        Some(std::path::Path::new(r"C:\Tools\jdtls"))
    );
    assert_eq!(
        app.lsp.manual_jdk_home(),
        Some(std::path::Path::new(r"C:\Java\jdk-21"))
    );

    // Reabrir a IDE restaura do preferences.dat e sincroniza com LspBridge.
    let reopened = new_headless_app_with_store(store);
    assert_eq!(
        reopened.lsp.manual_jdtls_path(),
        Some(std::path::Path::new(r"C:\Tools\jdtls"))
    );
    assert_eq!(
        reopened.lsp.manual_jdk_home(),
        Some(std::path::Path::new(r"C:\Java\jdk-21"))
    );
}

#[test]
fn assistant_tab_renders_all_sections_and_states_at_1280x800_and_960x640() {
    let store = temp_workspace_store("settings-assistant-render");
    let mut app = new_headless_app_with_store(store);

    let jdk17 = fake_jdk(r"C:\Java\jdk-17", "17.0.10", 17, "Oracle");
    let jdk21 = fake_jdk(r"C:\Java\jdk-21", "21.0.5", 21, "Eclipse Adoptium");
    let jdk25 = fake_jdk(r"C:\Java\jdk-25", "25.0.1", 25, "Microsoft");
    app.lsp.install_test_spawner(
        Arc::new(UnusedSpawner),
        fake_jdtls_install(r"C:\Tools\jdtls", true),
        jdk21.clone(),
        vec![jdk17, jdk21, jdk25],
        None,
    );
    app.lsp.set_test_hud_state(
        Some(LspServerStatus::Ready),
        Some(ToolInstallFeedback::Idle),
        Some(None),
    );

    app.open_settings();
    app.ui.settings_tab = SettingsTab::Assistant;

    for (screen, hover_pos) in [
        (egui::vec2(1280.0, 800.0), Pos2::new(680.0, 420.0)),
        (egui::vec2(960.0, 640.0), Pos2::new(540.0, 340.0)),
    ] {
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let texts = scroll_at_and_render(&ctx, screen, hover_pos, 10, |ctx| {
            app.settings_ui(ctx);
        });
        let joined = texts.join("\n");

        for expected in [
            "Eclipse JDT LS",
            "Status do servidor: Pronto",
            "Atualização disponível",
            "Instalar / Verificar",
            "Reiniciar servidor",
            "JDK 21+ para o servidor",
            "Detecção automática (JDK 21+)",
            "Eclipse Adoptium (JDK 21.0.5)",
            "Microsoft (JDK 25.0.1)",
            "Caminho manual do Eclipse JDT LS",
            "Ativação",
            "Ativar auto-ativação",
            "Intervalo de auto-ativação (ms):",
            "Teclas de ativação:",
            "Tecla de confirmação:",
            "Tab ou Enter",
            "Expandir template prefix diretamente com Tab",
            "Inserção",
            "Inserir",
            "Sobrescrever",
            "Segure Ctrl enquanto o popup está aberto",
            "Adicionar import automaticamente em vez de nome qualificado",
            "Preencher argumentos de método",
            "Nomes dos parâmetros",
            "Melhores argumentos sugeridos",
            "Ordenação e Filtros",
            "Ordenar propostas:",
            "Por relevância",
            "Alfabética",
            "Mostrar correspondências camelCase",
            "Mostrar correspondências subword",
            "Ocultar propostas não visíveis no contexto",
            "Ocultar referências depreciadas (@Deprecated)",
        ] {
            assert!(
                joined.contains(expected),
                "esperado texto '{expected}' na aba Assistente em {screen:?}; coletado:\n{joined}"
            );
        }
        assert!(
            !joined.contains("Oracle (JDK 17.0.10)"),
            "JDK < 21 não deve aparecer no seletor de JDK do servidor JDT LS"
        );
    }

    // Estados de instalação em curso (com botão Cancelar) e falha (com Tentar novamente) + aviso JDK 21+ ausente.
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    app.lsp.set_test_hud_state(
        Some(LspServerStatus::Installing {
            message: Some("Baixando JDT LS...".to_owned()),
            fraction: Some(0.45),
        }),
        Some(ToolInstallFeedback::InProgress {
            stage: ToolInstallStage::Downloading {
                downloaded_bytes: 45,
                total_bytes: Some(100),
                fraction: Some(0.45),
            },
            progress: Some(0.45),
            message: "Baixando JDT LS...".to_owned(),
        }),
        None,
    );
    let render_once = |ctx: &egui::Context, app: &mut BlackHoleApp| -> String {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let mut warm = ctx.run_ui(raw.clone(), |ui| app.settings_ui(ui.ctx()));
        warm.textures_delta.clear();
        let mut out = ctx.run_ui(raw, |ui| app.settings_ui(ui.ctx()));
        out.textures_delta.clear();
        collect_all_texts(&out.shapes).join("\n")
    };

    let prog_texts = render_once(&ctx, &mut app);
    assert!(
        prog_texts.contains("Status do servidor: Instalando (45%)"),
        "texto inesperado no estado Instalando:\n{prog_texts}"
    );
    assert!(prog_texts.contains("Baixando JDT LS..."));
    assert!(prog_texts.contains("Cancelar"));

    app.lsp.set_test_hud_state(
        Some(LspServerStatus::Unavailable {
            reason: "Nenhum JDK 21+ encontrado.".to_owned(),
        }),
        Some(ToolInstallFeedback::Failed {
            reason: "Falha de rede simulada".to_owned(),
        }),
        Some(Some("Nenhum JDK 21+ encontrado.".to_owned())),
    );
    let fail_texts = render_once(&ctx, &mut app);
    assert!(
        fail_texts.contains("Status do servidor: Indisponível"),
        "texto inesperado no estado Indisponível:\n{fail_texts}"
    );
    assert!(fail_texts.contains("Falha na instalação: Falha de rede simulada"));
    assert!(fail_texts.contains("Tentar novamente"));
}

#[test]
fn assistant_preferences_edit_and_persist_across_reopen() {
    let store = temp_workspace_store("settings-assistant-persist");
    let mut app = new_headless_app_with_store(store.clone());

    app.open_settings();
    app.ui.settings_tab = SettingsTab::Assistant;
    let live = super::super::state::SettingsDraft::from_app(&app);
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        assert!(!draft.has_unsaved_changes(&live));
        draft.jdtls_manual_path_input = r"C:\Custom\jdtls".to_owned();
        draft.jdtls_server_jdk_input = r"C:\Custom\jdk-21".to_owned();
        draft.preferences.assist_auto_activate = false;
        draft.preferences.assist_auto_activate_delay_ms = 350;
        draft.preferences.assist_trigger_chars = "._:".to_owned();
        draft.preferences.assist_confirm_key = AssistConfirmKey::Enter;
        draft.preferences.expand_prefix_with_tab = false;
        draft.preferences.assist_insert_mode = AssistInsertMode::Overwrite;
        draft.preferences.assist_auto_import = false;
        draft.preferences.assist_fill_method_args = false;
        draft.preferences.assist_method_arg_mode = AssistMethodArgMode::BestGuess;
        draft.preferences.assist_sort_order = AssistSortOrder::Alphabetical;
        draft.preferences.assist_match_camel_case = false;
        draft.preferences.assist_match_subword = false;
        draft.preferences.assist_hide_not_visible = false;
        draft.preferences.assist_hide_deprecated = true;
        assert!(draft.has_unsaved_changes(&live));
    }

    let draft_to_apply = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_to_apply, true);
    assert!(!app.ui.settings_open);

    let reopened = new_headless_app_with_store(store);
    let prefs: &IdePreferences = &reopened.ui.preferences;
    assert_eq!(
        prefs.jdtls_manual_path.as_deref(),
        Some(std::path::Path::new(r"C:\Custom\jdtls"))
    );
    assert_eq!(
        prefs.jdtls_server_jdk_home.as_deref(),
        Some(std::path::Path::new(r"C:\Custom\jdk-21"))
    );
    assert!(!prefs.assist_auto_activate);
    assert_eq!(prefs.assist_auto_activate_delay_ms, 350);
    assert_eq!(prefs.assist_trigger_chars, "._:");
    assert_eq!(prefs.assist_confirm_key, AssistConfirmKey::Enter);
    assert!(!prefs.expand_prefix_with_tab);
    assert_eq!(prefs.assist_insert_mode, AssistInsertMode::Overwrite);
    assert!(!prefs.assist_auto_import);
    assert!(!prefs.assist_fill_method_args);
    assert_eq!(prefs.assist_method_arg_mode, AssistMethodArgMode::BestGuess);
    assert_eq!(prefs.assist_sort_order, AssistSortOrder::Alphabetical);
    assert!(!prefs.assist_match_camel_case);
    assert!(!prefs.assist_match_subword);
    assert!(!prefs.assist_hide_not_visible);
    assert!(prefs.assist_hide_deprecated);
}

#[test]
fn ca_is_03_assistant_settings_apply_immediately_without_ide_restart() {
    let code = "public class Demo {\n    void run() {\n        \n    }\n}\n";
    let (mut app, doc_id, key) = setup_java_app("ca-is-03-live-apply", code);
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));

    focus_editor_at(&mut app, &ctx, screen, 1.0);
    let cursor_offset = code.find("        \n").unwrap() + 8;
    place_cursor(&mut app, key, doc_id, cursor_offset);

    // Antes de alterar: '@' não dispara o Code Assistant.
    run_ide_frame(
        &mut app,
        &ctx,
        screen,
        1.1,
        Modifiers::NONE,
        vec![Event::Text("@".to_owned())],
    );
    assert!(!app.code_assist.has_open_popup(key));
    assert!(app.code_assist.pending_auto.is_none());

    // Altera trigger_chars, hide_deprecated, sort_order e expand_prefix_with_tab via SettingsDraft e aplica sem reiniciar.
    app.open_settings();
    app.ui.settings_tab = SettingsTab::Assistant;
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        draft.preferences.assist_trigger_chars = ".@".to_owned();
        draft.preferences.assist_auto_activate_delay_ms = 0;
        draft.preferences.assist_hide_deprecated = true;
        draft.preferences.assist_sort_order = AssistSortOrder::Alphabetical;
        draft.preferences.expand_prefix_with_tab = false;
    }
    let draft = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft, true);

    // 1. assist_trigger_chars aplicado imediatamente: digitar '@' abre o popup na mesma sessão.
    run_ide_frame(
        &mut app,
        &ctx,
        screen,
        1.2,
        Modifiers::NONE,
        vec![Event::Text("@".to_owned())],
    );
    assert!(
        app.code_assist.has_open_popup(key),
        "novo caractere de ativação '@' deve abrir o popup imediatamente após apply_settings_draft"
    );

    // 2. assist_hide_deprecated e assist_sort_order aplicados imediatamente ao filtrar/ordenar propostas LSP.
    let req_id = 42;
    app.code_assist.popup.as_mut().unwrap().lsp_request_id = Some(req_id);
    let mut item_beta = CompletionItem {
        label: "betaValue".to_owned(),
        kind: Some(6),
        ..Default::default()
    };
    item_beta.sort_text = Some("01".to_owned());
    let mut item_alpha = CompletionItem {
        label: "alphaValue".to_owned(),
        kind: Some(6),
        ..Default::default()
    };
    item_alpha.sort_text = Some("02".to_owned());
    let item_deprecated = CompletionItem {
        label: "legacyRemoved".to_owned(),
        kind: Some(6),
        deprecated: Some(true),
        ..Default::default()
    };
    app.code_assist.on_lsp_completion_result(
        req_id,
        "file:///Demo.java".to_owned(),
        Ok(CompletionList {
            is_incomplete: false,
            items: vec![item_beta, item_deprecated, item_alpha],
        }),
    );
    app.code_assist
        .sync_popup_after_lsp_events(&app.lsp, &app.ui.preferences);

    let filtered_labels: Vec<&str> = app
        .code_assist
        .popup
        .as_ref()
        .unwrap()
        .filtered
        .iter()
        .filter(|p| p.kind != ProposalKind::PrefixTemplate)
        .map(|p| p.label.as_str())
        .collect();
    assert_eq!(filtered_labels, vec!["alphaValue", "betaValue"]);
    app.code_assist.close(&app.lsp);

    // 3. expand_prefix_with_tab = false aplicado imediatamente: 'sysout' + Tab apenas indenta.
    run_ide_frame(
        &mut app,
        &ctx,
        screen,
        1.3,
        Modifiers::NONE,
        vec![Event::Text("\n        sysout".to_owned())],
    );
    run_ide_frame(
        &mut app,
        &ctx,
        screen,
        1.4,
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    let after_disabled_tab = doc_text(&app, doc_id);
    assert!(
        !after_disabled_tab.contains("System.out.println"),
        "com expand_prefix_with_tab=false, Tab não deve expandir 'sysout':\n{after_disabled_tab}"
    );

    // Reativa expand_prefix_with_tab = true via apply_settings_draft e valida expansão imediata com Tab.
    app.open_settings();
    app.ui
        .settings_draft
        .as_mut()
        .unwrap()
        .preferences
        .expand_prefix_with_tab = true;
    let reenabled_draft = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(reenabled_draft, true);

    run_ide_frame(
        &mut app,
        &ctx,
        screen,
        1.5,
        Modifiers::NONE,
        vec![Event::Text("\n        sysout".to_owned())],
    );
    run_ide_frame(
        &mut app,
        &ctx,
        screen,
        1.6,
        Modifiers::NONE,
        vec![key_ev(Key::Tab, Modifiers::NONE)],
    );
    let after_enabled_tab = doc_text(&app, doc_id);
    assert!(
        after_enabled_tab.contains("System.out.println();"),
        "ao reativar expand_prefix_with_tab=true, Tab deve expandir 'sysout' imediatamente:\n{after_enabled_tab}"
    );
}

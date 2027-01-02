use super::*;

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

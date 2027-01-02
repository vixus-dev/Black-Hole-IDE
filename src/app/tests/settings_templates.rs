use super::*;
use crate::templates::{CodeTemplate, PostfixContext, TemplateMode};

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

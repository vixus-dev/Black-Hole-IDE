use super::*;

#[test]
fn builtin_catalog_contains_all_required_prefix_and_postfix_templates() {
    let catalog = TemplateCatalog::from_defaults();
    let entries = catalog.list_entries();

    let expected_prefix = [
        "main", "psvm", "sysout", "sout", "syserr", "soutv", "fori", "forr", "foreach", "iter",
        "formap", "while", "if", "ifelse", "ifn", "inn", "try", "tryres", "switch", "psf", "psfs",
    ];
    for shortcut in expected_prefix {
        assert!(
            entries.iter().any(|e| {
                e.template.mode == TemplateMode::Prefix
                    && e.template.shortcut == shortcut
                    && e.template.enabled
                    && e.origin == TemplateOrigin::Builtin
            }),
            "faltando template prefix embutido '{shortcut}'"
        );
    }

    let expected_postfix = [
        "for", "fori", "forr", "sout", "syserr", "if", "ifn", "inn", "var", "return", "try",
        "cast", "par",
    ];
    for shortcut in expected_postfix {
        assert!(
            entries.iter().any(|e| {
                e.template.mode == TemplateMode::Postfix
                    && e.template.shortcut == shortcut
                    && e.template.enabled
                    && e.origin == TemplateOrigin::Builtin
            }),
            "faltando template postfix embutido '.{shortcut}'"
        );
    }

    for entry in &entries {
        validate_code_template(&entry.template).expect("builtin template must validate");
    }
}

#[test]
fn global_store_saves_loads_overrides_custom_templates_and_restores_defaults() {
    let dir = TempStoreDir::new("roundtrip");
    let store = TemplateStore::new(&dir.path);

    // Sem arquivo em disco, carrega catálogo padrão intacto.
    let mut catalog = store.load_catalog().expect("load default catalog");
    assert!(!store.catalog_file_path().exists());

    // Desabilita um embutido e altera outro.
    catalog
        .set_enabled("builtin-prefix-psvm", false)
        .expect("disable psvm");
    let mut edited_sout = find_builtin_template("builtin-prefix-sout").unwrap();
    edited_sout.body = "System.out.println(\"DEBUG: \" + ${cursor});".to_owned();
    catalog.upsert_template(edited_sout).expect("override sout");

    // Cria um template personalizado e duplica um embutido.
    let custom = catalog
        .upsert_template(CodeTemplate::new_custom(
            "",
            "logi",
            "Log informativo",
            TemplateMode::Prefix,
            PostfixContext::Any,
            "logger.info(\"${msg}\");${cursor}",
        ))
        .expect("create custom template");
    assert!(custom.id.starts_with("custom-prefix-logi"));

    let duplicated = catalog
        .duplicate_template("builtin-postfix-sout", Some("logp"))
        .expect("duplicate postfix sout");
    assert_eq!(duplicated.mode, TemplateMode::Postfix);
    assert_eq!(duplicated.display_shortcut(), ".logp");

    store.save_catalog(&catalog).expect("save catalog");
    assert!(store.catalog_file_path().is_file());

    // Recarrega do disco e verifica persistência.
    let mut reloaded = store.load_catalog().expect("reload catalog");
    let psvm_entry = reloaded.find_by_id("builtin-prefix-psvm").unwrap();
    assert!(!psvm_entry.template.enabled);
    assert_eq!(psvm_entry.origin, TemplateOrigin::BuiltinOverridden);

    let sout_entry = reloaded.find_by_id("builtin-prefix-sout").unwrap();
    assert!(sout_entry.template.body.contains("DEBUG: "));
    assert_eq!(sout_entry.origin, TemplateOrigin::BuiltinOverridden);

    assert!(
        reloaded
            .matching_prefix("psvm")
            .into_iter()
            .all(|t| t.id != "builtin-prefix-psvm")
    );
    assert!(
        reloaded
            .matching_prefix("logi")
            .iter()
            .any(|t| t.id == custom.id)
    );

    // Embutido não pode ser excluído; personalizado pode.
    assert!(reloaded.delete_custom("builtin-prefix-sout").is_err());
    reloaded
        .delete_custom(&duplicated.id)
        .expect("delete duplicated custom");

    // Restauração individual devolve apenas `sout` ao padrão.
    reloaded
        .restore_builtin("builtin-prefix-sout")
        .expect("restore sout");
    let restored_sout = reloaded.find_by_id("builtin-prefix-sout").unwrap();
    assert_eq!(restored_sout.origin, TemplateOrigin::Builtin);
    assert_eq!(
        restored_sout.template.body,
        find_builtin_template("builtin-prefix-sout").unwrap().body
    );
    assert!(
        !reloaded
            .find_by_id("builtin-prefix-psvm")
            .unwrap()
            .template
            .enabled
    );

    // Restauração total dos embutidos mantém personalizados; restauração completa remove tudo.
    reloaded.restore_all_builtins();
    assert!(
        reloaded
            .find_by_id("builtin-prefix-psvm")
            .unwrap()
            .template
            .enabled
    );
    assert!(reloaded.find_by_id(&custom.id).is_some());

    let cleared = store
        .restore_defaults_and_save(true)
        .expect("reset all to defaults");
    assert!(cleared.find_by_id(&custom.id).is_none());
    assert!(cleared.persisted_state().builtin_overrides.is_empty());
    assert!(cleared.persisted_state().custom_templates.is_empty());
}

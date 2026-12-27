use super::*;
use std::fs;
use std::path::PathBuf;

fn sample_faculdade_preset() -> ProjectPreset {
    let mut preset = ProjectPreset::draft(
        "Faculdade",
        ProjectKind::Maven,
        ProjectCreationMode::Advanced,
        JavaVersionSpec::JAVA_21,
    );
    preset.jdk_home = Some(PathBuf::from(r"C:\Program Files\Java\jdk-21.0.10"));
    preset.create_main = true;
    preset.description = Some("Projetos da disciplina de POO\nTurma A".to_owned());
    preset.use_group = true;
    preset.group_id = Some("faculdade.school".to_owned());
    preset.artifact_version = Some("1.0-SNAPSHOT".to_owned());
    preset.selected_modules = vec![
        "lombok".to_owned(),
        "junit5".to_owned(),
        "postgresql-jdbc".to_owned(),
    ];
    preset.manual_dependencies = vec![
        MavenCoordinate {
            group_id: "com.acme".to_owned(),
            artifact_id: "academic-utils".to_owned(),
            version: Some("1.2.3".to_owned()),
            scope: MavenScope::Runtime,
            optional: true,
            description: Some("Utilitários acadêmicos da turma".to_owned()),
        },
        MavenCoordinate::new(
            "org.example",
            "sem-desc",
            Some("0.1.0".to_owned()),
            MavenScope::Compile,
        ),
    ];
    preset.classpath = vec![
        ClasspathEntry::new(ClasspathEntryKind::CopyToLib, r"C:\libs\sqlite-driver.jar"),
        ClasspathEntry::new(ClasspathEntryKind::Reference, r"D:\shared\math.jar"),
        ClasspathEntry::new(ClasspathEntryKind::WorkspaceLib, "libs/common.jar"),
    ];
    preset.create_gitignore = true;
    preset.create_readme = true;
    preset.run_git_init = true;
    preset.generate_maven_wrapper = true;
    preset.default_base_dir = Some(PathBuf::from(r"C:\Users\Aluno\Projetos\Faculdade"));
    preset.default_cluster_id = Some("faculdade".to_owned());
    preset.default_cluster_name = Some("Faculdade".to_owned());
    preset
}

#[test]
fn preset_store_crud_persists_all_fields_round_trip() {
    let root = temp_project_dir("presets-crud");
    let store = ProjectPresetStore::new(&root);
    assert_eq!(store.root(), root.as_path());

    let default_store = ProjectPresetStore::default_global();
    assert!(default_store.presets_dir().ends_with("presets"));

    let created = store.create_preset(sample_faculdade_preset()).unwrap();
    assert_eq!(created.id, "faculdade");
    assert_eq!(created.name, "Faculdade");
    assert!(!created.is_builtin);
    assert!(store.preset_file_path(&created.id).is_file());

    let loaded = store.load_preset(&created.id).unwrap();
    assert_eq!(loaded, created);

    let listed = store.list_presets().unwrap();
    assert_eq!(listed.len(), 4);
    assert!(listed.iter().any(|p| p.id == "faculdade"));

    // Atualiza campos e confirma persistência atômica no disco.
    let mut updated = loaded;
    updated.java_version = JavaVersionSpec::JAVA_17;
    updated.artifact_version = Some("2.0.0".to_owned());
    updated.run_git_init = false;
    updated.selected_modules.push("dotenv-java".to_owned());
    let saved = store.update_preset(updated.clone()).unwrap();
    assert_eq!(saved, updated);
    assert_eq!(store.load_preset("faculdade").unwrap(), updated);

    // Criação com ID explícito duplicado (case-insensitive) deve ser rejeitada.
    let mut duplicate_id = ProjectPreset::new(
        "Faculdade",
        "Outro Nome",
        ProjectKind::Java,
        ProjectCreationMode::Simple,
        JavaVersionSpec::JAVA_21,
    );
    assert!(store.create_preset(duplicate_id.clone()).is_err());

    // Mesmo nome sem ID explícito gera slug único automático.
    duplicate_id.id.clear();
    let second = store.create_preset(duplicate_id).unwrap();
    assert_eq!(second.id, "outro-nome");

    // Duplicar preset de usuário gera novo arquivo independente.
    let cloned = store.duplicate_preset("faculdade", None).unwrap();
    assert_eq!(cloned.name, "Faculdade (Cópia)");
    assert_eq!(cloned.id, "faculdade-copia");
    assert_eq!(cloned.group_id.as_deref(), Some("faculdade.school"));
    assert!(!cloned.is_builtin);

    // Excluir preset remove apenas o alvo.
    assert!(store.delete_preset("faculdade-copia").unwrap());
    assert!(!store.delete_preset("faculdade-copia").unwrap());
    assert!(store.load_preset("faculdade").is_ok());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn builtin_presets_are_readonly_duplicable_and_protected_from_delete() {
    let root = temp_project_dir("presets-builtins");
    let store = ProjectPresetStore::new(&root);

    let list = store.list_presets().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0].id, BUILTIN_JAVA_21_CLI_ID);
    assert_eq!(list[0].name, "Java 21 CLI (Simples)");
    assert_eq!(list[0].kind, ProjectKind::Java);
    assert_eq!(list[0].mode, ProjectCreationMode::Simple);
    assert!(list[0].is_builtin);

    assert_eq!(list[1].id, BUILTIN_MAVEN_21_STANDARD_ID);
    assert_eq!(list[1].name, "Maven Java 21 Padrão");
    assert_eq!(list[1].kind, ProjectKind::Maven);
    assert!(list[1].is_builtin);

    assert_eq!(list[2].id, BUILTIN_SPRING_BOOT_WEB_21_ID);
    assert_eq!(list[2].name, "Spring Boot Web API (Java 21)");
    assert_eq!(list[2].kind, ProjectKind::Maven);
    assert_eq!(list[2].selected_modules, vec!["spring-boot-web"]);
    assert!(list[2].is_builtin);
    assert!(list[2].compatibility_issues().is_empty());

    // Não podem ser excluídos, editados ou sobrescritos diretamente.
    for builtin in &list {
        assert!(store.delete_preset(&builtin.id).is_err());
        assert!(
            store
                .delete_preset(&builtin.id.to_ascii_uppercase())
                .is_err()
        );
        assert!(store.update_preset(builtin.clone()).is_err());

        let mut spoofed = builtin.clone();
        spoofed.is_builtin = false;
        assert!(store.update_preset(spoofed.clone()).is_err());
        assert!(store.create_preset(spoofed).is_err());
    }

    // Podem ser duplicados para um preset editável de usuário.
    let duplicated = store
        .duplicate_preset(BUILTIN_SPRING_BOOT_WEB_21_ID, None)
        .unwrap();
    assert!(!duplicated.is_builtin);
    assert_eq!(duplicated.name, "Spring Boot Web API (Java 21) (Cópia)");
    assert_eq!(duplicated.selected_modules, vec!["spring-boot-web"]);
    assert_ne!(duplicated.id, BUILTIN_SPRING_BOOT_WEB_21_ID);

    let mut customized = duplicated;
    customized.java_version = JavaVersionSpec::JAVA_8;
    assert!(!customized.compatibility_issues().is_empty());
    customized.java_version = JavaVersionSpec::JAVA_17;
    assert!(customized.compatibility_issues().is_empty());
    customized.run_git_init = true;
    let updated = store.update_preset(customized).unwrap();
    assert_eq!(updated.java_version, JavaVersionSpec::JAVA_17);
    assert!(updated.run_git_init);

    assert!(store.delete_preset(&updated.id).unwrap());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn bhpreset_export_import_preserves_config_and_resolves_collisions() {
    let root = temp_project_dir("presets-bhpreset");
    let store_a = ProjectPresetStore::new(root.join("machine-a"));
    let store_b = ProjectPresetStore::new(root.join("machine-b"));

    let created = store_a.create_preset(sample_faculdade_preset()).unwrap();
    let export_path = root.join("exports").join("faculdade.bhpreset");
    store_a.export_preset(&created.id, &export_path).unwrap();

    let raw_exported = fs::read_to_string(&export_path).unwrap();
    assert!(raw_exported.contains("schema_version=1"));
    assert!(raw_exported.contains("group_id=faculdade.school"));

    // Importação limpa em outro store preserva todos os campos.
    let imported_b = store_b.import_preset_from_file(&export_path).unwrap();
    assert_eq!(imported_b, created);

    // Nova importação no mesmo store resolve colisão de ID e de nome automaticamente.
    let imported_again = store_b.import_preset_from_file(&export_path).unwrap();
    assert_eq!(imported_again.id, "faculdade-2");
    assert_eq!(imported_again.name, "Faculdade (Importado)");
    assert_eq!(imported_again.group_id, created.group_id);
    assert_eq!(imported_again.selected_modules, created.selected_modules);
    assert_eq!(
        imported_again.manual_dependencies,
        created.manual_dependencies
    );
    assert_eq!(imported_again.classpath, created.classpath);
    assert_eq!(imported_again.default_base_dir, created.default_base_dir);
    assert_eq!(
        imported_again.default_cluster_id,
        created.default_cluster_id
    );

    let imported_third = store_b.import_preset_from_file(&export_path).unwrap();
    assert_eq!(imported_third.id, "faculdade-3");
    assert_eq!(imported_third.name, "Faculdade (Importado 2)");

    // Exportar um preset nativo e importar converte em preset de usuário sem colisão com o nativo.
    let builtin_export = root.join("exports").join("spring.bhpreset");
    store_a
        .export_preset(BUILTIN_SPRING_BOOT_WEB_21_ID, &builtin_export)
        .unwrap();
    let imported_builtin = store_b.import_preset_from_file(&builtin_export).unwrap();
    assert!(!imported_builtin.is_builtin);
    assert_ne!(imported_builtin.id, BUILTIN_SPRING_BOOT_WEB_21_ID);
    assert_eq!(
        imported_builtin.name,
        "Spring Boot Web API (Java 21) (Importado)"
    );
    assert_eq!(imported_builtin.selected_modules, vec!["spring-boot-web"]);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn bhpreset_import_rejects_corrupted_invalid_and_oversized_files() {
    let root = temp_project_dir("presets-invalid");
    let store = ProjectPresetStore::new(&root);

    let empty_file = root.join("empty.bhpreset");
    fs::write(&empty_file, "").unwrap();
    assert!(store.import_preset_from_file(&empty_file).is_err());

    let missing_file = root.join("does-not-exist.bhpreset");
    assert!(store.import_preset_from_file(&missing_file).is_err());

    let bad_schema = root.join("bad-schema.bhpreset");
    fs::write(
        &bad_schema,
        "schema_version=99\nid=teste\nname=Teste\nkind=java\nmode=simple\njava_version=21\n",
    )
    .unwrap();
    assert!(store.import_preset_from_file(&bad_schema).is_err());

    let unknown_key = root.join("unknown-key.bhpreset");
    fs::write(
        &unknown_key,
        "schema_version=1\nid=teste\nname=Teste\nkind=java\nmode=simple\njava_version=21\nhack=1\n",
    )
    .unwrap();
    assert!(store.import_preset_from_file(&unknown_key).is_err());

    let duplicate_key = root.join("dup-key.bhpreset");
    fs::write(
        &duplicate_key,
        "schema_version=1\nid=teste\nid=outro\nname=Teste\nkind=java\nmode=simple\njava_version=21\n",
    )
    .unwrap();
    assert!(store.import_preset_from_file(&duplicate_key).is_err());

    let traversal = root.join("traversal.bhpreset");
    fs::write(
        &traversal,
        "schema_version=1\nid=teste\nname=Teste\nkind=java\nmode=simple\njava_version=21\ndefault_base_dir=C:\\\\a\\\\..\\\\b\n",
    )
    .unwrap();
    assert!(store.import_preset_from_file(&traversal).is_err());

    let unknown_module = root.join("unknown-mod.bhpreset");
    fs::write(
        &unknown_module,
        "schema_version=1\nid=teste\nname=Teste\nkind=maven\nmode=advanced\njava_version=21\nselected_modules_count=1\nselected_module.0=nao-existe\n",
    )
    .unwrap();
    assert!(store.import_preset_from_file(&unknown_module).is_err());

    let oversized = root.join("oversized.bhpreset");
    let big_payload = "x".repeat((MAX_PRESET_FILE_BYTES as usize) + 64);
    fs::write(&oversized, big_payload).unwrap();
    assert!(store.import_preset_from_file(&oversized).is_err());

    // Compatibilidade retroativa: preset antigo sem manual_dependency.0.description.
    let legacy = deserialize_project_preset(
        "schema_version=1\nid=legado\nname=Legado\nkind=maven\nmode=advanced\njava_version=21\nmanual_dependencies_count=1\nmanual_dependency.0.group_id=com.acme\nmanual_dependency.0.artifact_id=legacy-lib\nmanual_dependency.0.version=1.0.0\nmanual_dependency.0.scope=compile\nmanual_dependency.0.optional=false\n",
    )
    .unwrap();
    assert_eq!(legacy.manual_dependencies.len(), 1);
    assert_eq!(legacy.manual_dependencies[0].description, None);

    let _ = fs::remove_dir_all(&root);
}

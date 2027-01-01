use super::*;
use serde_json::json;

#[test]
fn jdtls_config_isolates_data_dir_and_never_touches_project_folders() {
    let temp = test_root("isolated-config");
    let maven_root = temp.path.join("app-maven");
    let simple_root = temp.path.join("app-java-simples");
    let global_lib = temp.path.join("ws-libs").join("shared-util.jar");

    fs::create_dir_all(maven_root.join("src").join("main").join("java")).unwrap();
    fs::write(maven_root.join("pom.xml"), "<project/>").unwrap();

    fs::create_dir_all(simple_root.join("src").join("main").join("java")).unwrap();
    fs::create_dir_all(simple_root.join("src").join("test").join("java")).unwrap();
    fs::create_dir_all(simple_root.join("lib")).unwrap();
    fs::create_dir_all(global_lib.parent().unwrap()).unwrap();

    let local_jar = simple_root.join("lib").join("gson-2.11.0.jar");
    let ext_jar = temp.path.join("external.jar");
    fs::write(&local_jar, b"jar").unwrap();
    fs::write(&ext_jar, b"jar").unwrap();
    fs::write(&global_lib, b"jar").unwrap();

    write_simple_project_metadata(
        &simple_root,
        JavaVersionSpec::JAVA_17,
        vec![
            jar_entry(
                ClasspathEntryKind::CopyToLib,
                PathBuf::from("lib/gson-2.11.0.jar"),
            ),
            jar_entry(ClasspathEntryKind::Reference, ext_jar.clone()),
            jar_entry(ClasspathEntryKind::WorkspaceLib, global_lib.clone()),
        ],
    );

    let mut cfg = make_workspace_config(
        &temp.path,
        "ws-multi-01",
        vec![
            ProjectLspInput {
                name: "app-maven".to_owned(),
                root: maven_root.clone(),
                jdk_home: None,
            },
            ProjectLspInput {
                name: "app-java-simples".to_owned(),
                root: simple_root.clone(),
                jdk_home: None,
            },
        ],
    );
    let jdk26 = fake_jdk(&temp.path, "jdk-26", 26);
    cfg.available_jdks.push(jdk26);

    let snapshot = build_workspace_lsp_snapshot(&cfg).unwrap();
    assert_eq!(snapshot.workspace_folders.len(), 2);

    // Runtimes Java 1.8 - 26 mapeados corretamente
    let runtime_names: Vec<&str> = snapshot.runtimes.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(runtime_names, vec!["JavaSE-1.8", "JavaSE-21", "JavaSE-26"]);
    assert!(
        snapshot
            .runtimes
            .iter()
            .any(|r| r.name == "JavaSE-21" && r.default)
    );

    // Nenhum arquivo Eclipse (.project, .classpath, .settings) deve ser criado nos projetos
    for proj in [&maven_root, &simple_root] {
        assert!(!proj.join(".project").exists());
        assert!(!proj.join(".classpath").exists());
        assert!(!proj.join(".settings").exists());
    }

    // Diretório de dados isolado fora das pastas dos projetos
    let data_dir =
        ensure_isolated_jdtls_data_dir(&cfg.resolved_data_root(), &cfg.workspace_id).unwrap();
    assert!(data_dir.starts_with(cfg.resolved_data_root()));
    assert!(!data_dir.starts_with(&maven_root));
    assert!(!data_dir.starts_with(&simple_root));

    // Configuração por scopeUri para Java simples vs Maven
    let simple_uri = path_to_file_uri(&simple_root).unwrap();
    let maven_uri = path_to_file_uri(&maven_root).unwrap();

    assert_eq!(
        snapshot.resolve_configuration_item(Some(&simple_uri), Some("java.project.sourcePaths")),
        json!(["src/main/java", "src/test/java"])
    );

    let ref_libs = snapshot
        .resolve_configuration_item(Some(&simple_uri), Some("java.project.referencedLibraries"));
    let libs_arr = ref_libs.as_array().unwrap();
    assert_eq!(libs_arr.len(), 3);

    // Maven não deve receber `java.project.sourcePaths` de unmanaged folder
    assert_eq!(
        snapshot.resolve_configuration_item(Some(&maven_uri), Some("java.project")),
        json!(null)
    );
    assert_eq!(
        snapshot.resolve_configuration_item(
            Some(&maven_uri),
            Some("java.import.generatesMetadataFilesAtProjectRoot")
        ),
        json!(false)
    );

    // Especificação de comando JDT LS inclui launcher JAR, -configuration e -data isolado
    let launch = build_jdtls_launch_spec(&cfg.jdtls, &cfg.server_jdk, &data_dir, 1024);
    assert!(launch.args.contains(&"-Xmx1024m".to_owned()));
    assert!(launch.args.contains(&"-data".to_owned()));
    assert!(
        launch
            .args
            .contains(&data_dir.to_string_lossy().into_owned())
    );
}

#[test]
fn simple_java_source_paths_fallback_matches_runtime_convention() {
    let temp = test_root("source-paths");
    let proj_src = temp.path.join("proj-src");
    let proj_flat = temp.path.join("proj-flat");
    fs::create_dir_all(proj_src.join("src")).unwrap();
    fs::create_dir_all(&proj_flat).unwrap();

    assert_eq!(detect_simple_java_source_paths(&proj_src), vec!["src"]);
    assert_eq!(detect_simple_java_source_paths(&proj_flat), vec!["."]);
}

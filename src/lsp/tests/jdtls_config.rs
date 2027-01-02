use super::*;
use crate::lsp::jdtls_paths::normalize_uri_key;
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

    // Em workspace misto (Maven + 1 Java simples), global_settings["java"]["project"] deve estar populado
    let global_project = snapshot.global_settings["java"]["project"]
        .as_object()
        .expect(
            "global_settings.java.project deve existir em workspace misto Maven + Java simples",
        );
    assert_eq!(
        global_project["sourcePaths"],
        json!(["src/main/java", "src/test/java"])
    );
    assert_eq!(
        global_project["referencedLibraries"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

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

    // Diretório de dados isolado fora das pastas dos projetos + subpasta config gravável
    let data_dir =
        ensure_isolated_jdtls_data_dir(&cfg.resolved_data_root(), &cfg.workspace_id).unwrap();
    assert!(data_dir.starts_with(cfg.resolved_data_root()));
    assert!(data_dir.join("config").is_dir());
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
    assert_eq!(ref_libs.as_array().unwrap().len(), 3);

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

    // Especificação de comando JDT LS com flags OSGi em cascata, UTF-8, log INFO e config gravável
    let launch = build_jdtls_launch_spec(&cfg.jdtls, &cfg.server_jdk, &data_dir, 1024);
    let expected_shared = crate::runtime::jvm_safe_path(&cfg.jdtls.config_dir)
        .to_string_lossy()
        .replace('\\', "/");
    let expected_ws_config = data_dir.join("config");

    assert_eq!(
        launch.java_home,
        crate::runtime::jvm_safe_path(&cfg.server_jdk.home)
    );
    assert_eq!(launch.workspace_config_dir, expected_ws_config);
    assert!(
        launch
            .args
            .contains(&"-Dosgi.checkConfiguration=true".to_owned())
    );
    assert!(launch.args.contains(&format!(
        "-Dosgi.sharedConfiguration.area={expected_shared}"
    )));
    assert!(
        launch
            .args
            .contains(&"-Dosgi.sharedConfiguration.area.readOnly=true".to_owned())
    );
    assert!(
        launch
            .args
            .contains(&"-Dosgi.configuration.cascaded=true".to_owned())
    );
    assert!(launch.args.contains(&"-Dfile.encoding=UTF-8".to_owned()));
    assert!(launch.args.contains(&"-Dstdout.encoding=UTF-8".to_owned()));
    assert!(launch.args.contains(&"-Dstderr.encoding=UTF-8".to_owned()));
    assert!(launch.args.contains(&"-Dlog.level=INFO".to_owned()));
    assert!(!launch.args.contains(&"-Dlog.level=ALL".to_owned()));
    assert!(launch.args.contains(&"-Xmx1024m".to_owned()));

    let cfg_idx = launch
        .args
        .iter()
        .position(|a| a == "-configuration")
        .unwrap();
    assert_eq!(
        launch.args[cfg_idx + 1],
        expected_ws_config.to_string_lossy()
    );
    let data_idx = launch.args.iter().position(|a| a == "-data").unwrap();
    assert_eq!(launch.args[data_idx + 1], data_dir.to_string_lossy());
}

#[test]
fn multi_java_workspace_unions_global_project_settings_while_preserving_scope_uri() {
    let temp = test_root("multi-java-union");
    let java_a = temp.path.join("java-a");
    let java_b = temp.path.join("java-b");
    let maven_c = temp.path.join("maven-c");

    fs::create_dir_all(java_a.join("src").join("main").join("java")).unwrap();
    fs::create_dir_all(java_a.join("lib")).unwrap();
    fs::write(java_a.join("lib").join("alpha.jar"), b"jar").unwrap();

    fs::create_dir_all(java_b.join("src")).unwrap();
    fs::create_dir_all(java_b.join("lib")).unwrap();
    fs::write(java_b.join("lib").join("beta.jar"), b"jar").unwrap();

    fs::create_dir_all(&maven_c).unwrap();
    fs::write(maven_c.join("pom.xml"), "<project/>").unwrap();

    let cfg = make_workspace_config(
        &temp.path,
        "ws-multi-java",
        vec![
            ProjectLspInput {
                name: "java-a".to_owned(),
                root: java_a.clone(),
                jdk_home: None,
            },
            ProjectLspInput {
                name: "java-b".to_owned(),
                root: java_b.clone(),
                jdk_home: None,
            },
            ProjectLspInput {
                name: "maven-c".to_owned(),
                root: maven_c.clone(),
                jdk_home: None,
            },
        ],
    );

    let snapshot = build_workspace_lsp_snapshot(&cfg).unwrap();
    let global_proj = &snapshot.global_settings["java"]["project"];
    assert_eq!(global_proj["sourcePaths"], json!(["src/main/java", "src"]));

    let global_libs = global_proj["referencedLibraries"].as_array().unwrap();
    assert_eq!(global_libs.len(), 2);
    assert!(
        global_libs
            .iter()
            .any(|v| v.as_str().unwrap().ends_with("/alpha.jar"))
    );
    assert!(
        global_libs
            .iter()
            .any(|v| v.as_str().unwrap().ends_with("/beta.jar"))
    );

    // `workspace/configuration` por `scopeUri` continua entregando configurações isoladas por projeto
    let uri_a = path_to_file_uri(&java_a).unwrap();
    let uri_b = path_to_file_uri(&java_b).unwrap();
    let uri_m = path_to_file_uri(&maven_c).unwrap();
    assert_eq!(
        snapshot.resolve_configuration_item(Some(&uri_a), Some("java.project.sourcePaths")),
        json!(["src/main/java"])
    );
    assert_eq!(
        snapshot.resolve_configuration_item(Some(&uri_b), Some("java.project.sourcePaths")),
        json!(["src"])
    );
    assert_eq!(
        snapshot.resolve_configuration_item(Some(&uri_m), Some("java.project")),
        json!(null)
    );
}

#[test]
fn simple_java_source_paths_handles_test_only_and_fallbacks() {
    let temp = test_root("source-paths");
    let proj_src = temp.path.join("proj-src");
    let proj_flat = temp.path.join("proj-flat");
    let proj_test_only = temp.path.join("proj-test-only");
    fs::create_dir_all(proj_src.join("src")).unwrap();
    fs::create_dir_all(&proj_flat).unwrap();
    fs::create_dir_all(proj_test_only.join("src").join("test").join("java")).unwrap();

    assert_eq!(detect_simple_java_source_paths(&proj_src), vec!["src"]);
    assert_eq!(detect_simple_java_source_paths(&proj_flat), vec!["."]);
    assert_eq!(
        detect_simple_java_source_paths(&proj_test_only),
        vec!["src/test/java"]
    );
}

#[test]
fn classpath_expands_directories_rejects_unsafe_entries_and_escapes_globs() {
    let temp = test_root("classpath-hardening");
    let proj = temp.path.join("app[v1]{a}");
    let jars_dir = proj.join("vendor-jars");
    let classes_dir = proj.join("out-classes");
    let empty_dir = proj.join("empty-dir");
    fs::create_dir_all(&jars_dir).unwrap();
    fs::create_dir_all(&classes_dir).unwrap();
    fs::create_dir_all(&empty_dir).unwrap();

    fs::write(jars_dir.join("a.jar"), b"jar").unwrap();
    fs::write(jars_dir.join("b.jar"), b"jar").unwrap();
    fs::write(classes_dir.join("Main.class"), b"class").unwrap();
    fs::write(classes_dir.join("helper.jar"), b"jar").unwrap();

    let mut meta = ProjectMetadata::new(ProjectKind::Java, JavaVersionSpec::JAVA_21);
    meta.classpath = vec![
        jar_entry(ClasspathEntryKind::CopyToLib, PathBuf::from(".")),
        jar_entry(
            ClasspathEntryKind::CopyToLib,
            PathBuf::from("bad\npath.jar"),
        ),
        jar_entry(
            ClasspathEntryKind::CopyToLib,
            PathBuf::from("bad\rpath.jar"),
        ),
        jar_entry(ClasspathEntryKind::CopyToLib, PathBuf::from("vendor-jars")),
        jar_entry(ClasspathEntryKind::CopyToLib, PathBuf::from("out-classes")),
        jar_entry(ClasspathEntryKind::CopyToLib, PathBuf::from("empty-dir")),
    ];
    let libs = collect_simple_java_referenced_libraries(&proj, Some(&meta), &[], false);

    // Deve expandir a.jar, b.jar, helper.jar e incluir out-classes (tem .class), mas não empty-dir nem "."
    assert_eq!(libs.len(), 4, "libs coletadas: {libs:?}");
    assert!(libs.iter().all(|p| p.contains(r"app\[v1\]\{a\}")));
    assert!(libs.iter().any(|p| p.ends_with("/vendor-jars/a.jar")));
    assert!(libs.iter().any(|p| p.ends_with("/vendor-jars/b.jar")));
    assert!(libs.iter().any(|p| p.ends_with("/out-classes")));
    assert!(libs.iter().any(|p| p.ends_with("/out-classes/helper.jar")));
    assert!(!libs.iter().any(|p| p.ends_with("/empty-dir")));
}

#[test]
fn runtimes_prioritize_preferred_jdk_same_major_and_include_project_jdk_home() {
    let temp = test_root("runtimes-pref");
    let jdk21_a = fake_jdk(&temp.path, "jdk-21-temurin", 21);
    let jdk21_b = fake_jdk(&temp.path, "jdk-21-zulu", 21);
    let proj_jdk17 = fake_jdk(&temp.path, "jdk-17-project", 17);

    let runtimes = build_jdtls_runtimes(&[jdk21_a.clone(), jdk21_b.clone()], Some(&jdk21_b.home));
    assert_eq!(runtimes.len(), 1);
    assert_eq!(runtimes[0].name, "JavaSE-21");
    assert!(runtimes[0].default);
    assert_eq!(
        runtimes[0].path,
        crate::runtime::jvm_safe_path(&jdk21_b.home).to_string_lossy()
    );

    let proj = temp.path.join("proj-17");
    fs::create_dir_all(proj.join("src")).unwrap();
    let mut cfg = make_workspace_config(
        &temp.path,
        "ws-proj-jdk",
        vec![ProjectLspInput {
            name: "proj-17".to_owned(),
            root: proj,
            jdk_home: Some(proj_jdk17.home.clone()),
        }],
    );
    cfg.available_jdks = vec![jdk21_a.clone(), jdk21_b.clone()];
    cfg.workspace_jdk_home = Some(jdk21_b.home.clone());

    let snapshot = build_workspace_lsp_snapshot(&cfg).unwrap();
    assert!(
        snapshot.runtimes.iter().any(|r| r.name == "JavaSE-17"),
        "ProjectLspInput.jdk_home válido deve ser incluído nos runtimes: {:?}",
        snapshot.runtimes
    );
    assert!(snapshot.runtimes.iter().any(|r| {
        r.name == "JavaSE-21"
            && r.default
            && r.path == crate::runtime::jvm_safe_path(&jdk21_b.home).to_string_lossy()
    }));
}

#[test]
fn workspace_hash_uses_sha256_and_normalize_uri_key_unifies_variants() {
    let expected = &crate::tools::sha256_hex(b"ws-demo-key")[..32];
    assert_eq!(workspace_hash_hex("  ws-demo-key  "), expected);
    assert_eq!(workspace_hash_hex("ws-demo-key").len(), 32);

    let k1 = normalize_uri_key("file:///C:/Users/Dev/App/");
    let k2 = normalize_uri_key("file:///c%3A/Users/Dev/App");
    let k3 = normalize_uri_key("file:/C%3a/Users/Dev/App/");
    let k4 = normalize_uri_key("file://LOCALHOST/C:/Users/Dev/App");
    assert_eq!(k1, k2);
    assert_eq!(k1, k3);
    assert_eq!(k1, k4);

    let (added, removed) = crate::lsp::session::diff_workspace_folders(
        &[WorkspaceFolder {
            uri: "file:/C:/Users/Dev/App/".to_owned(),
            name: "app".to_owned(),
        }],
        &[WorkspaceFolder {
            uri: "file:///c%3A/Users/Dev/App".to_owned(),
            name: "app".to_owned(),
        }],
    );
    assert!(added.is_empty());
    assert!(removed.is_empty());
}

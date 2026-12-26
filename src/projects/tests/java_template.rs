use super::*;
use std::fs;
use std::path::PathBuf;

fn assert_plan_matches_disk_exactly(plan: &[PlannedFile], project_root: &std::path::Path) {
    let disk_tree = collect_disk_tree(project_root);
    let mut expected = std::collections::BTreeMap::new();
    for item in plan {
        let key = item.relative_display_path();
        match &item.kind {
            PlannedFileKind::Directory => {
                expected.insert(key, DiskEntrySnapshot::Dir);
            }
            PlannedFileKind::TextFile { content } => {
                expected.insert(key, DiskEntrySnapshot::File(content.as_bytes().to_vec()));
            }
            PlannedFileKind::BinaryCopy { source } => {
                expected.insert(key, DiskEntrySnapshot::File(fs::read(source).unwrap()));
            }
        }
    }
    assert_eq!(disk_tree, expected);
}

#[test]
fn plan_project_files_never_touches_disk_and_matches_java_simple_materialization() {
    let base = temp_project_dir("java-simple");
    let project_root = base.join("orbita-simples");

    let cfg = JavaProjectConfig::simple("orbita-simples", JavaVersionSpec::JAVA_8);
    assert_eq!(cfg.kind(), ProjectKind::Java);
    assert_eq!(ProjectCreationMode::default(), ProjectCreationMode::Simple);
    assert_eq!(ProjectCreationMode::Simple.as_str(), "simple");
    assert_eq!(ProjectCreationMode::Advanced.as_str(), "advanced");
    assert_eq!(ProjectCreationMode::Simple.display_name(), "Simples");
    assert_eq!(ProjectCreationMode::Advanced.display_name(), "Avançado");
    assert_eq!(
        ProjectCreationMode::parse("simples"),
        Some(ProjectCreationMode::Simple)
    );
    assert_eq!(
        ProjectCreationMode::parse("avançado"),
        Some(ProjectCreationMode::Advanced)
    );
    assert_eq!(ProjectCreationMode::parse("invalido"), None);

    let mut cfg = cfg;
    cfg.jdk_home = Some(PathBuf::from(r"C:\JDKs\jdk1.8.0_412"));
    // Campos exclusivos de Avançado devem ser ignorados no modo Simples.
    cfg.base_package = Some("com.ignorado.pkg".to_owned());
    cfg.description = Some("Ignorada no modo simples".to_owned());
    cfg.create_gitignore = true;
    cfg.create_readme = true;

    let plan = plan_project_files(&cfg).unwrap();
    // Preview em memória não cria nada no disco.
    assert!(!project_root.exists());

    let planned_paths: Vec<String> = plan
        .iter()
        .map(PlannedFile::relative_display_path)
        .collect();
    assert_eq!(
        planned_paths,
        vec![
            "src",
            "src/Main.java",
            ".black-hole",
            ".black-hole/.gitignore",
            ".black-hole/project.dat",
        ]
    );

    let main_preview = plan[1].preview_text().unwrap();
    assert!(!main_preview.contains("package "));
    assert!(main_preview.contains("public class Main"));
    assert!(!main_preview.contains("var "));

    materialize_project(&project_root, &plan).unwrap();
    assert_plan_matches_disk_exactly(&plan, &project_root);

    let loaded_meta = load_project_metadata(&project_root).unwrap().unwrap();
    assert_eq!(loaded_meta.kind, ProjectKind::Java);
    assert_eq!(loaded_meta.java_version, JavaVersionSpec::JAVA_8);
    assert_eq!(loaded_meta.jdk_home, cfg.jdk_home);
    assert_eq!(loaded_meta.description, None);
    assert!(loaded_meta.classpath.is_empty());

    // Java Simples sem Main.java.
    let no_main_root = base.join("sem-main");
    let mut no_main_cfg = JavaProjectConfig::simple("sem-main", JavaVersionSpec::JAVA_21);
    no_main_cfg.create_main_class = false;
    let no_main_plan = scaffold_project(&no_main_root, &no_main_cfg).unwrap();
    assert_plan_matches_disk_exactly(&no_main_plan, &no_main_root);
    assert!(!no_main_root.join("src/Main.java").exists());
    assert!(no_main_root.join("src").is_dir());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn java_advanced_generates_package_subfolders_gitignore_readme_and_classpath_modes() {
    let base = temp_project_dir("java-advanced");
    let libs_a = base.join("downloads");
    let libs_b = base.join("outro");
    fs::create_dir_all(&libs_a).unwrap();
    fs::create_dir_all(&libs_b).unwrap();

    let jar_gson = libs_a.join("gson-2.11.0.jar");
    let jar_dup_name = libs_b.join("gson-2.11.0.jar");
    let jar_ref = libs_a.join("external-driver.jar");
    let ws_lib = base.join("ws-shared.jar");
    fs::write(&jar_gson, b"PK\x03\x04gson-a").unwrap();
    fs::write(&jar_dup_name, b"PK\x03\x04gson-b").unwrap();
    fs::write(&jar_ref, b"PK\x03\x04ref").unwrap();
    fs::write(&ws_lib, b"PK\x03\x04ws").unwrap();

    let mut cfg = JavaProjectConfig::advanced("Sistema Orbital", JavaVersionSpec::JAVA_21);
    cfg.jdk_home = Some(PathBuf::from(r"C:\JDKs\jdk-21"));
    cfg.description = Some("Motor principal da estação".to_owned());
    cfg.base_package = Some("com.gemini.inc".to_owned());
    cfg.classpath = vec![
        ClasspathEntry::new(ClasspathEntryKind::CopyToLib, &jar_gson),
        // Duplicata exata deve ser deduplicada.
        ClasspathEntry::new(ClasspathEntryKind::CopyToLib, &jar_gson),
        // Colisão de nome com origem distinta deve desambiguar para `gson-2.11.0-2.jar`.
        ClasspathEntry::new(ClasspathEntryKind::CopyToLib, &jar_dup_name),
        ClasspathEntry::new(ClasspathEntryKind::Reference, &jar_ref),
        ClasspathEntry::new(ClasspathEntryKind::WorkspaceLib, &ws_lib),
    ];

    let plan = plan_project_files(&cfg).unwrap();
    let project_root = base.join("Sistema Orbital");
    assert!(!project_root.exists());

    let planned_paths: Vec<String> = plan
        .iter()
        .map(PlannedFile::relative_display_path)
        .collect();
    assert_eq!(
        planned_paths,
        vec![
            "src",
            "src/com",
            "src/com/gemini",
            "src/com/gemini/inc",
            "src/com/gemini/inc/Main.java",
            "lib",
            "lib/gson-2.11.0.jar",
            "lib/gson-2.11.0-2.jar",
            ".gitignore",
            "README.md",
            ".black-hole",
            ".black-hole/.gitignore",
            ".black-hole/project.dat",
        ]
    );

    materialize_project(&project_root, &plan).unwrap();
    assert_plan_matches_disk_exactly(&plan, &project_root);

    let main_content =
        fs::read_to_string(project_root.join("src/com/gemini/inc/Main.java")).unwrap();
    assert!(main_content.starts_with("package com.gemini.inc;\n\n"));
    assert!(main_content.contains("public class Main"));

    let gitignore = fs::read_to_string(project_root.join(".gitignore")).unwrap();
    assert!(gitignore.contains(".black-hole/"));
    assert!(gitignore.contains("*.class"));
    assert!(!gitignore.contains("*.jar"));

    let readme = fs::read_to_string(project_root.join("README.md")).unwrap();
    assert_eq!(readme, "# Sistema Orbital\n\nMotor principal da estação\n");

    let loaded_meta = load_project_metadata(&project_root).unwrap().unwrap();
    assert_eq!(loaded_meta.kind, ProjectKind::Java);
    assert_eq!(loaded_meta.java_version, JavaVersionSpec::JAVA_21);
    assert_eq!(
        loaded_meta.description.as_deref(),
        Some("Motor principal da estação")
    );
    assert_eq!(
        loaded_meta.classpath,
        vec![
            ClasspathEntry::new(ClasspathEntryKind::CopyToLib, "lib/gson-2.11.0.jar"),
            ClasspathEntry::new(ClasspathEntryKind::CopyToLib, "lib/gson-2.11.0-2.jar"),
            ClasspathEntry::new(ClasspathEntryKind::Reference, &jar_ref),
            ClasspathEntry::new(ClasspathEntryKind::WorkspaceLib, &ws_lib),
        ]
    );

    // Avançado sem Main.java, sem .gitignore, sem README.md, mas com pacote base ainda cria a pasta do pacote.
    let pkg_only_root = base.join("pkg-sem-main");
    let mut pkg_only = JavaProjectConfig::advanced("pkg-sem-main", JavaVersionSpec::JAVA_17);
    pkg_only.create_main_class = false;
    pkg_only.create_gitignore = false;
    pkg_only.create_readme = false;
    pkg_only.base_package = Some("org.orbita.core".to_owned());
    let pkg_only_plan = scaffold_project(&pkg_only_root, &pkg_only).unwrap();
    assert_plan_matches_disk_exactly(&pkg_only_plan, &pkg_only_root);
    assert!(pkg_only_root.join("src/org/orbita/core").is_dir());
    assert!(!pkg_only_root.join(".gitignore").exists());
    assert!(!pkg_only_root.join("README.md").exists());

    // CopyToLib rejeita arquivo que não seja .jar.
    let txt_path = libs_a.join("notas.txt");
    fs::write(&txt_path, "texto").unwrap();
    let mut bad_ext = JavaProjectConfig::advanced("bad-ext", JavaVersionSpec::JAVA_21);
    bad_ext.classpath.push(ClasspathEntry::new(
        ClasspathEntryKind::CopyToLib,
        &txt_path,
    ));
    assert!(plan_project_files(&bad_ext).is_err());

    let _ = fs::remove_dir_all(&base);
}

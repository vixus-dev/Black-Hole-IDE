use super::*;
use std::fs;
use std::path::PathBuf;

#[test]
fn maven_simple_generates_valid_pom_for_java_8_and_java_21_and_matches_disk() {
    let base = temp_project_dir("maven-simple");

    assert_eq!(
        slugify_maven_artifact_id("Aplicação Orbital 2.0!"),
        "aplicacao-orbital-2.0"
    );
    assert_eq!(slugify_maven_artifact_id("___"), "maven-app");

    // Java 1.8 usa maven.compiler.source / target = 1.8 e ignora campos exclusivos do Avançado.
    let mut cfg_8 = MavenProjectConfig::simple("Meu Projeto 8", JavaVersionSpec::JAVA_8);
    assert_eq!(cfg_8.kind(), ProjectKind::Maven);
    cfg_8.jdk_home = Some(PathBuf::from(r"C:\JDKs\jdk1.8.0_412"));
    cfg_8.group_id = Some("com.ignorado.simples".to_owned());
    cfg_8.description = Some("Ignorada no simples".to_owned());
    cfg_8.selected_modules = vec!["lombok".to_owned()];
    cfg_8.create_gitignore = true;
    cfg_8.create_readme = true;

    assert!(cfg_8.check_compatibility().is_empty());

    let plan_8 = plan_project_files(&cfg_8).unwrap();
    let root_8 = base.join("Meu Projeto 8");
    assert!(!root_8.exists());

    let paths_8: Vec<String> = plan_8
        .iter()
        .map(PlannedFile::relative_display_path)
        .collect();
    assert_eq!(
        paths_8,
        vec![
            "src",
            "src/main",
            "src/main/java",
            "src/main/java/Main.java",
            "src/main/resources",
            "pom.xml",
            ".black-hole",
            ".black-hole/.gitignore",
            ".black-hole/project.dat",
        ]
    );

    let pom_8 = cfg_8.preview_pom_xml().unwrap();
    assert!(pom_8.contains("<groupId>com.example</groupId>"));
    assert!(pom_8.contains("<artifactId>meu-projeto-8</artifactId>"));
    assert!(pom_8.contains("<version>0.0.1-SNAPSHOT</version>"));
    assert!(pom_8.contains("<maven.compiler.source>1.8</maven.compiler.source>"));
    assert!(pom_8.contains("<maven.compiler.target>1.8</maven.compiler.target>"));
    assert!(!pom_8.contains("<maven.compiler.release>"));
    assert!(!pom_8.contains("<description>"));
    assert!(!pom_8.contains("<dependencies>"));

    materialize_project(&root_8, &plan_8).unwrap();
    assert_plan_matches_disk_exactly(&plan_8, &root_8);

    let meta_8 = load_project_metadata(&root_8).unwrap().unwrap();
    assert_eq!(meta_8.kind, ProjectKind::Maven);
    assert_eq!(meta_8.java_version, JavaVersionSpec::JAVA_8);
    assert_eq!(meta_8.description, None);

    // Java 21 sem Main.java usa maven.compiler.release = 21.
    let mut cfg_21 = MavenProjectConfig::simple("app-21", JavaVersionSpec::JAVA_21);
    cfg_21.create_main_class = false;
    let root_21 = base.join("app-21");
    let plan_21 = scaffold_project(&root_21, &cfg_21).unwrap();
    assert_plan_matches_disk_exactly(&plan_21, &root_21);
    assert!(!root_21.join("src/main/java/Main.java").exists());
    let pom_21 = fs::read_to_string(root_21.join("pom.xml")).unwrap();
    assert!(pom_21.contains("<maven.compiler.release>21</maven.compiler.release>"));
    assert!(!pom_21.contains("<maven.compiler.source>"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn maven_advanced_escapes_xml_splits_group_id_and_generates_readme_and_gitignore() {
    let base = temp_project_dir("maven-adv-xml");

    let mut cfg = MavenProjectConfig::advanced("Core & API", JavaVersionSpec::JAVA_25);
    cfg.group_id = Some("com.gemini.inc".to_owned());
    cfg.artifact_id = Some("orbit-core".to_owned());
    cfg.version = Some("2.1.0-RC1".to_owned());
    cfg.description = Some("Motor <rápido> & \"seguro\" p/ 'testes'".to_owned());

    let plan = plan_project_files(&cfg).unwrap();
    let root = base.join("Core & API");
    assert!(!root.exists());

    let paths: Vec<String> = plan
        .iter()
        .map(PlannedFile::relative_display_path)
        .collect();
    assert_eq!(
        paths,
        vec![
            "src",
            "src/main",
            "src/main/java",
            "src/main/java/com",
            "src/main/java/com/gemini",
            "src/main/java/com/gemini/inc",
            "src/main/java/com/gemini/inc/Main.java",
            "src/main/resources",
            "pom.xml",
            ".gitignore",
            "README.md",
            ".black-hole",
            ".black-hole/.gitignore",
            ".black-hole/project.dat",
        ]
    );

    materialize_project(&root, &plan).unwrap();
    assert_plan_matches_disk_exactly(&plan, &root);

    let pom = fs::read_to_string(root.join("pom.xml")).unwrap();
    assert_eq!(pom, cfg.preview_pom_xml().unwrap());
    assert!(pom.contains("<groupId>com.gemini.inc</groupId>"));
    assert!(pom.contains("<artifactId>orbit-core</artifactId>"));
    assert!(pom.contains("<version>2.1.0-RC1</version>"));
    assert!(pom.contains("<name>Core &amp; API</name>"));
    assert!(pom.contains(
        "<description>Motor &lt;rápido&gt; &amp; &quot;seguro&quot; p/ &apos;testes&apos;</description>"
    ));
    assert!(pom.contains("<maven.compiler.release>25</maven.compiler.release>"));

    let main_src = fs::read_to_string(root.join("src/main/java/com/gemini/inc/Main.java")).unwrap();
    assert!(main_src.starts_with("package com.gemini.inc;\n\n"));

    let gitignore = fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(gitignore.contains("target/"));
    assert!(!gitignore.contains(".env"));

    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    assert_eq!(
        readme,
        "# Core & API\n\nMotor <rápido> & \"seguro\" p/ 'testes'\n"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn maven_smart_modules_apply_lombok_dotenv_spring_boot_and_junit5_effects() {
    let base = temp_project_dir("maven-modules");

    let mut cfg = MavenProjectConfig::advanced("orbital-api", JavaVersionSpec::JAVA_21);
    cfg.group_id = Some("br.com.blackhole".to_owned());
    cfg.selected_modules = vec![
        "lombok".to_owned(),
        "dotenv-java".to_owned(),
        "spring-boot-web".to_owned(),
        "spring-boot-devtools".to_owned(),
        "junit5".to_owned(),
        "jackson-databind".to_owned(),
        "postgresql-jdbc".to_owned(),
    ];
    cfg.manual_dependencies = vec![
        MavenCoordinate::parse_manual("org.apache.commons:commons-lang3:3.17.0", None).unwrap(),
        MavenCoordinate::parse_manual(
            "org.testcontainers:postgresql:1.20.4",
            Some(MavenScope::Test),
        )
        .unwrap(),
        // Duplicata de coordenada já fornecida por módulo é deduplicada.
        MavenCoordinate::parse_manual(
            "org.projectlombok:lombok:1.18.38",
            Some(MavenScope::Provided),
        )
        .unwrap(),
    ];

    assert!(cfg.check_compatibility().is_empty());

    let root = base.join("orbital-api");
    let plan = scaffold_project(&root, &cfg).unwrap();
    assert_plan_matches_disk_exactly(&plan, &root);

    assert!(
        root.join("src/main/java/br/com/blackhole/Main.java")
            .is_file()
    );
    assert!(
        root.join("src/main/resources/application.properties")
            .is_file()
    );
    assert!(root.join("src/test/java/br/com/blackhole").is_dir());
    assert!(root.join(".env.example").is_file());
    assert_eq!(fs::read_to_string(root.join(".env")).unwrap(), "");

    let main_java =
        fs::read_to_string(root.join("src/main/java/br/com/blackhole/Main.java")).unwrap();
    assert!(main_java.contains("package br.com.blackhole;"));
    assert!(main_java.contains("@SpringBootApplication"));
    assert!(main_java.contains("SpringApplication.run(Main.class, args);"));

    let app_props =
        fs::read_to_string(root.join("src/main/resources/application.properties")).unwrap();
    assert!(app_props.contains("spring.application.name=orbital-api"));

    let gitignore = fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(gitignore.lines().any(|line| line.trim() == ".env"));

    let pom = fs::read_to_string(root.join("pom.xml")).unwrap();
    assert!(pom.contains("<artifactId>spring-boot-starter-parent</artifactId>"));
    assert!(pom.contains("<java.version>21</java.version>"));
    assert!(pom.contains("<artifactId>spring-boot-starter-web</artifactId>"));
    assert!(pom.contains("<artifactId>spring-boot-starter-devtools</artifactId>"));
    assert!(pom.contains("<optional>true</optional>"));
    assert!(pom.contains("<artifactId>lombok</artifactId>"));
    assert!(pom.contains("<scope>provided</scope>"));
    assert!(pom.contains("<annotationProcessorPaths>"));
    assert!(pom.contains("<artifactId>dotenv-java</artifactId>"));
    assert!(pom.contains("<artifactId>junit-jupiter</artifactId>"));
    assert!(pom.contains("<scope>test</scope>"));
    assert!(pom.contains("<artifactId>maven-surefire-plugin</artifactId>"));
    assert!(pom.contains("<artifactId>spring-boot-maven-plugin</artifactId>"));
    assert!(pom.contains("<artifactId>commons-lang3</artifactId>"));
    assert!(pom.contains("<artifactId>postgresql</artifactId>"));
    assert_eq!(pom.matches("<artifactId>lombok</artifactId>").count(), 2);

    // Mesmo com create_gitignore = false, .env força criação de .gitignore protegendo .env.
    let mut env_no_gi = MavenProjectConfig::advanced("env-sem-gi", JavaVersionSpec::JAVA_21);
    env_no_gi.create_gitignore = false;
    env_no_gi.create_readme = false;
    env_no_gi.selected_modules = vec!["dotenv-java".to_owned()];
    let env_root = base.join("env-sem-gi");
    let env_plan = scaffold_project(&env_root, &env_no_gi).unwrap();
    assert_plan_matches_disk_exactly(&env_plan, &env_root);
    assert_eq!(
        fs::read_to_string(env_root.join(".gitignore")).unwrap(),
        ".env\n"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn maven_config_reports_compatibility_and_rejects_invalid_inputs() {
    let mut incompatible = MavenProjectConfig::advanced("spring-j11", JavaVersionSpec::JAVA_11);
    incompatible.selected_modules = vec!["spring-boot-web".to_owned()];
    let issues = incompatible.check_compatibility();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].recommended_java, JavaVersionSpec::JAVA_17);
    assert!(incompatible.preview_pom_xml().is_ok());

    let mut bad_module = MavenProjectConfig::advanced("bad-mod", JavaVersionSpec::JAVA_21);
    bad_module.selected_modules = vec!["modulo-inexistente".to_owned()];
    assert!(plan_project_files(&bad_module).is_err());

    let mut bad_group = MavenProjectConfig::advanced("bad-grp", JavaVersionSpec::JAVA_21);
    bad_group.group_id = Some("com.class.app".to_owned());
    assert!(plan_project_files(&bad_group).is_err());

    let mut bad_manual = MavenProjectConfig::advanced("bad-dep", JavaVersionSpec::JAVA_21);
    bad_manual.manual_dependencies.push(MavenCoordinate::new(
        "com.bad<id>",
        "demo",
        Some("1.0".to_owned()),
        MavenScope::Compile,
    ));
    assert!(plan_project_files(&bad_manual).is_err());
}

#[test]
fn maven_manual_dependency_description_renders_sanitized_xml_comment() {
    let mut cfg = MavenProjectConfig::advanced("desc-deps", JavaVersionSpec::JAVA_21);
    cfg.manual_dependencies = vec![
        MavenCoordinate::parse_manual("com.acme:client:1.0.0", None)
            .unwrap()
            .with_description(Some("Cliente REST -- interno --- v1".to_owned())),
        MavenCoordinate::parse_manual("com.acme:plain:2.0.0", Some(MavenScope::Test)).unwrap(),
    ];

    let pom = cfg.preview_pom_xml().unwrap();
    let expected_comment = "        <!-- Cliente REST - - interno - - - v1 -->\n        <dependency>\n            <groupId>com.acme</groupId>\n            <artifactId>client</artifactId>";
    assert!(
        pom.contains(expected_comment),
        "pom não contém comentário esperado:\n{pom}"
    );
    assert!(!pom.contains("Cliente REST --"));
}

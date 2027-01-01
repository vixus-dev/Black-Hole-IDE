use super::*;

#[test]
fn offline_maven_catalog_covers_all_required_categories_and_search() {
    let catalog = OfflineMavenCatalog;
    assert_eq!(catalog.provider_id(), "offline-curated-maven");

    let categories = MavenModuleCategory::all();
    assert_eq!(categories.len(), 5);

    for required_id in [
        "lombok",
        "dotenv-java",
        "spring-boot-web",
        "spring-boot-data-jpa",
        "spring-boot-security",
        "spring-boot-validation",
        "spring-boot-devtools",
        "junit5",
        "mockito",
        "jackson-databind",
        "gson",
        "slf4j-logback",
        "postgresql-jdbc",
        "mysql-jdbc",
        "sqlite-jdbc",
        "h2-jdbc",
    ] {
        assert!(
            catalog.find_module(required_id).is_some(),
            "módulo obrigatório ausente no catálogo: {required_id}"
        );
    }

    let lombok = catalog.find_module("LOMBOK").unwrap();
    assert!(lombok.has_effect(MavenSpecialEffect::LombokAnnotationProcessor));
    assert!(!lombok.has_effect(MavenSpecialEffect::SpringBootApp));
    assert_eq!(lombok.min_java_spec(), None);
    let spring = catalog.find_module("spring-boot-web").unwrap();
    assert_eq!(spring.min_java_spec(), Some(JavaVersionSpec::JAVA_17));
    assert_eq!(catalog.search_modules("").len(), catalog.modules().len());

    let jdbc_matches = catalog.search_modules("jdbc");
    assert!(jdbc_matches.iter().any(|m| m.id == "postgresql-jdbc"));
    assert!(jdbc_matches.iter().any(|m| m.id == "sqlite-jdbc"));

    let spring_matches = catalog.search_modules("spring-boot-starter-web");
    assert_eq!(spring_matches.len(), 1);
    assert_eq!(spring_matches[0].id, "spring-boot-web");
}

#[test]
fn manual_maven_coordinates_validate_format_scope_and_reject_malformed_inputs() {
    let compiled = MavenCoordinate::parse_manual("com.acme:core-utils:1.2.3", None).unwrap();
    assert_eq!(compiled.group_id, "com.acme");
    assert_eq!(compiled.artifact_id, "core-utils");
    assert_eq!(compiled.version.as_deref(), Some("1.2.3"));
    assert_eq!(compiled.scope, MavenScope::Compile);
    assert_eq!(compiled.scope.xml_scope(), None);

    let tested =
        MavenCoordinate::parse_manual("org.assertj:assertj-core:3.27.2", Some(MavenScope::Test))
            .unwrap();
    assert_eq!(tested.scope, MavenScope::Test);
    assert_eq!(tested.scope.xml_scope(), Some("test"));

    assert_eq!(MavenScope::parse("provided"), Some(MavenScope::Provided));
    assert_eq!(MavenScope::parse("RUNTIME"), Some(MavenScope::Runtime));
    assert_eq!(MavenScope::parse("unknown"), None);

    for invalid in [
        "",
        "   ",
        " com.acme:lib:1.0.0",
        "com.acme:lib:1.0.0 ",
        "com.acme:lib",
        "com.acme:lib:1.0.0:test",
        ":lib:1.0.0",
        "com.acme::1.0.0",
        "com.acme:lib:",
        "com..acme:lib:1.0.0",
        ".com.acme:lib:1.0.0",
        "com.acme:lib.:1.0.0",
        "com.acme:lib<x>:1.0.0",
        "com.acme:lib:1.0&0",
        "com.acme:lib:1.0 0",
    ] {
        assert!(
            MavenCoordinate::parse_manual(invalid, None).is_err(),
            "esperado erro para coordenada inválida: {invalid:?}"
        );
    }
}

#[test]
fn maven_module_compatibility_flags_spring_boot_and_java_8_incompatibilities() {
    let spring_modules = vec![
        "spring-boot-web".to_owned(),
        "spring-boot-data-jpa".to_owned(),
        "spring-boot-web".to_owned(),
    ];

    let issues_java_11 =
        validate_maven_module_compatibility(&spring_modules, JavaVersionSpec::JAVA_11);
    assert_eq!(issues_java_11.len(), 2);
    assert_eq!(issues_java_11[0].min_java, JavaVersionSpec::JAVA_17);
    assert_eq!(issues_java_11[0].recommended_java, JavaVersionSpec::JAVA_17);
    assert!(issues_java_11[0].message.contains("Java 17"));
    assert!(issues_java_11[0].message.contains("Java 11"));
    assert_eq!(
        recommended_java_for_modules(&spring_modules, JavaVersionSpec::JAVA_11),
        Some(JavaVersionSpec::JAVA_17)
    );

    assert!(
        validate_maven_module_compatibility(&spring_modules, JavaVersionSpec::JAVA_17).is_empty()
    );
    assert!(
        validate_maven_module_compatibility(&spring_modules, JavaVersionSpec::JAVA_21).is_empty()
    );
    assert!(
        validate_maven_module_compatibility(&spring_modules, JavaVersionSpec::JAVA_25).is_empty()
    );
    assert_eq!(
        recommended_java_for_modules(&spring_modules, JavaVersionSpec::JAVA_21),
        None
    );

    let mixed_java_8 = vec!["lombok", "mockito", "slf4j-logback", "junit5"];
    let issues_java_8 = validate_maven_module_compatibility(&mixed_java_8, JavaVersionSpec::JAVA_8);
    assert_eq!(issues_java_8.len(), 2);
    assert!(issues_java_8.iter().any(|i| i.module_id == "mockito"));
    assert!(issues_java_8.iter().any(|i| i.module_id == "slf4j-logback"));
    assert_eq!(
        recommended_java_for_modules(&mixed_java_8, JavaVersionSpec::JAVA_8),
        Some(JavaVersionSpec::JAVA_11)
    );
}

#[test]
fn maven_coordinate_description_trims_validates_and_rejects_invalid_inputs() {
    let blank = MavenCoordinate::new(
        "com.acme",
        "demo",
        Some("1.0.0".to_owned()),
        MavenScope::Compile,
    )
    .with_description(Some("   \t  ".to_owned()));
    assert_eq!(blank.description, None);
    assert!(blank.validate().is_ok());

    let valid = MavenCoordinate::new(
        "com.acme",
        "demo",
        Some("1.0.0".to_owned()),
        MavenScope::Compile,
    )
    .with_description(Some("  Cliente HTTP síncrono  ".to_owned()));
    assert_eq!(valid.description.as_deref(), Some("Cliente HTTP síncrono"));
    assert!(valid.validate().is_ok());

    let max_ok = MavenCoordinate::new("com.acme", "demo", None, MavenScope::Compile)
        .with_description(Some("a".repeat(256)));
    assert!(max_ok.validate().is_ok());

    let too_long = MavenCoordinate::new("com.acme", "demo", None, MavenScope::Compile)
        .with_description(Some("a".repeat(257)));
    assert!(too_long.validate().is_err());

    for invalid_desc in ["linha1\nlinha2", "linha1\rlinha2", "com\0nul"] {
        let mut bad = MavenCoordinate::new("com.acme", "demo", None, MavenScope::Compile);
        bad.description = Some(invalid_desc.to_owned());
        assert!(
            bad.validate().is_err(),
            "esperado erro para descrição inválida: {invalid_desc:?}"
        );
    }
}

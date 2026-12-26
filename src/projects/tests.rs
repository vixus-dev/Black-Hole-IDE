use super::*;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_project_dir(label: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "black-hole-projects-{}-{}-{seq}",
        label,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn supported_java_versions_cover_1_8_through_25_with_exact_lts_flags() {
    assert_eq!(SUPPORTED_JAVA_VERSIONS.len(), 18);
    assert_eq!(
        SUPPORTED_JAVA_VERSIONS.first(),
        Some(&JavaVersionSpec::JAVA_8)
    );
    assert_eq!(
        SUPPORTED_JAVA_VERSIONS.last(),
        Some(&JavaVersionSpec::JAVA_25)
    );

    let majors: Vec<u16> = SUPPORTED_JAVA_VERSIONS.iter().map(|v| v.major).collect();
    let expected_majors: Vec<u16> = (8..=25).collect();
    assert_eq!(majors, expected_majors);

    let lts_majors: Vec<u16> = SUPPORTED_JAVA_VERSIONS
        .iter()
        .filter(|v| v.is_lts)
        .map(|v| v.major)
        .collect();
    assert_eq!(lts_majors, vec![8, 11, 17, 21, 25]);

    assert_eq!(JavaVersionSpec::JAVA_8.display_code(), "1.8");
    assert_eq!(JavaVersionSpec::JAVA_8.display_label(), "Java 1.8 (LTS)");
    assert_eq!(JavaVersionSpec::JAVA_8.javac_release_arg(), "8");
    assert_eq!(JavaVersionSpec::JAVA_8.maven_compiler_version(), "1.8");
    assert_eq!(JavaVersionSpec::JAVA_8.class_file_major(), 52);
    assert!(JavaVersionSpec::JAVA_8.uses_legacy_source_target_on(8));
    assert!(!JavaVersionSpec::JAVA_8.uses_legacy_source_target_on(21));

    assert_eq!(JavaVersionSpec::JAVA_21.display_code(), "21");
    assert_eq!(JavaVersionSpec::JAVA_21.display_label(), "Java 21 (LTS)");
    assert_eq!(JavaVersionSpec::JAVA_21.javac_release_arg(), "21");
    assert_eq!(JavaVersionSpec::JAVA_21.maven_compiler_version(), "21");
    assert_eq!(JavaVersionSpec::JAVA_21.class_file_major(), 65);

    assert_eq!(JavaVersionSpec::JAVA_22.display_label(), "Java 22");
    assert_eq!(JavaVersionSpec::JAVA_25.display_label(), "Java 25 (LTS)");
    assert_eq!(JavaVersionSpec::default(), JavaVersionSpec::JAVA_21);
}

#[test]
fn java_version_parsing_handles_jdk_strings_and_rejects_out_of_range() {
    assert_eq!(JavaVersionSpec::parse("1.8"), Some(JavaVersionSpec::JAVA_8));
    assert_eq!(
        JavaVersionSpec::parse("1.8.0_412"),
        Some(JavaVersionSpec::JAVA_8)
    );
    assert_eq!(
        JavaVersionSpec::parse("javac 1.8.0_392"),
        Some(JavaVersionSpec::JAVA_8)
    );
    assert_eq!(JavaVersionSpec::parse("8"), Some(JavaVersionSpec::JAVA_8));
    assert_eq!(
        JavaVersionSpec::parse("11.0.24"),
        Some(JavaVersionSpec::JAVA_11)
    );
    assert_eq!(
        JavaVersionSpec::parse("17.0.12+7"),
        Some(JavaVersionSpec::JAVA_17)
    );
    assert_eq!(
        JavaVersionSpec::parse("javac 21.0.10"),
        Some(JavaVersionSpec::JAVA_21)
    );
    assert_eq!(
        JavaVersionSpec::parse("25.0.4.1"),
        Some(JavaVersionSpec::JAVA_25)
    );

    // Versões fora da faixa 1.8–25 são extraídas como major, mas rejeitadas por `parse`.
    assert_eq!(JavaVersionSpec::parse_major_number("1.7.0_80"), Some(7));
    assert_eq!(JavaVersionSpec::parse("1.7.0_80"), None);
    assert_eq!(JavaVersionSpec::parse_major_number("26.0.1"), Some(26));
    assert_eq!(JavaVersionSpec::parse("26.0.1"), None);
    assert_eq!(JavaVersionSpec::parse(""), None);
    assert_eq!(JavaVersionSpec::parse("sem-versao"), None);
}

#[test]
fn project_metadata_atomic_roundtrip_preserves_all_fields_and_unicode() {
    let project_dir = temp_project_dir("roundtrip");
    assert_eq!(load_project_metadata(&project_dir).unwrap(), None);

    let metadata = ProjectMetadata {
        schema_version: PROJECT_METADATA_SCHEMA_VERSION,
        kind: ProjectKind::Java,
        java_version: JavaVersionSpec::JAVA_17,
        jdk_home: Some(PathBuf::from(
            r"C:\Program Files\Eclipse Adoptium\jdk-17.0.12",
        )),
        description: Some("Serviço Órbita — módulo principal\nLinha 2\tcom \\barra\\".to_owned()),
        classpath: vec![
            ClasspathEntry::new(ClasspathEntryKind::CopyToLib, "lib/gson-2.11.0.jar"),
            ClasspathEntry::new(
                ClasspathEntryKind::Reference,
                r"C:\Bibliotecas\driver-jdbc.jar",
            ),
            ClasspathEntry::new(ClasspathEntryKind::WorkspaceLib, r"C:\WsLibs\utils.jar"),
        ],
    };

    let saved_path = save_project_metadata(&project_dir, &metadata).unwrap();
    assert_eq!(saved_path, project_metadata_path(&project_dir));
    assert!(saved_path.is_file());
    assert!(project_dir.join(".black-hole").join(".gitignore").is_file());

    // Nenhum arquivo temporário deve permanecer após gravação atômica.
    let leftover_tmps: Vec<_> = fs::read_dir(project_dir.join(".black-hole"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftover_tmps.is_empty());

    let reloaded = load_project_metadata(&project_dir).unwrap().unwrap();
    assert_eq!(reloaded, metadata);

    // Sobrescrita atômica posterior atualiza para Maven + Java 1.8.
    let updated = ProjectMetadata {
        schema_version: PROJECT_METADATA_SCHEMA_VERSION,
        kind: ProjectKind::Maven,
        java_version: JavaVersionSpec::JAVA_8,
        jdk_home: None,
        description: None,
        classpath: Vec::new(),
    };
    save_project_metadata(&project_dir, &updated).unwrap();
    let reloaded_updated = load_project_metadata(&project_dir).unwrap().unwrap();
    assert_eq!(reloaded_updated, updated);

    let _ = fs::remove_dir_all(&project_dir);
}

#[test]
fn corrupted_or_unsafe_project_metadata_fails_safely() {
    let corrupted_cases = [
        ("", "schema_version"),
        ("schema_version=99\nkind=java\njava_version=21\n", "schema"),
        (
            "schema_version=1\nkind=rust\njava_version=21\n",
            "Tipo de projeto",
        ),
        (
            "schema_version=1\nkind=java\njava_version=7\n",
            "Versão Java",
        ),
        (
            "schema_version=1\nkind=java\njava_version=26\n",
            "Versão Java",
        ),
        (
            "schema_version=1\nkind=java\njava_version=corrompido21lixo\n",
            "Versão Java",
        ),
        (
            "schema_version=1\nkind=java\njava_version=21.0.10\n",
            "Versão Java",
        ),
        (
            "schema_version=1\nkind=java\njava_version=21\nchave_invalida=1\n",
            "Chave desconhecida",
        ),
        ("schema_version=1\nlinha_sem_igual\n", "Linha inválida"),
        (
            "schema_version=1\nkind=java\njava_version=21\nclasspath_count=1\nclasspath.0.kind=reference\n",
            "classpath.0.path",
        ),
        (
            "schema_version=1\nkind=java\njava_version=21\nclasspath_count=2\nclasspath.0.kind=reference\nclasspath.0.path=a.jar\n",
            "inconsistente",
        ),
        (
            "schema_version=1\nkind=java\njava_version=21\ndescription=quebrado\\",
            "escape incompleta",
        ),
        (
            "schema_version=1\nkind=java\njava_version=21\nclasspath_count=1\nclasspath.0.kind=copy_to_lib\nclasspath.0.path=../fora.jar\n",
            "..",
        ),
    ];

    for (raw, expected_fragment) in corrupted_cases {
        let err = deserialize_project_metadata(raw)
            .expect_err(&format!("esperado erro para payload corrompido: {raw:?}"));
        assert!(
            err.contains(expected_fragment),
            "erro '{err}' não contém '{expected_fragment}' para payload {raw:?}"
        );
    }

    // Arquivo corrompido em disco retorna Err em load_project_metadata.
    let project_dir = temp_project_dir("corrupted-disk");
    let meta_path = project_metadata_path(&project_dir);
    fs::create_dir_all(meta_path.parent().unwrap()).unwrap();
    fs::write(&meta_path, "conteudo_totalmente_corrompido").unwrap();
    assert!(load_project_metadata(&project_dir).is_err());

    // Arquivo acima do limite de tamanho é recusado antes da leitura.
    let oversized = "a".repeat((MAX_PROJECT_METADATA_BYTES as usize) + 64);
    fs::write(&meta_path, oversized).unwrap();
    let size_err = load_project_metadata(&project_dir).unwrap_err();
    assert!(size_err.contains("tamanho máximo"));

    // Validação bloqueia CopyToLib absoluto, root-relative, drive-relative, '.' e controle em jdk_home.
    for bad_rel in [r"C:\libs\abs.jar", r"\lib\evil.jar", r"C:evil.jar", "."] {
        let mut bad_copy = ProjectMetadata::default();
        bad_copy.classpath.push(ClasspathEntry::new(
            ClasspathEntryKind::CopyToLib,
            PathBuf::from(bad_rel),
        ));
        assert!(
            validate_project_metadata(&bad_copy).is_err(),
            "esperado erro para CopyToLib inseguro: {bad_rel:?}"
        );
    }

    assert_eq!(
        JavaVersionSpec::parse_exact_code("1.8"),
        Some(JavaVersionSpec::JAVA_8)
    );
    assert_eq!(
        JavaVersionSpec::parse_exact_code("8"),
        Some(JavaVersionSpec::JAVA_8)
    );
    assert_eq!(
        JavaVersionSpec::parse_exact_code("21"),
        Some(JavaVersionSpec::JAVA_21)
    );
    assert_eq!(
        JavaVersionSpec::parse_exact_code("25"),
        Some(JavaVersionSpec::JAVA_25)
    );
    assert_eq!(JavaVersionSpec::parse_exact_code("corrompido21lixo"), None);
    assert_eq!(JavaVersionSpec::parse_exact_code("21.0.10"), None);

    assert_eq!(ProjectKind::Java.display_name(), "Java");
    assert_eq!(ProjectKind::Maven.display_name(), "Maven");

    let bad_jdk = ProjectMetadata {
        jdk_home: Some(PathBuf::from("C:\\jdk\nmalicioso")),
        ..ProjectMetadata::default()
    };
    assert!(validate_project_metadata(&bad_jdk).is_err());

    let _ = fs::remove_dir_all(&project_dir);
}

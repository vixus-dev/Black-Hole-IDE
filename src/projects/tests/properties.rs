use super::*;
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, ProjectKind, ProjectPropertiesUpdate,
    apply_project_properties_update, detect_project_kind, load_project_metadata,
    load_project_properties,
};

#[test]
fn load_properties_detects_java_and_maven_even_without_project_dat() {
    let java_dir = temp_project_dir("props-detect-java");
    fs::create_dir_all(java_dir.join("src")).unwrap();
    let loaded_java = load_project_properties(&java_dir).unwrap();
    assert_eq!(loaded_java.kind, ProjectKind::Java);
    assert!(!loaded_java.has_pom_xml);
    assert!(!loaded_java.metadata_existed);

    let maven_dir = temp_project_dir("props-detect-maven");
    fs::write(maven_dir.join("pom.xml"), "<project></project>\n").unwrap();
    let loaded_maven = load_project_properties(&maven_dir).unwrap();
    assert_eq!(loaded_maven.kind, ProjectKind::Maven);
    assert!(loaded_maven.has_pom_xml);
    assert!(!loaded_maven.metadata_existed);
    assert_eq!(detect_project_kind(&maven_dir, None), ProjectKind::Maven);
}

#[test]
fn apply_properties_copies_and_cleans_copy_to_lib_jars_safely() {
    let root = temp_project_dir("props-cp-lib");
    let ext_dir = temp_project_dir("props-cp-ext");
    let jar_a = ext_dir.join("alpha.jar");
    let jar_b = ext_dir.join("beta.jar");
    let unmanaged_jar = root.join("lib").join("manual.jar");
    fs::create_dir_all(root.join("lib")).unwrap();
    fs::write(&jar_a, b"jar-a-bytes").unwrap();
    fs::write(&jar_b, b"jar-b-bytes").unwrap();
    fs::write(&unmanaged_jar, b"manual-jar").unwrap();

    // 1. Adiciona alpha.jar como CopyToLib e ext_dir como Reference
    let first = apply_project_properties_update(
        &root,
        &ProjectPropertiesUpdate {
            kind: ProjectKind::Java,
            java_version: JavaVersionSpec::JAVA_17,
            jdk_home: Some(PathBuf::from(r"C:\jdks\jdk-17")),
            description: Some("  Projeto atualizado  ".to_owned()),
            classpath: vec![
                ClasspathEntry::new(ClasspathEntryKind::CopyToLib, jar_a.clone()),
                ClasspathEntry::new(ClasspathEntryKind::Reference, ext_dir.clone()),
            ],
        },
    )
    .unwrap();

    assert_eq!(first.java_version, JavaVersionSpec::JAVA_17);
    assert_eq!(first.description.as_deref(), Some("Projeto atualizado"));
    assert_eq!(first.jdk_home, Some(PathBuf::from(r"C:\jdks\jdk-17")));
    assert_eq!(
        first.classpath,
        vec![
            ClasspathEntry::new(
                ClasspathEntryKind::CopyToLib,
                PathBuf::from("lib/alpha.jar")
            ),
            ClasspathEntry::new(ClasspathEntryKind::Reference, ext_dir.clone()),
        ]
    );
    assert!(root.join("lib/alpha.jar").is_file());
    assert!(unmanaged_jar.is_file());

    // 2. Preserva alpha.jar existente e adiciona beta.jar; depois remove alpha.jar
    let second = apply_project_properties_update(
        &root,
        &ProjectPropertiesUpdate {
            kind: ProjectKind::Java,
            java_version: JavaVersionSpec::JAVA_21,
            jdk_home: None,
            description: Some(String::new()),
            classpath: vec![ClasspathEntry::new(
                ClasspathEntryKind::CopyToLib,
                jar_b.clone(),
            )],
        },
    )
    .unwrap();

    assert_eq!(second.java_version, JavaVersionSpec::JAVA_21);
    assert_eq!(second.jdk_home, None);
    assert_eq!(second.description, None);
    assert_eq!(
        second.classpath,
        vec![ClasspathEntry::new(
            ClasspathEntryKind::CopyToLib,
            PathBuf::from("lib/beta.jar")
        )]
    );
    assert!(!root.join("lib/alpha.jar").exists());
    assert!(root.join("lib/beta.jar").is_file());
    assert!(
        unmanaged_jar.is_file(),
        "JAR manual fora de project.dat deve permanecer intacto"
    );

    let reloaded = load_project_metadata(&root).unwrap().unwrap();
    assert_eq!(reloaded, second);
}

#[test]
fn apply_properties_on_maven_preserves_pom_xml_byte_for_byte() {
    let root = temp_project_dir("props-maven-pom");
    let original_pom = "<project>\n  <!-- comentario preservado -->\n  <artifactId>demo</artifactId>\n</project>\n";
    let pom_path = root.join("pom.xml");
    fs::write(&pom_path, original_pom).unwrap();

    let saved = apply_project_properties_update(
        &root,
        &ProjectPropertiesUpdate {
            kind: ProjectKind::Maven,
            java_version: JavaVersionSpec::JAVA_21,
            jdk_home: None,
            description: Some("Descrição salva nos metadados da IDE".to_owned()),
            classpath: vec![ClasspathEntry::new(
                ClasspathEntryKind::Reference,
                PathBuf::from("ignored.jar"),
            )],
        },
    )
    .unwrap();

    assert_eq!(saved.kind, ProjectKind::Maven);
    assert_eq!(
        saved.description.as_deref(),
        Some("Descrição salva nos metadados da IDE")
    );
    assert!(saved.classpath.is_empty());
    assert_eq!(fs::read_to_string(&pom_path).unwrap(), original_pom);
}

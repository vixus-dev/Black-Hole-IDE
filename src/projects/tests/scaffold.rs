use super::super::scaffold::materialize_project_failing_after;
use super::*;
use std::fs;
use std::path::Path;

struct CustomMockProvider {
    files: Vec<PlannedFile>,
}

impl ProjectScaffoldProvider for CustomMockProvider {
    fn kind(&self) -> ProjectKind {
        ProjectKind::Java
    }

    fn plan_files(&self) -> Result<Vec<PlannedFile>, String> {
        Ok(self.files.clone())
    }
}

#[test]
fn project_name_validation_rejects_invalid_traversal_and_windows_reserved_names() {
    for valid in ["orbit-demo", "Meu Projeto Java", "app_v1.0", "Projeto25"] {
        assert_eq!(validate_project_name(valid).unwrap(), valid);
    }

    for invalid in [
        "",
        "   ",
        " leading",
        "trailing ",
        ".",
        "..",
        "a..b",
        ".oculto",
        "ponto.",
        "pasta/sub",
        r"pasta\sub",
        "nome:invalido",
        "nome*invalido",
        "nome?invalido",
        "nome\"invalido",
        "nome<invalido",
        "nome>invalido",
        "nome|invalido",
        "com\0nul",
        "com\nquebra",
        "CON",
        "con",
        "PRN",
        "AUX",
        "nul",
        "COM1",
        "com9",
        "LPT1",
        "lpt9",
        "con.java",
    ] {
        assert!(
            validate_project_name(invalid).is_err(),
            "esperado erro para nome de projeto inválido: {invalid:?}"
        );
    }

    let too_long = "a".repeat(MAX_PROJECT_NAME_LEN + 1);
    assert!(validate_project_name(&too_long).is_err());
}

#[test]
fn java_package_validation_handles_valid_segments_and_rejects_keywords_or_reserved() {
    assert_eq!(
        validate_java_package("com.gemini.inc").unwrap(),
        vec!["com", "gemini", "inc"]
    );
    assert_eq!(
        validate_java_package("br.com.empresa_1.$app2").unwrap(),
        vec!["br", "com", "empresa_1", "$app2"]
    );
    assert_eq!(validate_java_package("app").unwrap(), vec!["app"]);

    for invalid in [
        "",
        "   ",
        " com.app",
        "com.app ",
        ".com.app",
        "com.app.",
        "com..app",
        "com.1app",
        "com.my-app",
        "com.app!",
        "com._.app",
        "com.class.app",
        "public.app",
        "com.true.flag",
        "com.null.x",
        "com.con.app",
        "aux.demo",
        "com.lpt1.service",
    ] {
        assert!(
            validate_java_package(invalid).is_err(),
            "esperado erro para pacote Java inválido: {invalid:?}"
        );
    }
}

#[test]
fn destination_path_traversal_and_non_empty_directory_are_rejected() {
    let base = temp_project_dir("dest-checks");
    assert!(resolve_project_root(&base.join("../fora"), "ok").is_err());
    assert!(resolve_project_root(&base, "../fora").is_err());
    assert!(validate_target_dir_syntax(Path::new(r"C:\projetos\..\system")).is_err());
    assert!(validate_target_dir_syntax(Path::new("")).is_err());

    let valid_root = resolve_project_root(&base, "meu-app").unwrap();
    assert_eq!(valid_root, base.join("meu-app"));

    // Pasta já existente não vazia é rejeitada sem alterar nada.
    let non_empty = base.join("ocupada");
    fs::create_dir_all(&non_empty).unwrap();
    fs::write(non_empty.join("existente.txt"), "dados").unwrap();
    let cfg = JavaProjectConfig::simple("ocupada", JavaVersionSpec::JAVA_21);
    let err = scaffold_project(&non_empty, &cfg).unwrap_err();
    assert!(err.contains("não está vazia"), "erro inesperado: {err}");
    assert_eq!(
        fs::read_to_string(non_empty.join("existente.txt")).unwrap(),
        "dados"
    );

    // Pasta existente vazia é aceita.
    let empty_existing = base.join("vazia");
    fs::create_dir_all(&empty_existing).unwrap();
    let empty_cfg = JavaProjectConfig::simple("vazia", JavaVersionSpec::JAVA_21);
    scaffold_project(&empty_existing, &empty_cfg).unwrap();
    assert!(empty_existing.join("src/Main.java").is_file());

    // Caminho que aponta para um arquivo existente é rejeitado.
    let file_target = base.join("arquivo");
    fs::write(&file_target, "nao-sou-pasta").unwrap();
    assert!(scaffold_project(&file_target, &cfg).is_err());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn planned_files_validation_and_rollback_prevent_partial_state_on_disk() {
    let base = temp_project_dir("rollback");

    // Conflitos de plano em memória são rejeitados antes de qualquer escrita.
    let duplicate_plan = vec![
        PlannedFile::text("src/Main.java", "a"),
        PlannedFile::text("src/Main.java", "b"),
    ];
    assert!(validate_planned_files(&duplicate_plan).is_err());

    let traversal_plan = vec![PlannedFile::text("../escape.txt", "evil")];
    assert!(validate_planned_files(&traversal_plan).is_err());

    let mock_traversal = CustomMockProvider {
        files: traversal_plan,
    };
    assert_eq!(mock_traversal.kind(), ProjectKind::Java);
    assert!(plan_project_files(&mock_traversal).is_err());

    // Falha prévia por JAR ausente em BinaryCopy não deixa nem a pasta raiz criada.
    let missing_jar_root = base.join("projeto-sem-jar");
    let mut missing_jar_cfg =
        JavaProjectConfig::advanced("projeto-sem-jar", JavaVersionSpec::JAVA_21);
    missing_jar_cfg.classpath.push(ClasspathEntry::new(
        ClasspathEntryKind::CopyToLib,
        base.join("inexistente.jar"),
    ));
    let jar_err = scaffold_project(&missing_jar_root, &missing_jar_cfg).unwrap_err();
    assert!(jar_err.contains("não encontrado"), "erro: {jar_err}");
    assert!(!missing_jar_root.exists());

    // Falha no meio da materialização faz rollback completo removendo nova pasta raiz.
    let cfg = JavaProjectConfig::advanced("falha-meio", JavaVersionSpec::JAVA_21);
    let plan = plan_project_files(&cfg).unwrap();
    let new_root = base.join("falha-meio");
    let mid_err = materialize_project_failing_after(&new_root, &plan, 2).unwrap_err();
    assert!(mid_err.contains("simulada"));
    assert!(!new_root.exists());

    // Falha no meio quando a pasta destino pré-existia vazia limpa tudo dentro dela e preserva a pasta vazia.
    let existing_empty = base.join("preexistente-vazia");
    fs::create_dir_all(&existing_empty).unwrap();
    let mid_existing_err =
        materialize_project_failing_after(&existing_empty, &plan, 2).unwrap_err();
    assert!(mid_existing_err.contains("simulada"));
    assert!(existing_empty.is_dir());
    assert!(fs::read_dir(&existing_empty).unwrap().next().is_none());

    let _ = fs::remove_dir_all(&base);
}

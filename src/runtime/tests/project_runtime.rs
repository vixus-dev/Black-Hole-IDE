use super::*;
use crate::projects::{JavaVersionSpec, ProjectKind, ProjectMetadata, save_project_metadata};
use crate::runtime::build::write_javac_argfile;
use crate::runtime::project_config::resolve_project_runtime_config;
use crate::runtime::snapshot_meta::read_snapshot_meta;
use std::io::Read;

fn read_class_major_version(class_file: &Path) -> u16 {
    let mut file = fs::File::open(class_file).unwrap();
    let mut header = [0u8; 8];
    file.read_exact(&mut header).unwrap();
    assert_eq!(&header[0..4], &[0xCA, 0xFE, 0xBA, 0xBE]);
    u16::from_be_bytes([header[6], header[7]])
}

#[test]
fn project_jdk_precedence_and_isolation_do_not_alter_workspace_default_jdk() {
    let root = test_root("project-jdk-precedence");
    let proj_a = root.join("proj-a");
    let proj_b = root.join("proj-b");
    let proj_c = root.join("proj-c");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    fs::create_dir_all(proj_b.join("src")).unwrap();
    fs::create_dir_all(proj_c.join("src")).unwrap();

    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let real_jdk = coord.jdk_status().unwrap();
    let absent_ws_jdk = root.join("missing-workspace-jdk");
    let absent_proj_jdk = root.join("missing-project-jdk");

    // Precedência: project.jdk_home (manifesto) > project.dat > workspace.jdk_home > padrão.
    let mut meta_a = ProjectMetadata::new(ProjectKind::Java, JavaVersionSpec::JAVA_17);
    meta_a.jdk_home = Some(real_jdk.home.clone());
    save_project_metadata(&proj_a, &meta_a).unwrap();

    let cfg_manifest_wins = resolve_project_runtime_config(
        &ProjectKey::Directory(proj_a.clone()),
        Some(&absent_proj_jdk),
        Some(&absent_ws_jdk),
    )
    .unwrap();
    assert_eq!(
        cfg_manifest_wins.jdk_home_override.as_deref(),
        Some(absent_proj_jdk.as_path())
    );

    let cfg_dat_wins_over_ws = resolve_project_runtime_config(
        &ProjectKey::Directory(proj_a.clone()),
        None,
        Some(&absent_ws_jdk),
    )
    .unwrap();
    assert!(
        crate::documents::same_file_path(
            cfg_dat_wins_over_ws.jdk_home_override.as_deref().unwrap(),
            &real_jdk.home
        ),
        "esperado jdk_home de project.dat prevalecer sobre workspace.jdk_home"
    );

    // 1) Workspace JDK inválido, mas Projeto A tem jdk_home próprio em project.dat e Projeto C
    //    tem jdk_home próprio via WorkspaceProjectRef (set_project_jdk_homes).
    coord.set_custom_jdk_home_async(Some(absent_ws_jdk.clone()));
    assert!(wait_until(Duration::from_secs(5), || {
        matches!(coord.cached_jdk_status(), Some(Err(_)))
    }));

    coord.set_project_jdk_homes(vec![(proj_c.clone(), Some(real_jdk.home.clone()))]);

    let main_a = proj_a.join("src").join("MainA.java");
    fs::write(
        &main_a,
        r#"public class MainA {
    public static void main(String[] args) {
        System.out.println("PROJ_A_OK");
    }
}"#,
    )
    .unwrap();
    let main_c = proj_c.join("src").join("MainC.java");
    fs::write(
        &main_c,
        r#"public class MainC {
    public static void main(String[] args) {
        System.out.println("PROJ_C_OK");
    }
}"#,
    )
    .unwrap();

    let tree_a = read_project_tree(&proj_a).unwrap();
    let doc_a = Document::open(1, &main_a).unwrap();
    let pf_a = coord.prepare_run_preflight(&doc_a, std::slice::from_ref(&doc_a), &[tree_a]);
    let inst_a = coord.start_background_build_and_run(pf_a);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst_a),
            Some(RunState::Exited { code: 0 })
        )
    }));
    assert!(
        coord
            .instance_output(inst_a)
            .unwrap()
            .combined_text()
            .contains("PROJ_A_OK")
    );

    let tree_c = read_project_tree(&proj_c).unwrap();
    let doc_c = Document::open(2, &main_c).unwrap();
    let pf_c = coord.prepare_run_preflight(&doc_c, std::slice::from_ref(&doc_c), &[tree_c]);
    let inst_c = coord.start_background_build_and_run(pf_c);
    assert!(
        wait_until(Duration::from_secs(15), || {
            matches!(
                coord.instance_state(inst_c),
                Some(RunState::Exited { .. } | RunState::Failed { .. })
            )
        }),
        "timeout waiting inst_c: state={:?}",
        coord.instance_state(inst_c)
    );
    assert_eq!(
        coord.instance_state(inst_c),
        Some(RunState::Exited { code: 0 }),
        "inst_c failed: out={:?}",
        coord.instance_output(inst_c).map(|o| o.combined_text())
    );
    assert!(
        coord
            .instance_output(inst_c)
            .unwrap()
            .combined_text()
            .contains("PROJ_C_OK")
    );

    // O JDK do workspace (e dos demais projetos) permaneceu inalterado.
    assert_eq!(
        coord.custom_jdk_home().as_deref(),
        Some(absent_ws_jdk.as_path())
    );
    assert!(matches!(coord.cached_jdk_status(), Some(Err(_))));

    // 2) Agora o workspace usa o JDK válido, e Projeto B usa um jdk_home inválido próprio:
    //    Projeto B falha, enquanto o JDK padrão do workspace e Projeto A continuam válidos.
    coord.set_custom_jdk_home_async(None);
    assert!(wait_until(Duration::from_secs(5), || {
        matches!(coord.cached_jdk_status(), Some(Ok(_)))
    }));
    let mut meta_b = ProjectMetadata::new(ProjectKind::Java, JavaVersionSpec::JAVA_21);
    meta_b.jdk_home = Some(absent_proj_jdk);
    save_project_metadata(&proj_b, &meta_b).unwrap();

    let main_b = proj_b.join("src").join("MainB.java");
    fs::write(
        &main_b,
        "public class MainB { public static void main(String[] args) {} }",
    )
    .unwrap();
    let tree_b = read_project_tree(&proj_b).unwrap();
    let doc_b = Document::open(3, &main_b).unwrap();
    let pf_b = coord.prepare_run_preflight(&doc_b, std::slice::from_ref(&doc_b), &[tree_b]);
    let inst_b = coord.start_background_build_and_run(pf_b);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(coord.instance_state(inst_b), Some(RunState::Failed { .. }))
    }));
    assert!(matches!(coord.cached_jdk_status(), Some(Ok(_))));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn base_javac_applies_release_and_1_8_flags_validates_target_gt_jdk_and_invalidates_cache() {
    let root = test_root("java-release-flags");
    let argfile_jdk8 = root.join("javac-jdk8.args");
    let argfile_jdk21 = root.join("javac-jdk21.args");
    let dummy_classes = root.join("classes");

    write_javac_argfile(
        &argfile_jdk8,
        8,
        Some(JavaVersionSpec::JAVA_8),
        &dummy_classes,
        &[],
        &[],
        &[],
    )
    .unwrap();
    let content_jdk8 = fs::read_to_string(&argfile_jdk8).unwrap();
    assert!(content_jdk8.contains("-source 1.8"));
    assert!(content_jdk8.contains("-target 1.8"));
    assert!(!content_jdk8.contains("--release"));

    write_javac_argfile(
        &argfile_jdk21,
        21,
        Some(JavaVersionSpec::JAVA_8),
        &dummy_classes,
        &[],
        &[],
        &[],
    )
    .unwrap();
    let content_jdk21 = fs::read_to_string(&argfile_jdk21).unwrap();
    assert!(content_jdk21.contains("--release 8"));
    assert!(!content_jdk21.contains("-source 1.8"));

    // Compilação real com --release 8 (bytecode major = 52) e invalidação ao subir para --release 17 (61).
    let proj_dir = root.join("release-proj");
    let src_dir = proj_dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_file = src_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("REL_OK");
    }
}"#,
    )
    .unwrap();

    save_project_metadata(
        &proj_dir,
        &ProjectMetadata::new(ProjectKind::Java, JavaVersionSpec::JAVA_8),
    )
    .unwrap();

    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let jdk = coord.jdk_status().unwrap();
    assert!(
        jdk.major_version >= 17,
        "teste requer JDK 17+ para testar --release 8 e 17"
    );

    let tree = read_project_tree(&proj_dir).unwrap();
    let doc = Document::open(1, &main_file).unwrap();
    let pf1 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst1 = coord.start_background_build_and_run(pf1);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst1),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let snap1 = coord
        .cached_last_valid_snapshot(&ProjectKey::Directory(proj_dir.clone()))
        .unwrap();
    assert_eq!(
        read_class_major_version(&snap1.classes_dir.join("Main.class")),
        52
    );
    let meta1 = read_snapshot_meta(snap1.classes_dir.parent().unwrap()).unwrap();
    assert_eq!(meta1.java_release, Some(8));

    // Muda para Java 17 sem alterar o .java -> deve invalidar o cache e recompilar (major = 61).
    save_project_metadata(
        &proj_dir,
        &ProjectMetadata::new(ProjectKind::Java, JavaVersionSpec::JAVA_17),
    )
    .unwrap();

    let pf2 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst2 = coord.start_background_build_and_run(pf2);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst2),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let snap2 = coord
        .cached_last_valid_snapshot(&ProjectKey::Directory(proj_dir.clone()))
        .unwrap();
    assert_ne!(snap2.build_number, snap1.build_number);
    assert_eq!(
        read_class_major_version(&snap2.classes_dir.join("Main.class")),
        61
    );
    let meta2 = read_snapshot_meta(snap2.classes_dir.parent().unwrap()).unwrap();
    assert_eq!(meta2.java_release, Some(17));

    // Se a versão alvo (25) for maior que o JDK efetivo (ex.: 21), deve falhar com erro claro.
    if jdk.major_version < 25 {
        save_project_metadata(
            &proj_dir,
            &ProjectMetadata::new(ProjectKind::Java, JavaVersionSpec::JAVA_25),
        )
        .unwrap();
        let pf3 = coord.prepare_run_preflight(&doc, std::slice::from_ref(&doc), &[tree]);
        let inst3 = coord.start_background_build_and_run(pf3);
        assert!(wait_until(Duration::from_secs(10), || {
            matches!(coord.instance_state(inst3), Some(RunState::Failed { .. }))
        }));
        let out = coord.instance_output(inst3).unwrap().combined_text();
        assert!(
            out.contains("Java 25") && out.contains("maior que a versão suportada"),
            "erro esperado sobre versão alvo > JDK, obtido: {out}"
        );
    }

    let _ = fs::remove_dir_all(&root);
}

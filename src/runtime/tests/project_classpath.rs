use super::build_test_jar_with_release;
use super::*;
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, ProjectKind, ProjectMetadata,
    save_project_metadata,
};
use crate::runtime::project_config::resolve_project_runtime_config;

#[test]
fn project_lib_jars_and_metadata_classpath_compile_run_and_invalidate_cache_on_add_edit_remove() {
    let root = test_root("project-classpath-e2e");
    let proj_dir = root.join("cp-proj");
    let src_dir = proj_dir.join("src").join("app");
    let lib_dir = proj_dir.join("lib");
    let ext_classes_dir = root.join("ext-classes");
    let ext_pkg_dir = ext_classes_dir.join("extcls");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&lib_dir).unwrap();
    fs::create_dir_all(&ext_pkg_dir).unwrap();

    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let jdk = coord.jdk_status().unwrap();

    // 1) JAR descoberto automaticamente em <projeto>/lib/greeter.jar
    let lib_jar = lib_dir.join("greeter.jar");
    build_test_jar_with_release(
        &jdk,
        &root.join("jar-v1"),
        &lib_jar,
        "extlib",
        "Greeter.java",
        r#"package extlib;
public final class Greeter {
    public static String greet() { return "JAR_V1"; }
}"#,
    );

    // 2) Diretório com .class declarado em ProjectMetadata.classpath
    let helper_java = root.join("Helper.java");
    fs::write(
        &helper_java,
        r#"package extcls;
public final class Helper {
    public static String tag() { return "DIR_V1"; }
}"#,
    )
    .unwrap();
    assert!(
        std::process::Command::new(&jdk.javac_bin)
            .args(["-encoding", "UTF-8", "-d"])
            .arg(&ext_classes_dir)
            .arg(&helper_java)
            .status()
            .unwrap()
            .success()
    );

    // 3) JAR adicional referenciado via ProjectMetadata.classpath
    let ref_jar = root.join("refs").join("extra.jar");
    build_test_jar_with_release(
        &jdk,
        &root.join("ref-jar-v1"),
        &ref_jar,
        "extref",
        "RefUtil.java",
        r#"package extref;
public final class RefUtil {
    public static String label() { return "REF_V1"; }
}"#,
    );

    let mut meta = ProjectMetadata::new(ProjectKind::Java, JavaVersionSpec::JAVA_17);
    meta.classpath.push(ClasspathEntry::new(
        ClasspathEntryKind::Reference,
        ext_classes_dir.clone(),
    ));
    meta.classpath.push(ClasspathEntry::new(
        ClasspathEntryKind::Reference,
        ref_jar.clone(),
    ));
    // Inclui também entrada duplicada em lib/ para validar deduplicação.
    meta.classpath.push(ClasspathEntry::new(
        ClasspathEntryKind::CopyToLib,
        "lib/greeter.jar",
    ));
    save_project_metadata(&proj_dir, &meta).unwrap();

    let main_file = src_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"package app;
import extlib.Greeter;
import extcls.Helper;
import extref.RefUtil;
public class Main {
    public static void main(String[] args) {
        System.out.println(Greeter.greet() + "|" + Helper.tag() + "|" + RefUtil.label());
    }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&proj_dir).unwrap();
    let doc = Document::open(1, &main_file).unwrap();

    // Execução 1: compila com lib/greeter.jar + ext-classes + refs/extra.jar.
    let pf1 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    assert!(
        pf1.last_valid_snapshot.is_none(),
        "prepare_run_preflight não deve varrer disco"
    );
    let inst1 = coord.start_background_build_and_run(pf1);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst1),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out1 = coord.instance_output(inst1).unwrap().combined_text();
    assert!(out1.contains("JAR_V1|DIR_V1|REF_V1"), "out1={out1}");
    let snap1 = coord
        .cached_last_valid_snapshot(&ProjectKey::Directory(proj_dir.clone()))
        .unwrap();
    let greeter_matches = snap1
        .extra_classpath
        .iter()
        .filter(|p| crate::documents::same_file_path(p, &lib_jar))
        .count();
    assert_eq!(greeter_matches, 1, "classpath deve ser deduplicado");

    // Execução 2 sem mudanças: reutiliza cache exatamente no mesmo build_number.
    let pf2 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst2 = coord.start_background_build_and_run(pf2);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(inst2),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let snap2 = coord
        .cached_last_valid_snapshot(&ProjectKey::Directory(proj_dir.clone()))
        .unwrap();
    assert_eq!(snap2.build_number, snap1.build_number);

    // Edição do JAR em lib/ (JAR_V1 -> JAR_V2): deve invalidar cache e refletir nova saída.
    std::thread::sleep(Duration::from_millis(40));
    build_test_jar_with_release(
        &jdk,
        &root.join("jar-v2"),
        &lib_jar,
        "extlib",
        "Greeter.java",
        r#"package extlib;
public final class Greeter {
    public static String greet() { return "JAR_V2"; }
}"#,
    );

    let pf3 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst3 = coord.start_background_build_and_run(pf3);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst3),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out3 = coord.instance_output(inst3).unwrap().combined_text();
    assert!(out3.contains("JAR_V2|DIR_V1|REF_V1"), "out3={out3}");
    let snap3 = coord
        .cached_last_valid_snapshot(&ProjectKey::Directory(proj_dir.clone()))
        .unwrap();
    assert_ne!(snap3.build_number, snap1.build_number);

    // Adição de novo JAR em lib/: deve invalidar o cache novamente.
    let added_jar = lib_dir.join("added.jar");
    build_test_jar_with_release(
        &jdk,
        &root.join("jar-added"),
        &added_jar,
        "extadded",
        "Added.java",
        "package extadded; public class Added {}",
    );
    let pf4 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst4 = coord.start_background_build_and_run(pf4);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst4),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let snap4 = coord
        .cached_last_valid_snapshot(&ProjectKey::Directory(proj_dir.clone()))
        .unwrap();
    assert_ne!(snap4.build_number, snap3.build_number);
    assert!(
        snap4
            .extra_classpath
            .iter()
            .any(|p| crate::documents::same_file_path(p, &added_jar))
    );

    // Remoção do JAR greeter.jar: deve invalidar o cache e falhar a compilação ao tentar usar Greeter.
    fs::remove_file(&lib_jar).unwrap();
    let pf5 = coord.prepare_run_preflight(&doc, std::slice::from_ref(&doc), &[tree]);
    let inst5 = coord.start_background_build_and_run(pf5);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(coord.instance_state(inst5), Some(RunState::Failed { .. }))
    }));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn project_classpath_sanitizes_jar_directory_and_rejects_symlinks_and_preflight_stays_in_memory() {
    let root = test_root("project-cp-sanitize");
    let proj_dir = root.join("proj");
    let src_dir = proj_dir.join("src");
    let lib_dir = proj_dir.join("lib");
    let ext_jar_dir = root.join("ext-jar-dir");
    let empty_dir = root.join("empty-dir");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&lib_dir).unwrap();
    fs::create_dir_all(&ext_jar_dir).unwrap();
    fs::create_dir_all(&empty_dir).unwrap();

    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let jdk = coord.jdk_status().unwrap();

    let valid_jar = ext_jar_dir.join("dirjar.jar");
    build_test_jar_with_release(
        &jdk,
        &root.join("dirjar-build"),
        &valid_jar,
        "extdir",
        "DirApi.java",
        "package extdir; public class DirApi {}",
    );
    let outside_jar = root.join("outside.jar");
    fs::write(&outside_jar, b"PK\x05\x06").unwrap();

    #[cfg(windows)]
    {
        let link_in_lib = lib_dir.join("linked.jar");
        let _ = std::os::windows::fs::symlink_file(&outside_jar, &link_in_lib);
    }

    let mut meta = ProjectMetadata::new(ProjectKind::Java, JavaVersionSpec::JAVA_21);
    meta.classpath.push(ClasspathEntry::new(
        ClasspathEntryKind::Reference,
        ext_jar_dir.clone(),
    ));
    meta.classpath.push(ClasspathEntry::new(
        ClasspathEntryKind::Reference,
        empty_dir.clone(),
    ));
    save_project_metadata(&proj_dir, &meta).unwrap();

    let cfg = resolve_project_runtime_config(&ProjectKey::Directory(proj_dir.clone()), None, None)
        .unwrap();
    assert_eq!(
        cfg.project_classpath.len(),
        1,
        "cp={:?}",
        cfg.project_classpath
    );
    assert!(crate::documents::same_file_path(
        &cfg.project_classpath[0],
        &valid_jar
    ));

    // prepare_run_preflight continua estritamente em memória mesmo com project.dat + lib/ + target/classes.
    let main_file = src_dir.join("Main.java");
    fs::write(
        &main_file,
        "public class Main { public static void main(String[] a) {} }",
    )
    .unwrap();
    let target_classes = proj_dir.join("target").join("classes");
    fs::create_dir_all(&target_classes).unwrap();
    let tree = read_project_tree(&proj_dir).unwrap();
    let doc = Document::open(1, &main_file).unwrap();
    let pf = coord.prepare_run_preflight(&doc, std::slice::from_ref(&doc), &[tree]);
    assert!(pf.last_valid_snapshot.is_none());

    let _ = fs::remove_dir_all(&root);
}

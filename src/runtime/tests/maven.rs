use super::*;

#[test]
fn maven_pom_triggers_official_maven_build_and_runs_class() {
    let root = test_root("maven-official");
    fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(
        root.join("pom.xml"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
    <modelVersion>4.0.0</modelVersion>
    <groupId>local.test</groupId>
    <artifactId>maven-official-test</artifactId>
    <version>1.0.0</version>
    <properties>
        <maven.compiler.release>21</maven.compiler.release>
        <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
    </properties>
</project>"#,
    )
    .unwrap();
    let app_path = root.join("src/main/java/demo/MavenApp.java");
    fs::write(
        &app_path,
        r#"package demo;
public class MavenApp {
    public static void main(String[] args) {
        System.out.println("MAVEN_OFFICIAL_OK");
    }
}"#,
    )
    .unwrap();
    // Arquivo quebrado fora do escopo Maven
    fs::write(root.join("docs/Broken.java"), "INVALID {{{").unwrap();

    let tree = read_project_tree(&root).unwrap();
    let doc = Document::open(1, &app_path).unwrap();
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let plan = coord
        .plan_run(
            &doc,
            std::slice::from_ref(&doc),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    assert!(matches!(plan.build_mode, BuildMode::Maven { .. }));

    let inst = coord.start_build_and_run(plan);
    assert!(wait_until(Duration::from_secs(30), || {
        matches!(
            coord.instance_state(inst),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out = coord.instance_output(inst).unwrap().combined_text();
    assert!(out.contains("MAVEN_OFFICIAL_OK"), "Output: {out}");
}

#[test]
fn parse_maven_compiler_error_format() {
    let stderr = "[ERROR] /C:/proj/src/main/java/Main.java:[12,24] ';' expected\n";
    let diags = parse_javac_diagnostics(stderr);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].line, Some(12));
    assert_eq!(diags[0].column, Some(24));
    assert_eq!(diags[0].message, "';' expected");
    assert!(
        diags[0]
            .file
            .as_ref()
            .unwrap()
            .to_string_lossy()
            .ends_with("Main.java")
    );
}

#[test]
fn base_engine_reuses_snapshot_instantly_and_compiles_incrementally_on_single_edit() {
    let root = test_root("incremental-cache");
    fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
    let main_path = root.join("src/main/java/demo/Main.java");
    let helper_path = root.join("src/main/java/demo/Helper.java");
    fs::write(
        &main_path,
        r#"package demo;
public class Main {
    public static void main(String[] args) {
        System.out.println("VAL=" + Helper.value());
    }
}"#,
    )
    .unwrap();
    fs::write(
        &helper_path,
        r#"package demo;
public class Helper {
    public static String value() { return "V1"; }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&root).unwrap();
    let doc = Document::open(1, &main_path).unwrap();
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));

    // 1ª execução: build completo
    let plan1 = coord
        .plan_run(
            &doc,
            std::slice::from_ref(&doc),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst1 = coord.start_build_and_run(plan1);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst1),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out1 = coord.instance_output(inst1).unwrap().combined_text();
    assert!(out1.contains("VAL=V1"), "Out1: {out1}");

    // 2ª execução sem alterações: cache instantâneo (0ms de javac)
    let plan2 = coord
        .plan_run(
            &doc,
            std::slice::from_ref(&doc),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst2 = coord.start_build_and_run(plan2);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(inst2),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out2 = coord.instance_output(inst2).unwrap().combined_text();
    assert!(out2.contains("Cache válido"), "Out2: {out2}");
    assert!(out2.contains("VAL=V1"), "Out2: {out2}");

    // 3ª execução alterando apenas Helper.java: compilação incremental (1 de 2)
    fs::write(
        &helper_path,
        r#"package demo;
public class Helper {
    public static String value() { return "V2"; }
}"#,
    )
    .unwrap();
    let plan3 = coord
        .plan_run(
            &doc,
            std::slice::from_ref(&doc),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst3 = coord.start_build_and_run(plan3);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst3),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out3 = coord.instance_output(inst3).unwrap().combined_text();
    assert!(
        out3.contains("Compilação incremental: 1 de 2"),
        "Out3: {out3}"
    );
    assert!(out3.contains("VAL=V2"), "Out3: {out3}");
}

#[test]
fn maven_incremental_javac_skips_mvn_and_invalidates_on_resource_edits() {
    let root = test_root("maven-inc-resources");
    fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
    fs::create_dir_all(root.join("src/main/resources")).unwrap();
    fs::write(
        root.join("pom.xml"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
    <modelVersion>4.0.0</modelVersion>
    <groupId>local.test</groupId>
    <artifactId>maven-inc-res-test</artifactId>
    <version>1.0.0</version>
    <properties>
        <maven.compiler.release>21</maven.compiler.release>
        <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
    </properties>
</project>"#,
    )
    .unwrap();
    let main_path = root.join("src/main/java/demo/App.java");
    let helper_path = root.join("src/main/java/demo/Helper.java");
    let res_path = root.join("src/main/resources/banner.txt");
    fs::write(&res_path, "RES_V1").unwrap();
    fs::write(
        &main_path,
        r#"package demo;
import java.nio.charset.StandardCharsets;
public class App {
    public static void main(String[] args) throws Exception {
        try (var in = App.class.getResourceAsStream("/banner.txt")) {
            String res = new String(in.readAllBytes(), StandardCharsets.UTF_8).trim();
            System.out.println("H=" + Helper.tag() + "|R=" + res);
        }
    }
}"#,
    )
    .unwrap();
    fs::write(
        &helper_path,
        r#"package demo;
public class Helper {
    public static String tag() { return "V1"; }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&root).unwrap();
    let doc = Document::open(1, &main_path).unwrap();
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));

    // 1) Initial Maven build
    let pre1 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst1 = coord.start_background_build_and_run(pre1);
    assert!(wait_until(Duration::from_secs(30), || {
        matches!(
            coord.instance_state(inst1),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out1 = coord.instance_output(inst1).unwrap().combined_text();
    assert!(out1.contains("H=V1|R=RES_V1"), "Out1: {out1}");

    // 2) Edit only Helper.java -> must take incremental Maven javac path without invoking mvn
    thread::sleep(Duration::from_millis(30));
    fs::write(
        &helper_path,
        r#"package demo;
public class Helper {
    public static String tag() { return "V2"; }
}"#,
    )
    .unwrap();
    let pre2 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst2 = coord.start_background_build_and_run(pre2);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst2),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out2 = coord.instance_output(inst2).unwrap().combined_text();
    assert!(
        out2.contains("Compilação incremental Maven (javac)"),
        "Out2: {out2}"
    );
    assert!(out2.contains("H=V2|R=RES_V1"), "Out2: {out2}");

    // 3) Edit only src/main/resources/banner.txt -> must invalidate cache and pick up RES_V2
    thread::sleep(Duration::from_millis(30));
    fs::write(&res_path, "RES_V2_UPDATED").unwrap();
    let pre3 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst3 = coord.start_background_build_and_run(pre3);
    assert!(wait_until(Duration::from_secs(30), || {
        matches!(
            coord.instance_state(inst3),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out3 = coord.instance_output(inst3).unwrap().combined_text();
    assert!(
        !out3.contains("Cache válido"),
        "Resource edit must invalidate in-memory cache: {out3}"
    );
    assert!(out3.contains("H=V2|R=RES_V2_UPDATED"), "Out3: {out3}");
}

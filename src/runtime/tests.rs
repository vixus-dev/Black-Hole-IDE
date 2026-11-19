use super::java_source::{collect_java_files_recursive, parse_package_name};
use super::*;
use crate::documents::{Document, read_project_tree};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn test_root(label: &str) -> PathBuf {
    let seq = next_sequence();
    let dir = std::env::current_dir()
        .unwrap()
        .join("target/runtime-tests")
        .join(format!("{label}-{}-{seq}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    jvm_safe_path(&dir)
}

fn wait_until<F>(timeout: Duration, mut condition: F) -> bool
where
    F: FnMut() -> bool,
{
    let start = Instant::now();
    while start.elapsed() < timeout {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    condition()
}

#[test]
fn jvm_safe_path_strips_windows_verbatim_prefix() {
    let verbatim = Path::new(r"\\?\C:\Users\vixus\Desktop\Main.java");
    assert_eq!(
        jvm_safe_path(verbatim),
        PathBuf::from(r"C:\Users\vixus\Desktop\Main.java")
    );
    let unc = Path::new(r"\\?\UNC\server\share\Main.java");
    assert_eq!(
        jvm_safe_path(unc),
        PathBuf::from(r"\\server\share\Main.java")
    );
}

#[test]
fn invalid_jdk_home_returns_clear_actionable_error() {
    let missing = test_root("invalid-jdk").join("absent-jdk");
    let err = validate_jdk_home(&missing).unwrap_err();
    assert!(err.contains("JDK 21"));
}

#[test]
fn parse_package_name_rejects_path_traversal_and_invalid_segments() {
    assert_eq!(
        parse_package_name("package dev.blackhole.orbit;\npublic class Main {}"),
        Some("dev.blackhole.orbit".to_owned())
    );
    assert_eq!(parse_package_name("package .evil;\nclass Main {}"), None);
    assert_eq!(parse_package_name("package ..evil;\nclass Main {}"), None);
    assert_eq!(
        parse_package_name(r"package C:\evil.dir;\nclass Main {}"),
        None
    );
    assert_eq!(parse_package_name("package dev/evil;\nclass Main {}"), None);
}

#[test]
fn ca_core_04_and_07_in_memory_orbit_demo_utf8_prompt_without_newline_and_stdin() {
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    assert!(coord.jdk_status().is_ok());

    let docs = vec![
        Document::sample(
            1,
            "Main.java",
            r#"package dev.blackhole.orbit;
import java.util.Scanner;
public class Main {
    public static void main(String[] args) {
        var scanner = new Scanner(System.in);
        var greeter = new Greeter("Black Hole");
        System.out.println(greeter.welcome());
        System.out.print("Como você se chama? ");
        String name = scanner.nextLine();
        System.out.printf("Bem-vindo à sua órbita, %s!%n", name);
        System.err.println("Diagnóstico UTF-8: ação concluída");
    }
}"#,
        ),
        Document::sample(
            2,
            "Greeter.java",
            r#"package dev.blackhole.orbit;
public record Greeter(String workspace) {
    public String welcome() {
        return "Sua próxima ideia começa em " + workspace + ".";
    }
}"#,
        ),
    ];

    let plan = coord.plan_run(&docs[0], &docs, &[]).unwrap();
    let instance_id = coord.start_build_and_run(plan);

    // Prompt without '\n' must appear before sending stdin!
    let saw_prompt = wait_until(Duration::from_secs(15), || {
        coord
            .instance_output(instance_id)
            .is_some_and(|out| out.combined_text().contains("Como você se chama? "))
    });
    assert!(
        saw_prompt,
        "Output so far: {:?}",
        coord
            .instance_output(instance_id)
            .map(|o| o.combined_text())
    );

    coord
        .send_stdin_line(instance_id, "João Conceição")
        .unwrap();

    let finished = wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(instance_id),
            Some(RunState::Exited { code: 0 })
        )
    });
    assert!(finished, "State: {:?}", coord.instance_state(instance_id));

    let text = coord.instance_output(instance_id).unwrap().combined_text();
    assert!(text.contains("Sua próxima ideia começa em Black Hole."));
    assert!(text.contains("Bem-vindo à sua órbita, João Conceição!"));
    assert!(text.contains("Diagnóstico UTF-8: ação concluída"));
}

#[test]
fn ca_core_05_and_06_compile_error_preserves_previous_snapshot_and_hides_class_files() {
    let root = test_root("proj-v1-v2");
    let main_path = root.join("Main.java");
    fs::write(
        &main_path,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("SNAPSHOT_V1_OK");
    }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&root).unwrap();
    let doc_v1 = Document::open(1, &main_path).unwrap();
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));

    let plan_v1 = coord
        .plan_run(
            &doc_v1,
            std::slice::from_ref(&doc_v1),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst_v1 = coord.start_build_and_run(plan_v1);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst_v1),
            Some(RunState::Exited { code: 0 })
        )
    }));
    assert!(
        coord
            .instance_output(inst_v1)
            .unwrap()
            .combined_text()
            .contains("SNAPSHOT_V1_OK")
    );

    // Verify no .class or .black-hole appears in explorer tree
    let refreshed_tree = read_project_tree(&root).unwrap();
    assert_eq!(refreshed_tree.children.len(), 1);
    assert_eq!(refreshed_tree.children[0].name, "Main.java");

    let snap_v1 = coord
        .last_valid_snapshot(&ProjectKey::Directory(jvm_safe_path(&root)))
        .expect("snapshot V1 should be recorded");

    // Now break compilation in V2 on disk
    fs::write(&main_path, "public class Main { ERRO_DE_SINTAXE }").unwrap();
    let doc_v2 = Document::open(1, &main_path).unwrap();
    let plan_v2 = coord
        .plan_run(
            &doc_v2,
            std::slice::from_ref(&doc_v2),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst_v2 = coord.start_build_and_run(plan_v2);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(coord.instance_state(inst_v2), Some(RunState::Failed { .. }))
    }));

    let events = coord.poll_events();
    assert!(events.iter().any(|ev| matches!(
        ev,
        RuntimeEvent::BuildFailed {
            diagnostics,
            preserved_snapshot: Some(s),
            ..
        } if !diagnostics.is_empty() && s.id == snap_v1.id
    )));

    // Explicitly run preserved V1 snapshot (INV-04 option "Última compilação válida")
    let inst_fallback = coord.start_snapshot_run(snap_v1.id).unwrap();
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(inst_fallback),
            Some(RunState::Exited { code: 0 })
        )
    }));
    assert!(
        coord
            .instance_output(inst_fallback)
            .unwrap()
            .combined_text()
            .contains("SNAPSHOT_V1_OK")
    );
}

#[test]
fn ca_core_08_concurrent_instances_lazy_classloading_and_isolated_stop() {
    let root = test_root("coexistence");
    let main_path = root.join("Main.java");
    let helper_path = root.join("LazyHelper.java");

    fs::write(
        &main_path,
        r#"import java.util.Scanner;
public class Main {
    public static void main(String[] args) throws Exception {
        System.out.print("READY_WAIT ");
        Scanner sc = new Scanner(System.in);
        String cmd = sc.nextLine();
        Class<?> c = Class.forName("LazyHelper");
        System.out.println("LOADED=" + c.getMethod("tag").invoke(null) + ":" + cmd);
    }
}"#,
    )
    .unwrap();
    fs::write(
        &helper_path,
        r#"public class LazyHelper {
    public static String tag() { return "VERSION_A"; }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&root).unwrap();
    let doc_main = Document::open(1, &main_path).unwrap();
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));

    // Start Instance A (VERSION_A)
    let plan_a = coord
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst_a = coord.start_build_and_run(plan_a);
    assert!(wait_until(Duration::from_secs(15), || {
        coord
            .instance_output(inst_a)
            .is_some_and(|o| o.combined_text().contains("READY_WAIT "))
    }));

    // Modify LazyHelper on disk to VERSION_B and start Instance B while A is still waiting on stdin!
    fs::write(
        &helper_path,
        r#"public class LazyHelper {
    public static String tag() { return "VERSION_B"; }
}"#,
    )
    .unwrap();
    let plan_b = coord
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst_b = coord.start_build_and_run(plan_b);
    assert!(wait_until(Duration::from_secs(15), || {
        coord
            .instance_output(inst_b)
            .is_some_and(|o| o.combined_text().contains("READY_WAIT "))
    }));

    // Stop Instance B explicitly; Instance A must remain alive and load VERSION_A via Class.forName!
    coord.stop_instance(inst_b);
    assert!(wait_until(Duration::from_secs(5), || {
        matches!(coord.instance_state(inst_b), Some(RunState::StoppedByUser))
    }));

    coord.send_stdin_line(inst_a, "GO_A").unwrap();
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(inst_a),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out_a = coord.instance_output(inst_a).unwrap().combined_text();
    assert!(out_a.contains("LOADED=VERSION_A:GO_A"), "Output A: {out_a}");
}

#[test]
fn stdin_wait_pauses_program_timer_and_retracts_on_finish() {
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let docs = vec![Document::sample(
        1,
        "Main.java",
        r#"import java.util.Scanner;
public class Main {
    public static void main(String[] args) {
        Scanner sc = new Scanner(System.in);
        System.out.print("INPUT_PROMPT ");
        String v = sc.nextLine();
        System.out.println("GOT=" + v);
    }
}"#,
    )];

    let plan = coord.plan_run(&docs[0], &docs, &[]).unwrap();
    let inst_id = coord.start_build_and_run(plan);

    let waiting = wait_until(Duration::from_secs(15), || {
        coord
            .instance_timing(inst_id)
            .is_some_and(|t| t.waiting_for_input)
    });
    assert!(
        waiting,
        "instance should report waiting_for_input while blocked on Scanner.nextLine()"
    );

    let t_before = coord.instance_timing(inst_id).unwrap();
    thread::sleep(Duration::from_millis(350));
    let t_during = coord.instance_timing(inst_id).unwrap();

    assert!(t_during.waiting_for_input);
    assert!(
        t_during.real_elapsed >= t_before.real_elapsed + Duration::from_millis(250),
        "real_elapsed should advance while waiting for input: before={:?}, during={:?}",
        t_before.real_elapsed,
        t_during.real_elapsed
    );
    assert!(
        t_during.program_elapsed <= t_before.program_elapsed + Duration::from_millis(40),
        "program_elapsed should pause while waiting for input: before={:?}, during={:?}",
        t_before.program_elapsed,
        t_during.program_elapsed
    );

    coord.send_stdin_line(inst_id, "ok").unwrap();
    let finished = wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(inst_id),
            Some(RunState::Exited { code: 0 })
        )
    });
    assert!(finished);

    let t_final = coord.instance_timing(inst_id).unwrap();
    assert!(t_final.finished);
    assert!(
        !t_final.waiting_for_input,
        "waiting_for_input must be false after exit"
    );
    assert!(
        t_final.real_elapsed > t_final.program_elapsed + Duration::from_millis(200),
        "final real_elapsed should exceed program_elapsed by at least the input wait duration: {:?}",
        t_final
    );
}

#[test]
fn collect_java_files_ignores_dot_folders_like_github() {
    let root = std::env::current_dir()
        .unwrap()
        .join("target/runtime-dot-tests")
        .join(format!("{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
    fs::create_dir_all(root.join(".github/skills/java-example")).unwrap();
    fs::create_dir_all(root.join(".vscode")).unwrap();
    fs::write(
        root.join("src/main/java/demo/App.java"),
        "package demo; public class App {}",
    )
    .unwrap();
    fs::write(
        root.join(".github/skills/java-example/BrokenSkill.java"),
        "invalid java syntax {{{",
    )
    .unwrap();
    fs::write(root.join(".vscode/Temp.java"), "class Temp {}").unwrap();

    let mut out = Vec::new();
    collect_java_files_recursive(&root, 0, &mut out).unwrap();
    assert_eq!(out.len(), 1);
    assert!(out[0].ends_with("App.java"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn base_engine_ignores_other_folders_and_unrelated_broken_java_via_sourcepath() {
    let root = test_root("base-engine-focused");
    fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
    fs::create_dir_all(root.join("docs/samples")).unwrap();
    fs::create_dir_all(root.join("examples")).unwrap();
    fs::create_dir_all(root.join(".github/skills")).unwrap();

    let app_path = root.join("src/main/java/demo/App.java");
    fs::write(
        &app_path,
        r#"package demo;
public class App {
    public static void main(String[] args) {
        System.out.println("BASE_ENGINE_OK:" + Helper.msg());
    }
}"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main/java/demo/Helper.java"),
        r#"package demo;
public class Helper {
    public static String msg() { return "FOCUSED"; }
}"#,
    )
    .unwrap();
    // Arquivo quebrado na mesma source root mas NÃO referenciado por App.java
    fs::write(
        root.join("src/main/java/demo/BrokenUnrelated.java"),
        "package demo; public class BrokenUnrelated { SINTAXE_INVALIDA !!! }",
    )
    .unwrap();
    // Arquivos quebrados em pastas externas
    fs::write(root.join("docs/samples/Bad.java"), "INVALID {{{").unwrap();
    fs::write(root.join("examples/BadExample.java"), "INVALID {{{").unwrap();
    fs::write(root.join(".github/skills/Skill.java"), "INVALID {{{").unwrap();

    let tree = read_project_tree(&root).unwrap();
    let doc = Document::open(1, &app_path).unwrap();
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let plan = coord
        .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
        .unwrap();
    assert!(matches!(plan.build_mode, BuildMode::BaseJavac { .. }));

    let inst = coord.start_build_and_run(plan);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(coord.instance_state(inst), Some(RunState::Exited { code: 0 }))
    }));
    let out = coord.instance_output(inst).unwrap().combined_text();
    assert!(out.contains("BASE_ENGINE_OK:FOCUSED"), "Output: {out}");
}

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
        .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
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
        .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
        .unwrap();
    let inst1 = coord.start_build_and_run(plan1);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(coord.instance_state(inst1), Some(RunState::Exited { code: 0 }))
    }));
    let out1 = coord.instance_output(inst1).unwrap().combined_text();
    assert!(out1.contains("VAL=V1"), "Out1: {out1}");

    // 2ª execução sem alterações: cache instantâneo (0ms de javac)
    let plan2 = coord
        .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
        .unwrap();
    let inst2 = coord.start_build_and_run(plan2);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(coord.instance_state(inst2), Some(RunState::Exited { code: 0 }))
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
        .plan_run(&doc, std::slice::from_ref(&doc), std::slice::from_ref(&tree))
        .unwrap();
    let inst3 = coord.start_build_and_run(plan3);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(coord.instance_state(inst3), Some(RunState::Exited { code: 0 }))
    }));
    let out3 = coord.instance_output(inst3).unwrap().combined_text();
    assert!(out3.contains("Compilação incremental: 1 de 2"), "Out3: {out3}");
    assert!(out3.contains("VAL=V2"), "Out3: {out3}");
}

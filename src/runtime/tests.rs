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
        .plan_run(
            &doc,
            std::slice::from_ref(&doc),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    assert!(matches!(plan.build_mode, BuildMode::BaseJavac { .. }));

    let inst = coord.start_build_and_run(plan);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst),
            Some(RunState::Exited { code: 0 })
        )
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
fn background_preflight_builds_and_tracks_output_revision_without_redundant_clones() {
    let root = test_root("bg-preflight");
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_path = src_dir.join("Main.java");
    fs::write(
        &main_path,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("BG_OK_LINE_1");
        System.out.println("BG_OK_LINE_2");
    }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&root).unwrap();
    let doc = Document::open(1, &main_path).unwrap();
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));

    let preflight = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    assert!(preflight.dirty_doc_ids.is_empty());
    assert_eq!(preflight.open_java_docs.len(), 1);

    let inst = coord.start_background_build_and_run(preflight);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst),
            Some(RunState::Exited { code: 0 })
        )
    }));

    let first_snap = coord.instance_output_if_changed(inst, None).unwrap();
    assert!(first_snap.row_count() >= 2);
    assert!(
        (0..first_snap.row_count())
            .filter_map(|idx| first_snap.row_at(idx))
            .any(|(stream, text, _)| stream == StreamKind::Stdout && text == "BG_OK_LINE_2")
    );
    assert!(
        coord
            .instance_output_if_changed(inst, Some(first_snap.revision()))
            .is_none(),
        "unchanged revision must avoid cloning the output buffer"
    );

    coord.clear_instance_output(inst);
    let cleared_snap = coord
        .instance_output_if_changed(inst, Some(first_snap.revision()))
        .expect("clear must bump revision");
    assert_eq!(cleared_snap.row_count(), 0);
}

#[test]
fn reuses_persisted_black_hole_snapshot_across_coordinator_restart() {
    let root = test_root("persisted-restart");
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_path = src_dir.join("Main.java");
    fs::write(
        &main_path,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("PERSISTED_V1");
    }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&root).unwrap();
    let doc1 = Document::open(1, &main_path).unwrap();
    let coord1 = ExecutionCoordinator::new(Arc::new(|| {}));
    let plan1 = coord1
        .plan_run(
            &doc1,
            std::slice::from_ref(&doc1),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst1 = coord1.start_build_and_run(plan1);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord1.instance_state(inst1),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let snap1 = coord1
        .last_valid_snapshot(&ProjectKey::Directory(jvm_safe_path(&root)))
        .expect("snapshot 1 must be stored");
    drop(coord1);

    let snapshots_dir = root.join(".black-hole").join("build").join("snapshots");
    let count_before = fs::read_dir(&snapshots_dir).unwrap().count();
    assert_eq!(count_before, 1);

    // Novo coordinator (simula reinício da IDE): não deve recompilar nem criar novo snapshot
    let coord2 = ExecutionCoordinator::new(Arc::new(|| {}));
    let doc2 = Document::open(1, &main_path).unwrap();
    let plan2 = coord2
        .plan_run(
            &doc2,
            std::slice::from_ref(&doc2),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst2 = coord2.start_build_and_run(plan2);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord2.instance_state(inst2),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out2 = coord2.instance_output(inst2).unwrap().combined_text();
    assert!(
        out2.contains(&format!(
            "Snapshot anterior da Black Hole encontrado (Build #{})",
            snap1.build_number
        )),
        "Out2: {out2}"
    );
    assert!(out2.contains("PERSISTED_V1"), "Out2: {out2}");
    assert_eq!(
        fs::read_dir(&snapshots_dir).unwrap().count(),
        1,
        "must reuse existing snapshot folder without creating another"
    );

    // Após editar o fonte, deve recompilar e não colidir com o snapshot anterior
    fs::write(
        &main_path,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("PERSISTED_V2");
    }
}"#,
    )
    .unwrap();
    let doc3 = Document::open(1, &main_path).unwrap();
    let plan3 = coord2
        .plan_run(
            &doc3,
            std::slice::from_ref(&doc3),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst3 = coord2.start_build_and_run(plan3);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord2.instance_state(inst3),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out3 = coord2.instance_output(inst3).unwrap().combined_text();
    assert!(out3.contains("PERSISTED_V2"), "Out3: {out3}");
    assert_eq!(fs::read_dir(&snapshots_dir).unwrap().count(), 2);
}

#[test]
fn reuses_legacy_black_hole_snapshot_02_without_meta_and_offers_in_preflight() {
    let root = test_root("legacy-snap-02");
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_path = src_dir.join("Main.java");
    fs::write(
        &main_path,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("LEGACY_SNAP_02_OK");
    }
}"#,
    )
    .unwrap();

    // Simula compilação anterior feita por versão antiga da Black Hole IDE (snap-02 sem snapshot.meta)
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let jdk = coord.jdk_status().unwrap();
    let legacy_classes = root
        .join(".black-hole")
        .join("build")
        .join("snapshots")
        .join("snap-02")
        .join("classes");
    fs::create_dir_all(&legacy_classes).unwrap();
    let status = std::process::Command::new(&jdk.javac_bin)
        .args(["-encoding", "UTF-8", "-d"])
        .arg(&legacy_classes)
        .arg(&main_path)
        .status()
        .unwrap();
    assert!(status.success());

    let tree = read_project_tree(&root).unwrap();

    // Se houver edição não salva, preflight inicial é estritamente em memória e a descoberta
    // do Build #2 legado ocorre no worker em segundo plano sem travar a thread de UI.
    let mut dirty_doc = Document::open(1, &main_path).unwrap();
    dirty_doc.text = "public class Main { /* dirty */ }".to_owned();
    let preflight = coord.prepare_run_preflight(
        &dirty_doc,
        std::slice::from_ref(&dirty_doc),
        std::slice::from_ref(&tree),
    );
    assert!(
        preflight.last_valid_snapshot.is_none(),
        "prepare_run_preflight must remain strictly in-memory without scanning disk"
    );
    coord.request_snapshot_discovery(&preflight);
    assert!(wait_until(Duration::from_secs(5), || {
        coord
            .cached_last_valid_snapshot(&preflight.project_key)
            .is_some_and(|s| s.build_number == 2)
    }));
    let events = coord.poll_events();
    assert!(events.iter().any(|ev| matches!(
        ev,
        RuntimeEvent::SnapshotDiscovered { snapshot, .. } if snapshot.build_number == 2
    )));

    // Com o arquivo limpo, deve executar o snap-02 diretamente sem recompilar
    let clean_doc = Document::open(1, &main_path).unwrap();
    let plan = coord
        .plan_run(
            &clean_doc,
            std::slice::from_ref(&clean_doc),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst = coord.start_build_and_run(plan);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(inst),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out = coord.instance_output(inst).unwrap().combined_text();
    assert!(
        out.contains("Snapshot anterior da Black Hole encontrado (Build #2, formato legado)"),
        "Out: {out}"
    );
    assert!(out.contains("LEGACY_SNAP_02_OK"), "Out: {out}");

    let snapshots_dir = root.join(".black-hole").join("build").join("snapshots");
    assert_eq!(fs::read_dir(&snapshots_dir).unwrap().count(), 1);

    // Após editar o código depois da compilação, deve detectar defasagem e recompilar para Build #3+
    thread::sleep(Duration::from_millis(30));
    fs::write(
        &main_path,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("LEGACY_EDITED_V3");
    }
}"#,
    )
    .unwrap();
    let updated_doc = Document::open(1, &main_path).unwrap();
    let plan2 = coord
        .plan_run(
            &updated_doc,
            std::slice::from_ref(&updated_doc),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst2 = coord.start_build_and_run(plan2);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst2),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out2 = coord.instance_output(inst2).unwrap().combined_text();
    assert!(out2.contains("LEGACY_EDITED_V3"), "Out2: {out2}");
    assert_eq!(fs::read_dir(&snapshots_dir).unwrap().count(), 2);
}

#[test]
fn reuses_external_ide_builds_and_rejects_stale_or_eclipse_error_stubs() {
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let jdk = coord.jdk_status().unwrap();

    // 1) IntelliJ IDEA: out/production/<module>
    let ij_root = test_root("ext-intellij");
    let ij_src = ij_root.join("src").join("demo");
    fs::create_dir_all(&ij_src).unwrap();
    let ij_main = ij_src.join("App.java");
    fs::write(
        &ij_main,
        r#"package demo;
public class App {
    public static void main(String[] args) {
        System.out.println("INTELLIJ_OK");
    }
}"#,
    )
    .unwrap();
    let ij_out = ij_root.join("out").join("production").join("DemoMod");
    fs::create_dir_all(&ij_out).unwrap();
    assert!(
        std::process::Command::new(&jdk.javac_bin)
            .args(["-encoding", "UTF-8", "-d"])
            .arg(&ij_out)
            .arg(&ij_main)
            .status()
            .unwrap()
            .success()
    );
    let ij_tree = read_project_tree(&ij_root).unwrap();
    let ij_doc = Document::open(1, &ij_main).unwrap();
    let ij_plan = coord
        .plan_run(
            &ij_doc,
            std::slice::from_ref(&ij_doc),
            std::slice::from_ref(&ij_tree),
        )
        .unwrap();
    let ij_inst = coord.start_build_and_run(ij_plan);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(ij_inst),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let ij_text = coord.instance_output(ij_inst).unwrap().combined_text();
    assert!(ij_text.contains("IntelliJ IDEA"), "Out: {ij_text}");
    assert!(ij_text.contains("INTELLIJ_OK"), "Out: {ij_text}");

    // 2) Gradle: build/classes/java/main + build/resources/main
    let gr_root = test_root("ext-gradle");
    let gr_src = gr_root.join("src").join("main").join("java").join("demo");
    fs::create_dir_all(&gr_src).unwrap();
    let gr_main = gr_src.join("GradleApp.java");
    fs::write(
        &gr_main,
        r#"package demo;
import java.nio.charset.StandardCharsets;
public class GradleApp {
    public static void main(String[] args) throws Exception {
        try (var in = GradleApp.class.getResourceAsStream("/banner.txt")) {
            String banner = new String(in.readAllBytes(), StandardCharsets.UTF_8).trim();
            System.out.println("GRADLE_RES=" + banner);
        }
    }
}"#,
    )
    .unwrap();
    let gr_classes = gr_root
        .join("build")
        .join("classes")
        .join("java")
        .join("main");
    let gr_res = gr_root.join("build").join("resources").join("main");
    fs::create_dir_all(&gr_classes).unwrap();
    fs::create_dir_all(&gr_res).unwrap();
    fs::write(gr_res.join("banner.txt"), "BANNER_OK").unwrap();
    assert!(
        std::process::Command::new(&jdk.javac_bin)
            .args(["-encoding", "UTF-8", "-d"])
            .arg(&gr_classes)
            .arg(&gr_main)
            .status()
            .unwrap()
            .success()
    );
    let gr_tree = read_project_tree(&gr_root).unwrap();
    let gr_doc = Document::open(1, &gr_main).unwrap();
    let gr_plan = coord
        .plan_run(
            &gr_doc,
            std::slice::from_ref(&gr_doc),
            std::slice::from_ref(&gr_tree),
        )
        .unwrap();
    let gr_inst = coord.start_build_and_run(gr_plan);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(gr_inst),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let gr_text = coord.instance_output(gr_inst).unwrap().combined_text();
    assert!(gr_text.contains("Gradle"), "Out: {gr_text}");
    assert!(gr_text.contains("GRADLE_RES=BANNER_OK"), "Out: {gr_text}");

    // 3) Eclipse / VS Code: .classpath custom output + rejeição de stub com erro + detecção de fonte editado
    let ec_root = test_root("ext-eclipse");
    let ec_src = ec_root.join("src");
    fs::create_dir_all(&ec_src).unwrap();
    let ec_main = ec_src.join("Main.java");
    let ec_helper = ec_src.join("Helper.java");
    fs::write(
        &ec_main,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("ECLIPSE=" + Helper.tag());
    }
}"#,
    )
    .unwrap();
    fs::write(
        &ec_helper,
        r#"public class Helper {
    public static String tag() { return "V1"; }
}"#,
    )
    .unwrap();
    fs::write(
        ec_root.join(".classpath"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<classpath>
    <classpathentry kind="src" path="src"/>
    <classpathentry kind="output" path="custom-bin"/>
</classpath>"#,
    )
    .unwrap();
    let ec_out = ec_root.join("custom-bin");
    fs::create_dir_all(&ec_out).unwrap();
    assert!(
        std::process::Command::new(&jdk.javac_bin)
            .args(["-encoding", "UTF-8", "-d"])
            .arg(&ec_out)
            .arg(&ec_main)
            .arg(&ec_helper)
            .status()
            .unwrap()
            .success()
    );
    let ec_tree = read_project_tree(&ec_root).unwrap();
    let ec_doc = Document::open(1, &ec_main).unwrap();
    let ec_plan = coord
        .plan_run(
            &ec_doc,
            std::slice::from_ref(&ec_doc),
            std::slice::from_ref(&ec_tree),
        )
        .unwrap();
    let ec_inst = coord.start_build_and_run(ec_plan);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(ec_inst),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let ec_text = coord.instance_output(ec_inst).unwrap().combined_text();
    assert!(ec_text.contains("Eclipse / VS Code"), "Out: {ec_text}");
    assert!(ec_text.contains("ECLIPSE=V1"), "Out: {ec_text}");

    // Simula alteração em Helper.java depois do build externo -> não deve reaproveitar V1!
    let coord_fresh = ExecutionCoordinator::new(Arc::new(|| {}));
    let _ = fs::remove_dir_all(ec_root.join(".black-hole"));
    thread::sleep(Duration::from_millis(30));
    fs::write(
        &ec_helper,
        r#"public class Helper {
    public static String tag() { return "V2_FRESH"; }
}"#,
    )
    .unwrap();
    let ec_plan2 = coord_fresh
        .plan_run(
            &ec_doc,
            std::slice::from_ref(&ec_doc),
            std::slice::from_ref(&ec_tree),
        )
        .unwrap();
    let ec_inst2 = coord_fresh.start_build_and_run(ec_plan2);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord_fresh.instance_state(ec_inst2),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let ec_text2 = coord_fresh
        .instance_output(ec_inst2)
        .unwrap()
        .combined_text();
    assert!(ec_text2.contains("ECLIPSE=V2_FRESH"), "Out2: {ec_text2}");

    // Simula stub com "Unresolved compilation problem" no custom-bin -> deve ser rejeitado e recompilado
    let stub_root = test_root("ext-eclipse-stub");
    fs::create_dir_all(stub_root.join("bin")).unwrap();
    let stub_main = stub_root.join("Main.java");
    fs::write(
        &stub_main,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("RECOMPILED_NOT_STUB");
    }
}"#,
    )
    .unwrap();
    let mut fake_class = vec![0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 0x41, 0x00, 0x00];
    fake_class.extend_from_slice(b"Unresolved compilation problem");
    fs::write(stub_root.join("bin").join("Main.class"), fake_class).unwrap();

    let stub_tree = read_project_tree(&stub_root).unwrap();
    let stub_doc = Document::open(1, &stub_main).unwrap();
    let stub_plan = coord_fresh
        .plan_run(
            &stub_doc,
            std::slice::from_ref(&stub_doc),
            std::slice::from_ref(&stub_tree),
        )
        .unwrap();
    let stub_inst = coord_fresh.start_build_and_run(stub_plan);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord_fresh.instance_state(stub_inst),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let stub_out = coord_fresh
        .instance_output(stub_inst)
        .unwrap()
        .combined_text();
    assert!(
        stub_out.contains("RECOMPILED_NOT_STUB"),
        "StubOut: {stub_out}"
    );
}

fn build_test_jar(jdk: &JdkInfo, work_dir: &Path, jar_path: &Path, greeter_tag: &str) {
    let src_dir = work_dir.join("src").join("extlib");
    let classes_dir = work_dir.join("classes");
    let _ = fs::remove_dir_all(&classes_dir);
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&classes_dir).unwrap();
    let java_file = src_dir.join("Greeter.java");
    fs::write(
        &java_file,
        format!(
            r#"package extlib;
public final class Greeter {{
    public static String greet(String who) {{
        return "{greeter_tag}:" + who;
    }}
}}"#
        ),
    )
    .unwrap();

    let javac_status = std::process::Command::new(&jdk.javac_bin)
        .args(["-encoding", "UTF-8", "-d"])
        .arg(&classes_dir)
        .arg(&java_file)
        .status()
        .unwrap();
    assert!(javac_status.success(), "javac failed compiling helper jar");

    let jar_bin = jdk
        .home
        .join("bin")
        .join(if cfg!(windows) { "jar.exe" } else { "jar" });
    if let Some(parent) = jar_path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let jar_status = std::process::Command::new(&jar_bin)
        .arg("cf")
        .arg(jar_path)
        .arg("-C")
        .arg(&classes_dir)
        .arg(".")
        .status()
        .unwrap();
    assert!(jar_status.success(), "jar tool failed creating helper jar");
    assert!(jar_path.is_file());
}

#[test]
fn workspace_libs_filters_invalid_paths_normalizes_and_deduplicates() {
    let root = test_root("workspace-libs-filter");
    let alpha = root.join("alpha.jar");
    let beta = root.join("BETA.JAR");
    let not_jar = root.join("notes.txt");
    let dir_named_jar = root.join("folder.jar");
    let missing_jar = root.join("missing.jar");
    let subdir = root.join("sub");
    fs::create_dir_all(&dir_named_jar).unwrap();
    fs::create_dir_all(&subdir).unwrap();
    fs::write(&alpha, b"PK\x05\x06").unwrap();
    fs::write(&beta, b"PK\x05\x06").unwrap();
    fs::write(&not_jar, b"plain text").unwrap();

    let alpha_canon = fs::canonicalize(&alpha).unwrap();
    let alpha_relative_dup = subdir.join("..").join("alpha.jar");
    let control_path = PathBuf::from(format!("{}\n.jar", root.display()));

    let mut inputs = vec![
        alpha_canon,
        not_jar,
        dir_named_jar,
        missing_jar,
        control_path,
        alpha_relative_dup,
        beta.clone(),
    ];

    // If the environment permits creating a file symlink, verify symlinks are rejected.
    #[cfg(windows)]
    {
        let link_jar = root.join("symlinked.jar");
        if std::os::windows::fs::symlink_file(&alpha, &link_jar).is_ok() {
            inputs.push(link_jar);
        }
    }

    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    assert!(coord.workspace_libs().is_empty());

    coord.set_workspace_libs(inputs);
    let stored = coord.workspace_libs();
    assert_eq!(stored.len(), 2, "Stored libs: {stored:?}");
    assert!(crate::documents::same_file_path(&stored[0], &alpha));
    assert!(crate::documents::same_file_path(&stored[1], &beta));
    assert!(
        !stored[0].to_string_lossy().starts_with(r"\\?\"),
        "Must be normalized with jvm_safe_path: {:?}",
        stored[0]
    );

    coord.set_workspace_libs(Vec::new());
    assert!(coord.workspace_libs().is_empty());
}

#[test]
fn workspace_libs_compiles_runs_incrementally_and_invalidates_cache_on_jar_updates() {
    let root = test_root("workspace-libs-e2e");
    let libs_dir = root.join("workspace-libs");
    let project_dir = root.join("consumer-project");
    let src_dir = project_dir.join("src").join("demo");
    fs::create_dir_all(&src_dir).unwrap();

    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let jdk = coord.jdk_status().unwrap();

    // 1) Build real helper JAR v1 using JDK 21 javac + jar.exe
    let jar_v1 = libs_dir.join("greeter.jar");
    build_test_jar(&jdk, &root.join("jar-build-v1"), &jar_v1, "GREET_V1");

    // 2) Create a separate multi-file Java project importing extlib.Greeter
    let main_path = src_dir.join("Main.java");
    let helper_path = src_dir.join("LocalFormat.java");
    fs::write(
        &main_path,
        r#"package demo;
import extlib.Greeter;
public class Main {
    public static void main(String[] args) {
        System.out.println(LocalFormat.wrap(Greeter.greet("Orbit")));
    }
}"#,
    )
    .unwrap();
    fs::write(
        &helper_path,
        r#"package demo;
import extlib.Greeter;
public final class LocalFormat {
    public static String wrap(String msg) {
        return "FMT_A|" + msg + "|" + Greeter.greet("Sub");
    }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&project_dir).unwrap();
    let doc_main = Document::open(1, &main_path).unwrap();

    coord.set_workspace_libs(vec![jar_v1.clone()]);
    assert_eq!(coord.workspace_libs().len(), 1);

    // 3) First run: full compile + run with workspace JAR
    let plan1 = coord
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst1 = coord.start_build_and_run(plan1);
    assert!(
        wait_until(Duration::from_secs(15), || {
            matches!(
                coord.instance_state(inst1),
                Some(RunState::Exited { code: 0 })
            )
        }),
        "inst1 state: {:?}, out: {:?}",
        coord.instance_state(inst1),
        coord.instance_output(inst1).map(|o| o.combined_text())
    );
    let out1 = coord.instance_output(inst1).unwrap().combined_text();
    assert!(
        out1.contains("FMT_A|GREET_V1:Orbit|GREET_V1:Sub"),
        "Out1: {out1}"
    );

    // 4) Second run without changes: 0ms instant cache hit
    let plan2 = coord
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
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
    assert!(
        out2.contains("FMT_A|GREET_V1:Orbit|GREET_V1:Sub"),
        "Out2: {out2}"
    );

    // 5) Edit only LocalFormat.java (workspace JAR unchanged): incremental javac must include workspace_libs on -cp
    fs::write(
        &helper_path,
        r#"package demo;
import extlib.Greeter;
public final class LocalFormat {
    public static String wrap(String msg) {
        return "FMT_B|" + msg + "|" + Greeter.greet("Sub");
    }
}"#,
    )
    .unwrap();
    let plan3 = coord
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst3 = coord.start_build_and_run(plan3);
    assert!(
        wait_until(Duration::from_secs(15), || {
            matches!(
                coord.instance_state(inst3),
                Some(RunState::Exited { code: 0 })
            )
        }),
        "inst3 state: {:?}, out: {:?}",
        coord.instance_state(inst3),
        coord.instance_output(inst3).map(|o| o.combined_text())
    );
    let out3 = coord.instance_output(inst3).unwrap().combined_text();
    assert!(
        out3.contains("Compilação incremental: 1 de 2"),
        "Out3: {out3}"
    );
    assert!(
        out3.contains("FMT_B|GREET_V1:Orbit|GREET_V1:Sub"),
        "Out3: {out3}"
    );

    // 6) Modify the JAR in place on disk (same path, updated implementation): cache must invalidate!
    thread::sleep(Duration::from_millis(30));
    build_test_jar(&jdk, &root.join("jar-build-v2"), &jar_v1, "GREET_V2");
    let plan4 = coord
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst4 = coord.start_build_and_run(plan4);
    assert!(
        wait_until(Duration::from_secs(15), || {
            matches!(
                coord.instance_state(inst4),
                Some(RunState::Exited { code: 0 })
            )
        }),
        "inst4 state: {:?}, out: {:?}",
        coord.instance_state(inst4),
        coord.instance_output(inst4).map(|o| o.combined_text())
    );
    let out4 = coord.instance_output(inst4).unwrap().combined_text();
    assert!(
        !out4.contains("Cache válido"),
        "Modifying JAR in place must invalidate in-memory cache: {out4}"
    );
    assert!(
        out4.contains("FMT_B|GREET_V2:Orbit|GREET_V2:Sub"),
        "Out4: {out4}"
    );

    // 7) Swap workspace_libs to a different JAR path: cache must invalidate and reflect new JAR
    let jar_v3 = libs_dir.join("greeter-v3.jar");
    build_test_jar(&jdk, &root.join("jar-build-v3"), &jar_v3, "GREET_V3");
    coord.set_workspace_libs(vec![jar_v3.clone()]);
    let plan5 = coord
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst5 = coord.start_build_and_run(plan5);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord.instance_state(inst5),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out5 = coord.instance_output(inst5).unwrap().combined_text();
    assert!(
        !out5.contains("Cache válido"),
        "Swapping workspace JAR must invalidate cache: {out5}"
    );
    assert!(
        out5.contains("FMT_B|GREET_V3:Orbit|GREET_V3:Sub"),
        "Out5: {out5}"
    );
    drop(coord);

    // 8) Restart with matching workspace_libs: persisted snapshot must be reused cleanly
    let coord_restart = ExecutionCoordinator::new(Arc::new(|| {}));
    coord_restart.set_workspace_libs(vec![jar_v3]);
    let plan6 = coord_restart
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst6 = coord_restart.start_build_and_run(plan6);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord_restart.instance_state(inst6),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out6 = coord_restart
        .instance_output(inst6)
        .unwrap()
        .combined_text();
    assert!(
        out6.contains("Snapshot anterior da Black Hole encontrado"),
        "Out6: {out6}"
    );
    assert!(
        out6.contains("FMT_B|GREET_V3:Orbit|GREET_V3:Sub"),
        "Out6: {out6}"
    );

    // 9) Removing workspace_libs must invalidate cache and fail cleanly instead of serving stale output
    coord_restart.set_workspace_libs(Vec::new());
    let plan7 = coord_restart
        .plan_run(
            &doc_main,
            std::slice::from_ref(&doc_main),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    let inst7 = coord_restart.start_build_and_run(plan7);
    assert!(wait_until(Duration::from_secs(15), || {
        matches!(
            coord_restart.instance_state(inst7),
            Some(RunState::Failed { .. })
        )
    }));
}

#[test]
fn maven_build_appends_workspace_libs_to_runtime_classpath() {
    let root = test_root("maven-workspace-libs");
    let project_dir = root.join("maven-proj");
    fs::create_dir_all(project_dir.join("src/main/java/demo")).unwrap();

    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let jdk = coord.jdk_status().unwrap();
    let jar_path = root.join("libs").join("greeter-mvn.jar");
    build_test_jar(&jdk, &root.join("jar-build"), &jar_path, "GREET_MVN");

    fs::write(
        project_dir.join("pom.xml"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
    <modelVersion>4.0.0</modelVersion>
    <groupId>local.test</groupId>
    <artifactId>maven-workspace-libs-test</artifactId>
    <version>1.0.0</version>
    <properties>
        <maven.compiler.release>21</maven.compiler.release>
        <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
    </properties>
</project>"#,
    )
    .unwrap();
    let app_path = project_dir.join("src/main/java/demo/MavenLibApp.java");
    fs::write(
        &app_path,
        r#"package demo;
public class MavenLibApp {
    public static void main(String[] args) throws Exception {
        Class<?> cls = Class.forName("extlib.Greeter");
        Object res = cls.getMethod("greet", String.class).invoke(null, "Maven");
        System.out.println("MAVEN_LIB=" + res);
    }
}"#,
    )
    .unwrap();

    let tree = read_project_tree(&project_dir).unwrap();
    let doc = Document::open(1, &app_path).unwrap();
    coord.set_workspace_libs(vec![jar_path.clone(), jar_path.clone()]);

    let plan = coord
        .plan_run(
            &doc,
            std::slice::from_ref(&doc),
            std::slice::from_ref(&tree),
        )
        .unwrap();
    assert!(matches!(plan.build_mode, BuildMode::Maven { .. }));

    let inst = coord.start_build_and_run(plan);
    assert!(
        wait_until(Duration::from_secs(30), || {
            matches!(
                coord.instance_state(inst),
                Some(RunState::Exited { code: 0 })
            )
        }),
        "state: {:?}, out: {:?}",
        coord.instance_state(inst),
        coord.instance_output(inst).map(|o| o.combined_text())
    );
    let out = coord.instance_output(inst).unwrap().combined_text();
    assert!(out.contains("MAVEN_LIB=GREET_MVN:Maven"), "Out: {out}");

    let snap = coord
        .last_valid_snapshot(&ProjectKey::Directory(jvm_safe_path(&project_dir)))
        .expect("maven snapshot should be cached");
    assert_eq!(snap.extra_classpath.len(), 1);
    assert!(crate::documents::same_file_path(
        &snap.extra_classpath[0],
        &jar_path
    ));
}

#[test]
fn legacy_snapshot_auto_upgrades_meta_and_external_build_runs_directly_without_copy() {
    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    let jdk = coord.jdk_status().unwrap();

    // 1) Legacy snapshot without snapshot.meta must auto-upgrade on first reuse
    let legacy_root = test_root("legacy-auto-upgrade");
    let src_dir = legacy_root.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_path = src_dir.join("Main.java");
    let helper_path = src_dir.join("Helper.java");
    fs::write(
        &main_path,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("UPGRADE_OK:" + Helper.label());
    }
}"#,
    )
    .unwrap();
    fs::write(
        &helper_path,
        r#"public class Helper {
    public static String label() { return "DISK_CACHED"; }
}"#,
    )
    .unwrap();
    let snap_dir = legacy_root
        .join(".black-hole")
        .join("build")
        .join("snapshots")
        .join("snap-04");
    let snap_classes = snap_dir.join("classes");
    fs::create_dir_all(&snap_classes).unwrap();
    assert!(
        std::process::Command::new(&jdk.javac_bin)
            .args(["-encoding", "UTF-8", "-d"])
            .arg(&snap_classes)
            .arg(&main_path)
            .arg(&helper_path)
            .status()
            .unwrap()
            .success()
    );
    assert!(!snap_dir.join("snapshot.meta").exists());

    let tree = read_project_tree(&legacy_root).unwrap();
    let doc = Document::open(1, &main_path).unwrap();
    let preflight1 = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst1 = coord.start_background_build_and_run(preflight1);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord.instance_state(inst1),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let meta_path = snap_dir.join("snapshot.meta");
    assert!(
        meta_path.is_file(),
        "reusing legacy snapshot must persist snapshot.meta"
    );
    let meta_text = fs::read_to_string(&meta_path).unwrap();
    assert!(
        meta_text.contains("fmeta="),
        "persisted snapshot.meta should store mtime/len file metadata: {meta_text}"
    );

    // After restart, the upgraded snapshot must hit the non-legacy fast path
    let coord2 = ExecutionCoordinator::new(Arc::new(|| {}));
    let preflight2 = coord2.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let inst2 = coord2.start_background_build_and_run(preflight2);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord2.instance_state(inst2),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let out2 = coord2.instance_output(inst2).unwrap().combined_text();
    assert!(
        out2.contains("Snapshot anterior da Black Hole encontrado (Build #4):"),
        "Upgraded snapshot must not fall back to legacy path: {out2}"
    );
    assert!(out2.contains("UPGRADE_OK:DISK_CACHED"), "Out2: {out2}");

    // 2) External build (IntelliJ out/production) must run directly without copying into .black-hole
    let ext_root = test_root("ext-direct-no-copy");
    let ext_src = ext_root.join("src").join("demo");
    fs::create_dir_all(&ext_src).unwrap();
    let ext_main = ext_src.join("DirectApp.java");
    fs::write(
        &ext_main,
        r#"package demo;
public class DirectApp {
    public static void main(String[] args) {
        System.out.println("DIRECT_NO_COPY_OK");
    }
}"#,
    )
    .unwrap();
    let ext_out = ext_root.join("out").join("production").join("AppMod");
    fs::create_dir_all(&ext_out).unwrap();
    assert!(
        std::process::Command::new(&jdk.javac_bin)
            .args(["-encoding", "UTF-8", "-d"])
            .arg(&ext_out)
            .arg(&ext_main)
            .status()
            .unwrap()
            .success()
    );
    let ext_tree = read_project_tree(&ext_root).unwrap();
    let ext_doc = Document::open(1, &ext_main).unwrap();
    let ext_preflight = coord2.prepare_run_preflight(
        &ext_doc,
        std::slice::from_ref(&ext_doc),
        std::slice::from_ref(&ext_tree),
    );
    let ext_inst = coord2.start_background_build_and_run(ext_preflight);
    assert!(wait_until(Duration::from_secs(10), || {
        matches!(
            coord2.instance_state(ext_inst),
            Some(RunState::Exited { code: 0 })
        )
    }));
    let ext_text = coord2.instance_output(ext_inst).unwrap().combined_text();
    assert!(ext_text.contains("DIRECT_NO_COPY_OK"), "Out: {ext_text}");
    assert!(
        !ext_root
            .join(".black-hole")
            .join("build")
            .join("snapshots")
            .exists(),
        "external build reuse must not duplicate classes into .black-hole/build/snapshots"
    );
    let direct_snap = coord2
        .last_valid_snapshot(&ProjectKey::Directory(jvm_safe_path(&ext_root)))
        .expect("direct external snapshot should be registered");
    assert!(crate::documents::same_file_path(
        &direct_snap.classes_dir,
        &ext_out
    ));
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

#[test]
fn prepare_run_preflight_does_not_scan_populated_target_classes_or_block_ui() {
    let root = test_root("preflight-no-disk-scan");
    let src_dir = root.join("src").join("main").join("java").join("demo");
    let target_classes = root
        .join("target")
        .join("classes")
        .join("com")
        .join("heavy");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&target_classes).unwrap();

    // Popula target/classes com 1.500 arquivos .class inválidos/sem main para simular projeto grande
    for idx in 0..1500 {
        let sub = target_classes.join(format!("pkg{}", idx % 25));
        if idx < 25 {
            fs::create_dir_all(&sub).unwrap();
        }
        fs::write(sub.join(format!("Generated{idx}.class")), b"NOT_A_CLASS").unwrap();
    }

    let main_path = src_dir.join("App.java");
    let src_text = r#"package demo;
// "package fake.comment;"
public class App {
    /* static void main(String[] args) {} */
    public static void main(String[] args) {
        System.out.println("PREFLIGHT_FAST_OK");
    }
}"#;
    fs::write(&main_path, src_text).unwrap();

    let (pkg, has_main) = super::java_source::parse_package_and_has_main(src_text);
    assert_eq!(pkg.as_deref(), Some("demo"));
    assert!(has_main);

    let (no_main_pkg, no_main) = super::java_source::parse_package_and_has_main(
        "package demo.util;\npublic class Helper { String s = \"public static void main(String[] args)\"; }",
    );
    assert_eq!(no_main_pkg.as_deref(), Some("demo.util"));
    assert!(!no_main);

    let coord = ExecutionCoordinator::new(Arc::new(|| {}));
    // A probe de JDK em background deve popular cached_jdk_status sem bloquear a UI
    assert!(wait_until(Duration::from_secs(5), || {
        coord.cached_jdk_status().is_some()
    }));
    assert!(coord.cached_jdk_status().unwrap().is_ok());

    let tree = read_project_tree(&root).unwrap();
    let doc = Document::open(1, &main_path).unwrap();

    let start = Instant::now();
    let preflight = coord.prepare_run_preflight(
        &doc,
        std::slice::from_ref(&doc),
        std::slice::from_ref(&tree),
    );
    let elapsed = start.elapsed();

    assert!(
        preflight.last_valid_snapshot.is_none(),
        "prepare_run_preflight must not scan target/classes synchronously"
    );
    assert!(
        elapsed < Duration::from_millis(50),
        "prepare_run_preflight took {:?} — must stay strictly in-memory",
        elapsed
    );
}

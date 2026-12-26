use super::*;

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

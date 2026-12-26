use super::*;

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

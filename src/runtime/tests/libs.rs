use super::*;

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

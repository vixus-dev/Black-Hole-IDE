use super::console::presentation::{TerminalTabStatusKind, classify_terminal_tab};
use super::explorer::tree::{
    ExplorerNode, ExplorerNodeKind, build_disk_tree, build_sample_tree, default_expanded_nodes,
    disk_node_key, expand_project_defaults, file_icon_for_name, is_java_explorer_selection,
};
use super::state::{ExplorerSelection, NewItemMockKind};
use super::*;
use crate::{
    documents::{read_project_tree, same_file_path},
    icons::Icon,
    theme::ERROR,
};
use std::collections::HashSet;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_APP_TEST: AtomicU64 = AtomicU64::new(1);

fn new_headless_app() -> BlackHoleApp {
    let runtime = ExecutionCoordinator::new(Arc::new(|| {}));
    BlackHoleApp::new_with_runtime(runtime)
}

fn temp_project_dir(label: &str) -> PathBuf {
    let id = NEXT_APP_TEST.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::current_dir()
        .unwrap()
        .join("target/app-tests")
        .join(format!("{label}-{}-{id}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn wait_app_until<F>(app: &mut BlackHoleApp, timeout: Duration, mut cond: F) -> bool
where
    F: FnMut(&mut BlackHoleApp) -> bool,
{
    let start = Instant::now();
    while start.elapsed() < timeout {
        app.process_runtime_events();
        if cond(app) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    app.process_runtime_events();
    cond(app)
}

#[test]
fn inv04_matrix_all_eight_cases_and_ui_flows() {
    let mut app = new_headless_app();
    let proj_dir = temp_project_dir("inv04");
    let main_file = proj_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_V1");
    }
}"#,
    )
    .unwrap();

    let root_node = read_project_tree(&proj_dir).unwrap();
    app.explorer.projects.push(root_node);
    app.open_path(main_file.clone());
    let doc_id = app.editor.active;

    // Case 6 (CEN-UI-08): auto_save_run = false, dirty file, NO prior valid build
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_UNSAVED");
    }
}"#
    .to_owned();
    app.trigger_run();
    let plan_case6 = app
        .exec
        .pre_run_modal
        .as_ref()
        .expect("modal must open in Case 6");
    assert!(
        plan_case6.last_valid_snapshot.is_none(),
        "no valid snapshot should exist yet"
    );
    assert_eq!(app.exec.instances.len(), 0);

    // Case 8 (CEN-UI-10): user cancels modal -> stays dirty, nothing launched
    app.exec.pre_run_modal = None;
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty()
    );
    assert_eq!(app.exec.instances.len(), 0);

    // Revert buffer to clean V1 and test Case 4 (CEN-UI-06): auto_save_run = false, clean project
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = fs::read_to_string(&main_file).unwrap();
    app.trigger_run();
    assert!(app.exec.pre_run_modal.is_none());
    assert_eq!(app.exec.instances.len(), 1);
    let inst1 = app.exec.instances[0].id;
    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        matches!(a.exec.instances[0].state, RunState::Exited { code: 0 })
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst1)
            .unwrap()
            .combined_text()
            .contains("OUT_V1")
    );

    // Case 5 (CEN-UI-07): auto_save_run = false, dirty file, valid build V1 exists -> run V1 snapshot
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_V2_DIRTY");
    }
}"#
    .to_owned();
    app.trigger_run();
    let snap_v1 = app
        .exec
        .pre_run_modal
        .take()
        .expect("modal must open in Case 5")
        .last_valid_snapshot
        .expect("V1 snapshot must be offered");
    app.begin_snapshot_run(snap_v1);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty(),
        "dirty buffer must remain unsaved when running previous valid snapshot"
    );
    let inst2 = app.exec.active_instance.unwrap();
    assert!(wait_app_until(&mut app, Duration::from_secs(10), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst2 && matches!(s.state, RunState::Exited { code: 0 }))
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst2)
            .unwrap()
            .combined_text()
            .contains("OUT_V1")
    );

    // Case 7 (CEN-UI-09): auto_save_run = false, user chooses Save & Run on broken syntax -> fails build, does NOT run V1
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text =
        "public class Main { public static void main(String[] a) { ERRO_SINTAXE } }".to_owned();
    app.trigger_run();
    let plan_case7 = app
        .exec
        .pre_run_modal
        .take()
        .expect("modal must open in Case 7");
    assert!(app.commit_dirty_documents_for_run(&plan_case7.dirty_doc_ids));
    let refreshed_doc = app.editor.target_document().cloned().unwrap();
    let fresh_plan7 = app.exec.runtime.prepare_run_preflight(
        &refreshed_doc,
        &app.editor.documents,
        &app.explorer.projects,
    );
    app.begin_build_and_run(fresh_plan7);
    let inst3 = app.exec.active_instance.unwrap();
    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst3 && matches!(s.state, RunState::Failed { .. }))
    }));
    assert!(!app.exec.diagnostics.is_empty());
    assert!(
        !app.exec
            .runtime
            .instance_output(inst3)
            .unwrap()
            .combined_text()
            .contains("OUT_V1")
    );

    // Case 2 & Case 1 (CEN-UI-04 & CEN-UI-03): auto_save_run = true, dirty -> saves automatically and runs V2
    app.ui.auto_save_run = true;
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_AUTOSAVE_V2");
    }
}"#
    .to_owned();
    app.trigger_run();
    assert!(app.exec.pre_run_modal.is_none());
    assert!(
        !app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty()
    );
    let inst4 = app.exec.active_instance.unwrap();
    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst4 && matches!(s.state, RunState::Exited { code: 0 }))
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst4)
            .unwrap()
            .combined_text()
            .contains("OUT_AUTOSAVE_V2")
    );

    // Case 3 (CEN-UI-05): auto_save_run = true, external conflict causes save failure -> aborts run, keeps dirty
    let instance_count_before = app.exec.instances.len();
    fs::write(&main_file, "// mudanca externa conflitante\n").unwrap();
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = "// edicao local conflitante\n".to_owned();
    app.trigger_run();
    assert!(app.ui.error.is_some(), "conflict error must be surfaced");
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .is_dirty(),
        "buffer must remain dirty on save failure"
    );
    assert_eq!(
        app.exec.instances.len(),
        instance_count_before,
        "no new instance may start when auto-save fails"
    );
}

#[test]
fn window_close_d3_terminates_active_java_processes() {
    let mut app = new_headless_app();
    let proj_dir = temp_project_dir("close-d3");
    let main_file = proj_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"public class Main {
    public static void main(String[] args) throws Exception {
        System.out.println("SLEEPING_START");
        Thread.sleep(60000);
    }
}"#,
    )
    .unwrap();

    let root_node = read_project_tree(&proj_dir).unwrap();
    app.explorer.projects.push(root_node);
    app.open_path(main_file);
    app.trigger_run();
    let inst_id = app.exec.active_instance.unwrap();

    assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
        a.exec
            .runtime
            .instance_output(inst_id)
            .is_some_and(|o| o.combined_text().contains("SLEEPING_START"))
    }));
    let pid = app.exec.instances[0]
        .pid
        .expect("running instance must have PID");
    assert!(pid > 0);

    // Simulate window close D3 policy
    app.exec.runtime.shutdown_all();

    let stopped = wait_app_until(&mut app, Duration::from_secs(5), |a| {
        !matches!(
            a.exec.runtime.instance_state(inst_id),
            Some(RunState::Running { .. } | RunState::Preparing)
        )
    });
    assert!(
        stopped,
        "active Java process must terminate on shutdown_all"
    );
}

#[test]
fn package_classification_and_explorer_tree_model() {
    let sample = build_sample_tree();
    assert_eq!(sample.kind, ExplorerNodeKind::Project);
    assert_eq!(sample.children[0].kind, ExplorerNodeKind::Folder);
    assert_eq!(
        sample.children[0].children[0].kind,
        ExplorerNodeKind::Package
    );
    assert_eq!(
        sample.children[0].children[0].children[0].kind,
        ExplorerNodeKind::File
    );
    assert!(sample.children[0].children[0].children[0].is_java_file);
    assert_eq!(sample.children[1].kind, ExplorerNodeKind::File);
    assert!(!sample.children[1].is_java_file);

    let expanded_defaults = default_expanded_nodes();
    assert!(expanded_defaults.contains(&sample.key));
    assert!(expanded_defaults.contains(&sample.children[0].key));
    assert!(expanded_defaults.contains(&sample.children[0].children[0].key));

    let proj_dir = temp_project_dir("explorer-tree");
    fs::write(proj_dir.join("pom.xml"), "<project/>").unwrap();
    fs::create_dir_all(proj_dir.join("src/main/java/local/blackhole")).unwrap();
    fs::create_dir_all(proj_dir.join("src/main/resources")).unwrap();
    fs::create_dir_all(proj_dir.join("src/test/java/local/blackhole")).unwrap();
    fs::create_dir_all(proj_dir.join("custompkg")).unwrap();
    fs::create_dir_all(proj_dir.join("docs")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/local/blackhole/Eco.java"),
        "package local.blackhole; public class Eco {}",
    )
    .unwrap();
    fs::write(proj_dir.join("src/main/resources/app.txt"), "cfg").unwrap();
    fs::write(
        proj_dir.join("src/test/java/local/blackhole/EcoTest.java"),
        "package local.blackhole; public class EcoTest {}",
    )
    .unwrap();
    fs::write(proj_dir.join("custompkg/Helper.java"), "class Helper {}").unwrap();
    fs::write(proj_dir.join("docs/notes.md"), "# Notes").unwrap();

    let root_node = read_project_tree(&proj_dir).unwrap();
    let disk_tree = build_disk_tree(&root_node, 0, false);
    assert_eq!(disk_tree.kind, ExplorerNodeKind::Project);

    fn find_child<'a>(parent: &'a ExplorerNode, name: &str) -> &'a ExplorerNode {
        parent
            .children
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing child {name}"))
    }

    let docs_node = find_child(&disk_tree, "docs");
    assert_eq!(docs_node.kind, ExplorerNodeKind::Folder);

    let custom_pkg = find_child(&disk_tree, "custompkg");
    assert_eq!(custom_pkg.kind, ExplorerNodeKind::Package);

    let src_node = find_child(&disk_tree, "src");
    assert_eq!(src_node.kind, ExplorerNodeKind::Folder);
    let main_node = find_child(src_node, "main");
    assert_eq!(main_node.kind, ExplorerNodeKind::Folder);
    let resources_node = find_child(main_node, "resources");
    assert_eq!(resources_node.kind, ExplorerNodeKind::Folder);
    let java_node = find_child(main_node, "java");
    assert_eq!(java_node.kind, ExplorerNodeKind::Folder);
    let local_node = find_child(java_node, "local");
    assert_eq!(local_node.kind, ExplorerNodeKind::Package);
    let blackhole_node = find_child(local_node, "blackhole");
    assert_eq!(blackhole_node.kind, ExplorerNodeKind::Package);
    let eco_file = find_child(blackhole_node, "Eco.java");
    assert_eq!(eco_file.kind, ExplorerNodeKind::File);
    assert!(eco_file.is_java_file);

    let test_node = find_child(src_node, "test");
    let test_java = find_child(test_node, "java");
    let test_local = find_child(test_java, "local");
    assert_eq!(test_java.kind, ExplorerNodeKind::Folder);
    assert_eq!(test_local.kind, ExplorerNodeKind::Package);

    let mut expanded = HashSet::new();
    expand_project_defaults(&root_node, &mut expanded);
    assert!(expanded.contains(&disk_tree.key));
    assert!(expanded.contains(&src_node.key));
    assert!(expanded.contains(&main_node.key));
    assert!(expanded.contains(&java_node.key));
    assert!(expanded.contains(&local_node.key));
    assert!(expanded.contains(&blackhole_node.key));
    assert!(!expanded.contains(&docs_node.key));
}

#[test]
fn terminal_tab_status_classification() {
    let prep = classify_terminal_tab(&RunState::Preparing);
    assert_eq!(prep.kind, TerminalTabStatusKind::Active);
    assert!(!prep.is_error);

    let running = classify_terminal_tab(&RunState::Running { pid: 42 });
    assert_eq!(running.kind, TerminalTabStatusKind::Active);
    assert!(!running.is_error);

    let ok = classify_terminal_tab(&RunState::Exited { code: 0 });
    assert_eq!(ok.kind, TerminalTabStatusKind::Stopped);
    assert!(!ok.is_error);

    let stopped = classify_terminal_tab(&RunState::StoppedByUser);
    assert_eq!(stopped.kind, TerminalTabStatusKind::Stopped);
    assert!(!stopped.is_error);

    let exit_err = classify_terminal_tab(&RunState::Exited { code: 1 });
    assert_eq!(exit_err.kind, TerminalTabStatusKind::Error);
    assert!(exit_err.is_error);
    assert_eq!(exit_err.status_color, ERROR);

    let failed = classify_terminal_tab(&RunState::Failed {
        reason: "Erro de compilação".into(),
    });
    assert_eq!(failed.kind, TerminalTabStatusKind::Error);
    assert!(failed.is_error);
    assert_eq!(failed.status_color, ERROR);
}

#[test]
fn explorer_copy_paste_file_folder_project_and_new_mocks() {
    let mut app = new_headless_app();
    let proj_dir = temp_project_dir("explorer-copy-paste");
    let src_dir = proj_dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_java = src_dir.join("Main.java");
    fs::write(&main_java, "public class Main {}").unwrap();

    app.add_project_path(&proj_dir);
    assert_eq!(app.explorer.projects.len(), 1);
    let proj_canon = app.explorer.projects[0].path.clone();
    let main_canon = fs::canonicalize(&main_java).unwrap();

    // 1. Copiar e colar arquivo no mesmo diretório
    let file_sel = ExplorerSelection {
        key: disk_node_key(&main_canon),
        name: "Main.java".to_owned(),
        kind: ExplorerNodeKind::File,
        disk_path: Some(main_canon.clone()),
        sample_file: None,
    };
    app.copy_explorer_target(Some(file_sel.clone()));
    assert!(app.explorer.clipboard.is_some());
    app.paste_into_explorer_target(Some(file_sel));
    assert!(src_dir.join("Main-copia.java").is_file());
    let refreshed_src = app.explorer.projects[0]
        .children
        .iter()
        .find(|c| c.name == "src")
        .unwrap();
    assert!(
        refreshed_src
            .children
            .iter()
            .any(|c| c.name == "Main-copia.java")
    );

    // 2. Copiar e colar projeto inteiro (cria irmão e adiciona ao workspace)
    let proj_sel = ExplorerSelection {
        key: disk_node_key(&proj_canon),
        name: app.explorer.projects[0].name.clone(),
        kind: ExplorerNodeKind::Project,
        disk_path: Some(proj_canon.clone()),
        sample_file: None,
    };
    app.copy_explorer_target(Some(proj_sel.clone()));
    app.paste_into_explorer_target(Some(proj_sel));
    assert_eq!(app.explorer.projects.len(), 2);
    assert!(app.explorer.projects[1].name.ends_with("-copia"));

    // 3. Ação mock de "Novo" exibe notificação clara
    app.trigger_new_item_mock(NewItemMockKind::Class, None);
    let (note, is_err) = app.ui.notification.as_ref().unwrap();
    assert!(!is_err);
    assert!(note.contains("Mock"));
    assert!(note.contains("Nova Classe Java"));
}

#[test]
fn explorer_delete_workspace_vs_disk_and_file_icons() {
    assert_eq!(file_icon_for_name("Main.java").0, Icon::FileJava);
    assert_eq!(file_icon_for_name("pom.xml").0, Icon::FileXml);
    assert_eq!(file_icon_for_name("config.json").0, Icon::FileJson);
    assert_eq!(file_icon_for_name("README.md").0, Icon::FileMarkdown);
    assert_eq!(file_icon_for_name("Cargo.toml").0, Icon::FileConfig);
    assert_eq!(file_icon_for_name("app.jar").0, Icon::Archive);
    assert_eq!(file_icon_for_name("notes.txt").0, Icon::File);

    let mut app = new_headless_app();
    let proj_a = temp_project_dir("delete-proj-a");
    let file_a = proj_a.join("App.java");
    fs::write(&file_a, "public class App {}").unwrap();
    app.add_project_path(&proj_a);
    assert_eq!(app.explorer.projects.len(), 1);
    let proj_a_canon = app.explorer.projects[0].path.clone();

    // 1. Remover do workspace mantém os arquivos intactos no disco
    app.remove_from_workspace(Some(ExplorerSelection {
        key: disk_node_key(&proj_a_canon),
        name: app.explorer.projects[0].name.clone(),
        kind: ExplorerNodeKind::Project,
        disk_path: Some(proj_a_canon.clone()),
        sample_file: None,
    }));
    assert!(app.explorer.projects.is_empty());
    assert!(file_a.is_file());

    // 2. Reimporta, abre arquivo e apaga arquivo do disco (fecha aba + remove do disco)
    app.add_project_path(&proj_a);
    app.open_path(file_a.clone());
    let file_a_canon = fs::canonicalize(&file_a).unwrap();
    assert!(app.editor.documents.iter().any(|d| {
        d.path
            .as_ref()
            .is_some_and(|p| same_file_path(p, &file_a_canon))
    }));
    app.request_delete_from_disk(Some(ExplorerSelection {
        key: disk_node_key(&file_a_canon),
        name: "App.java".to_owned(),
        kind: ExplorerNodeKind::File,
        disk_path: Some(file_a_canon.clone()),
        sample_file: None,
    }));
    assert!(app.explorer.pending_delete.is_some());
    app.confirm_delete_from_disk();
    assert!(!file_a.exists());
    assert!(!app.editor.documents.iter().any(|d| {
        d.path
            .as_ref()
            .is_some_and(|p| same_file_path(p, &file_a_canon))
    }));

    // 3. Apagar projeto inteiro do disco remove do workspace e do disco
    app.request_delete_from_disk(Some(ExplorerSelection {
        key: disk_node_key(&proj_a_canon),
        name: app.explorer.projects[0].name.clone(),
        kind: ExplorerNodeKind::Project,
        disk_path: Some(proj_a_canon),
        sample_file: None,
    }));
    app.confirm_delete_from_disk();
    assert!(app.explorer.projects.is_empty());
    assert!(!proj_a.exists());
}

#[test]
fn explorer_context_menu_java_selection_detection() {
    let java_sel = ExplorerSelection {
        key: "sample://orbit-demo/Main.java".to_owned(),
        name: "Main.java".to_owned(),
        kind: ExplorerNodeKind::File,
        disk_path: None,
        sample_file: Some("Main.java"),
    };
    let xml_sel = ExplorerSelection {
        key: "sample://orbit-demo/pom.xml".to_owned(),
        name: "pom.xml".to_owned(),
        kind: ExplorerNodeKind::File,
        disk_path: None,
        sample_file: Some("pom.xml"),
    };
    let folder_sel = ExplorerSelection {
        key: "sample://orbit-demo/src".to_owned(),
        name: "src.java".to_owned(),
        kind: ExplorerNodeKind::Folder,
        disk_path: None,
        sample_file: None,
    };
    assert!(is_java_explorer_selection(&java_sel));
    assert!(!is_java_explorer_selection(&xml_sel));
    assert!(!is_java_explorer_selection(&folder_sel));
}

fn temp_workspace_store(label: &str) -> WorkspaceStore {
    let dir = temp_project_dir(label);
    WorkspaceStore::new(dir)
}

fn new_headless_app_with_store(store: WorkspaceStore) -> BlackHoleApp {
    let runtime = ExecutionCoordinator::new(Arc::new(|| {}));
    BlackHoleApp::new_with_runtime_and_store(runtime, store)
}

fn write_minimal_jar(path: &std::path::Path) {
    // Minimal valid empty ZIP/JAR End-Of-Central-Directory (22 bytes)
    let eocd: [u8; 22] = [
        0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    fs::write(path, eocd).unwrap();
}

#[test]
fn workspace_startup_restores_projects_settings_open_files_with_zero_jvms() {
    let store = temp_workspace_store("ws-restore-store");
    let proj_alpha = temp_project_dir("ws-proj-alpha");
    let proj_beta = temp_project_dir("ws-proj-beta");
    let alpha_java = proj_alpha.join("Alpha.java");
    let beta_java = proj_beta.join("Beta.java");
    fs::write(&alpha_java, "public class Alpha {}\n").unwrap();
    fs::write(&beta_java, "public class Beta {}\n").unwrap();

    let created_id = {
        let mut app = new_headless_app_with_store(store.clone());
        assert_eq!(app.workspace.active_name(), Some("Workspace Principal"));

        let manifest = app
            .create_and_activate_workspace("Estudos Java", false)
            .expect("create workspace");
        app.add_project_path(&proj_alpha);
        app.add_project_path(&proj_beta);
        assert_eq!(app.explorer.projects.len(), 2);

        assert!(app.open_path(alpha_java.clone()));
        assert!(app.open_path(beta_java.clone()));

        app.ui.font_size = 18.0;
        app.ui.explorer_open = false;
        app.ui.console_open = false;
        app.ui.auto_save_run = true;
        app.persist_active_workspace();
        manifest.id
    };

    // Reabre a aplicação no mesmo WorkspaceStore isolado (nunca toca %LOCALAPPDATA%)
    let reopened = new_headless_app_with_store(store);
    let active_ws = reopened
        .workspace
        .active
        .as_ref()
        .expect("last workspace must auto-restore on startup");
    assert_eq!(active_ws.id, created_id);
    assert_eq!(active_ws.name, "Estudos Java");
    assert_eq!(reopened.explorer.projects.len(), 2);
    assert!(reopened.workspace.missing_projects.is_empty());

    assert!((reopened.ui.font_size - 18.0).abs() < f32::EPSILON);
    assert!(!reopened.ui.explorer_open);
    assert!(!reopened.ui.console_open);
    assert!(reopened.ui.auto_save_run);

    assert_eq!(reopened.editor.tabs.len(), 2);
    let active_doc = reopened
        .editor
        .active_index()
        .map(|i| &reopened.editor.documents[i])
        .expect("active file must be restored");
    assert!(
        active_doc
            .path
            .as_ref()
            .is_some_and(|p| same_file_path(p, &beta_java))
    );

    // CA-EP-09: nenhuma JVM antiga é restaurada como ativa ou no histórico
    assert!(reopened.exec.instances.is_empty());
    assert!(reopened.exec.history.is_empty());
    assert!(reopened.exec.active_instance.is_none());
}

#[test]
fn workspace_missing_project_relocate_and_remove_preserves_disk_files() {
    let store = temp_workspace_store("ws-missing-store");
    let proj_keep = temp_project_dir("ws-keep");
    let proj_move_src = temp_project_dir("ws-move-src");
    let proj_move_dst = temp_project_dir("ws-move-dst");
    fs::remove_dir_all(&proj_move_dst).unwrap();

    fs::write(proj_keep.join("Keep.java"), "public class Keep {}").unwrap();
    fs::write(proj_move_src.join("Moved.java"), "public class Moved {}").unwrap();

    let stored_old_path = {
        let mut app = new_headless_app_with_store(store.clone());
        app.create_and_activate_workspace("MultiRepo", false)
            .unwrap();
        app.add_project_path(&proj_keep);
        app.add_project_path(&proj_move_src);
        assert_eq!(app.explorer.projects.len(), 2);
        app.workspace.active.as_ref().unwrap().projects[1]
            .path
            .clone()
    };

    // Move uma pasta fora da IDE antes de reabrir
    fs::rename(&proj_move_src, &proj_move_dst).unwrap();

    let mut app = new_headless_app_with_store(store.clone());
    assert_eq!(
        app.explorer.projects.len(),
        1,
        "sibling valid project must mount normally"
    );
    assert_eq!(
        app.workspace.missing_projects.len(),
        1,
        "moved project must appear as Missing"
    );
    assert!(same_file_path(
        &app.workspace.missing_projects[0].reference.path,
        &stored_old_path
    ));
    assert!(!app.workspace.missing_projects[0].reason.is_empty());

    // Ações destrutivas/cópia são recusadas em MissingProject
    let missing_sel = ExplorerSelection {
        key: format!("missing://{}", stored_old_path.to_string_lossy()),
        name: app.workspace.missing_projects[0].reference.display_name(),
        kind: ExplorerNodeKind::MissingProject,
        disk_path: Some(stored_old_path.clone()),
        sample_file: None,
    };
    app.request_delete_from_disk(Some(missing_sel.clone()));
    assert!(app.explorer.pending_delete.is_none());
    app.copy_explorer_target(Some(missing_sel));
    assert!(app.explorer.clipboard.is_none());

    // Realocar pasta restaura o projeto normalmente
    app.relocate_missing_project(&stored_old_path, &proj_move_dst)
        .expect("relocate missing project");
    assert!(app.workspace.missing_projects.is_empty());
    assert_eq!(app.explorer.projects.len(), 2);

    // Remover referência do workspace NUNCA apaga os arquivos em disco
    let relocated_path = app.explorer.projects[1].path.clone();
    app.remove_from_workspace(Some(ExplorerSelection {
        key: disk_node_key(&relocated_path),
        name: app.explorer.projects[1].name.clone(),
        kind: ExplorerNodeKind::Project,
        disk_path: Some(relocated_path),
        sample_file: None,
    }));
    assert_eq!(app.explorer.projects.len(), 1);
    assert!(proj_move_dst.join("Moved.java").is_file());

    // Também testa remover diretamente um nó MissingProject sem apagar nada em disco
    let proj_vanish = temp_project_dir("ws-vanish");
    fs::write(proj_vanish.join("Ghost.java"), "class Ghost {}").unwrap();
    app.add_project_path(&proj_vanish);
    let vanish_stored = app.workspace.active.as_ref().unwrap().projects[1]
        .path
        .clone();
    fs::remove_dir_all(&proj_vanish).unwrap();
    app.refresh_projects();
    assert_eq!(app.workspace.missing_projects.len(), 1);

    app.remove_from_workspace(Some(ExplorerSelection {
        key: format!("missing://{}", vanish_stored.to_string_lossy()),
        name: "ws-vanish".to_owned(),
        kind: ExplorerNodeKind::MissingProject,
        disk_path: Some(vanish_stored),
        sample_file: None,
    }));
    assert!(app.workspace.missing_projects.is_empty());
    assert_eq!(app.explorer.projects.len(), 1);
    assert!(proj_keep.join("Keep.java").is_file());
}

#[test]
fn workspace_switch_rename_and_delete_preserves_disk_projects() {
    let store = temp_workspace_store("ws-lifecycle-store");
    let proj_a = temp_project_dir("ws-life-a");
    let proj_b = temp_project_dir("ws-life-b");
    let file_a = proj_a.join("A.java");
    let file_b = proj_b.join("B.java");
    fs::write(&file_a, "public class A {}\n").unwrap();
    fs::write(&file_b, "public class B {}\n").unwrap();

    let mut app = new_headless_app_with_store(store.clone());

    let ws_a = app
        .create_and_activate_workspace("Alpha WS", false)
        .unwrap();
    app.add_project_path(&proj_a);
    app.open_path(file_a.clone());

    let ws_b = app.create_and_activate_workspace("Beta WS", false).unwrap();
    app.add_project_path(&proj_b);
    app.open_path(file_b.clone());
    assert_eq!(app.workspace.active_name(), Some("Beta WS"));

    // Renomear workspace ativo
    app.rename_workspace_by_id(&ws_b.id, "Beta Renomeado")
        .unwrap();
    assert_eq!(app.workspace.active_name(), Some("Beta Renomeado"));

    // Trocar de volta para Alpha WS
    app.switch_workspace(&ws_a.id).unwrap();
    assert_eq!(app.workspace.active_name(), Some("Alpha WS"));
    assert_eq!(app.explorer.projects.len(), 1);
    assert!(same_file_path(&app.explorer.projects[0].path, &proj_a));

    // Buffer dirty dispara pending_switch ao solicitar troca pela UI
    let active_idx = app.editor.active_index().unwrap();
    app.editor.documents[active_idx]
        .text
        .push_str("// editado\n");
    app.request_switch_workspace(&ws_b.id, "Beta Renomeado".to_owned());
    assert!(app.workspace.pending_switch.is_some());
    assert_eq!(app.workspace.active_name(), Some("Alpha WS"));
    app.workspace.pending_switch = None;

    // Excluir workspace A preserva proj_a em disco e cai para o workspace B remanescente
    app.delete_workspace_by_id(&ws_a.id).unwrap();
    assert!(file_a.is_file(), "disk project A must be preserved");
    assert_eq!(app.workspace.active_name(), Some("Beta Renomeado"));

    // Excluir todos os workspaces restantes volta para sessão temporária preservando proj_b em disco
    app.delete_workspace_by_id(&ws_b.id).unwrap();
    assert!(file_b.is_file(), "disk project B must be preserved");
    while let Some(remaining_id) = app.workspace.active.as_ref().map(|m| m.id.clone()) {
        app.delete_workspace_by_id(&remaining_id).unwrap();
    }
    assert!(app.workspace.active.is_none());
    assert!(app.explorer.projects.is_empty());
    assert!(!app.editor.documents.is_empty());
}

#[test]
fn workspace_libs_sync_and_export_workspace_jar() {
    let store = temp_workspace_store("ws-libs-jar-store");
    let proj_dir = temp_project_dir("ws-libs-proj");
    fs::write(
        proj_dir.join("Main.java"),
        "public class Main { public static void main(String[] a) {} }\n",
    )
    .unwrap();
    let ext_jar_dir = temp_project_dir("ws-ext-jars");
    let helper_jar = ext_jar_dir.join("helper-utils.jar");
    write_minimal_jar(&helper_jar);

    let ws_id = {
        let mut app = new_headless_app_with_store(store.clone());
        let ws = app
            .create_and_activate_workspace("Libs Demo", false)
            .unwrap();
        app.add_project_path(&proj_dir);
        assert!(app.exec.runtime.workspace_libs().is_empty());

        let imported = app
            .import_workspace_lib_jar(&helper_jar)
            .expect("import lib jar");
        assert!(imported.is_file());
        assert_eq!(app.workspace.libs.len(), 1);
        assert_eq!(app.exec.runtime.workspace_libs().len(), 1);
        assert!(same_file_path(
            &app.exec.runtime.workspace_libs()[0],
            &imported
        ));

        let exported_jar = app
            .export_active_workspace_jar()
            .expect("export workspace jar");
        assert!(exported_jar.is_file());
        assert!(exported_jar.to_string_lossy().contains(&format!(
            "jars{}{}.jar",
            std::path::MAIN_SEPARATOR,
            ws.id
        )));
        let jar_bytes = fs::read(&exported_jar).unwrap();
        assert!(jar_bytes.starts_with(b"PK\x03\x04"));
        assert!(app.explorer.export_toast.is_some());
        ws.id
    };

    // Reabre no mesmo store: libs/*.jar sincronizam automaticamente no runtime
    let mut reopened = new_headless_app_with_store(store);
    assert_eq!(
        reopened.workspace.active.as_ref().map(|m| m.id.as_str()),
        Some(ws_id.as_str())
    );
    assert_eq!(reopened.workspace.libs.len(), 1);
    assert_eq!(reopened.exec.runtime.workspace_libs().len(), 1);

    // Remover biblioteca atualiza runtime imediatamente
    reopened
        .remove_workspace_lib_jar("helper-utils.jar")
        .expect("remove lib jar");
    assert!(reopened.workspace.libs.is_empty());
    assert!(reopened.exec.runtime.workspace_libs().is_empty());
}

#[test]
fn workspace_manager_ui_renders_cleanly_at_1440x900_and_960x640() {
    let store = temp_workspace_store("ws-ui-render-store");
    let proj_ok = temp_project_dir("ws-ui-ok");
    let proj_miss = temp_project_dir("ws-ui-miss");
    fs::write(proj_ok.join("Ok.java"), "class Ok {}").unwrap();
    let jar_dir = temp_project_dir("ws-ui-jar");
    let sample_jar = jar_dir.join("gson-mock.jar");
    write_minimal_jar(&sample_jar);

    let mut app = new_headless_app_with_store(store.clone());
    app.create_and_activate_workspace("Workspace UI", false)
        .unwrap();
    app.add_project_path(&proj_ok);
    app.add_project_path(&proj_miss);
    app.import_workspace_lib_jar(&sample_jar).unwrap();

    // Cria segundo workspace para exercitar a lista + remove pasta para exercitar nó ausente
    app.create_and_activate_workspace("Segundo Workspace", false)
        .unwrap();
    let first_id = app
        .workspace
        .summaries
        .iter()
        .find(|s| s.name == "Workspace UI")
        .unwrap()
        .id
        .clone();
    fs::remove_dir_all(&proj_miss).unwrap();
    app.switch_workspace(&first_id).unwrap();
    assert_eq!(app.workspace.missing_projects.len(), 1);

    app.open_workspace_manager();

    for (w, h) in [(1440.0_f32, 900.0_f32), (960.0_f32, 640.0_f32)] {
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(w, h),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw_input, |ui| {
            let ctx = ui.ctx().clone();
            egui::Panel::top("toolbar")
                .exact_size(64.)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| app.toolbar(ui));
            egui::Panel::left("explorer")
                .default_size(255.)
                .frame(theme::glass_frame())
                .show(ui, |ui| app.explorer_ui(ui));
            app.workspace_manager_ui(&ctx);
        });
        output.textures_delta.clear();

        let modal_rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("workspace-manager-modal")))
            .expect("workspace manager modal rect must exist");
        assert!(
            modal_rect.width() <= w && modal_rect.height() <= h,
            "workspace manager overflowed {w}x{h}: rect={modal_rect:?}"
        );
    }

    // Exercita menu de contexto em MissingProject no viewport compacto 960x640
    app.close_workspace_manager();
    let miss_ref = &app.workspace.missing_projects[0].reference;
    app.explorer.context_menu = Some(super::state::ExplorerContextMenu {
        pos: egui::pos2(120., 180.),
        target: Some(ExplorerSelection {
            key: format!("missing://{}", miss_ref.path.to_string_lossy()),
            name: miss_ref.display_name(),
            kind: ExplorerNodeKind::MissingProject,
            disk_path: Some(miss_ref.path.clone()),
            sample_file: None,
        }),
        open_submenu: None,
        submenu_anchor_y: 180.,
        just_opened: true,
    });
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(960., 640.),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw_input, |ui| {
        let ctx = ui.ctx().clone();
        app.explorer_context_menu_ui(&ctx);
    });
    output.textures_delta.clear();
}

#[test]
fn default_workspace_persists_imported_projects_and_allows_removing_demo() {
    let store = temp_workspace_store("ws-default-bootstrap");
    let proj_dir = temp_project_dir("ws-default-proj");
    let main_java = proj_dir.join("Hello.java");
    fs::write(
        &main_java,
        "public class Hello { public static void main(String[] a) {} }\n",
    )
    .unwrap();

    {
        // Primeira abertura em store vazio: cria Workspace Principal automaticamente
        let mut app = new_headless_app_with_store(store.clone());
        assert_eq!(app.workspace.active_name(), Some("Workspace Principal"));
        assert!(app.workspace.should_show_sample_demo());
        assert!(app.editor.documents.iter().any(|d| d.path.is_none()));

        // Importa projeto sem precisar criar workspace manualmente antes
        app.add_project_path(&proj_dir);
        assert_eq!(app.explorer.projects.len(), 1);

        // Remove o projeto de exemplo orbit-demo do workspace
        app.remove_from_workspace(Some(ExplorerSelection {
            key: "sample://orbit-demo".to_owned(),
            name: "orbit-demo".to_owned(),
            kind: ExplorerNodeKind::Project,
            disk_path: None,
            sample_file: None,
        }));
        assert!(!app.workspace.should_show_sample_demo());
        assert!(app.editor.documents.iter().all(|d| d.path.is_some()));
    }

    // Reabre a IDE: projeto importado permanece e orbit-demo continua removido
    let reopened = new_headless_app_with_store(store);
    assert_eq!(
        reopened.workspace.active_name(),
        Some("Workspace Principal")
    );
    assert_eq!(reopened.explorer.projects.len(), 1);
    assert!(same_file_path(
        &reopened.explorer.projects[0].path,
        &proj_dir
    ));
    assert!(!reopened.workspace.should_show_sample_demo());
    assert!(reopened.editor.documents.iter().all(|d| d.path.is_some()));
    let trees = super::explorer::tree::build_explorer_trees(
        &reopened.explorer.projects,
        &reopened.workspace.missing_projects,
        reopened
            .workspace
            .active
            .as_ref()
            .map(|m| m.projects.as_slice()),
        reopened.workspace.should_show_sample_demo(),
    );
    assert!(trees.iter().all(|n| n.key != "sample://orbit-demo"));
}

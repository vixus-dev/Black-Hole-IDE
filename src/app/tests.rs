use super::console::presentation::{TerminalTabStatusKind, classify_terminal_tab};
use super::explorer::tree::{
    ExplorerNode, ExplorerNodeKind, build_disk_tree, build_sample_tree, default_expanded_nodes,
    disk_node_key, file_icon_for_name, is_java_explorer_selection,
};
use super::state::{ExplorerSelection, NewItemMockKind};
use super::*;
use crate::{
    documents::{read_project_tree, same_file_path},
    icons::Icon,
    theme::ERROR,
};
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
    assert!(
        expanded_defaults.is_empty(),
        "projetos devem iniciar fechados por padrão"
    );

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
    let compacted_pkg = find_child(java_node, "local.blackhole");
    assert_eq!(compacted_pkg.kind, ExplorerNodeKind::Package);
    assert!(
        compacted_pkg
            .disk_path
            .as_ref()
            .is_some_and(|p| same_file_path(p, &proj_dir.join("src/main/java/local/blackhole")))
    );
    let eco_file = find_child(compacted_pkg, "Eco.java");
    assert_eq!(eco_file.kind, ExplorerNodeKind::File);
    assert!(eco_file.is_java_file);

    let test_node = find_child(src_node, "test");
    let test_java = find_child(test_node, "java");
    let test_compacted = find_child(test_java, "local.blackhole");
    assert_eq!(test_java.kind, ExplorerNodeKind::Folder);
    assert_eq!(test_compacted.kind, ExplorerNodeKind::Package);

    // Garante que ao adicionar/carregar projeto ele permaneça fechado por padrão
    let runtime = ExecutionCoordinator::new(Arc::new(|| {}));
    let mut app = BlackHoleApp::new_with_runtime(runtime);
    app.add_project_path(&proj_dir);
    assert!(
        !app.explorer.expanded_nodes.contains(&disk_tree.key),
        "projeto recém-adicionado deve iniciar fechado por padrão"
    );
    assert!(
        app.explorer.expanded_nodes.is_empty(),
        "nenhum projeto deve ser expandido automaticamente por padrão"
    );
}

#[test]
fn empty_middle_packages_compact_and_respect_branches_and_files() {
    let proj_dir = temp_project_dir("compact-packages");
    fs::write(proj_dir.join("pom.xml"), "<project/>").unwrap();
    // Cadeia simples: sptech -> school (vazio no meio) => sptech.school
    fs::create_dir_all(proj_dir.join("src/main/java/sptech/school")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/sptech/school/App.java"),
        "package sptech.school; public class App {}",
    )
    .unwrap();
    // Cadeia longa com ramificação no fim: br -> com -> demo -> (api, core -> impl)
    fs::create_dir_all(proj_dir.join("src/main/java/br/com/demo/api")).unwrap();
    fs::create_dir_all(proj_dir.join("src/main/java/br/com/demo/core/impl")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/br/com/demo/api/Api.java"),
        "package br.com.demo.api; public class Api {}",
    )
    .unwrap();
    fs::write(
        proj_dir.join("src/main/java/br/com/demo/core/impl/CoreImpl.java"),
        "package br.com.demo.core.impl; public class CoreImpl {}",
    )
    .unwrap();
    // Pacote pai NÃO vazio (tem arquivo próprio + subpacote) => não deve compactar
    fs::create_dir_all(proj_dir.join("src/main/java/mixed/sub")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/mixed/Root.java"),
        "package mixed; public class Root {}",
    )
    .unwrap();
    fs::write(
        proj_dir.join("src/main/java/mixed/sub/Leaf.java"),
        "package mixed.sub; public class Leaf {}",
    )
    .unwrap();
    // Pacotes vazios sem arquivos => ainda compactam entre si
    fs::create_dir_all(proj_dir.join("src/main/java/vazio/interno")).unwrap();

    let root_node = read_project_tree(&proj_dir).unwrap();
    let disk_tree = build_disk_tree(&root_node, 0, false);

    fn find_child<'a>(parent: &'a ExplorerNode, name: &str) -> &'a ExplorerNode {
        parent
            .children
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| {
                let names: Vec<&str> = parent.children.iter().map(|c| c.name.as_str()).collect();
                panic!("missing child '{name}' in {names:?}")
            })
    }

    let java_node = find_child(find_child(find_child(&disk_tree, "src"), "main"), "java");

    let sptech_school = find_child(java_node, "sptech.school");
    assert_eq!(sptech_school.kind, ExplorerNodeKind::Package);
    assert_eq!(
        find_child(sptech_school, "App.java").kind,
        ExplorerNodeKind::File
    );

    let br_com_demo = find_child(java_node, "br.com.demo");
    assert_eq!(br_com_demo.kind, ExplorerNodeKind::Package);
    assert_eq!(
        find_child(br_com_demo, "api").kind,
        ExplorerNodeKind::Package
    );
    let core_impl = find_child(br_com_demo, "core.impl");
    assert_eq!(core_impl.kind, ExplorerNodeKind::Package);
    assert_eq!(
        find_child(core_impl, "CoreImpl.java").kind,
        ExplorerNodeKind::File
    );

    let mixed = find_child(java_node, "mixed");
    assert_eq!(mixed.kind, ExplorerNodeKind::Package);
    assert_eq!(find_child(mixed, "Root.java").kind, ExplorerNodeKind::File);
    assert_eq!(find_child(mixed, "sub").kind, ExplorerNodeKind::Package);

    let vazio_interno = find_child(java_node, "vazio.interno");
    assert_eq!(vazio_interno.kind, ExplorerNodeKind::Package);
    assert!(vazio_interno.children.is_empty());

    // Projeto Java simples sem Maven (src/sptech/school/Main.java)
    let plain_proj = temp_project_dir("compact-packages-plain");
    fs::create_dir_all(plain_proj.join("src/sptech/school")).unwrap();
    fs::write(
        plain_proj.join("src/sptech/school/Main.java"),
        "package sptech.school; public class Main {}",
    )
    .unwrap();
    let plain_root = read_project_tree(&plain_proj).unwrap();
    let plain_tree = build_disk_tree(&plain_root, 0, false);
    let plain_src = find_child(&plain_tree, "src");
    assert_eq!(plain_src.kind, ExplorerNodeKind::Folder);
    let plain_pkg = find_child(plain_src, "sptech.school");
    assert_eq!(plain_pkg.kind, ExplorerNodeKind::Package);
    assert_eq!(
        find_child(plain_pkg, "Main.java").kind,
        ExplorerNodeKind::File
    );
}

#[test]
fn removing_or_deleting_project_closes_all_its_open_tabs() {
    let store = temp_workspace_store("close-tabs-on-remove");
    let proj_a = temp_project_dir("close-tabs-a");
    let proj_b = temp_project_dir("close-tabs-b");
    fs::create_dir_all(proj_a.join("src/pkg")).unwrap();
    let a_main = proj_a.join("Main.java");
    let a_helper = proj_a.join("src/pkg/Helper.java");
    let b_keep = proj_b.join("Keep.java");
    fs::write(&a_main, "public class Main {}\n").unwrap();
    fs::write(&a_helper, "package pkg; public class Helper {}\n").unwrap();
    fs::write(&b_keep, "public class Keep {}\n").unwrap();

    let mut app = new_headless_app_with_store(store.clone());
    app.create_and_activate_workspace("Tabs WS", false).unwrap();
    app.add_project_path(&proj_a);
    app.add_project_path(&proj_b);
    app.wait_for_tree_scan();

    assert!(app.open_path(a_main.clone()));
    assert!(app.open_path(a_helper.clone()));
    assert!(app.open_path(b_keep.clone()));

    // Torna uma das abas de proj_a dirty para garantir fechamento completo sem bloqueio
    let helper_doc = app
        .editor
        .documents
        .iter_mut()
        .find(|d| d.name == "Helper.java")
        .unwrap();
    helper_doc.text.push_str("// dirty\n");
    let helper_id = helper_doc.id;
    app.ui.pending_close = Some(super::state::PendingClose::Tab(helper_id));

    // 1. Remover proj_a do workspace fecha todas as abas dele e preserva b_keep
    let proj_a_canon = app.explorer.projects[0].path.clone();
    app.remove_from_workspace(Some(ExplorerSelection {
        key: disk_node_key(&proj_a_canon),
        name: app.explorer.projects[0].name.clone(),
        kind: ExplorerNodeKind::Project,
        disk_path: Some(proj_a_canon),
        sample_file: None,
    }));
    assert_eq!(app.editor.tabs.len(), 1);
    assert_eq!(app.editor.documents.len(), 1);
    assert_eq!(app.editor.documents[0].name, "Keep.java");
    assert!(app.ui.pending_close.is_none());
    assert!(a_main.is_file(), "remover do workspace preserva disco");

    // Reabrir no mesmo store confirma que as abas fechadas não foram persistidas
    let mut reopened = new_headless_app_with_store(store);
    assert_eq!(reopened.editor.tabs.len(), 1);
    assert_eq!(reopened.editor.documents[0].name, "Keep.java");

    // 2. Deletar proj_b do disco usando caminho não-canônico fecha completamente a aba dele
    reopened.request_delete_from_disk(Some(ExplorerSelection {
        key: disk_node_key(&proj_b),
        name: "close-tabs-b".to_owned(),
        kind: ExplorerNodeKind::Project,
        disk_path: Some(proj_b.clone()),
        sample_file: None,
    }));
    reopened.confirm_delete_from_disk();
    assert!(!proj_b.exists());
    assert!(reopened.editor.tabs.is_empty());
    assert!(reopened.editor.documents.is_empty());
    assert_eq!(reopened.editor.active, 0);
}

#[test]
fn console_empty_terminal_and_problems_tab_render_without_history() {
    let mut app = new_headless_app();
    app.exec.history.push(super::state::ExecutionHistoryEntry {
        instance_id: 1,
        project_name: "demo".to_owned(),
        main_class: "Main".to_owned(),
        build_number: Some(1),
        pid: Some(1234),
        state: RunState::Exited { code: 0 },
        timing: Default::default(),
        diagnostics: Vec::new(),
    });

    for problems_open in [false, true] {
        app.ui.problems_open = problems_open;
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1024., 300.),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw_input, |ui| {
            app.console_ui(ui);
        });
        output.textures_delta.clear();
    }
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
    app.wait_for_tree_scan();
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
    app.wait_for_tree_scan();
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
    app.wait_for_tree_scan();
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
    app.wait_for_tree_scan();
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
    app.wait_for_tree_scan();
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
        app.wait_for_tree_scan();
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
    let mut reopened = new_headless_app_with_store(store);
    reopened.wait_for_tree_scan();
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
        app.wait_for_tree_scan();
        assert_eq!(app.explorer.projects.len(), 2);
        app.workspace.active.as_ref().unwrap().projects[1]
            .path
            .clone()
    };

    // Move uma pasta fora da IDE antes de reabrir
    fs::rename(&proj_move_src, &proj_move_dst).unwrap();

    let mut app = new_headless_app_with_store(store.clone());
    app.wait_for_tree_scan();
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
    app.wait_for_tree_scan();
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
    app.wait_for_tree_scan();
    let vanish_stored = app.workspace.active.as_ref().unwrap().projects[1]
        .path
        .clone();
    fs::remove_dir_all(&proj_vanish).unwrap();
    app.refresh_projects();
    app.wait_for_tree_scan();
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
    app.wait_for_tree_scan();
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
fn workspace_libs_sync_and_export_workspace_zip() {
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

        let exported_zip = app
            .export_active_workspace_zip()
            .expect("export workspace zip");
        assert!(exported_zip.is_file());
        assert!(exported_zip.to_string_lossy().contains(&format!(
            "exports{}{}.zip",
            std::path::MAIN_SEPARATOR,
            ws.id
        )));
        let zip_bytes = fs::read(&exported_zip).unwrap();
        assert!(zip_bytes.starts_with(b"PK\x03\x04"));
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
    app.wait_for_tree_scan();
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
        open_nested: None,
        nested_anchor_y: 0.,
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
        app.wait_for_tree_scan();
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
    let mut reopened = new_headless_app_with_store(store);
    reopened.wait_for_tree_scan();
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

#[test]
fn global_clusters_colors_assignment_import_and_strict_sidebar_ordering() {
    use super::explorer::tree::{build_explorer_sections, rgba_to_color32};
    use crate::workspace::{self, CLUSTER_COLOR_PRESETS};

    let store = temp_workspace_store("clusters-ordering-store");
    let proj_clustered = temp_project_dir("cl-proj-clustered");
    let proj_standalone = temp_project_dir("cl-proj-standalone");
    let isolated_dir = temp_project_dir("cl-isolated-dir");
    let isolated_file = isolated_dir.join("LooseNotes.java");
    fs::write(proj_clustered.join("A.java"), "public class A {}\n").unwrap();
    fs::write(proj_standalone.join("B.java"), "public class B {}\n").unwrap();
    fs::write(&isolated_file, "public class LooseNotes {}\n").unwrap();

    let custom_bg = [24, 34, 62, 215];
    let custom_accent = [250, 118, 196, 255];

    let cluster_id = {
        let mut app = new_headless_app_with_store(store.clone());
        app.create_and_activate_workspace("Cluster WS A", false)
            .unwrap();
        app.add_project_path(&proj_clustered);
        app.add_project_path(&proj_standalone);
        app.wait_for_tree_scan();
        assert!(app.open_path(isolated_file.clone()));

        let clustered_canon = app.explorer.projects[0].path.clone();

        // 1. Cria cluster via diálogo usando paleta predefinida
        app.open_new_cluster_dialog(Some(clustered_canon.clone()));
        let preset = &CLUSTER_COLOR_PRESETS[1]; // Cosmic Violet
        app.workspace.cluster_dialog.name_input = "Aulas Faculdade".to_owned();
        app.workspace.cluster_dialog.apply_preset(preset);
        app.save_cluster_dialog();

        assert!(!app.workspace.cluster_dialog.open);
        assert_eq!(app.workspace.clusters.len(), 1);
        let created = app.workspace.clusters[0].clone();
        assert_eq!(created.name, "Aulas Faculdade");
        assert_eq!(created.preset_id.as_deref(), Some(preset.id));
        assert_eq!(created.bg_color, preset.bg_color);
        assert_eq!(created.accent_color, preset.accent_color);
        assert!(app.explorer.expanded_clusters.contains(&created.id));

        // 2. Verifica ordenação estrita no Explorador: Clusters -> Projetos independentes -> Arquivos isolados
        let active_clusters = app.workspace.active_clusters();
        let sections = build_explorer_sections(
            &app.explorer.projects,
            &app.workspace.missing_projects,
            app.workspace.active.as_ref().map(|m| m.projects.as_slice()),
            &active_clusters,
            &app.editor.documents,
            app.workspace.should_show_sample_demo(),
        );
        assert_eq!(sections.clusters.len(), 1);
        assert_eq!(sections.clusters[0].projects.len(), 1);
        assert_eq!(
            sections.clusters[0].bg_color,
            rgba_to_color32(preset.bg_color)
        );
        assert_eq!(
            sections.clusters[0].accent_color,
            rgba_to_color32(preset.accent_color)
        );
        assert_eq!(sections.standalone_projects.len(), 1);
        assert_eq!(sections.isolated_files.len(), 1);
        assert_eq!(sections.isolated_files[0].name, "LooseNotes.java");
        assert_eq!(
            sections.ordered_root_kinds(),
            vec![
                ExplorerNodeKind::Cluster,
                ExplorerNodeKind::Project,
                ExplorerNodeKind::File,
            ]
        );

        // 3. Move projeto independente para dentro do cluster e remove novamente
        let standalone_canon = app.explorer.projects[1].path.clone();
        app.move_project_to_cluster(standalone_canon.clone(), Some(created.id.clone()));
        assert_eq!(app.workspace.clusters[0].project_paths.len(), 2);
        app.move_project_to_cluster(standalone_canon, None);
        assert_eq!(app.workspace.clusters[0].project_paths.len(), 1);

        // 4. Edita cluster com cores personalizadas (bg + accent, preset_id = None)
        app.open_edit_cluster_dialog(&created.id);
        app.workspace.cluster_dialog.name_input = "Faculdade Custom".to_owned();
        app.workspace.cluster_dialog.preset_id = None;
        app.workspace.cluster_dialog.bg_color = custom_bg;
        app.workspace.cluster_dialog.accent_color = custom_accent;
        app.save_cluster_dialog();

        let edited = app.workspace.find_cluster(&created.id).unwrap();
        assert_eq!(edited.name, "Faculdade Custom");
        assert_eq!(edited.preset_id, None);
        assert_eq!(edited.bg_color, custom_bg);
        assert_eq!(edited.accent_color, custom_accent);

        // Exercita renderização do Explorador (cluster expandido e recolhido) + diálogo de cluster
        app.open_edit_cluster_dialog(&created.id);
        for expanded in [true, false] {
            if expanded {
                app.explorer.expanded_clusters.insert(created.id.clone());
            } else {
                app.explorer.expanded_clusters.remove(&created.id);
            }
            let ctx = egui::Context::default();
            theme::setup(&ctx);
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1280., 800.),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw_input, |ui| {
                let ctx = ui.ctx().clone();
                egui::Panel::left("explorer")
                    .default_size(260.)
                    .frame(theme::glass_frame())
                    .show(ui, |ui| app.explorer_ui(ui));
                app.cluster_dialog_ui(&ctx);
            });
            output.textures_delta.clear();
        }
        app.workspace.cluster_dialog.open = false;
        created.id
    };

    // 5. Reabre app no mesmo store: cluster global e cores personalizadas persistem
    let mut reopened = new_headless_app_with_store(store);
    let persisted = reopened
        .workspace
        .find_cluster(&cluster_id)
        .expect("global cluster must persist across restart");
    assert_eq!(persisted.name, "Faculdade Custom");
    assert_eq!(persisted.bg_color, custom_bg);
    assert_eq!(persisted.accent_color, custom_accent);

    // 6. Importa cluster global em um segundo workspace e testa detach vs delete global
    reopened
        .create_and_activate_workspace("Cluster WS B", false)
        .unwrap();
    assert!(reopened.explorer.projects.is_empty());
    reopened.import_global_cluster_into_active_workspace(&cluster_id);
    reopened.wait_for_tree_scan();
    assert_eq!(reopened.workspace.active_clusters().len(), 1);
    assert_eq!(
        reopened.explorer.projects.len(),
        1,
        "importing global cluster must bring its projects into the workspace"
    );

    // Remover do workspace preserva cluster globalmente
    reopened.detach_cluster_from_active_workspace(&cluster_id);
    assert!(reopened.workspace.active_clusters().is_empty());
    assert!(reopened.workspace.find_cluster(&cluster_id).is_some());

    // Excluir cluster globalmente remove do store e das referências
    reopened.delete_global_cluster(&cluster_id);
    assert!(reopened.workspace.find_cluster(&cluster_id).is_none());
    assert!(workspace::WorkspaceStore::list_clusters(&reopened.workspace.store).is_empty());
}

#[test]
fn new_workspace_wizard_multi_folder_discovery_cluster_import_and_empty_creation() {
    use crate::workspace::{self, CLUSTER_COLOR_PRESETS};

    let store = temp_workspace_store("wizard-multi-folder-store");
    let root_a = temp_project_dir("wiz-root-a");
    let root_b = temp_project_dir("wiz-root-b");
    let proj_maven = root_a.join("svc-maven");
    let proj_java = root_a.join("svc-java");
    let proj_gradle = root_b.join("svc-gradle");
    fs::create_dir_all(&proj_maven).unwrap();
    fs::create_dir_all(proj_java.join("src")).unwrap();
    fs::create_dir_all(&proj_gradle).unwrap();
    fs::write(proj_maven.join("pom.xml"), "<project/>").unwrap();
    fs::write(proj_java.join("src/Main.java"), "public class Main {}").unwrap();
    fs::write(proj_gradle.join("build.gradle"), "plugins {}").unwrap();

    let proj_from_cluster = temp_project_dir("wiz-cluster-proj");
    fs::write(proj_from_cluster.join("Cl.java"), "class Cl {}").unwrap();

    let mut app = new_headless_app_with_store(store);
    let preset = &CLUSTER_COLOR_PRESETS[2];
    let global_cluster = app
        .workspace
        .store
        .create_cluster(
            "Shared Services",
            preset.bg_color,
            preset.accent_color,
            Some(preset.id.to_owned()),
            vec![proj_from_cluster.clone()],
        )
        .unwrap();

    // 1. Abre wizard e acumula projetos descobertos de duas pastas distintas + importa cluster global
    app.open_new_workspace_wizard();
    assert!(app.workspace.wizard.open);
    app.workspace.wizard.name = "Multi Folder WS".to_owned();

    let discovered_a = workspace::discover_projects_in_folder(&root_a).unwrap();
    assert_eq!(discovered_a.len(), 2);
    app.workspace
        .wizard
        .add_discovered(root_a.clone(), discovered_a);

    let discovered_b = workspace::discover_projects_in_folder(&root_b).unwrap();
    assert_eq!(discovered_b.len(), 1);
    app.workspace
        .wizard
        .add_discovered(root_b.clone(), discovered_b);

    assert_eq!(app.workspace.wizard.scanned_folders.len(), 2);
    assert_eq!(app.workspace.wizard.discovered_projects.len(), 3);

    // Seleciona apenas 2 dos 3 projetos (1 de root_a e 1 de root_b) + o cluster global
    let p_maven_disc = app
        .workspace
        .wizard
        .discovered_projects
        .iter()
        .find(|p| p.name == "svc-maven")
        .unwrap()
        .path
        .clone();
    let p_gradle_disc = app
        .workspace
        .wizard
        .discovered_projects
        .iter()
        .find(|p| p.name == "svc-gradle")
        .unwrap()
        .path
        .clone();
    app.workspace.wizard.toggle_project_selection(&p_maven_disc);
    app.workspace
        .wizard
        .toggle_project_selection(&p_gradle_disc);
    app.workspace
        .wizard
        .toggle_cluster_selection(&global_cluster.id);

    // Renderiza a janela do wizard em 1440x900 e 960x640 sem panic ou overflow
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
            app.new_workspace_wizard_ui(&ctx);
        });
        output.textures_delta.clear();
        let rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("new-workspace-wizard-modal")))
            .expect("wizard window rect must exist");
        assert!(rect.width() <= w && rect.height() <= h);
    }

    let created = app.create_workspace_from_wizard(false).unwrap();
    app.wait_for_tree_scan();
    assert!(!app.workspace.wizard.open);
    assert_eq!(created.name, "Multi Folder WS");
    assert_eq!(created.cluster_ids, vec![global_cluster.id.clone()]);
    // 2 selecionados das pastas + 1 trazido pelo cluster global
    assert_eq!(created.projects.len(), 3);
    assert_eq!(app.explorer.projects.len(), 3);

    // 2. Cria workspace vazio pelo wizard mesmo com seleções anteriores limpas
    app.open_new_workspace_wizard();
    app.workspace.wizard.name = "Workspace Vazio".to_owned();
    let empty_ws = app.create_workspace_from_wizard(true).unwrap();
    assert_eq!(empty_ws.name, "Workspace Vazio");
    assert!(empty_ws.projects.is_empty());
    assert!(empty_ws.cluster_ids.is_empty());
    assert!(!app.workspace.should_show_sample_demo());
}

#[test]
fn edit_workspace_renames_ids_projects_clusters_and_validates_collisions() {
    use super::state::ClusterDraftState;

    let store = temp_workspace_store("edit-ws-full-store");
    let proj_one = temp_project_dir("edit-proj-one");
    let proj_two = temp_project_dir("edit-proj-two");
    let proj_three = temp_project_dir("edit-proj-three");
    fs::write(proj_one.join("One.java"), "class One {}").unwrap();
    fs::write(proj_two.join("Two.java"), "class Two {}").unwrap();
    fs::write(proj_three.join("Three.java"), "class Three {}").unwrap();

    let mut app = new_headless_app_with_store(store.clone());
    let original = app
        .create_and_activate_workspace("Original WS", false)
        .unwrap();
    app.add_project_path(&proj_one);
    app.add_project_path(&proj_two);
    app.wait_for_tree_scan();
    assert_eq!(app.explorer.projects.len(), 2);

    // Abre janela de edição para o workspace ativo
    app.open_edit_workspace(&original.id).unwrap();
    assert!(app.workspace.edit_modal.open);
    assert_eq!(app.workspace.edit_modal.projects.len(), 2);

    // Valida rejeição de IDs de projeto duplicados sem alterar estado em disco
    app.workspace.edit_modal.projects[0].id_input = "dup-id".to_owned();
    app.workspace.edit_modal.projects[1].id_input = "dup-id".to_owned();
    assert!(app.commit_edit_workspace().is_err());
    assert!(app.workspace.edit_modal.error.is_some());

    // Edita identidade do workspace (nome + ID), renomeia/re-ID proj_one, remove proj_two, adiciona proj_three
    app.workspace.edit_modal.error = None;
    app.workspace.edit_modal.name_input = "Workspace Editado".to_owned();
    app.workspace.edit_modal.id_input = "ws-custom-id".to_owned();
    app.workspace.edit_modal.projects[0].name_input = "API Principal".to_owned();
    app.workspace.edit_modal.projects[0].id_input = "api-core".to_owned();
    app.workspace.edit_modal.projects[1].removed = true;
    app.workspace
        .edit_modal
        .selected_new_paths
        .push(proj_three.clone());

    // Cria e vincula um cluster diretamente pelo editor do workspace
    let mut draft = ClusterDraftState::new_default();
    draft.name_input = "Core Services".to_owned();
    draft.preset_id = None;
    draft.bg_color = [18, 46, 52, 220];
    draft.accent_color = [88, 232, 198, 255];
    draft.toggle_project(&app.workspace.edit_modal.projects[0].path);
    app.workspace.edit_modal.cluster_draft = draft;
    app.workspace.edit_modal.cluster_draft_open = true;

    // Renderiza janela de edição (com rascunho de cluster aberto e fechado) em 1440x900 e 960x640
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
            app.edit_workspace_ui(&ctx);
        });
        output.textures_delta.clear();
        let rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("edit-workspace-modal")))
            .expect("edit workspace window rect must exist");
        assert!(rect.width() <= w && rect.height() <= h);
    }

    let created_cluster = app.save_edit_workspace_cluster_draft().unwrap();
    assert!(!app.workspace.edit_modal.cluster_draft_open);
    assert!(
        app.workspace
            .edit_modal
            .is_cluster_attached(&created_cluster.id)
    );

    let updated = app.commit_edit_workspace().unwrap();
    app.wait_for_tree_scan();
    assert!(!app.workspace.edit_modal.open);
    assert_eq!(updated.id, "ws-custom-id");
    assert_eq!(updated.name, "Workspace Editado");
    assert_eq!(updated.projects.len(), 2);
    assert_eq!(updated.projects[0].id, "api-core");
    assert_eq!(updated.projects[0].display_name(), "API Principal");
    assert!(same_file_path(&updated.projects[1].path, &proj_three));
    assert_eq!(updated.cluster_ids, vec![created_cluster.id.clone()]);

    // Pastas em disco do projeto removido permanecem intactas
    assert!(proj_two.join("Two.java").is_file());
    // Nome customizado reflete imediatamente no Explorador
    assert_eq!(app.explorer.projects[0].name, "API Principal");

    // Reabre no mesmo store: novo ID, nome, projetos e cluster persistem como último workspace ativo
    let reopened = new_headless_app_with_store(store);
    let active = reopened.workspace.active.as_ref().unwrap();
    assert_eq!(active.id, "ws-custom-id");
    assert_eq!(active.name, "Workspace Editado");
    assert_eq!(active.projects.len(), 2);
    assert_eq!(active.projects[0].id, "api-core");
    assert_eq!(active.projects[0].display_name(), "API Principal");
    assert_eq!(active.cluster_ids, vec![created_cluster.id]);
}

#[test]
fn edit_workspace_and_wizard_windows_keep_stable_bounded_width_across_frames() {
    use super::state::ClusterDraftState;
    use crate::workspace::{self, CLUSTER_COLOR_PRESETS};

    let store = temp_workspace_store("ws-window-stability-store");
    let deep_root_a =
        temp_project_dir("very-long-parent-directory-name-for-layout-stability-testing-alpha");
    let deep_root_b =
        temp_project_dir("very-long-parent-directory-name-for-layout-stability-testing-beta");
    let proj_a = deep_root_a.join("enterprise-microservice-order-processing-service-java21");
    let proj_b = deep_root_a.join("enterprise-microservice-billing-reconciliation-engine");
    let proj_c = deep_root_b.join("enterprise-shared-authentication-and-audit-gateway");
    fs::create_dir_all(&proj_a).unwrap();
    fs::create_dir_all(&proj_b).unwrap();
    fs::create_dir_all(&proj_c).unwrap();
    fs::write(proj_a.join("pom.xml"), "<project/>").unwrap();
    fs::write(proj_b.join("pom.xml"), "<project/>").unwrap();
    fs::write(proj_c.join("build.gradle"), "plugins {}").unwrap();

    let mut app = new_headless_app_with_store(store);
    let ws = app
        .create_and_activate_workspace("Stability Test Workspace", false)
        .unwrap();
    app.add_project_path(&proj_a);
    app.add_project_path(&proj_b);

    let preset = &CLUSTER_COLOR_PRESETS[0];
    let cluster = app
        .workspace
        .store
        .create_cluster(
            "Cluster com Nome Muito Extenso Para Testar Truncamento de Layout",
            preset.bg_color,
            preset.accent_color,
            Some(preset.id.to_owned()),
            vec![proj_a.clone()],
        )
        .unwrap();
    app.workspace.refresh_clusters();

    // 1. Testa Editar Workspace por 15 frames consecutivos em 1440x900 e 960x640,
    //    tanto com a lista Projetos+Clusters quanto com o editor de Cluster aberto,
    //    com projetos descobertos longos e com ID inválido (ícone vermelho + tooltip).
    app.open_edit_workspace(&ws.id).unwrap();
    app.workspace.edit_modal.id_input = "INVALID ID!".to_owned();
    app.workspace.edit_modal.projects[1].id_input = "bad id".to_owned();
    let disc_a = workspace::discover_projects_in_folder(&deep_root_a).unwrap();
    let disc_b = workspace::discover_projects_in_folder(&deep_root_b).unwrap();
    app.workspace
        .edit_modal
        .add_discovered(deep_root_a.clone(), disc_a.clone());
    app.workspace
        .edit_modal
        .add_discovered(deep_root_b.clone(), disc_b.clone());
    app.workspace.edit_modal.toggle_new_path(&proj_c);
    app.workspace.edit_modal.cluster_draft = ClusterDraftState::from_cluster(&cluster);

    for draft_open in [false, true] {
        app.workspace.edit_modal.cluster_draft_open = draft_open;
        for (w, h) in [(1440.0_f32, 900.0_f32), (960.0_f32, 640.0_f32)] {
            let ctx = egui::Context::default();
            theme::setup(&ctx);
            let mut widths = Vec::new();
            let mut heights = Vec::new();
            for _frame in 0..15 {
                let raw_input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::Vec2::new(w, h),
                    )),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw_input, |ui| {
                    let ctx = ui.ctx().clone();
                    app.edit_workspace_ui(&ctx);
                });
                output.textures_delta.clear();
                let rect = ctx
                    .memory(|m| m.area_rect(egui::Id::unique("edit-workspace-modal")))
                    .expect("edit-workspace-modal rect must exist");
                assert!(
                    rect.width() <= w && rect.height() <= h && rect.width() <= 980.0,
                    "edit_workspace_ui exceeded bounds on {w}x{h} (draft_open={draft_open}): {rect:?}"
                );
                widths.push(rect.width());
                heights.push(rect.height());
            }
            let settled_w = widths[2];
            let settled_h = heights[2];
            for frame_idx in 3..widths.len() {
                assert!(
                    (widths[frame_idx] - settled_w).abs() <= 0.5,
                    "edit_workspace_ui width grew/drifted at frame {frame_idx} ({w}x{h}, draft_open={draft_open}): {widths:?}"
                );
                assert!(
                    (heights[frame_idx] - settled_h).abs() <= 0.5,
                    "edit_workspace_ui height drifted at frame {frame_idx} ({w}x{h}, draft_open={draft_open}): {heights:?}"
                );
            }
        }
    }
    app.close_edit_workspace();

    // 2. Testa Novo Workspace Wizard por 15 frames consecutivos em 1440x900 e 960x640
    app.open_new_workspace_wizard();
    app.workspace.wizard.name = "Novo Workspace Estabilidade".to_owned();
    app.workspace.wizard.add_discovered(deep_root_a, disc_a);
    app.workspace.wizard.add_discovered(deep_root_b, disc_b);
    app.workspace.wizard.toggle_cluster_selection(&cluster.id);

    for (w, h) in [(1440.0_f32, 900.0_f32), (960.0_f32, 640.0_f32)] {
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let mut widths = Vec::new();
        let mut heights = Vec::new();
        for _frame in 0..15 {
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(w, h),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw_input, |ui| {
                let ctx = ui.ctx().clone();
                app.new_workspace_wizard_ui(&ctx);
            });
            output.textures_delta.clear();
            let rect = ctx
                .memory(|m| m.area_rect(egui::Id::unique("new-workspace-wizard-modal")))
                .expect("new-workspace-wizard-modal rect must exist");
            assert!(
                rect.width() <= w && rect.height() <= h && rect.width() <= 880.0,
                "new_workspace_wizard_ui exceeded bounds on {w}x{h}: {rect:?}"
            );
            widths.push(rect.width());
            heights.push(rect.height());
        }
        let settled_w = widths[2];
        let settled_h = heights[2];
        for frame_idx in 3..widths.len() {
            assert!(
                (widths[frame_idx] - settled_w).abs() <= 0.5,
                "new_workspace_wizard_ui width grew/drifted at frame {frame_idx} ({w}x{h}): {widths:?}"
            );
            assert!(
                (heights[frame_idx] - settled_h).abs() <= 0.5,
                "new_workspace_wizard_ui height drifted at frame {frame_idx} ({w}x{h}): {heights:?}"
            );
        }
    }
}

#[test]
fn cluster_v2_local_vs_global_single_cluster_invariant_and_eight_presets() {
    use crate::workspace::{self, CLUSTER_COLOR_PRESETS};

    // Req 4: 8 paletas prontas incluindo Branco e Cinza Claro
    assert_eq!(CLUSTER_COLOR_PRESETS.len(), 8);
    let white = workspace::find_cluster_preset("white").expect("white preset must exist");
    assert_eq!(white.name, "Branco");
    let light_gray =
        workspace::find_cluster_preset("light-gray").expect("light-gray preset must exist");
    assert_eq!(light_gray.name, "Cinza Claro");

    let store = temp_workspace_store("cluster-v2-scope-store");
    let proj_1 = temp_project_dir("cl-v2-proj-1");
    let proj_2 = temp_project_dir("cl-v2-proj-2");
    fs::write(proj_1.join("One.java"), "class One {}").unwrap();
    fs::write(proj_2.join("Two.java"), "class Two {}").unwrap();

    let mut app = new_headless_app_with_store(store.clone());
    let ws_a = app
        .create_and_activate_workspace("WS Alpha", false)
        .unwrap();
    app.add_project_path(&proj_1);
    app.add_project_path(&proj_2);
    app.wait_for_tree_scan();
    let proj_1_canon = app.explorer.projects[0].path.clone();
    let proj_2_canon = app.explorer.projects[1].path.clone();

    let ws_b = app.create_and_activate_workspace("WS Beta", false).unwrap();
    app.switch_workspace(&ws_a.id).unwrap();

    // Req 1: Cria cluster LOCAL no WS Alpha usando paleta Branco
    app.open_new_cluster_dialog(Some(proj_1_canon.clone()));
    app.workspace.cluster_dialog.name_input = "Local Alpha".to_owned();
    app.workspace.cluster_dialog.is_local = true;
    app.workspace.cluster_dialog.apply_preset(white);
    app.save_cluster_dialog();

    let local_cluster = app
        .workspace
        .clusters
        .iter()
        .find(|c| c.name == "Local Alpha")
        .expect("local cluster must be saved")
        .clone();
    assert!(local_cluster.is_local());
    assert!(!local_cluster.is_global());
    assert!(!local_cluster.can_export());
    assert_eq!(
        local_cluster.local_workspace_id.as_deref(),
        Some(ws_a.id.as_str())
    );
    assert!(local_cluster.is_visible_in_workspace(&ws_a.id));
    assert!(!local_cluster.is_visible_in_workspace(&ws_b.id));
    assert!(!local_cluster.is_importable_into_workspace(&ws_b.id));

    // Cluster local nunca aparece na lista de clusters globais importáveis nem nos visíveis de WS Beta
    assert!(
        app.workspace
            .importable_global_clusters(&[])
            .iter()
            .all(|c| c.id != local_cluster.id)
    );
    assert!(
        app.workspace
            .workspace_visible_clusters(&ws_b.id)
            .iter()
            .all(|c| c.id != local_cluster.id)
    );
    let mut ws_b_manifest = store.load_workspace(&ws_b.id).unwrap();
    assert!(
        workspace::import_cluster_into_workspace(&mut ws_b_manifest, &local_cluster).is_err(),
        "importing another workspace's local cluster must fail"
    );

    // Req 3: Invariante de um único cluster por projeto no workspace
    let ws_a_cluster_ids = app.workspace.active.as_ref().unwrap().cluster_ids.clone();
    assert!(workspace::is_project_in_other_cluster(
        &app.workspace.clusters,
        &ws_a_cluster_ids,
        None,
        &proj_1_canon,
    ));
    assert!(!workspace::is_project_in_other_cluster(
        &app.workspace.clusters,
        &ws_a_cluster_ids,
        Some(&local_cluster.id),
        &proj_1_canon,
    ));
    assert!(!workspace::is_project_in_other_cluster(
        &app.workspace.clusters,
        &ws_a_cluster_ids,
        None,
        &proj_2_canon,
    ));

    // Cria cluster GLOBAL com proj_2 usando paleta Cinza Claro e importa no WS Beta
    app.open_new_cluster_dialog(Some(proj_2_canon.clone()));
    app.workspace.cluster_dialog.name_input = "Global Shared".to_owned();
    app.workspace.cluster_dialog.is_local = false;
    app.workspace.cluster_dialog.apply_preset(light_gray);
    app.save_cluster_dialog();

    let global_cluster = app
        .workspace
        .clusters
        .iter()
        .find(|c| c.name == "Global Shared")
        .expect("global cluster must exist")
        .clone();
    assert!(global_cluster.is_global());
    assert!(global_cluster.can_export());
    assert!(global_cluster.is_importable_into_workspace(&ws_b.id));

    app.switch_workspace(&ws_b.id).unwrap();
    app.import_global_cluster_into_active_workspace(&global_cluster.id);
    assert!(
        store
            .load_workspace(&ws_b.id)
            .unwrap()
            .cluster_ids
            .contains(&global_cluster.id)
    );

    // Converte Global Shared -> Local no WS Alpha: deve desvincular automaticamente do WS Beta
    app.switch_workspace(&ws_a.id).unwrap();
    app.open_edit_cluster_dialog(&global_cluster.id);
    app.workspace.cluster_dialog.is_local = true;
    app.save_cluster_dialog();
    let converted = app.workspace.find_cluster(&global_cluster.id).unwrap();
    assert!(converted.is_local());
    assert_eq!(
        converted.local_workspace_id.as_deref(),
        Some(ws_a.id.as_str())
    );
    assert!(
        !store
            .load_workspace(&ws_b.id)
            .unwrap()
            .cluster_ids
            .contains(&global_cluster.id),
        "converting cluster to Local in WS Alpha must detach it from WS Beta"
    );

    // Exclusividade no backend: criar novo cluster com proj_1 remove proj_1 do cluster anterior no mesmo WS
    let ws_a_ids_now = app.workspace.active.as_ref().unwrap().cluster_ids.clone();
    let exclusive = store
        .create_cluster_with_scope(
            "Exclusive Cluster",
            white.bg_color,
            white.accent_color,
            Some(white.id.to_owned()),
            vec![proj_1_canon.clone()],
            None,
            &ws_a_ids_now,
        )
        .unwrap();
    app.workspace.refresh_clusters();
    assert!(exclusive.contains_project(&proj_1_canon));
    assert!(
        !app.workspace
            .find_cluster(&local_cluster.id)
            .unwrap()
            .contains_project(&proj_1_canon),
        "project must belong to at most one cluster within a workspace"
    );

    // Renomear ID do WS Alpha migra local_workspace_id; excluir WS Alpha apaga clusters locais mas preserva globais
    app.open_edit_workspace(&ws_a.id).unwrap();
    app.workspace.edit_modal.id_input = "ws-alpha-renamed".to_owned();
    app.commit_edit_workspace().unwrap();
    app.workspace.refresh_clusters();
    assert_eq!(
        app.workspace
            .find_cluster(&local_cluster.id)
            .unwrap()
            .local_workspace_id
            .as_deref(),
        Some("ws-alpha-renamed")
    );

    app.delete_workspace_by_id("ws-alpha-renamed").unwrap();
    app.workspace.refresh_clusters();
    assert!(app.workspace.find_cluster(&local_cluster.id).is_none());
    assert!(app.workspace.find_cluster(&global_cluster.id).is_none());
    assert!(
        app.workspace.find_cluster(&exclusive.id).is_some(),
        "deleting a workspace must preserve global clusters"
    );
}

#[test]
fn cluster_dialog_v2_two_column_window_stays_bounded_and_stable_across_frames() {
    use crate::workspace;

    let store = temp_workspace_store("cluster-dialog-v2-stability");
    let proj_a = temp_project_dir("cluster-preview-enterprise-order-service-alpha");
    let proj_b = temp_project_dir("cluster-preview-enterprise-billing-service-beta");
    let proj_c = temp_project_dir("cluster-preview-enterprise-audit-service-gamma");
    fs::write(proj_a.join("A.java"), "class A {}").unwrap();
    fs::write(proj_b.join("B.java"), "class B {}").unwrap();
    fs::write(proj_c.join("C.java"), "class C {}").unwrap();

    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Cluster Dialog Stability", false)
        .unwrap();
    app.add_project_path(&proj_a);
    app.add_project_path(&proj_b);
    app.add_project_path(&proj_c);

    let paths: Vec<PathBuf> = app
        .explorer
        .projects
        .iter()
        .map(|p| p.path.clone())
        .collect();
    let white = workspace::find_cluster_preset("white").unwrap();
    let light_gray = workspace::find_cluster_preset("light-gray").unwrap();

    for (case_idx, (is_local, selected_count, preset)) in
        [(false, 0usize, white), (true, 3usize, light_gray)]
            .into_iter()
            .enumerate()
    {
        app.open_new_cluster_dialog(None);
        app.workspace.cluster_dialog.name_input = format!("Cluster Estabilidade #{case_idx}");
        app.workspace.cluster_dialog.is_local = is_local;
        app.workspace.cluster_dialog.apply_preset(preset);
        app.workspace.cluster_dialog.selected_project_paths =
            paths.iter().take(selected_count).cloned().collect();

        for (w, h) in [(1440.0_f32, 900.0_f32), (960.0_f32, 640.0_f32)] {
            let ctx = egui::Context::default();
            theme::setup(&ctx);
            let mut widths = Vec::new();
            let mut heights = Vec::new();
            for _frame in 0..15 {
                let raw_input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::Vec2::new(w, h),
                    )),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw_input, |ui| {
                    let ctx = ui.ctx().clone();
                    app.cluster_dialog_ui(&ctx);
                });
                output.textures_delta.clear();
                let rect = ctx
                    .memory(|m| {
                        m.areas()
                            .visible_layer_ids()
                            .into_iter()
                            .filter(|layer| layer.order == egui::Order::Middle)
                            .find_map(|layer| m.area_rect(layer.id))
                    })
                    .expect("cluster dialog window rect must exist");
                assert!(
                    rect.width() <= w && rect.height() <= h && rect.width() <= 800.0,
                    "cluster_dialog_ui exceeded bounds on {w}x{h} (case={case_idx}): {rect:?}"
                );
                widths.push(rect.width());
                heights.push(rect.height());
            }
            let settled_w = widths[2];
            let settled_h = heights[2];
            for frame_idx in 3..widths.len() {
                assert!(
                    (widths[frame_idx] - settled_w).abs() <= 0.5,
                    "cluster_dialog_ui width drifted at frame {frame_idx} ({w}x{h}): {widths:?}"
                );
                assert!(
                    (heights[frame_idx] - settled_h).abs() <= 0.5,
                    "cluster_dialog_ui height drifted at frame {frame_idx} ({w}x{h}): {heights:?}"
                );
            }
        }
    }
}

#[test]
fn projects_start_collapsed_explorer_caches_sections_and_cluster_scope_resolves() {
    let store_dir = temp_project_dir("perf-cluster-scope-store");
    let proj_a = temp_project_dir("perf-proj-a");
    let proj_b = temp_project_dir("perf-proj-b");
    let proj_c = temp_project_dir("perf-proj-c");
    fs::write(proj_a.join("Alpha.java"), "public class Alpha {}").unwrap();
    fs::write(proj_b.join("Beta.java"), "public class Beta {}").unwrap();
    fs::write(proj_c.join("Gamma.java"), "public class Gamma {}").unwrap();

    let runtime = ExecutionCoordinator::new(Arc::new(|| {}));
    let mut app = BlackHoleApp::new_with_runtime_and_store(runtime, WorkspaceStore::new(store_dir));
    app.add_project_path(&proj_a);
    app.add_project_path(&proj_b);
    app.add_project_path(&proj_c);
    app.wait_for_tree_scan();

    // Todos os projetos devem iniciar fechados por padrão
    assert!(app.explorer.expanded_nodes.is_empty());

    // Cria cluster contendo proj_a e proj_b (proj_c fica independente)
    app.open_new_cluster_dialog(Some(proj_a.clone()));
    app.workspace.cluster_dialog.name_input = "Core Services".to_owned();
    app.workspace.cluster_dialog.toggle_project(&proj_b);
    app.save_cluster_dialog();

    // Renderiza 2 frames do explorador e garante reaproveitamento do cache
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280., 800.),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw_input.clone(), |ui| {
        egui::Panel::left("explorer")
            .default_size(255.)
            .show(ui, |ui| app.explorer_ui(ui));
    });
    out.textures_delta.clear();
    let ptr_first = app
        .explorer
        .sections_cache
        .as_ref()
        .expect("cache populated")
        .sections
        .standalone_projects
        .as_ptr();

    let mut out = ctx.run_ui(raw_input, |ui| {
        egui::Panel::left("explorer")
            .default_size(255.)
            .show(ui, |ui| app.explorer_ui(ui));
    });
    out.textures_delta.clear();
    let ptr_second = app
        .explorer
        .sections_cache
        .as_ref()
        .expect("cache reused")
        .sections
        .standalone_projects
        .as_ptr();
    assert_eq!(
        ptr_first, ptr_second,
        "explorer_ui não deve reconstruir ExplorerSections em frames sem alteração"
    );

    // Resolução de escopo Cluster na paleta:
    // 1) Arquivo aberto em proj_a -> resolve Cluster "Core Services" com proj_a e proj_b
    assert!(app.open_path(proj_a.join("Alpha.java")));
    app.ui.search_scope_mode = super::palette::SearchScopeMode::Cluster;
    match app.resolve_search_scope() {
        super::palette::SearchScope::Cluster { name, roots } => {
            assert_eq!(name, "Core Services");
            assert_eq!(roots.len(), 2);
        }
        other => panic!("esperava SearchScope::Cluster, obtido {other:?}"),
    }

    // 2) Arquivo aberto em proj_c (fora de cluster) -> resolve SearchScope::NoCluster
    assert!(app.open_path(proj_c.join("Gamma.java")));
    assert!(matches!(
        app.resolve_search_scope(),
        super::palette::SearchScope::NoCluster { .. }
    ));

    // 3) Reabrir workspace do zero mantém projetos fechados por padrão mesmo com abas salvas
    let ws_id = app.workspace.active.as_ref().unwrap().id.clone();
    let reloaded = app.workspace.store.load_workspace(&ws_id).unwrap();
    app.activate_workspace_manifest(reloaded, false);
    assert!(
        app.explorer.expanded_nodes.is_empty(),
        "reabrir workspace deve manter todos os projetos fechados por padrão"
    );
}

#[test]
fn workspace_pill_opens_dropdown_switches_workspace_and_opens_manager_via_gerenciar() {
    let store = temp_workspace_store("ws-dropdown-store");
    let proj_a = temp_project_dir("ws-dropdown-a");
    let proj_b = temp_project_dir("ws-dropdown-b");
    fs::write(proj_a.join("A.java"), "class A {}").unwrap();
    fs::write(proj_b.join("B.java"), "class B {}").unwrap();

    let mut app = new_headless_app_with_store(store);
    let ws_a = app
        .create_and_activate_workspace("Alpha WS", false)
        .unwrap();
    app.add_project_path(&proj_a);
    let ws_b = app.create_and_activate_workspace("Beta WS", false).unwrap();
    app.add_project_path(&proj_b);
    assert_eq!(app.workspace.active_name(), Some("Beta WS"));

    let ctx = egui::Context::default();
    theme::setup(&ctx);

    let run_frame = |app: &mut BlackHoleApp, events: Vec<egui::Event>| {
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1280., 800.),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            let ctx = ui.ctx().clone();
            egui::Panel::top("toolbar")
                .exact_size(64.)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| app.toolbar(ui));
            app.workspace_dropdown_ui(&ctx);
            app.workspace_manager_ui(&ctx);
            app.pending_workspace_switch_modal_ui(&ctx);
        });
        out.textures_delta.clear();
    };

    let click_at = |app: &mut BlackHoleApp, pos: egui::Pos2| {
        run_frame(app, vec![egui::Event::PointerMoved(pos)]);
        run_frame(
            app,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_frame(
            app,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    };

    // Frame inicial para calcular a posição do botão de workspaces na toolbar
    run_frame(&mut app, Vec::new());
    let pill_rect = app
        .workspace
        .dropdown_anchor
        .expect("workspace pill rect must be recorded");

    // 1. Clicar no botão de workspaces abre o dropdown (e NÃO abre o gerenciador direto)
    click_at(&mut app, pill_rect.center());
    assert!(app.workspace.dropdown_open);
    assert!(!app.workspace.manager_open);

    let dropdown_rect = ctx
        .memory(|m| m.area_rect(egui::Id::unique("workspace-dropdown")))
        .expect("workspace dropdown rect must exist");
    assert!(dropdown_rect.top() >= pill_rect.bottom());
    assert!(dropdown_rect.right() <= 1280.0 && dropdown_rect.bottom() <= 800.0);

    // 2. Clicar no item inativo (Alpha WS) exibe confirmação no canto esquerdo sem trocar ainda
    let alpha_idx = app
        .workspace
        .summaries
        .iter()
        .position(|s| s.id == ws_a.id)
        .expect("Alpha WS must be in summaries");
    let beta_idx = app
        .workspace
        .summaries
        .iter()
        .position(|s| s.id == ws_b.id)
        .expect("Beta WS must be in summaries");
    assert_ne!(alpha_idx, beta_idx);

    let gerenciar_pos = egui::pos2(dropdown_rect.center().x, dropdown_rect.bottom() - 20.0);
    // Header tem ~20px + margem 6px = 26px; cada linha tem 30px + 2px spacing
    let alpha_y = dropdown_rect.top() + 28.0 + alpha_idx as f32 * 32.0 + 15.0;
    click_at(&mut app, egui::pos2(dropdown_rect.center().x, alpha_y));
    assert!(
        app.workspace.dropdown_open,
        "dropdown deve permanecer aberto aguardando clique no confirmar"
    );
    assert_eq!(
        app.workspace.dropdown_confirm_id.as_deref(),
        Some(ws_a.id.as_str())
    );
    assert_eq!(app.workspace.active_name(), Some("Beta WS"));

    run_frame(&mut app, Vec::new());
    let confirm_rect = app
        .workspace
        .dropdown_confirm_rect
        .expect("botão confirmar deve estar visível");
    assert!(
        confirm_rect.left() < dropdown_rect.left() + 30.0,
        "botão confirmar deve aparecer no canto esquerdo do dropdown"
    );

    // Clicar no botão confirmar no canto esquerdo da linha troca para Alpha WS e fecha o dropdown
    click_at(&mut app, confirm_rect.center());
    assert!(!app.workspace.dropdown_open);
    assert!(app.workspace.dropdown_confirm_id.is_none());
    assert_eq!(app.workspace.active_name(), Some("Alpha WS"));

    // 3. Reabrir o dropdown e clicar em "Gerenciar" abre o gerenciador de workspaces
    run_frame(&mut app, Vec::new());
    let pill_rect = app.workspace.dropdown_anchor.unwrap();
    click_at(&mut app, pill_rect.center());
    assert!(app.workspace.dropdown_open);

    click_at(&mut app, gerenciar_pos);
    assert!(!app.workspace.dropdown_open);
    assert!(app.workspace.manager_open);
}

#[test]
fn elapsed_timer_omits_milliseconds_at_one_minute_or_more() {
    use super::console::presentation::format_elapsed;
    use std::time::Duration;

    assert_eq!(format_elapsed(Duration::from_millis(450)), "0.45s");
    assert_eq!(format_elapsed(Duration::from_millis(59_990)), "59.99s");
    assert_eq!(format_elapsed(Duration::from_secs(60)), "1m 00s");
    assert_eq!(format_elapsed(Duration::from_millis(65_750)), "1m 05s");
    assert_eq!(format_elapsed(Duration::from_millis(150_999)), "2m 30s");
}

#[test]
fn collapsed_cluster_keeps_same_width_and_header_height_as_expanded_cluster() {
    use super::explorer::panel_ui::render_cluster_section;
    use super::explorer::tree::build_explorer_sections;

    let store_dir = temp_project_dir("cluster-size-consistency-store");
    let proj_a = temp_project_dir("cluster-size-proj-a");
    fs::write(proj_a.join("Main.java"), "class Main {}").unwrap();

    let mut app = new_headless_app_with_store(WorkspaceStore::new(store_dir));
    app.add_project_path(&proj_a);
    app.open_new_cluster_dialog(Some(proj_a.clone()));
    app.workspace.cluster_dialog.name_input = "DANTES".to_owned();
    app.save_cluster_dialog();

    let active_clusters = app.workspace.active_clusters();
    let sections = build_explorer_sections(
        &app.explorer.projects,
        &app.workspace.missing_projects,
        None,
        &active_clusters,
        &app.editor.documents,
        false,
    );
    let cluster = &sections.clusters[0];
    let cluster_id = cluster.id.clone();

    let mut measure_cluster_rect = |expanded: bool| -> egui::Rect {
        if expanded {
            app.explorer.expanded_clusters.insert(cluster_id.clone());
        } else {
            app.explorer.expanded_clusters.remove(&cluster_id);
        }
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1280., 800.),
            )),
            ..Default::default()
        };
        let mut measured = None;
        let mut out = ctx.run_ui(raw_input, |ui| {
            egui::Panel::left("explorer")
                .exact_size(255.)
                .frame(theme::glass_frame())
                .show(ui, |ui| {
                    let mut sample_open = None;
                    let mut path_open = None;
                    let mut relocate_missing = None;
                    let mut clicked_selection = None;
                    let mut right_clicked = None;
                    let resp = render_cluster_section(
                        ui,
                        cluster,
                        None,
                        None,
                        &mut app.explorer.expanded_clusters,
                        &mut app.explorer.expanded_nodes,
                        &mut sample_open,
                        &mut path_open,
                        &mut relocate_missing,
                        &mut clicked_selection,
                        &mut right_clicked,
                    );
                    measured = Some(resp.rect);
                });
        });
        out.textures_delta.clear();
        measured.expect("cluster section rect must be measured")
    };

    let expanded_rect = measure_cluster_rect(true);
    let collapsed_rect = measure_cluster_rect(false);
    assert!(
        (expanded_rect.width() - collapsed_rect.width()).abs() <= 0.5,
        "largura do cluster expandido ({}) deve ser igual ao retraído ({})",
        expanded_rect.width(),
        collapsed_rect.width()
    );
    assert!(
        (collapsed_rect.height() - 38.5).abs() <= 0.5,
        "altura do cluster retraído ({}) deve equivaler ao cabeçalho + borda/margem até a linha divisória (~38.5px)",
        collapsed_rect.height()
    );
}

#[test]
fn collapsed_and_expanded_clusters_do_not_grow_explorer_width_across_frames() {
    let store_dir = temp_project_dir("cluster-growth-store");
    let proj_a = temp_project_dir("cluster-growth-proj-a");
    fs::write(proj_a.join("Main.java"), "class Main {}").unwrap();

    let mut app = new_headless_app_with_store(WorkspaceStore::new(store_dir));
    app.add_project_path(&proj_a);
    app.open_new_cluster_dialog(Some(proj_a.clone()));
    app.workspace.cluster_dialog.name_input = "DANTES".to_owned();
    app.save_cluster_dialog();
    let cluster_id = app.workspace.clusters[0].id.clone();

    for expanded in [false, true] {
        if expanded {
            app.explorer.expanded_clusters.insert(cluster_id.clone());
        } else {
            app.explorer.expanded_clusters.remove(&cluster_id);
        }
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let mut frame = |events| {
            let raw_input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1440., 900.),
                )),
                ..Default::default()
            };
            let mut panel_w = 0.0;
            let mut out = ctx.run_ui(raw_input, |ui| {
                let r = egui::Panel::left("explorer")
                    .default_size(255.)
                    .min_size(190.)
                    .max_size(400.)
                    .resizable(true)
                    .frame(theme::glass_frame())
                    .show(ui, |ui| app.explorer_ui(ui));
                panel_w = r.response.rect.width();
            });
            out.textures_delta.clear();
            panel_w
        };
        let start = egui::pos2(frame(vec![]), 200.);
        let end = egui::pos2(start.x - 50., start.y);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(start)]);
        frame(vec![button(start, true)]);
        frame(vec![egui::Event::PointerMoved(end)]);
        frame(vec![]);
        frame(vec![button(end, false)]);

        let widths: Vec<_> = (0..12).map(|_| frame(vec![])).collect();
        assert!(
            widths.iter().all(|w| (w - end.x).abs() <= 0.5),
            "largura esperada após arrastar: {} (expanded={expanded}), medidas: {widths:?}",
            end.x
        );
    }
}

#[test]
fn split_screen_supports_up_to_16_editor_panes_and_layout_presets() {
    let mut app = new_headless_app();
    let dir = temp_project_dir("split-16-panes");
    let mut paths = Vec::new();
    for i in 0..16 {
        let p = dir.join(format!("File{i:02}.java"));
        fs::write(&p, format!("public class File{i:02} {{}}\n")).unwrap();
        assert!(app.open_path(p.clone()));
        paths.push(p);
    }
    assert_eq!(app.editor.tabs.len(), 18);

    for (preset, expected_panes) in [
        (super::split::LayoutPreset::Split2Horizontal, 2),
        (super::split::LayoutPreset::Grid4, 4),
        (super::split::LayoutPreset::Grid8, 8),
        (super::split::LayoutPreset::Grid16, 16),
    ] {
        app.apply_split_preset(preset);
        assert_eq!(app.editor.layout.editor_pane_count(), expected_panes);
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200., 800.));
        let (pane_rects, _) = app.editor.layout.compute_geometry(bounds);
        let editor_rects: Vec<_> = pane_rects.iter().filter(|p| p.is_editor).collect();
        assert_eq!(editor_rects.len(), expected_panes);
        for pr in &editor_rects {
            assert!(pr.rect.width() > 40.0 && pr.rect.height() > 40.0);
        }
    }

    // 17ª divisão deve ser recusada (limite de 16 editores simultâneos)
    app.split_focused_pane(super::split::SplitAxis::Horizontal);
    assert_eq!(app.editor.layout.editor_pane_count(), 16);
    assert!(app.ui.notification.as_ref().is_some_and(|(_, err)| *err));
}

#[test]
fn split_screen_quarter_terminal_half_file_quarter_files_and_drag_swap_reorder() {
    let mut app = new_headless_app();
    let dir = temp_project_dir("split-drag-reorder");
    for name in ["One.java", "Two.java", "Three.java"] {
        let p = dir.join(name);
        fs::write(
            &p,
            format!("class {} {{}}\n", name.trim_end_matches(".java")),
        )
        .unwrap();
        assert!(app.open_path(p));
    }

    app.apply_split_preset(super::split::LayoutPreset::HalfTerminalHalfEditorHorizontal);
    assert!(app.ui.console_open);
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1205., 800.));
    let (panes_half, _) = app.editor.layout.compute_geometry(bounds);
    let console_half = panes_half.iter().find(|p| !p.is_editor).unwrap();
    let editor_half = panes_half.iter().find(|p| p.is_editor).unwrap();
    assert!((console_half.rect.width() - editor_half.rect.width()).abs() <= 2.0);

    // 1/4 Terminal · 1/2 Arquivo · 1/4 Arquivos
    app.apply_split_preset(super::split::LayoutPreset::QuarterTerminalHalfFileQuarterFiles);
    let (panes_q, _) = app.editor.layout.compute_geometry(bounds);
    let console_q = panes_q.iter().find(|p| !p.is_editor).unwrap();
    let editors_q: Vec<_> = panes_q.iter().filter(|p| p.is_editor).collect();
    assert_eq!(editors_q.len(), 3);
    assert!(
        (console_q.rect.width() - 300.0).abs() <= 4.0,
        "terminal deve ocupar ~1/4 (~300px), obteve {}",
        console_q.rect.width()
    );
    assert!(
        (editors_q[0].rect.width() - 600.0).abs() <= 4.0,
        "arquivo principal deve ocupar ~1/2 (~600px), obteve {}",
        editors_q[0].rect.width()
    );
    assert!(
        (editors_q[1].rect.width() - 300.0).abs() <= 4.0
            && (editors_q[2].rect.width() - 300.0).abs() <= 4.0,
        "arquivos da direita devem ocupar ~1/4 (~300px)"
    );

    // Trocar posição (swap) entre o Terminal (esquerda 1/4) e o Arquivo principal (meio 1/2)
    let console_id = console_q.pane_id;
    let middle_editor_id = editors_q[0].pane_id;
    assert!(app.editor.layout.move_pane(
        console_id,
        middle_editor_id,
        super::split::DropZone::Center
    ));
    let (panes_swapped, _) = app.editor.layout.compute_geometry(bounds);
    let swapped_console = panes_swapped.iter().find(|p| !p.is_editor).unwrap();
    let swapped_middle_editor = panes_swapped
        .iter()
        .find(|p| p.pane_id == middle_editor_id)
        .unwrap();
    assert!((swapped_middle_editor.rect.left() - 0.0).abs() <= 1.0);
    assert!((swapped_console.rect.width() - 600.0).abs() <= 4.0);

    // Mover aba de um painel para outro
    let target_pane = editors_q[1].pane_id;
    let doc_to_move = app
        .editor
        .layout
        .editor_pane(middle_editor_id)
        .unwrap()
        .active;
    assert!(app.editor.layout.move_tab(
        middle_editor_id,
        doc_to_move,
        target_pane,
        super::split::DropZone::Center
    ));
    assert!(
        app.editor
            .layout
            .editor_pane(target_pane)
            .unwrap()
            .tabs
            .contains(&doc_to_move)
    );
}

#[test]
fn split_screen_persists_and_restores_across_workspace_reopen() {
    let store = temp_workspace_store("split-persist-store");
    let proj_dir = temp_project_dir("split-persist-proj");
    let a = proj_dir.join("A.java");
    let b = proj_dir.join("B.java");
    let c = proj_dir.join("C.java");
    fs::write(&a, "class A {}").unwrap();
    fs::write(&b, "class B {}").unwrap();
    fs::write(&c, "class C {}").unwrap();

    {
        let mut app = new_headless_app_with_store(store.clone());
        app.create_and_activate_workspace("SplitWS", false).unwrap();
        app.add_project_path(&proj_dir);
        assert!(app.open_path(a.clone()));
        assert!(app.open_path(b.clone()));
        assert!(app.open_path(c.clone()));
        app.apply_split_preset(super::split::LayoutPreset::QuarterTerminalHalfFileQuarterFiles);
        assert_eq!(app.editor.layout.editor_pane_count(), 3);
        assert!(app.ui.console_open);
    }

    let reopened = new_headless_app_with_store(store);
    assert_eq!(reopened.editor.layout.editor_pane_count(), 3);
    assert!(reopened.ui.console_open);
    assert!(reopened.editor.layout.has_console());
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1205., 800.));
    let (panes, _) = reopened.editor.layout.compute_geometry(bounds);
    let console = panes.iter().find(|p| !p.is_editor).unwrap();
    assert!((console.rect.width() - 300.0).abs() <= 4.0);
}

#[test]
fn split_screen_16_panes_and_terminal_render_cleanly_in_egui() {
    let mut app = new_headless_app();
    let dir = temp_project_dir("split-render-16");
    for i in 0..16 {
        let p = dir.join(format!("Class{i}.java"));
        fs::write(
            &p,
            format!("public class Class{i} {{\n    int x = {i};\n}}\n"),
        )
        .unwrap();
        assert!(app.open_path(p));
    }
    app.apply_split_preset(super::split::LayoutPreset::Grid16);
    app.ui.console_open = true;

    for (w, h) in [(1440., 900.), (960., 640.)] {
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(w, h),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                app.workspace_area_ui(ui);
            });
        });
        out.textures_delta.clear();
        assert!(!out.shapes.is_empty());
    }
}

#[test]
fn split_screen_auto_closes_division_when_it_becomes_empty() {
    let mut app = new_headless_app();
    let dir = temp_project_dir("split-auto-close");
    let a = dir.join("A.java");
    let b = dir.join("B.java");
    fs::write(&a, "class A {}").unwrap();
    fs::write(&b, "class B {}").unwrap();
    assert!(app.open_path(a));
    assert!(app.open_path(b));

    // 1. Dividir em 2 painéis e fechar a única aba do 2º painel -> 2º painel fecha automaticamente
    app.split_focused_pane(super::split::SplitAxis::Horizontal);
    assert_eq!(app.editor.layout.editor_pane_count(), 2);
    let second_pane = app.editor.layout.focused_editor;
    let second_doc = app.editor.layout.editor_pane(second_pane).unwrap().active;
    app.request_tab_close_in_pane(second_pane, second_doc);
    assert_eq!(
        app.editor.layout.editor_pane_count(),
        1,
        "fechar a última aba da divisão deve fechar a divisão automaticamente"
    );

    // 2. Dividir novamente com aba única por painel e fechar o documento globalmente -> divisão vazia fecha
    app.apply_split_preset(super::split::LayoutPreset::Split2Horizontal);
    assert_eq!(app.editor.layout.editor_pane_count(), 2);
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000., 600.));
    let (panes, _) = app.editor.layout.compute_geometry(bounds);
    let right_pane = panes.iter().filter(|p| p.is_editor).nth(1).unwrap().pane_id;
    let right_doc = app.editor.layout.editor_pane(right_pane).unwrap().active;
    app.editor.close_tab(right_doc);
    assert_eq!(
        app.editor.layout.editor_pane_count(),
        1,
        "remover o único documento de uma divisão deve fechá-la automaticamente"
    );

    // 3. Mover a única aba de uma divisão para outra divisão fecha a divisão de origem vazia
    app.apply_split_preset(super::split::LayoutPreset::Split2Horizontal);
    assert_eq!(app.editor.layout.editor_pane_count(), 2);
    let (panes2, _) = app.editor.layout.compute_geometry(bounds);
    let editors2: Vec<_> = panes2.iter().filter(|p| p.is_editor).collect();
    let src_pane = editors2[1].pane_id;
    let dst_pane = editors2[0].pane_id;
    let src_doc = app.editor.layout.editor_pane(src_pane).unwrap().active;
    assert!(app.editor.layout.move_tab(
        src_pane,
        src_doc,
        dst_pane,
        super::split::DropZone::Center
    ));
    assert_eq!(app.editor.layout.editor_pane_count(), 1);

    // 4. Fechar todas as abas do último painel restante ainda mantém 1 painel de editor ativo
    let remaining_tabs = app.editor.tabs.clone();
    for doc_id in remaining_tabs {
        app.editor.close_tab(doc_id);
    }
    assert_eq!(app.editor.layout.editor_pane_count(), 1);
}

#[test]
fn split_drop_zone_uses_20_percent_edge_margin_and_tab_bar_adds_to_split() {
    use super::editor::{pane_tab_bar_height, resolve_drag_drop_zone};
    use super::split::{DropZone, PaneRect, SplitDragPayload, compute_drop_zone};

    let body = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(500.0, 500.0));
    // Dentro da margem de 20% (< 100px): cria split na borda correspondente
    assert_eq!(
        compute_drop_zone(body, egui::pos2(95.0, 250.0), true),
        DropZone::Left
    );
    assert_eq!(
        compute_drop_zone(body, egui::pos2(405.0, 250.0), true),
        DropZone::Right
    );
    assert_eq!(
        compute_drop_zone(body, egui::pos2(250.0, 95.0), true),
        DropZone::Top
    );
    assert_eq!(
        compute_drop_zone(body, egui::pos2(250.0, 405.0), true),
        DropZone::Bottom
    );
    // Além da margem de 20% (>= 100px de todas as bordas): centro (adiciona às abas)
    assert_eq!(
        compute_drop_zone(body, egui::pos2(105.0, 250.0), true),
        DropZone::Center
    );
    assert_eq!(
        compute_drop_zone(body, egui::pos2(250.0, 105.0), true),
        DropZone::Center
    );

    let mut app = new_headless_app();
    let dir = temp_project_dir("split-20-percent");
    let a = dir.join("A.java");
    let b = dir.join("B.java");
    let c = dir.join("C.java");
    fs::write(&a, "class A {}").unwrap();
    fs::write(&b, "class B {}").unwrap();
    fs::write(&c, "class C {}").unwrap();
    assert!(app.open_path(a));
    assert!(app.open_path(b));
    assert!(app.open_path(c.clone()));
    app.apply_split_preset(super::split::LayoutPreset::Split2Horizontal);

    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000.0, 600.0));
    let (panes, _) = app.editor.layout.compute_geometry(bounds);
    let editors: Vec<PaneRect> = panes.into_iter().filter(|p| p.is_editor).collect();
    assert_eq!(editors.len(), 2);
    let left_pane = editors[0];
    let right_pane = editors[1];

    let doc_to_move = app
        .editor
        .layout
        .editor_pane(left_pane.pane_id)
        .unwrap()
        .tabs[0];
    let tab_drag = SplitDragPayload::Tab {
        source_pane_id: left_pane.pane_id,
        doc_id: doc_to_move,
        label: "A.java".to_owned(),
    };

    // Soltar na barra de abas do split de destino deve adicionar às abas (Center), nunca dividir acima
    let tab_bar_y = right_pane.rect.top() + pane_tab_bar_height(right_pane.rect) * 0.5;
    assert_eq!(
        resolve_drag_drop_zone(
            &app.editor.layout,
            &tab_drag,
            right_pane,
            egui::pos2(right_pane.rect.center().x, tab_bar_y),
        ),
        Some(DropZone::Center)
    );

    // Soltar no centro do split de destino (ex: 25% da borda esquerda) também adiciona às abas
    let center_near_left = egui::pos2(
        right_pane.rect.left() + right_pane.rect.width() * 0.25,
        right_pane.rect.center().y,
    );
    assert_eq!(
        resolve_drag_drop_zone(&app.editor.layout, &tab_drag, right_pane, center_near_left),
        Some(DropZone::Center)
    );

    // Soltar a <= 20% da borda direita cria novo split à direita
    let edge_right = egui::pos2(
        right_pane.rect.right() - right_pane.rect.width() * 0.10,
        right_pane.rect.center().y,
    );
    assert_eq!(
        resolve_drag_drop_zone(&app.editor.layout, &tab_drag, right_pane, edge_right),
        Some(DropZone::Right)
    );

    // Arrastar sobre a própria barra de abas ou centro do mesmo painel não cria split acidental
    let own_tab_bar_pos = egui::pos2(
        left_pane.rect.center().x,
        left_pane.rect.top() + pane_tab_bar_height(left_pane.rect) * 0.5,
    );
    assert_eq!(
        resolve_drag_drop_zone(&app.editor.layout, &tab_drag, left_pane, own_tab_bar_pos),
        None
    );
    assert_eq!(
        resolve_drag_drop_zone(
            &app.editor.layout,
            &tab_drag,
            left_pane,
            left_pane.rect.center(),
        ),
        None
    );

    // Arrastar arquivo do Explorador para o centro adiciona às abas do split alvo
    let explorer_drag = SplitDragPayload::ExplorerFile {
        path: Some(c),
        sample_name: None,
        label: "C.java".to_owned(),
    };
    assert_eq!(
        resolve_drag_drop_zone(
            &app.editor.layout,
            &explorer_drag,
            right_pane,
            right_pane.rect.center(),
        ),
        Some(DropZone::Center)
    );
    assert_eq!(
        resolve_drag_drop_zone(&app.editor.layout, &explorer_drag, right_pane, edge_right),
        Some(DropZone::Right)
    );
}

#[test]
fn toolbar_has_no_split_button_and_split_renders_cleanly() {
    let mut app = new_headless_app();
    app.apply_split_preset(super::split::LayoutPreset::Split2Horizontal);

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 720.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw_input, |ui| {
        egui::Panel::top("toolbar")
            .exact_size(64.0)
            .show(ui, |ui| app.toolbar(ui));
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out.textures_delta.clear();

    let mut rendered_texts = Vec::new();
    for clipped in &out.shapes {
        if let egui::Shape::Text(text_shape) = &clipped.shape {
            rendered_texts.push(text_shape.galley.text().to_owned());
        }
    }
    assert!(
        !rendered_texts.iter().any(|t| t.contains("Split")),
        "botão superior 'Split' não deve mais aparecer na toolbar: {rendered_texts:?}"
    );
}

#[test]
fn vscode_drag_overlay_highlights_tab_bar_and_renders_clean_ghost_without_movendo_pill() {
    use super::editor::{compute_drop_preview_rect, pane_tab_bar_height};
    use super::split::{DropZone, PaneRect, SplitDragPayload};

    let pane = PaneRect {
        pane_id: 2,
        is_editor: true,
        rect: egui::Rect::from_min_size(egui::pos2(500.0, 0.0), egui::vec2(500.0, 600.0)),
    };
    let bar_h = pane_tab_bar_height(pane.rect);
    let tab_bar_preview =
        compute_drop_preview_rect(pane, DropZone::Center, egui::pos2(650.0, bar_h * 0.5));
    assert!((tab_bar_preview.height() - bar_h).abs() <= 0.5);
    assert!((tab_bar_preview.top() - 0.0).abs() <= 0.5);

    let body_preview = compute_drop_preview_rect(pane, DropZone::Center, egui::pos2(650.0, 300.0));
    assert!((body_preview.top() - bar_h).abs() <= 0.5);
    assert!((body_preview.bottom() - 600.0).abs() <= 0.5);

    let mut app = new_headless_app();
    app.apply_split_preset(super::split::LayoutPreset::Split2Horizontal);
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000.0, 600.0));
    let (panes, _) = app.editor.layout.compute_geometry(bounds);
    let editors: Vec<_> = panes.into_iter().filter(|p| p.is_editor).collect();
    let src_pane = editors[0].pane_id;
    let dst_pane = editors[1];
    let doc_id = app.editor.layout.editor_pane(src_pane).unwrap().tabs[0];
    app.editor.layout.drag = Some(SplitDragPayload::Tab {
        source_pane_id: src_pane,
        doc_id,
        label: "Main.java".to_owned(),
    });

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(bounds),
        events: vec![
            egui::Event::PointerMoved(dst_pane.rect.center()),
            egui::Event::PointerButton {
                pos: dst_pane.rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw_input, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| app.workspace_area_ui(ui));
    });
    out.textures_delta.clear();

    let mut rendered_texts = Vec::new();
    for clipped in &out.shapes {
        if let egui::Shape::Text(text_shape) = &clipped.shape {
            rendered_texts.push(text_shape.galley.text().to_owned());
        }
    }
    assert!(
        rendered_texts.iter().any(|t| t == "Main.java"),
        "ghost limpo deve exibir apenas o nome do arquivo: {rendered_texts:?}"
    );
    assert!(
        !rendered_texts
            .iter()
            .any(|t| t.contains("Movendo:") || t.contains("Adicionar às abas")),
        "overlay clean estilo VS Code não deve exibir prefixo 'Movendo:' nem pill central: {rendered_texts:?}"
    );
}

#[test]
fn explorer_refresh_reloads_workspace_and_prunes_missing_folders() {
    let store = temp_workspace_store("ws-refresh-prune");
    let proj_keep = temp_project_dir("ws-refresh-keep");
    let proj_deleted = temp_project_dir("ws-refresh-del");
    let keep_file = proj_keep.join("Keep.java");
    let clean_file = proj_deleted.join("Clean.java");
    let dirty_file = proj_deleted.join("Dirty.java");
    fs::write(&keep_file, "class Keep {}\n").unwrap();
    fs::write(&clean_file, "class Clean {}\n").unwrap();
    fs::write(&dirty_file, "class Dirty {}\n").unwrap();

    let mut app = new_headless_app_with_store(store.clone());
    app.add_project_path(&proj_keep);
    app.add_project_path(&proj_deleted);
    let ws_id = app.workspace.active.as_ref().unwrap().id.clone();
    let deleted_stored_path = app.workspace.active.as_ref().unwrap().projects[1]
        .path
        .clone();

    assert!(app.open_path(clean_file.clone()));
    assert!(app.open_path(dirty_file.clone()));
    let dirty_doc = app
        .editor
        .documents
        .iter_mut()
        .find(|d| {
            d.path
                .as_deref()
                .is_some_and(|p| same_file_path(p, &dirty_file))
        })
        .expect("dirty doc must be open");
    dirty_doc.text = "class Dirty { int x; }\n".to_owned();

    app.explorer.selected = Some(ExplorerSelection {
        key: disk_node_key(&deleted_stored_path),
        name: "ws-refresh-del".to_owned(),
        kind: ExplorerNodeKind::Project,
        disk_path: Some(deleted_stored_path.clone()),
        sample_file: None,
    });
    app.explorer.clipboard = Some(super::state::ExplorerClipboard {
        name: "Clean.java".to_owned(),
        kind: ExplorerNodeKind::File,
        path: clean_file.clone(),
    });

    // Atualiza o projeto válido e apaga o outro fora da IDE
    let added_file = proj_keep.join("Added.java");
    fs::write(&added_file, "class Added {}\n").unwrap();
    fs::remove_dir_all(&proj_deleted).unwrap();

    app.refresh_workspace_and_prune_missing();
    app.wait_for_tree_scan();

    assert_eq!(app.explorer.projects.len(), 1);
    assert!(app.workspace.missing_projects.is_empty());
    assert!(
        app.explorer.projects[0]
            .children
            .iter()
            .any(|child| child.name == "Added.java"),
        "projeto existente deve ser recarregado do disco"
    );
    assert_eq!(app.workspace.active.as_ref().unwrap().projects.len(), 1);
    let reloaded_manifest = store.load_workspace(&ws_id).unwrap();
    assert_eq!(
        reloaded_manifest.projects.len(),
        1,
        "remoção da pasta ausente deve ser persistida no manifesto"
    );

    assert!(
        !app.editor.documents.iter().any(|d| d
            .path
            .as_deref()
            .is_some_and(|p| same_file_path(p, &clean_file))),
        "aba limpa da pasta removida deve ser fechada"
    );
    assert!(
        app.editor.documents.iter().any(|d| d
            .path
            .as_deref()
            .is_some_and(|p| same_file_path(p, &dirty_file))
            && d.is_dirty()),
        "aba com alterações não salvas deve ser preservada"
    );
    assert!(app.explorer.selected.is_none());
    assert!(app.explorer.clipboard.is_none());

    let (msg, is_err) = app.ui.notification.as_ref().expect("notification expected");
    assert!(!is_err);
    assert!(
        msg.contains("1 pasta(s) ausente(s) removida(s)"),
        "msg={msg}"
    );
    assert!(
        msg.contains("1 aba(s) não salva(s) mantida(s)"),
        "msg={msg}"
    );
}

#[test]
fn explorer_refresh_prunes_missing_folders_in_temporary_session() {
    let store = temp_workspace_store("tmp-refresh-store");
    let mut app = new_headless_app_with_store(store);
    app.workspace.active = None;
    app.explorer.projects.clear();
    assert!(app.workspace.active.is_none());

    let proj_keep = temp_project_dir("tmp-refresh-keep");
    let proj_deleted = temp_project_dir("tmp-refresh-del");
    fs::write(proj_keep.join("Keep.java"), "class Keep {}\n").unwrap();
    fs::write(proj_deleted.join("Gone.java"), "class Gone {}\n").unwrap();

    app.explorer
        .projects
        .push(crate::documents::read_project_tree(&proj_keep).unwrap());
    app.explorer
        .projects
        .push(crate::documents::read_project_tree(&proj_deleted).unwrap());
    app.explorer.invalidate_tree_cache();

    fs::write(proj_keep.join("Fresh.java"), "class Fresh {}\n").unwrap();
    fs::remove_dir_all(&proj_deleted).unwrap();

    app.refresh_workspace_and_prune_missing();
    app.wait_for_tree_scan();

    assert_eq!(app.explorer.projects.len(), 1);
    assert!(app.workspace.missing_projects.is_empty());
    assert!(
        app.explorer.projects[0]
            .children
            .iter()
            .any(|child| child.name == "Fresh.java"),
        "árvore do projeto existente deve refletir novos arquivos em sessão temporária"
    );
    let (msg, is_err) = app.ui.notification.as_ref().expect("notification expected");
    assert!(!is_err);
    assert!(msg.contains("Explorador atualizado"), "msg={msg}");
    assert!(
        msg.contains("1 pasta(s) ausente(s) removida(s)"),
        "msg={msg}"
    );
}

#[test]
fn explorer_header_button_refreshes_and_replaces_import_button() {
    let store = temp_workspace_store("ws-refresh-ui-btn");
    let proj_keep = temp_project_dir("ws-refresh-ui-keep");
    let proj_deleted = temp_project_dir("ws-refresh-ui-del");
    fs::write(proj_keep.join("Main.java"), "class Main {}\n").unwrap();
    fs::write(proj_deleted.join("Old.java"), "class Old {}\n").unwrap();

    let mut app = new_headless_app_with_store(store);
    app.add_project_path(&proj_keep);
    app.add_project_path(&proj_deleted);
    fs::remove_dir_all(&proj_deleted).unwrap();

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::setup(&ctx);
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1280., 800.));

    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(bounds),
            ..Default::default()
        },
        |ui| {
            egui::Panel::left("explorer")
                .exact_size(255.)
                .show(ui, |ui| app.explorer_ui(ui));
        },
    );
    out.textures_delta.clear();

    let update = out
        .platform_output
        .accesskit_update
        .expect("accesskit tree update expected");
    let mut refresh_center = None;
    let mut found_old_import = false;
    for (_, node) in &update.nodes {
        if node.label() == Some("Atualizar workspace e remover pastas ausentes") {
            let b = node.bounds().expect("refresh button bounds");
            refresh_center = Some(egui::pos2(
                ((b.x0 + b.x1) * 0.5) as f32,
                ((b.y0 + b.y1) * 0.5) as f32,
            ));
        }
        if node.label() == Some("Importar projeto / Adicionar pasta") {
            found_old_import = true;
        }
    }
    assert!(
        !found_old_import,
        "botão antigo de importar não deve permanecer no cabeçalho do explorador"
    );
    let click_pos = refresh_center.expect("botão de atualizar deve existir no cabeçalho");

    let mut press = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(bounds),
            events: vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ui| {
            egui::Panel::left("explorer")
                .exact_size(255.)
                .show(ui, |ui| app.explorer_ui(ui));
        },
    );
    press.textures_delta.clear();

    let mut release = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(bounds),
            events: vec![egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        },
        |ui| {
            egui::Panel::left("explorer")
                .exact_size(255.)
                .show(ui, |ui| app.explorer_ui(ui));
        },
    );
    release.textures_delta.clear();
    app.wait_for_tree_scan();

    assert_eq!(app.explorer.projects.len(), 1);
    assert!(app.workspace.missing_projects.is_empty());
    assert_eq!(app.workspace.active.as_ref().unwrap().projects.len(), 1);
}

#[test]
fn explorer_never_shows_vertical_scrollbar() {
    let store_dir = temp_project_dir("explorer-no-scrollbar-store");
    let mut app = new_headless_app_with_store(WorkspaceStore::new(store_dir));
    let proj_short = temp_project_dir("explorer-no-scrollbar-short");
    fs::write(proj_short.join("Main.java"), "class Main {}").unwrap();
    app.add_project_path(&proj_short);

    let assert_no_scrollbar = |app: &mut BlackHoleApp, viewport_h: f32| {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::setup(&ctx);
        let bounds =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1280., viewport_h));
        let hover_right_edge = egui::pos2(248.0, viewport_h * 0.5);
        for _ in 0..4 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events: vec![egui::Event::PointerMoved(hover_right_edge)],
                    ..Default::default()
                },
                |ui| {
                    egui::Panel::left("explorer")
                        .exact_size(255.)
                        .show(ui, |ui| app.explorer_ui(ui));
                },
            );
            out.textures_delta.clear();
            let update = out
                .platform_output
                .accesskit_update
                .expect("accesskit tree update expected");
            let has_scrollbar = update
                .nodes
                .iter()
                .any(|(_, node)| node.role() == egui::accesskit::Role::ScrollBar);
            assert!(
                !has_scrollbar,
                "explorador não deve exibir barra de rolagem (viewport_h={viewport_h})"
            );
        }
    };

    // Caso 1: conteúdo curto (cabe com folga no painel)
    assert_no_scrollbar(&mut app, 800.0);

    // Caso 2: conteúdo excedendo a altura do painel
    for idx in 0..24 {
        let proj = temp_project_dir(&format!("explorer-no-scrollbar-many-{idx}"));
        fs::write(proj.join("Main.java"), "class Main {}").unwrap();
        app.add_project_path(&proj);
    }
    assert_no_scrollbar(&mut app, 260.0);
}

#[test]
fn markdown_preview_media_viewer_and_clean_relative_paths_render_without_error() {
    let proj_root = temp_project_dir("RPG_DANTES_MK5");
    let effects_dir = proj_root.join("src/main/resources/effects");
    fs::create_dir_all(&effects_dir).unwrap();

    let png_path = effects_dir.join("armadura_quebrada.png");
    let rgba = [
        255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 128,
    ];
    image::save_buffer_with_format(
        &png_path,
        &rgba,
        2,
        2,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    let md_path = proj_root.join("README.md");
    fs::write(
        &md_path,
        "# RPG Dantes\n\nTexto com **negrito** e `código`.\n\n- [x] Pronto\n\n```java\nclass X {}\n```\n",
    )
    .unwrap();

    let cp1252_path = proj_root.join("notas.txt");
    fs::write(&cp1252_path, [b'o', b'p', 0xE7, 0xE3, b'o']).unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    app.add_project_path(&proj_root);
    app.wait_for_tree_scan();
    app.explorer.projects[0].name = "RPG_DANTES_MK5".to_owned();

    // Opening PNG succeeds with no UTF-8 error modal
    assert!(app.open_path(png_path.clone()));
    assert!(app.ui.error.is_none());
    let img_doc_id = app.editor.active;
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == img_doc_id)
            .is_some_and(|d| d.is_image())
    );

    let ctx = egui::Context::default();
    let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
        let mut texts = Vec::new();
        for clipped in shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.text().to_owned());
            }
        }
        texts
    };

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let img_texts = loop {
        let mut out_img = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out_img.textures_delta.clear();
        let texts = collect_texts(&out_img.shapes);
        if texts.iter().any(|t| t.contains("2×2 px")) {
            break texts;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for async media decode; last texts: {texts:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert!(
        img_texts
            .iter()
            .any(|t| t.contains(r"RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png")),
        "expected clean project-relative path in media viewer, got: {img_texts:?}"
    );
    assert!(
        img_texts.iter().any(|t| t.contains("2×2 px")),
        "expected image dimensions in media viewer toolbar, got: {img_texts:?}"
    );
    assert!(
        !img_texts.iter().any(|t| t.contains(r"\\?\")),
        "verbatim prefix must not leak in UI: {img_texts:?}"
    );
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == img_doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 2,
                    height: 2,
                    ..
                }
            )),
        "expected async decode to sync image dimensions back into Document"
    );

    // Opening Markdown defaults to Preview and renders cleanly in Preview, Split, and Source modes
    assert!(app.open_path(md_path));
    assert!(app.ui.error.is_none());
    let md_doc_id = app.editor.active;
    for mode in [
        super::markdown::MarkdownViewMode::Preview,
        super::markdown::MarkdownViewMode::Split,
        super::markdown::MarkdownViewMode::Source,
    ] {
        app.editor.markdown_modes.insert(md_doc_id, mode);
        let mut out_md = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out_md.textures_delta.clear();
        let md_texts = collect_texts(&out_md.shapes);
        assert!(
            md_texts.iter().any(|t| t.contains("Markdown")),
            "expected Markdown toolbar in mode {mode:?}"
        );
    }

    // Opening Windows-1252 text file succeeds with decoded text and zero error
    assert!(app.open_path(cp1252_path));
    assert!(app.ui.error.is_none());
    let txt_doc_id = app.editor.active;
    let txt_doc = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == txt_doc_id)
        .unwrap();
    assert_eq!(txt_doc.text, "opção");
    assert_eq!(txt_doc.encoding_label(), "Windows-1252");

    // Explorer hover paths must be clean relative paths without verbatim prefixes
    let sections = super::explorer::tree::build_explorer_sections(
        &app.explorer.projects,
        &[],
        None,
        &[],
        &[],
        false,
    );
    let mut stack = sections.standalone_projects;
    let mut found_png_hover = None;
    while let Some(node) = stack.pop() {
        if node.name == "armadura_quebrada.png" {
            found_png_hover = node.hover;
            break;
        }
        stack.extend(node.children);
    }
    assert_eq!(
        found_png_hover.as_deref(),
        Some(r"RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png")
    );
}

#[test]
fn settings_tabs_changelog_rail_and_save_buttons_behave_as_expected() {
    let store = temp_workspace_store("settings-069-store");
    let mut app = new_headless_app_with_store(store.clone());
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };

    let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
        let mut texts = Vec::new();
        for clipped in shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.text().to_owned());
            }
        }
        texts
    };

    // 1. Rail não exibe mais o marcador "06"
    let mut out_rail = ctx.run_ui(raw.clone(), |ui| {
        egui::Panel::left("test-rail").show(ui, |ui| app.rail(ui));
    });
    out_rail.textures_delta.clear();
    let rail_texts = collect_texts(&out_rail.shapes);
    assert!(
        !rail_texts.iter().any(|t| t.trim() == "06"),
        "marcador '06' deve ter sido removido da barra lateral: {rail_texts:?}"
    );
    assert!(app.has_unseen_changelog());

    // 2. Abre Configurações e renderiza todas as abas + banner de changelog
    app.open_settings();
    for tab in super::state::SettingsTab::ALL {
        app.ui.settings_tab = tab;
        let mut warm = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.settings_ui(&ctx);
        });
        warm.textures_delta.clear();
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.settings_ui(&ctx);
        });
        out.textures_delta.clear();
        let texts = collect_texts(&out.shapes);
        assert!(
            texts.iter().any(|t| t.contains("Nova versão")),
            "banner verde de nova versão deve aparecer na aba {tab:?}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Salvar") && texts.iter().any(|t| t == "Salvar e aplicar"),
            "botões Salvar e Salvar e aplicar devem estar visíveis na aba {tab:?}: {texts:?}"
        );
    }

    // 3. Abrir pop-up de Changelog marca versão atual como vista e renderiza histórico
    app.open_changelog_modal();
    assert!(!app.has_unseen_changelog());
    let mut warm_cl = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.changelog_modal_ui(&ctx);
    });
    warm_cl.textures_delta.clear();
    let mut out_cl = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.changelog_modal_ui(&ctx);
    });
    out_cl.textures_delta.clear();
    let cl_texts = collect_texts(&out_cl.shapes);
    assert!(cl_texts.iter().any(|t| t.contains("Changelog")));
    assert!(
        cl_texts
            .iter()
            .any(|t| t.contains(crate::changelog::APP_VERSION))
    );
    assert!(
        crate::changelog::CHANGELOG_RELEASES
            .iter()
            .any(|r| r.version == "0.6.11")
    );
    assert!(
        crate::changelog::CHANGELOG_RELEASES
            .iter()
            .any(|r| r.version == "0.6.10")
    );
    app.ui.changelog_open = false;

    // Após ver o changelog, o banner some da janela de Configurações e fica apenas o card de versão
    let mut after_cl = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    after_cl.textures_delta.clear();
    let after_texts = collect_texts(&after_cl.shapes);
    assert!(
        !after_texts
            .iter()
            .any(|t| t.contains("Nova versão") || t.contains("VERSÃO ATUAL")),
        "banner de changelog deve sumir após abrir o changelog: {after_texts:?}"
    );
    let expected_version_card = format!("Black Hole IDE v{}", crate::changelog::APP_VERSION);
    assert!(
        after_texts
            .iter()
            .any(|t| t.contains(&expected_version_card)),
        "card da versão deve permanecer na barra lateral: {after_texts:?}"
    );

    // 4. Alteração no draft + "Salvar" mantém janela aberta e persiste; "Cancelar" descarta
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        draft.auto_save_run = true;
        draft.font_size = 19.0;
        draft.preferences.shortcuts.set(
            crate::settings::ShortcutAction::Run,
            crate::settings::ShortcutBinding::new(false, false, false, egui::Key::F11),
        );
    }
    let draft_for_save = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_for_save, false);
    assert!(app.ui.settings_open, "'Salvar' deve manter a janela aberta");
    assert!(app.ui.auto_save_run);
    assert!((app.ui.font_size - 19.0).abs() < f32::EPSILON);

    // Edição descartada por cancelamento não altera estado salvo
    app.ui.settings_draft.as_mut().unwrap().font_size = 13.0;
    app.close_settings();
    assert!(!app.ui.settings_open);
    assert!((app.ui.font_size - 19.0).abs() < f32::EPSILON);

    // 5. "Salvar e aplicar" salva e fecha a janela; reabrir restaura preferences.dat
    app.open_settings();
    app.ui.settings_draft.as_mut().unwrap().font_size = 17.5;
    let draft_for_apply = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_for_apply, true);
    assert!(
        !app.ui.settings_open,
        "'Salvar e aplicar' deve fechar a janela"
    );

    let mut reopened = new_headless_app_with_store(store);
    assert!(!reopened.has_unseen_changelog());
    assert_eq!(
        reopened
            .ui
            .preferences
            .shortcuts
            .get(crate::settings::ShortcutAction::Run)
            .format_label(),
        "F11"
    );
    assert!((reopened.ui.font_size - 17.5).abs() < f32::EPSILON);

    // 6. Atalho customizado (ex: ToggleExplorer alterado para F9) funciona na IDE
    reopened.ui.preferences.shortcuts.set(
        crate::settings::ShortcutAction::ToggleExplorer,
        crate::settings::ShortcutBinding::new(false, false, false, egui::Key::F9),
    );
    let was_explorer_open = reopened.ui.explorer_open;
    let f9_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![egui::Event::Key {
            key: egui::Key::F9,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut out_key = ctx.run_ui(f9_input, |ui| {
        let ctx = ui.ctx().clone();
        reopened.shortcuts(&ctx);
    });
    out_key.textures_delta.clear();
    assert_eq!(reopened.ui.explorer_open, !was_explorer_open);
}

#[test]
fn settings_window_maximize_sidebar_collapse_and_banner_dismiss_x() {
    let store = temp_workspace_store("settings-0610-controls");
    let mut app = new_headless_app_with_store(store.clone());
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };

    let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
        let mut texts = Vec::new();
        for clipped in shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.text().to_owned());
            }
        }
        texts
    };

    // 1. Aviso aparece na nova versão e desaparece ao dispensar pelo "X" sem sujar o rascunho
    app.open_settings();
    assert!(app.has_unseen_changelog());
    let mut warm = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    warm.textures_delta.clear();
    let mut first = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    first.textures_delta.clear();
    assert!(
        collect_texts(&first.shapes)
            .iter()
            .any(|t| t.contains("Nova versão"))
    );
    let initial_size = ctx
        .memory(|m| m.area_rect(egui::Id::unique("settings-window")))
        .expect("settings-window inicial deve registrar area_rect")
        .size();
    for frame_idx in 0..15 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.settings_ui(&ctx);
        });
        out.textures_delta.clear();
        let rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("settings-window")))
            .unwrap();
        assert!(
            (rect.size() - initial_size).length() < 0.01,
            "janela expandiu com banner visível no quadro {frame_idx}: inicial={initial_size:?}, atual={:?}",
            rect.size()
        );
    }

    app.dismiss_changelog_banner();
    assert!(!app.has_unseen_changelog());
    let mut after_dismiss = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    after_dismiss.textures_delta.clear();
    let dismissed_texts = collect_texts(&after_dismiss.shapes);
    assert!(
        !dismissed_texts
            .iter()
            .any(|t| t.contains("Nova versão") || t.contains("Ver changelog")),
        "aviso dispensado pelo X deve sumir da janela: {dismissed_texts:?}"
    );
    assert!(
        !dismissed_texts
            .iter()
            .any(|t| t.contains("Alterações não salvas")),
        "dispensar o aviso não deve marcar alterações não salvas"
    );

    // Persistência: reabrir a IDE mantém o aviso oculto para a mesma versão
    let reopened = new_headless_app_with_store(store);
    assert!(!reopened.has_unseen_changelog());

    // 2. Retrair e expandir categorias
    app.ui.settings_sidebar_collapsed = true;
    let mut collapsed_out = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    collapsed_out.textures_delta.clear();
    let collapsed_texts = collect_texts(&collapsed_out.shapes);
    assert!(
        !collapsed_texts.iter().any(|t| t == "Categorias"),
        "com categorias retraídas, título 'Categorias' deve ocultar-se: {collapsed_texts:?}"
    );
    assert!(
        collapsed_texts
            .iter()
            .any(|t| t == crate::changelog::APP_VERSION)
    );

    app.ui.settings_sidebar_collapsed = false;
    let mut expanded_out = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    expanded_out.textures_delta.clear();
    let expanded_texts = collect_texts(&expanded_out.shapes);
    assert!(expanded_texts.iter().any(|t| t == "Categorias"));
    assert!(expanded_texts.iter().any(|t| t == "Atalhos"));

    // 3. Maximizar e restaurar a janela de Configurações
    app.ui.settings_maximized = true;
    let mut max_out = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    max_out.textures_delta.clear();
    let max_rect = ctx
        .memory(|m| m.area_rect(egui::Id::unique("settings-window-max")))
        .expect("janela maximizada deve registrar area_rect");
    assert!(
        (max_rect.width() - 1280.0).abs() < 1.0 && (max_rect.height() - 800.0).abs() < 1.0,
        "janela maximizada deve preencher toda a tela (1280x800): {max_rect:?}"
    );

    app.ui.settings_maximized = false;
    let mut norm_out = ctx.run_ui(raw.clone(), |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    norm_out.textures_delta.clear();
    let norm_rect = ctx
        .memory(|m| m.area_rect(egui::Id::unique("settings-window")))
        .expect("janela normal deve registrar area_rect");
    assert!(norm_rect.width() < 900.0 && norm_rect.height() < 600.0);

    // 4. Regressão do bug recorrente: janela redimensionável não pode expandir ao longo de múltiplos quadros
    let settings_win_id = egui::Id::unique("settings-window");
    for tab in super::state::SettingsTab::ALL {
        app.ui.settings_tab = tab;
        for collapsed in [false, true] {
            app.ui.settings_sidebar_collapsed = collapsed;
            let mut prev_size = None;
            for frame_idx in 0..25 {
                let mut out = ctx.run_ui(raw.clone(), |ui| {
                    let ctx = ui.ctx().clone();
                    app.settings_ui(&ctx);
                });
                out.textures_delta.clear();
                let rect = ctx
                    .memory(|m| m.area_rect(settings_win_id))
                    .expect("settings-window deve manter area_rect");
                assert!(
                    rect.width() < 800.0 && rect.height() < 560.0,
                    "janela expandiu indevidamente na aba {tab:?} (collapsed={collapsed}, frame={frame_idx}): {rect:?}"
                );
                if frame_idx >= 2 {
                    if let Some(expected) = prev_size {
                        assert!(
                            (rect.size() - expected).length() < 0.01,
                            "tamanho deve ficar estático entre quadros na aba {tab:?} (collapsed={collapsed}, frame={frame_idx}): esperado={expected:?}, atual={:?}",
                            rect.size()
                        );
                    } else {
                        prev_size = Some(rect.size());
                    }
                }
            }
        }
    }
}

#[test]
fn settings_multikey_shortcuts_ctrl_enter_and_visibility_filters_work() {
    let store = temp_workspace_store("settings-0611-shortcuts-filters");
    let proj_dir = store.root().join("proj-filters");
    fs::create_dir_all(proj_dir.join(".black-hole/build")).unwrap();
    fs::write(proj_dir.join(".black-hole/build/Cached.class"), b"bytecode").unwrap();
    fs::write(proj_dir.join("Main.java"), "public class Main {}").unwrap();
    fs::write(proj_dir.join("Main.class"), b"bytecode").unwrap();

    let mut app = new_headless_app_with_store(store);
    app.add_project_path(&proj_dir);
    app.wait_for_tree_scan();
    assert!(
        !app.explorer.projects[0]
            .children
            .iter()
            .any(|c| c.name == ".black-hole" || c.name == "Main.class"),
        "por padrão .black-hole e .class ficam ocultos no Explorador"
    );

    // 1. Alterar opções hide_class_files e hide_black_hole_dir atualiza Explorador imediatamente
    app.open_settings();
    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        draft.preferences.hide_class_files = false;
        draft.preferences.hide_black_hole_dir = false;
    }
    let draft_show = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft_show, false);
    app.wait_for_tree_scan();
    let visible_names: Vec<&str> = app.explorer.projects[0]
        .children
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert!(visible_names.contains(&".black-hole"));
    assert!(visible_names.contains(&"Main.class"));

    // 2. Gravação de atalho multi-tecla: Ctrl (ControlLeft) + Enter -> Ctrl+Enter
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    app.ui.settings_tab = super::state::SettingsTab::Shortcuts;
    app.ui.recording_shortcut = Some(crate::settings::ShortcutAction::Run);
    app.ui.shortcut_recorder = super::state::ShortcutRecorder::default();

    // Frame 1: usuário pressiona ControlLeft primeiro (como egui-winit 0.37 emite)
    let ctrl_down = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![
            egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
            egui::Event::Key {
                key: egui::Key::ControlLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            },
        ],
        ..Default::default()
    };
    let mut out1 = ctx.run_ui(ctrl_down, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out1.textures_delta.clear();
    assert_eq!(
        app.ui.recording_shortcut,
        Some(crate::settings::ShortcutAction::Run),
        "pressionar Ctrl sozinho não deve encerrar a gravação do atalho"
    );

    // Frame 2: usuário pressiona Enter mantendo Ctrl
    let enter_down = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        }],
        ..Default::default()
    };
    let mut out2 = ctx.run_ui(enter_down, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out2.textures_delta.clear();

    // Frame 3: usuário solta Enter -> grava Ctrl+Enter
    let enter_up = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        }],
        ..Default::default()
    };
    let mut out3 = ctx.run_ui(enter_up, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out3.textures_delta.clear();
    assert_eq!(app.ui.recording_shortcut, None);
    assert_eq!(
        app.ui
            .settings_draft
            .as_ref()
            .unwrap()
            .preferences
            .shortcuts
            .get(crate::settings::ShortcutAction::Run)
            .format_label(),
        "Ctrl+Enter"
    );

    // 3. Acorde com múltiplas teclas não-modificadoras (Ctrl+K+S)
    app.ui.recording_shortcut = Some(crate::settings::ShortcutAction::Save);
    app.ui.shortcut_recorder = super::state::ShortcutRecorder::default();
    let chord_down = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![
            egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
            egui::Event::Key {
                key: egui::Key::K,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            },
            egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            },
        ],
        ..Default::default()
    };
    let mut out4 = ctx.run_ui(chord_down, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out4.textures_delta.clear();
    let chord_up = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        events: vec![
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    let mut out5 = ctx.run_ui(chord_up, |ui| {
        let ctx = ui.ctx().clone();
        app.settings_ui(&ctx);
    });
    out5.textures_delta.clear();
    assert_eq!(
        app.ui
            .settings_draft
            .as_ref()
            .unwrap()
            .preferences
            .shortcuts
            .get(crate::settings::ShortcutAction::Save)
            .format_label(),
        "Ctrl+K+S"
    );
}

fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut texts = Vec::new();
    for clipped in shapes {
        if let egui::Shape::Text(t) = &clipped.shape {
            texts.push(t.galley.text().to_owned());
        }
    }
    texts
}

fn run_workspace_until<F>(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    raw: &egui::RawInput,
    timeout: std::time::Duration,
    mut predicate: F,
) -> Vec<String>
where
    F: FnMut(&BlackHoleApp, &[String]) -> bool,
{
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
        let texts = collect_shape_texts(&out.shapes);
        if predicate(app, &texts) {
            return texts;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for async UI condition; last texts: {texts:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn media_viewer_loads_large_image_async_and_handles_eviction_and_errors() {
    let proj_root = temp_project_dir("media-async-large");
    fs::create_dir_all(&proj_root).unwrap();

    // Multi-megabyte uncompressed BMP (2048x1536 RGB ~= 9.4 MiB) exercises non-blocking load.
    let large_path = proj_root.join("backdrop_2k.bmp");
    let width = 2048u32;
    let height = 1536u32;
    let rgb = vec![42u8; (width * height * 3) as usize];
    image::save_buffer_with_format(
        &large_path,
        &rgb,
        width,
        height,
        image::ColorType::Rgb8,
        image::ImageFormat::Bmp,
    )
    .unwrap();
    assert!(fs::metadata(&large_path).unwrap().len() > 8 * 1024 * 1024);

    let broken_path = proj_root.join("corrupted.png");
    fs::write(&broken_path, b"not-a-valid-png-payload").unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(large_path.clone()));
    let large_doc_id = app.editor.active;

    // Opening must not synchronously decode or read dimensions on the UI thread.
    assert_eq!(app.editor.media.pane_decode_count(), 0);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == large_doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 0,
                    height: 0,
                    ..
                }
            ))
    );

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };

    // First frame immediately displays loading state while background worker decodes.
    let mut first_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    first_out.textures_delta.clear();
    let first_texts = collect_shape_texts(&first_out.shapes);
    assert!(
        app.editor.media.pane_is_loading(large_doc_id)
            || app.editor.media.pane_loaded_state(large_doc_id).is_some()
    );
    if app.editor.media.pane_is_loading(large_doc_id) {
        assert!(
            first_texts
                .iter()
                .any(|t| t.contains("Carregando imagem...")),
            "expected non-blocking loading message on first frame, got: {first_texts:?}"
        );
    }

    // Subsequent frames pick up the decoded 2048x1536 image and sync Document dimensions.
    let loaded_texts = run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(10),
        |app, texts| {
            app.editor.media.pane_loaded_state(large_doc_id).is_some()
                && texts.iter().any(|t| t.contains("2048×1536 px"))
        },
    );
    assert!(loaded_texts.iter().any(|t| t.contains("2048×1536 px")));
    assert_eq!(
        app.editor.media.pane_loaded_state(large_doc_id),
        Some((2048, 1536, false))
    );
    assert_eq!(app.editor.media.pane_decode_count(), 1);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == large_doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 2048,
                    height: 1536,
                    ..
                }
            ))
    );

    // Corrupted image transitions to non-blocking error state.
    assert!(app.open_path(broken_path));
    let broken_doc_id = app.editor.active;
    let err_texts = run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_error(broken_doc_id).is_some()
                && texts
                    .iter()
                    .any(|t| t.contains("Não foi possível decodificar a imagem"))
        },
    );
    assert!(
        err_texts
            .iter()
            .any(|t| t.contains("Não foi possível decodificar a imagem"))
    );

    // Oversized image (> MAX_IMAGE_BYTES) fails fast without invoking image::open.
    let oversized_path = proj_root.join("oversized.png");
    fs::File::create(&oversized_path)
        .unwrap()
        .set_len(crate::documents::MAX_IMAGE_BYTES + 1)
        .unwrap();
    let decodes_before_oversized = app.editor.media.pane_decode_count();
    assert!(app.open_path(oversized_path));
    let oversized_doc_id = app.editor.active;
    let oversized_texts = run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_error(oversized_doc_id).is_some()
                && texts
                    .iter()
                    .any(|t| t.contains("excede o limite de prévia"))
        },
    );
    assert!(
        oversized_texts
            .iter()
            .any(|t| t.contains("excede o limite de prévia"))
    );
    assert_eq!(
        app.editor.media.pane_decode_count(),
        decodes_before_oversized
    );

    // Closing a tab immediately after queuing discards stale worker responses deterministically.
    app.editor.close_tab(large_doc_id);
    let decodes_before_evict = app.editor.media.pane_decode_count();
    assert!(app.open_path(large_path));
    let evicted_doc_id = app.editor.active;
    let mut queue_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    queue_out.textures_delta.clear();
    app.editor.close_tab(evicted_doc_id);
    let evict_deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.editor.media.pane_decode_count() <= decodes_before_evict {
        assert!(std::time::Instant::now() < evict_deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut drain_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    drain_out.textures_delta.clear();
    assert!(!app.editor.media.has_pane_entry(evicted_doc_id));
}

#[test]
fn media_viewer_small_image_decodes_once_and_filter_toggle_skips_disk() {
    let proj_root = temp_project_dir("media-small-filter");
    fs::create_dir_all(&proj_root).unwrap();

    let sprite_path = proj_root.join("sprite_64.png");
    let rgba = vec![120u8; 64 * 64 * 4];
    image::save_buffer_with_format(
        &sprite_path,
        &rgba,
        64,
        64,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(sprite_path.clone()));
    let doc_id = app.editor.active;

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };

    run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, _| app.editor.media.pane_loaded_state(doc_id).is_some(),
    );

    // Small <=256px image defaults to pixelated=true on first upload without a second decode.
    assert_eq!(
        app.editor.media.pane_loaded_state(doc_id),
        Some((64, 64, true))
    );
    assert_eq!(app.editor.media.pane_decode_count(), 1);

    // Remove the file from disk to prove filter toggles use only the in-memory ColorImage.
    fs::remove_file(&sprite_path).unwrap();

    for expected_pixelated in [false, true, false, true] {
        app.editor.media.toggle_pixelated_for_test(doc_id);
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
        assert_eq!(
            app.editor.media.pane_loaded_state(doc_id),
            Some((64, 64, expected_pixelated))
        );
        assert_eq!(app.editor.media.pane_decode_count(), 1);
    }
}

#[test]
fn media_viewer_idle_frames_do_not_stat_disk_and_reload_picks_up_changes() {
    let proj_root = temp_project_dir("media-reload");
    fs::create_dir_all(&proj_root).unwrap();

    let img_path = proj_root.join("tile.png");
    image::save_buffer_with_format(
        &img_path,
        &[200u8; 4 * 4 * 4],
        4,
        4,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(img_path.clone()));
    let doc_id = app.editor.active;

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };

    run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, _| app.editor.media.pane_loaded_state(doc_id) == Some((4, 4, true)),
    );
    assert_eq!(app.editor.media.pane_decode_count(), 1);

    // Replace the file on disk with a new 12x8 PNG.
    image::save_buffer_with_format(
        &img_path,
        &[90u8; 12 * 8 * 4],
        12,
        8,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    // Idle frames must not poll fs::metadata or re-decode automatically.
    for _ in 0..15 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(
        app.editor.media.pane_loaded_state(doc_id),
        Some((4, 4, true))
    );
    assert_eq!(app.editor.media.pane_decode_count(), 1);

    // Clicking Recarregar queues a fresh async decode and picks up 12x8.
    let canonical = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .and_then(|d| d.path.clone())
        .unwrap();
    app.editor
        .media
        .trigger_reload_for_test(&ctx, doc_id, &canonical);

    run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_loaded_state(doc_id) == Some((12, 8, true))
                && texts.iter().any(|t| t.contains("12×8 px"))
        },
    );
    assert_eq!(app.editor.media.pane_decode_count(), 2);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 12,
                    height: 8,
                    ..
                }
            ))
    );

    // Rapid consecutive reloads bump epoch and settle on the latest disk version (20x10).
    let alt_path = proj_root.join("tile_v2.png");
    image::save_buffer_with_format(
        &alt_path,
        &[30u8; 6 * 6 * 4],
        6,
        6,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();
    image::save_buffer_with_format(
        &img_path,
        &[60u8; 20 * 10 * 4],
        20,
        10,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();
    app.editor
        .media
        .trigger_reload_for_test(&ctx, doc_id, &alt_path);
    app.editor
        .media
        .trigger_reload_for_test(&ctx, doc_id, &canonical);
    run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_loaded_state(doc_id) == Some((20, 10, true))
                && texts.iter().any(|t| t.contains("20×10 px"))
        },
    );

    // Removing the file and clicking Recarregar clears stale dimensions and shows error state.
    fs::remove_file(&img_path).unwrap();
    app.editor
        .media
        .trigger_reload_for_test(&ctx, doc_id, &canonical);
    let err_texts = run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_error(doc_id).is_some()
                && texts
                    .iter()
                    .any(|t| t.contains("Não foi possível decodificar a imagem"))
        },
    );
    assert!(
        !err_texts.iter().any(|t| t.contains("20×10 px")),
        "stale dimensions must not remain after reload failure: {err_texts:?}"
    );
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 0,
                    height: 0,
                    file_size: 0,
                    ..
                }
            ))
    );
}

#[test]
fn markdown_inline_images_async_lru_handles_more_than_24_images_without_thrashing() {
    let proj_root = temp_project_dir("md-inline-lru");
    fs::create_dir_all(&proj_root).unwrap();

    let mut image_paths = Vec::new();
    let mut md_content = String::from("# Galeria com 30 imagens\n\n");
    let pixel = vec![180u8; 16 * 16 * 4];
    for idx in 0..30 {
        let filename = format!("img_{idx:02}.png");
        let path = proj_root.join(&filename);
        image::save_buffer_with_format(
            &path,
            &pixel,
            16,
            16,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
        image_paths.push(path);
        md_content.push_str(&format!("![img-{idx:02}]({filename})\n\n"));
    }

    let md_path = proj_root.join("GALLERY.md");
    fs::write(&md_path, &md_content).unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(md_path));
    let ctx = egui::Context::default();
    let tall_raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 3200.0),
        )),
        ..Default::default()
    };

    // Wait for all 30 inline images to finish decoding asynchronously.
    run_workspace_until(
        &mut app,
        &ctx,
        &tall_raw,
        std::time::Duration::from_secs(10),
        |app, texts| {
            app.editor.media.inline_decode_count() >= 30
                && !texts.iter().any(|t| t.contains("Carregando imagem:"))
        },
    );
    assert_eq!(app.editor.media.inline_cache_len(), 30);
    assert_eq!(app.editor.media.inline_decode_count(), 30);

    // Rendering 10 additional frames must not clear cache or re-decode any image.
    for _ in 0..10 {
        let mut out = ctx.run_ui(tall_raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.media.inline_cache_len(), 30);
    assert_eq!(app.editor.media.inline_decode_count(), 30);

    // Direct LRU unit verification with capacity 24: evicts only the single least-recently-used key.
    let mut lru = super::media::MediaViewerState::with_inline_capacity(24);
    for path in &image_paths[..24] {
        let _ = lru.load_inline_image(&ctx, path);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let ready_count = image_paths[..24]
            .iter()
            .filter(|p| {
                matches!(
                    lru.peek_inline_image(&ctx, p, false),
                    Some(super::media::InlineImageStatus::Ready(_))
                )
            })
            .count();
        if ready_count == 24 {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(lru.inline_cache_len(), 24);

    // Offscreen peek (touch_lru = false) must NOT refresh recency of image 0 or 1.
    assert!(matches!(
        lru.peek_inline_image(&ctx, &image_paths[1], false),
        Some(super::media::InlineImageStatus::Ready(_))
    ));
    // Touch image 0 as visible (touch_lru = true) so image 1 remains the oldest LRU entry.
    assert!(matches!(
        lru.peek_inline_image(&ctx, &image_paths[0], true),
        Some(super::media::InlineImageStatus::Ready(_))
    ));

    // Requesting the 25th image must evict ONLY image 1 and keep the other 23 entries intact.
    let _ = lru.load_inline_image(&ctx, &image_paths[24]);
    assert_eq!(lru.inline_cache_len(), 24);
    assert!(!lru.inline_cache_contains(&image_paths[1]));
    assert!(lru.inline_cache_contains(&image_paths[0]));
    assert!(lru.inline_cache_contains(&image_paths[24]));
    for path in &image_paths[2..24] {
        assert!(lru.inline_cache_contains(path));
    }
}

fn collect_frame_geometry_and_texture_meshes(
    shapes: &[egui::epaint::ClippedShape],
    target_tex_id: egui::TextureId,
) -> (usize, usize, usize, Vec<egui::epaint::Mesh>) {
    fn visit_shape(
        shape: &egui::Shape,
        target_tex_id: egui::TextureId,
        vertices: &mut usize,
        indices: &mut usize,
        matching_meshes: &mut Vec<egui::epaint::Mesh>,
    ) {
        match shape {
            egui::Shape::Vec(list) => {
                for s in list {
                    visit_shape(s, target_tex_id, vertices, indices, matching_meshes);
                }
            }
            egui::Shape::Mesh(mesh) => {
                *vertices += mesh.vertices.len();
                *indices += mesh.indices.len();
                if mesh.texture_id == target_tex_id {
                    matching_meshes.push((**mesh).clone());
                }
            }
            _ => {}
        }
    }

    let mut total_vertices = 0usize;
    let mut total_indices = 0usize;
    let mut matching_meshes = Vec::new();
    for clipped in shapes {
        visit_shape(
            &clipped.shape,
            target_tex_id,
            &mut total_vertices,
            &mut total_indices,
            &mut matching_meshes,
        );
    }
    (shapes.len(), total_vertices, total_indices, matching_meshes)
}

fn mesh_pos_and_uv_bounds(mesh: &egui::epaint::Mesh) -> (egui::Rect, egui::Rect) {
    let mut min_pos = egui::pos2(f32::INFINITY, f32::INFINITY);
    let mut max_pos = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut min_uv = egui::pos2(f32::INFINITY, f32::INFINITY);
    let mut max_uv = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for v in &mesh.vertices {
        min_pos.x = min_pos.x.min(v.pos.x);
        min_pos.y = min_pos.y.min(v.pos.y);
        max_pos.x = max_pos.x.max(v.pos.x);
        max_pos.y = max_pos.y.max(v.pos.y);
        min_uv.x = min_uv.x.min(v.uv.x);
        min_uv.y = min_uv.y.min(v.uv.y);
        max_uv.x = max_uv.x.max(v.uv.x);
        max_uv.y = max_uv.y.max(v.uv.y);
    }
    (
        egui::Rect::from_min_max(min_pos, max_pos),
        egui::Rect::from_min_max(min_uv, max_uv),
    )
}

#[test]
fn draw_checkerboard_clips_to_visible_rect_and_preserves_uv_phase() {
    let ctx = egui::Context::default();
    let tex_id = egui::TextureId::User(42);
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 1200.0));
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };

    // 1. Quando `rect` está totalmente fora de `clip_rect` (ou apenas tangencia), 0 shapes são emitidos.
    let clip = egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(800.0, 600.0));
    for outside_rect in [
        egui::Rect::from_min_size(egui::pos2(900.0, 100.0), egui::vec2(16384.0, 16384.0)),
        egui::Rect::from_min_size(egui::pos2(100.0, 700.0), egui::vec2(16384.0, 16384.0)),
        egui::Rect::from_min_size(egui::pos2(-17000.0, 100.0), egui::vec2(16384.0, 16384.0)),
        egui::Rect::from_min_size(egui::pos2(2000.0, 2000.0), egui::vec2(16384.0, 16384.0)),
    ] {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let painter = ui.painter().with_clip_rect(clip);
            super::media::draw_checkerboard(&painter, outside_rect, tex_id);
        });
        out.textures_delta.clear();
        assert_eq!(
            out.shapes.len(),
            0,
            "rect fora de clip_rect ({outside_rect:?}) não pode emitir shapes"
        );
    }

    // 2. Quando `rect` (16384x16384) é recortado por diferentes `clip_rect` simulando scroll,
    // emite exatamente 1 Shape::Mesh (4 vértices, 6 índices) com fase e escala UV exatas.
    let period = 16.0_f32;
    let rect_origin = egui::pos2(40.0, 24.0);
    let large_rect = egui::Rect::from_min_size(rect_origin, egui::vec2(16384.0, 16384.0));
    let scroll_offsets = [0.0_f32, 5.0, 8.0, 20.0, 123.5];

    for sx in scroll_offsets {
        for sy in scroll_offsets {
            let vis_clip = egui::Rect::from_min_size(
                egui::pos2(rect_origin.x + sx, rect_origin.y + sy),
                egui::vec2(720.0, 480.0),
            );
            let expected_vis = large_rect.intersect(vis_clip);
            assert!(expected_vis.is_positive());

            let mut out = ctx.run_ui(raw.clone(), |ui| {
                let painter = ui.painter().with_clip_rect(vis_clip);
                super::media::draw_checkerboard(&painter, large_rect, tex_id);
            });
            out.textures_delta.clear();

            assert_eq!(
                out.shapes.len(),
                1,
                "scroll ({sx}, {sy}) deve emitir exatamente 1 shape"
            );
            let egui::Shape::Mesh(mesh) = &out.shapes[0].shape else {
                panic!(
                    "expected Shape::Mesh for scroll ({sx}, {sy}), got {:?}",
                    out.shapes[0].shape
                );
            };
            assert_eq!(mesh.texture_id, tex_id);
            assert_eq!(mesh.vertices.len(), 4);
            assert_eq!(mesh.indices.len(), 6);

            let (pos_bounds, uv_bounds) = mesh_pos_and_uv_bounds(mesh);
            assert!((pos_bounds.left() - expected_vis.left()).abs() < 1e-4);
            assert!((pos_bounds.top() - expected_vis.top()).abs() < 1e-4);
            assert!((pos_bounds.right() - expected_vis.right()).abs() < 1e-4);
            assert!((pos_bounds.bottom() - expected_vis.bottom()).abs() < 1e-4);

            let expected_u0 = ((expected_vis.left() - large_rect.left()) / period).rem_euclid(1.0);
            let expected_v0 = ((expected_vis.top() - large_rect.top()) / period).rem_euclid(1.0);
            let expected_uw = expected_vis.width() / period;
            let expected_vh = expected_vis.height() / period;

            assert!(
                (uv_bounds.left() - expected_u0).abs() < 1e-5,
                "scroll ({sx}, {sy}): u0={} != {expected_u0}",
                uv_bounds.left()
            );
            assert!(
                (uv_bounds.top() - expected_v0).abs() < 1e-5,
                "scroll ({sx}, {sy}): v0={} != {expected_v0}",
                uv_bounds.top()
            );
            assert!(
                (uv_bounds.width() - expected_uw).abs() < 1e-4,
                "scroll ({sx}, {sy}): uw={} != {expected_uw}",
                uv_bounds.width()
            );
            assert!(
                (uv_bounds.height() - expected_vh).abs() < 1e-4,
                "scroll ({sx}, {sy}): vh={} != {expected_vh}",
                uv_bounds.height()
            );
        }
    }

    // 3. Recorte assimétrico (bordas esquerda/topo ou direita/base parcialmente fora do clip_rect)
    // também mantém alinhamento exato da fase UV em relação a `rect.left_top()`.
    let asym_rect = egui::Rect::from_min_size(egui::pos2(200.0, 150.0), egui::vec2(500.0, 400.0));
    for asym_clip in [
        egui::Rect::from_min_size(egui::pos2(120.0, 90.0), egui::vec2(260.0, 210.0)),
        egui::Rect::from_min_size(egui::pos2(450.0, 330.0), egui::vec2(400.0, 320.0)),
    ] {
        let expected_vis = asym_rect.intersect(asym_clip);
        assert!(expected_vis.is_positive());
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let painter = ui.painter().with_clip_rect(asym_clip);
            super::media::draw_checkerboard(&painter, asym_rect, tex_id);
        });
        out.textures_delta.clear();
        assert_eq!(out.shapes.len(), 1);
        let egui::Shape::Mesh(mesh) = &out.shapes[0].shape else {
            panic!("expected Shape::Mesh for asymmetric clip");
        };
        let (pos_bounds, uv_bounds) = mesh_pos_and_uv_bounds(mesh);
        assert!((pos_bounds.left() - expected_vis.left()).abs() < 1e-4);
        assert!((pos_bounds.top() - expected_vis.top()).abs() < 1e-4);
        assert!((pos_bounds.right() - expected_vis.right()).abs() < 1e-4);
        assert!((pos_bounds.bottom() - expected_vis.bottom()).abs() < 1e-4);
        let expected_u0 = ((expected_vis.left() - asym_rect.left()) / period).rem_euclid(1.0);
        let expected_v0 = ((expected_vis.top() - asym_rect.top()) / period).rem_euclid(1.0);
        assert!((uv_bounds.left() - expected_u0).abs() < 1e-5);
        assert!((uv_bounds.top() - expected_v0).abs() < 1e-5);
        assert!((uv_bounds.width() - expected_vis.width() / period).abs() < 1e-4);
        assert!((uv_bounds.height() - expected_vis.height() / period).abs() < 1e-4);
    }
}

#[test]
fn media_viewer_large_image_1600_zoom_checkerboard_is_o1_across_scroll_and_toggle() {
    let proj_root = temp_project_dir("media-checkerboard-1600");
    fs::create_dir_all(&proj_root).unwrap();

    let img_path = proj_root.join("large_1024.png");
    let width = 1024u32;
    let height = 1024u32;
    let rgba = [80u8, 180, 220, 128].repeat((width * height) as usize);
    image::save_buffer_with_format(
        &img_path,
        &rgba,
        width,
        height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(img_path));
    let doc_id = app.editor.active;

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };

    // Carrega a imagem e captura deltas de textura para validar `media:checkerboard`.
    let mut recorded_deltas: Vec<(egui::TextureId, egui::epaint::ImageDelta)> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        for (id, deltas) in out.textures_delta.set.drain() {
            for delta in deltas {
                recorded_deltas.push((id, delta));
            }
        }
        out.textures_delta.clear();
        if app.editor.media.pane_loaded_state(doc_id) == Some((1024, 1024, false))
            && app
                .editor
                .media
                .checkerboard_texture_id_for_test()
                .is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "tempo esgotado aguardando carregamento da imagem 1024x1024"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let checker_tex_id = app
        .editor
        .media
        .checkerboard_texture_id_for_test()
        .expect("checkerboard texture must be registered");
    let checker_deltas: Vec<_> = recorded_deltas
        .iter()
        .filter(|(id, _)| *id == checker_tex_id)
        .collect();
    assert_eq!(
        checker_deltas.len(),
        1,
        "media:checkerboard deve ser enviada em textures_delta.set exatamente uma vez"
    );
    let (_, checker_delta) = checker_deltas[0];
    assert_eq!(
        checker_delta.options,
        egui::TextureOptions::NEAREST_REPEAT,
        "checkerboard deve usar TextureOptions::NEAREST_REPEAT"
    );
    assert_eq!(checker_delta.image.size(), [2, 2]);
    let egui::ImageData::Color(color_img) = &checker_delta.image;
    assert_eq!(
        color_img.pixels,
        vec![
            crate::theme::RAISED,
            crate::theme::SURFACE,
            crate::theme::SURFACE,
            crate::theme::RAISED,
        ]
    );

    // Ativa zoom 1600% (16.0 -> 16384x16384 px em tela) com checkerboard ligado.
    app.editor.media.set_zoom_for_test(doc_id, Some(16.0));
    let mut zoom_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    assert!(!zoom_out.textures_delta.set.contains_key(&checker_tex_id));
    zoom_out.textures_delta.clear();
    let mut zoom_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    assert!(!zoom_out.textures_delta.set.contains_key(&checker_tex_id));
    zoom_out.textures_delta.clear();

    let (shapes_before, verts_before, indices_before, meshes_before) =
        collect_frame_geometry_and_texture_meshes(&zoom_out.shapes, checker_tex_id);
    assert!(
        shapes_before < 200,
        "contagem de shapes no frame inteiro deve ser O(1), obtido {shapes_before}"
    );
    assert!(
        verts_before < 2000,
        "contagem de vértices no frame inteiro deve ser O(1), obtido {verts_before}"
    );
    assert!(
        indices_before < 3000,
        "contagem de índices no frame inteiro deve ser O(1), obtido {indices_before}"
    );
    assert_eq!(
        meshes_before.len(),
        1,
        "deve haver exatamente 1 mesh para o checkerboard"
    );
    assert_eq!(meshes_before[0].vertices.len(), 4);
    assert_eq!(meshes_before[0].indices.len(), 6);
    let (_, uv_before) = mesh_pos_and_uv_bounds(&meshes_before[0]);

    // Simula scroll na ScrollArea via MouseWheel e confirma geometria O(1) e avanço de UV.
    let hover_raw = egui::RawInput {
        events: vec![egui::Event::PointerMoved(egui::pos2(512.0, 360.0))],
        ..raw.clone()
    };
    let mut hover_out = ctx.run_ui(hover_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    hover_out.textures_delta.clear();

    let scroll_raw = egui::RawInput {
        events: vec![
            egui::Event::PointerMoved(egui::pos2(512.0, 360.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-323.5, -217.5),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..raw.clone()
    };
    let mut scroll_out = ctx.run_ui(scroll_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    assert!(!scroll_out.textures_delta.set.contains_key(&checker_tex_id));
    scroll_out.textures_delta.clear();
    let mut scroll_settled = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    assert!(
        !scroll_settled
            .textures_delta
            .set
            .contains_key(&checker_tex_id)
    );
    scroll_settled.textures_delta.clear();

    let (shapes_after, verts_after, indices_after, meshes_after) =
        collect_frame_geometry_and_texture_meshes(&scroll_settled.shapes, checker_tex_id);
    assert!(
        shapes_after < 200,
        "shapes após scroll devem permanecer O(1), obtido {shapes_after}"
    );
    assert!(
        verts_after < 2000,
        "vértices após scroll devem permanecer O(1), obtido {verts_after}"
    );
    assert!(
        indices_after < 3000,
        "índices após scroll devem permanecer O(1), obtido {indices_after}"
    );
    assert_eq!(meshes_after.len(), 1);
    assert_eq!(meshes_after[0].vertices.len(), 4);
    assert_eq!(meshes_after[0].indices.len(), 6);
    let (_, uv_after) = mesh_pos_and_uv_bounds(&meshes_after[0]);
    assert_ne!(
        uv_after, uv_before,
        "UV do checkerboard deve refletir o deslocamento após scroll"
    );

    // Desligar o fundo checkerboard remove o mesh da textura do checkerboard.
    app.editor.media.toggle_checkerboard_for_test(doc_id);
    let mut off_out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    off_out.textures_delta.clear();
    let (shapes_off, verts_off, _, meshes_off) =
        collect_frame_geometry_and_texture_meshes(&off_out.shapes, checker_tex_id);
    assert!(
        meshes_off.is_empty(),
        "desligar o fundo deve remover o mesh do checkerboard"
    );
    assert!(shapes_off < 200);
    assert!(verts_off < 2000);
}

#[test]
fn pre_run_modal_receives_async_snapshot_discovery_and_shows_preparing_state() {
    let mut app = new_headless_app();
    let proj_dir = temp_project_dir("async-preflight-modal");
    let src_dir = proj_dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let main_file = src_dir.join("Main.java");
    fs::write(
        &main_file,
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("ASYNC_MODAL_V1");
    }
}"#,
    )
    .unwrap();

    let jdk = app.exec.runtime.jdk_status().unwrap();
    let snap_classes = proj_dir
        .join(".black-hole")
        .join("build")
        .join("snapshots")
        .join("snap-03")
        .join("classes");
    fs::create_dir_all(&snap_classes).unwrap();
    assert!(
        std::process::Command::new(&jdk.javac_bin)
            .args(["-encoding", "UTF-8", "-d"])
            .arg(&snap_classes)
            .arg(&main_file)
            .status()
            .unwrap()
            .success()
    );

    let root_node = read_project_tree(&proj_dir).unwrap();
    app.explorer.projects.push(root_node);
    app.open_path(main_file.clone());
    let doc_id = app.editor.active;

    // Edição não salva com auto_save_run = false: modal deve abrir imediatamente sem varrer disco,
    // e receber Build #3 assim que o worker concluir a descoberta em background.
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("DIRTY_V2");
    }
}"#
    .to_owned();

    app.trigger_run();
    let modal_initial = app
        .exec
        .pre_run_modal
        .as_ref()
        .expect("modal must open immediately");
    assert!(
        modal_initial.last_valid_snapshot.is_none(),
        "initial preflight in modal must not perform synchronous disk scan"
    );

    assert!(wait_app_until(&mut app, Duration::from_secs(5), |a| {
        a.exec
            .pre_run_modal
            .as_ref()
            .and_then(|m| m.last_valid_snapshot.as_ref())
            .is_some_and(|s| s.build_number == 3)
    }));

    let snap = app
        .exec
        .pre_run_modal
        .take()
        .unwrap()
        .last_valid_snapshot
        .unwrap();
    app.begin_snapshot_run(snap);
    let inst_snap = app.exec.active_instance.unwrap();
    assert!(matches!(
        app.exec
            .instances
            .iter()
            .find(|s| s.id == inst_snap)
            .unwrap()
            .state,
        RunState::Preparing
    ));
    assert!(wait_app_until(&mut app, Duration::from_secs(10), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst_snap && matches!(s.state, RunState::Exited { code: 0 }))
    }));
    assert!(
        app.exec
            .runtime
            .instance_output(inst_snap)
            .unwrap()
            .combined_text()
            .contains("ASYNC_MODAL_V1")
    );
}

#[test]
fn terminal_console_avoids_per_frame_output_clones_and_updates_clear_button() {
    let mut app = new_headless_app();
    let inst_id = app.exec.runtime.register_test_instance();
    app.register_instance_session(
        inst_id,
        "demo".to_owned(),
        "com.demo.Main".to_owned(),
        Some(1),
    );
    app.exec.instances[0].state = RunState::Running { pid: 4242 };
    app.exec.instances[0].pid = Some(4242);
    app.exec.instances[0].refresh_labels();
    assert_eq!(app.exec.instances[0].tab_label, format!("#{inst_id} Main"));

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1024., 360.));

    let run_console_frame = |app: &mut BlackHoleApp, events: Vec<egui::Event>| {
        let raw_input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            app.console_ui(ui);
        });
        out.textures_delta.clear();
        out
    };

    let find_text_rect =
        |shapes: &[egui::epaint::ClippedShape], label: &str| -> Option<egui::Rect> {
            for clipped in shapes {
                if let egui::Shape::Text(text_shape) = &clipped.shape
                    && text_shape.galley.text() == label
                {
                    return Some(egui::Rect::from_min_size(
                        text_shape.pos,
                        text_shape.galley.size(),
                    ));
                }
            }
            None
        };

    // 1. Frame inicial sem saída: sincroniza rev 0 uma única vez; botão Limpar desabilitado
    let out_empty = run_console_frame(&mut app, Vec::new());
    let clones_after_first = app.exec.runtime.output_clone_count();
    assert_eq!(clones_after_first, 1);
    assert!(app.exec.instances[0].cached_output.is_empty());

    // 20 frames consecutivos sem mudança de revisão -> zero clones adicionais
    for _ in 0..20 {
        let _ = run_console_frame(&mut app, Vec::new());
    }
    assert_eq!(
        app.exec.runtime.output_clone_count(),
        clones_after_first,
        "frames ociosos não devem clonar InstanceOutputBuffer"
    );

    // Clicar em Limpar enquanto vazio não deve alterar nem clonar
    let clear_rect = find_text_rect(&out_empty.shapes, "Limpar")
        .expect("botão Limpar deve ser renderizado no cabeçalho do terminal");
    let _ = run_console_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(clear_rect.center()),
            egui::Event::PointerButton {
                pos: clear_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: clear_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert_eq!(app.exec.runtime.output_clone_count(), clones_after_first);

    // 2. Inserir 2.000 linhas de saída -> exatamente 1 clone para atualizar cached_output
    for i in 0..2_000 {
        app.exec.runtime.push_test_output_line(
            inst_id,
            crate::runtime::StreamKind::Stdout,
            &format!("linha-terminal-{i}"),
        );
    }
    let out_populated = run_console_frame(&mut app, Vec::new());
    assert_eq!(
        app.exec.runtime.output_clone_count(),
        clones_after_first + 1,
        "deve clonar apenas uma vez ao detectar nova revisão"
    );
    assert!(!app.exec.instances[0].cached_output.is_empty());
    assert_eq!(app.exec.instances[0].cached_output.row_count(), 2_000);
    assert!(
        !app.exec.instances[0].row_galleys.galleys.is_empty(),
        "linhas visíveis devem popular o cache de galleys"
    );

    let cached_buf_ptr = Arc::clone(&app.exec.instances[0].cached_output);
    let first_cached_galley_entry = app.exec.instances[0]
        .row_galleys
        .galleys
        .iter()
        .next()
        .map(|(&idx, g)| (idx, Arc::clone(g)))
        .expect("ao menos uma linha visível deve estar em cache");

    // 20 frames consecutivos em execução com 2.000 linhas e revisão estável -> zero clones e reuso de Arc/Galleys
    for _ in 0..20 {
        let _ = run_console_frame(&mut app, Vec::new());
    }
    assert_eq!(
        app.exec.runtime.output_clone_count(),
        clones_after_first + 1,
        "20 frames sem nova saída não devem clonar InstanceOutputBuffer"
    );
    assert!(Arc::ptr_eq(
        &cached_buf_ptr,
        &app.exec.instances[0].cached_output
    ));
    let reused_galley = app.exec.instances[0]
        .row_galleys
        .galleys
        .get(&first_cached_galley_entry.0)
        .expect("galley em cache deve permanecer disponível sem nova revisão");
    assert!(
        Arc::ptr_eq(&first_cached_galley_entry.1, reused_galley),
        "galley da linha visível deve ser reutilizado sem realocação"
    );

    // 3. Clicar no botão Limpar habilitado limpa imediatamente o buffer em cache e desabilita o botão
    let clear_rect = find_text_rect(&out_populated.shapes, "Limpar")
        .expect("botão Limpar deve estar presente com saída");
    let _ = run_console_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(clear_rect.center()),
            egui::Event::PointerButton {
                pos: clear_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: clear_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        app.exec.instances[0].cached_output.is_empty(),
        "clicar em Limpar deve limpar cached_output imediatamente"
    );
    let clones_after_clear = app.exec.runtime.output_clone_count();
    let _ = run_console_frame(&mut app, Vec::new());
    assert_eq!(app.exec.runtime.output_clone_count(), clones_after_clear);
    assert!(app.exec.instances[0].cached_output.is_empty());
}

#[test]
fn workspace_tab_interactions_do_not_call_sync_all_on_ui_thread_and_flush_on_close() {
    let store = temp_workspace_store("issue05-async-persist");
    let proj_dir = temp_project_dir("issue05-async-persist-proj");
    let mut files = Vec::new();
    for idx in 0..10 {
        let path = proj_dir.join(format!("File{idx}.java"));
        fs::write(&path, format!("public class File{idx} {{}}\n")).unwrap();
        files.push(path);
    }

    let ws_id = {
        let mut app = new_headless_app_with_store(store.clone());
        let ws = app
            .create_and_activate_workspace("Async Persist WS", false)
            .unwrap();
        app.add_project_path(&proj_dir);
        app.wait_for_tree_scan();
        app.flush_workspace_persistence();

        let ui_syncs_before = crate::workspace::sync_all_count_on_current_thread();
        let enqueued_before = app.workspace.persister.enqueued_count();

        // CA-IS-01: abrir, alternar, fechar abas e alternar painéis repetidamente
        // não pode chamar `file.sync_all()` na thread de UI.
        for path in &files {
            assert!(app.open_path(path.clone()));
        }
        let open_ids: Vec<u64> = app.editor.tabs.clone();
        for &doc_id in open_ids.iter().rev() {
            app.editor.activate(doc_id);
            app.persist_active_workspace();
        }
        for _ in 0..6 {
            app.ui.explorer_open = !app.ui.explorer_open;
            app.persist_active_workspace();
            app.ui.console_open = !app.ui.console_open;
            app.persist_active_workspace();
        }
        // Fecha as 3 últimas abas e deixa a 4ª aba ativa.
        for &doc_id in &open_ids[7..] {
            app.editor.close_tab(doc_id);
            app.persist_active_workspace();
        }
        app.editor.activate(open_ids[3]);
        app.ui.font_size = 19.5;
        app.ui.explorer_open = false;
        app.ui.console_open = true;
        app.persist_active_workspace();

        assert_eq!(
            crate::workspace::sync_all_count_on_current_thread(),
            ui_syncs_before,
            "interações de abas/painéis na UI não devem executar file.sync_all() na thread de UI"
        );
        assert!(
            app.workspace.persister.enqueued_count() - enqueued_before >= 30,
            "todas as alterações devem ter sido enfileiradas no worker assíncrono"
        );

        // CA-IS-02: fechar a janela descarrega tudo para disco antes de encerrar (via Drop).
        ws.id
    };

    // Reabre a IDE no mesmo store e valida preservação exata do último estado.
    let mut reopened = new_headless_app_with_store(store);
    reopened.wait_for_tree_scan();
    assert_eq!(
        reopened.workspace.active.as_ref().map(|m| m.id.as_str()),
        Some(ws_id.as_str())
    );
    assert_eq!(reopened.editor.tabs.len(), 7);
    assert!((reopened.ui.font_size - 19.5).abs() < f32::EPSILON);
    assert!(!reopened.ui.explorer_open);
    assert!(reopened.ui.console_open);
    let active_doc = reopened
        .editor
        .active_index()
        .map(|i| &reopened.editor.documents[i])
        .expect("aba ativa deve ser restaurada");
    assert!(
        active_doc
            .path
            .as_ref()
            .is_some_and(|p| same_file_path(p, &files[3]))
    );
}

#[test]
fn async_tree_scan_large_gradle_intellij_workspace_does_not_block_ui_and_hides_build_dirs() {
    let store = temp_workspace_store("issue05-large-gradle-store");
    let proj_dir = temp_project_dir("issue05-large-gradle-proj");

    // Cria pastas Gradle/IntelliJ/build/out/dist pesadas (2.500 arquivos) + fontes reais sob src/
    for (dir, count) in [
        (".gradle/caches/modules-2", 600),
        (".idea/libraries", 400),
        ("build/classes/java/main", 600),
        ("out/production/app", 500),
        ("dist/assets", 400),
    ] {
        let full = proj_dir.join(dir);
        fs::create_dir_all(&full).unwrap();
        for idx in 0..count {
            fs::write(full.join(format!("gen_{idx:04}.txt")), "x").unwrap();
        }
    }
    fs::create_dir_all(proj_dir.join("src/main/java/com/acme/build")).unwrap();
    fs::write(
        proj_dir.join("src/main/java/com/acme/build/Builder.java"),
        "package com.acme.build; public class Builder {}\n",
    )
    .unwrap();
    fs::write(proj_dir.join("build.gradle"), "plugins { id 'java' }\n").unwrap();

    let mut app = new_headless_app_with_store(store);
    app.add_project_path(&proj_dir);
    app.wait_for_tree_scan();
    assert_eq!(app.explorer.projects.len(), 1);

    // Refresh assíncrono retorna imediatamente na UI thread (não bloqueante) e conclui no worker.
    let start = Instant::now();
    app.refresh_workspace_and_prune_missing();
    let dispatch_elapsed = start.elapsed();
    assert!(
        app.explorer.tree_scan_in_progress,
        "refresh deve agendar leitura em background em vez de bloquear a UI"
    );
    assert!(
        dispatch_elapsed < Duration::from_millis(50),
        "disparo do refresh na UI deve ser instantâneo, levou {dispatch_elapsed:?}"
    );
    app.wait_for_tree_scan();

    let root = &app.explorer.projects[0];
    let root_names: Vec<&str> = root.children.iter().map(|c| c.name.as_str()).collect();
    for hidden in [".gradle", ".idea", "build", "out", "dist"] {
        assert!(
            !root_names.contains(&hidden),
            "pasta '{hidden}' deve ficar oculta por padrão: {root_names:?}"
        );
    }
    assert!(root_names.contains(&"src"));
    assert!(root_names.contains(&"build.gradle"));

    // Desligar hide_build_and_ide_dirs nas Configurações passa a exibir as pastas de build/IDE.
    app.open_settings();
    app.ui
        .settings_draft
        .as_mut()
        .unwrap()
        .preferences
        .hide_build_and_ide_dirs = false;
    let draft = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft, false);
    app.wait_for_tree_scan();

    let visible_names: Vec<&str> = app.explorer.projects[0]
        .children
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    for shown in [".gradle", ".idea", "build", "out", "dist"] {
        assert!(
            visible_names.contains(&shown),
            "pasta '{shown}' deve aparecer quando hide_build_and_ide_dirs=false: {visible_names:?}"
        );
    }
}

#[test]
fn expand_ancestors_for_file_skips_unrelated_subtrees_by_prefix() {
    use super::explorer::tree::expand_ancestors_for_file_counted;
    use crate::documents::FileNode;

    fn make_large_project(
        root_name: &str,
        folder_count: usize,
        files_per_folder: usize,
    ) -> FileNode {
        let root_path = PathBuf::from(format!(r"C:\workspace\{root_name}"));
        let mut children = Vec::with_capacity(folder_count);
        for f_idx in 0..folder_count {
            let dir_path = root_path.join(format!("mod_{f_idx:03}"));
            let mut dir_children = Vec::with_capacity(files_per_folder);
            for file_idx in 0..files_per_folder {
                let file_path = dir_path.join(format!("Class_{file_idx:03}.java"));
                dir_children.push(FileNode {
                    name: format!("Class_{file_idx:03}.java"),
                    path: file_path,
                    is_dir: false,
                    children: Vec::new(),
                    truncated: false,
                });
            }
            children.push(FileNode {
                name: format!("mod_{f_idx:03}"),
                path: dir_path,
                is_dir: true,
                children: dir_children,
                truncated: false,
            });
        }
        FileNode {
            name: root_name.to_owned(),
            path: root_path,
            is_dir: true,
            children,
            truncated: false,
        }
    }

    // 3 projetos * 20 pastas * 30 arquivos = 1.863 nós no total.
    let proj_a = make_large_project("alpha", 20, 30);
    let proj_b = make_large_project("beta", 20, 30);
    let proj_c = make_large_project("gamma", 20, 30);
    let projects = vec![proj_a, proj_b, proj_c];

    let target = PathBuf::from(r"C:\workspace\gamma\mod_017\Class_025.java");
    let mut expanded = std::collections::HashSet::new();
    let (found, visited) = expand_ancestors_for_file_counted(&projects, &target, &mut expanded);

    assert!(found, "arquivo alvo deve ser encontrado na árvore");
    assert!(expanded.contains(&disk_node_key(std::path::Path::new(r"C:\workspace\gamma"))));
    assert!(expanded.contains(&disk_node_key(std::path::Path::new(
        r"C:\workspace\gamma\mod_017"
    ))));
    assert_eq!(expanded.len(), 2);
    // Sem pruning seriam visitados >1.700 nós; com checagem por prefixo visitamos apenas:
    // 2 raízes ignoradas (alpha, beta) + raiz gamma + 18 pastas irmãs até mod_017 + 26 arquivos até Class_025 = 47 nós.
    assert!(
        visited < 80,
        "expand_ancestors_for_file não deve descer em subárvores fora do prefixo (visited={visited})"
    );
}

#[test]
fn markdown_preview_caches_ast_and_code_highlights_and_invalidates_on_split_edit() {
    let dir = temp_project_dir("md-cache-issue-06");
    let md_path = dir.join("README.md");
    let initial_md = "\
# Guia Inicial

Texto explicativo inicial.

```rust
fn main() {
    println!(\"ola\");
}
```

> Exemplo em citacao:
> ```java
> class App {}
> ```
";
    fs::write(&md_path, initial_md).unwrap();

    let store = temp_workspace_store("md-cache-issue-06-store");
    let mut app = new_headless_app_with_store(store);
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    assert!(app.open_path(md_path));
    let doc_id = app.editor.active;
    app.editor
        .markdown_modes
        .insert(doc_id, super::markdown::MarkdownViewMode::Preview);

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200.0, 800.0));
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };

    let collect_texts_with_x = |shapes: &[egui::epaint::ClippedShape]| -> Vec<(f32, String)> {
        let mut out = Vec::new();
        for clipped in shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                out.push((t.pos.x, t.galley.text().to_owned()));
            }
        }
        out
    };

    // Frame 1 (Preview): parseia AST uma vez e destaca os 2 blocos de código (incluindo o de citação).
    let mut out1 = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out1.textures_delta.clear();
    let texts1 = collect_texts_with_x(&out1.shapes);
    assert!(texts1.iter().any(|(_, t)| t.contains("Guia Inicial")));
    assert_eq!(app.editor.markdown_cache.parse_count(), 1);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 2);
    assert_eq!(
        app.editor
            .markdown_cache
            .cached_code_highlight_count(doc_id),
        2
    );

    // 10 frames estáticos em Preview: nenhum re-parse nem re-highlight.
    for _ in 0..10 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.markdown_cache.parse_count(), 1);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 2);

    // Alterar font_size invalida apenas o cache de highlight, sem re-parsear a AST.
    app.ui.font_size = 18.0;
    for _ in 0..3 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.markdown_cache.parse_count(), 1);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 4);

    // Modo Source não executa parse_markdown mesmo quando o texto muda.
    app.editor
        .markdown_modes
        .insert(doc_id, super::markdown::MarkdownViewMode::Source);
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text
        .push_str("\nParagrafo adicionado em Source.\n");
    let mut out_src = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out_src.textures_delta.clear();
    assert_eq!(app.editor.markdown_cache.parse_count(), 1);

    // Modo Dividido: parseia o texto atualizado, mantém hit em frames estáticos e atualiza
    // imediatamente no mesmo frame quando o usuário edita o texto no editor à esquerda.
    app.editor
        .markdown_modes
        .insert(doc_id, super::markdown::MarkdownViewMode::Split);
    app.editor.jump_to(doc_id, 1, 3);
    let mut out_split_init = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out_split_init.textures_delta.clear();
    assert_eq!(app.editor.markdown_cache.parse_count(), 2);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 6);

    for _ in 0..5 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.markdown_cache.parse_count(), 2);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 6);

    // Digita no editor (painel esquerdo) dentro do modo Dividido: preview à direita deve refletir
    // imediatamente no mesmo frame.
    let edit_raw = egui::RawInput {
        events: vec![egui::Event::Text("SPLIT_ATUALIZADO ".to_owned())],
        ..raw.clone()
    };
    let mut out_split_edit = ctx.run_ui(edit_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out_split_edit.textures_delta.clear();
    assert_eq!(app.editor.markdown_cache.parse_count(), 3);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text
            .contains("SPLIT_ATUALIZADO")
    );
    let right_texts: Vec<String> = collect_texts_with_x(&out_split_edit.shapes)
        .into_iter()
        .filter(|(x, _)| *x > screen.center().x)
        .map(|(_, t)| t)
        .collect();
    assert!(
        right_texts.iter().any(|t| t.contains("SPLIT_ATUALIZADO")),
        "preview no modo Dividido deve refletir a edição imediatamente no mesmo frame: {right_texts:?}"
    );

    // Frames estáticos seguintes mantêm hit sem re-parsear novamente.
    for _ in 0..3 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.markdown_cache.parse_count(), 3);

    // Fechar a aba remove as entradas do cache.
    app.editor.close_tab(doc_id);
    assert!(!app.editor.markdown_cache.has_doc(doc_id));
    assert!(!app.editor.metrics_cache.has_doc(doc_id));
}

#[test]
fn editor_gutter_culls_offscreen_lines_and_caches_cursor_line_col() {
    let dir = temp_project_dir("editor-gutter-cursor-issue-06");
    let java_path = dir.join("Large.java");
    let total_lines = 2_500usize;
    let mut content = String::with_capacity(total_lines * 36);
    for line in 1..=total_lines {
        if line == 1500 {
            content.push_str("// linha ação 🚀 1500 coluna extra\n");
        } else if line == total_lines {
            content.push_str(&format!("int ultimo_{line} = {line};"));
        } else {
            content.push_str(&format!("int linha_{line:04} = {line};\n"));
        }
    }
    fs::write(&java_path, &content).unwrap();

    let store = temp_workspace_store("editor-gutter-cursor-issue-06-store");
    let mut app = new_headless_app_with_store(store);
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    assert!(app.open_path(java_path));
    let doc_id = app.editor.active;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1000.0, 600.0));
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };

    let collect_gutter_numbers =
        |shapes: &[egui::epaint::ClippedShape]| -> Vec<(usize, egui::Color32)> {
            let mut nums = Vec::new();
            for clipped in shapes {
                if let egui::Shape::Text(t) = &clipped.shape
                    && t.pos.x < 80.0
                    && let Ok(n) = t.galley.text().trim().parse::<usize>()
                {
                    let color = t
                        .galley
                        .job
                        .sections
                        .first()
                        .map_or(egui::Color32::TRANSPARENT, |s| s.format.color);
                    nums.push((n, color));
                }
            }
            nums
        };

    // Frames iniciais no topo: apenas linhas visíveis no topo são pintadas e line_count é cacheado.
    let mut top_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    top_out.textures_delta.clear();
    for _ in 0..4 {
        top_out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        top_out.textures_delta.clear();
    }
    assert_eq!(app.editor.metrics_cache.line_count_recompute_count(), 1);
    let top_painted = app.editor.metrics_cache.last_gutter_painted_rows();
    assert!(
        (1..120).contains(&top_painted),
        "gutter no topo deve pintar apenas linhas visíveis, pintou {top_painted}"
    );
    let top_nums = collect_gutter_numbers(&top_out.shapes);
    assert!(top_nums.iter().any(|(n, _)| *n == 1));
    assert!(!top_nums.iter().any(|(n, _)| *n == 1500 || *n == 2500));

    // Salta para o meio do arquivo (linha 1500, coluna 14 após 'ação' UTF-8) e avança o tempo
    // para concluir a animação de scroll da ScrollArea.
    app.editor.jump_to(doc_id, 1500, 14);
    for step in 1..=6 {
        let mut timed_raw = raw.clone();
        timed_raw.time = Some(step as f64 * 0.25);
        let mut out = ctx.run_ui(timed_raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.line, 1500);
    assert_eq!(app.editor.column, 14);

    // 10 frames estáticos no meio do arquivo: 0 recálculos extras de Ln/Col e gutter apenas visível.
    let recomputes_after_jump = app.editor.metrics_cache.cursor_recompute_count();
    let mut mid_out = ctx.run_ui(
        egui::RawInput {
            time: Some(2.0),
            ..raw.clone()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        },
    );
    mid_out.textures_delta.clear();
    for step in 1..=9 {
        mid_out = ctx.run_ui(
            egui::RawInput {
                time: Some(2.0 + step as f64 * 0.016),
                ..raw.clone()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
            },
        );
        mid_out.textures_delta.clear();
    }
    assert_eq!(
        app.editor.metrics_cache.cursor_recompute_count(),
        recomputes_after_jump,
        "frames estáticos não devem recalcular Ln/Col"
    );
    assert_eq!(app.editor.line, 1500);
    assert_eq!(app.editor.column, 14);

    let mid_painted = app.editor.metrics_cache.last_gutter_painted_rows();
    assert!(
        (1..120).contains(&mid_painted),
        "gutter no meio do arquivo deve pintar apenas linhas visíveis, pintou {mid_painted}"
    );
    let mid_nums = collect_gutter_numbers(&mid_out.shapes);
    assert_eq!(mid_nums.len(), mid_painted);
    assert!(
        mid_nums
            .iter()
            .any(|(n, color)| *n == 1500 && *color == crate::theme::ACCENT),
        "linha ativa 1500 deve estar visível e destacada na gutter: {mid_nums:?}"
    );
    assert!(
        !mid_nums.iter().any(|(n, _)| *n == 1 || *n == 2500),
        "linhas fora da viewport não devem ser pintadas: {mid_nums:?}"
    );
    // Verifica que os números lógicos pintados são estritamente contíguos.
    for pair in mid_nums.windows(2) {
        assert_eq!(
            pair[1].0,
            pair[0].0 + 1,
            "números de linha visíveis na gutter devem ser contíguos: {mid_nums:?}"
        );
    }

    // Mover o cursor via teclado invalida o cache e atualiza Ln/Col imediatamente.
    let move_raw = egui::RawInput {
        events: vec![
            egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..raw.clone()
    };
    let mut move_out = ctx.run_ui(move_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    move_out.textures_delta.clear();
    assert_eq!(app.editor.line, 1501);
    assert_eq!(app.editor.column, 15);
    let recomputes_after_move = app.editor.metrics_cache.cursor_recompute_count();
    assert!(recomputes_after_move > recomputes_after_jump);

    // Frames estáticos após movimento não recalculam Ln/Col novamente.
    for _ in 0..5 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(
        app.editor.metrics_cache.cursor_recompute_count(),
        recomputes_after_move
    );

    // Editar inserindo quebra de linha + texto atualiza line_count e Ln/Col corretamente.
    let edit_raw = egui::RawInput {
        events: vec![
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Text("abc".to_owned()),
        ],
        ..raw.clone()
    };
    let mut edit_out = ctx.run_ui(edit_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    edit_out.textures_delta.clear();
    assert_eq!(app.editor.line, 1502);
    assert_eq!(app.editor.column, 4);
    assert!(app.editor.metrics_cache.line_count_recompute_count() >= 2);

    // Frames estáticos após edição mantêm cache estável.
    let recomputes_after_edit = app.editor.metrics_cache.cursor_recompute_count();
    for _ in 0..4 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(
        app.editor.metrics_cache.cursor_recompute_count(),
        recomputes_after_edit
    );
}

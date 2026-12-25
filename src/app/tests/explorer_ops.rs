use super::*;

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
    app.ui.pending_close = Some(super::super::state::PendingClose::Tab(helper_id));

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
    app.explorer.clipboard = Some(super::super::state::ExplorerClipboard {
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

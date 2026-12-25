use super::*;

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
    app.explorer.context_menu = Some(super::super::state::ExplorerContextMenu {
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
    let trees = super::super::explorer::tree::build_explorer_trees(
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

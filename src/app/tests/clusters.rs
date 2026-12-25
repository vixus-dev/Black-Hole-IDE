use super::*;

#[test]
fn global_clusters_colors_assignment_import_and_strict_sidebar_ordering() {
    use super::super::explorer::tree::{build_explorer_sections, rgba_to_color32};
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

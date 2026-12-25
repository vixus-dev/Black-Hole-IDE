use super::*;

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
    app.ui.search_scope_mode = super::super::palette::SearchScopeMode::Cluster;
    match app.resolve_search_scope() {
        super::super::palette::SearchScope::Cluster { name, roots } => {
            assert_eq!(name, "Core Services");
            assert_eq!(roots.len(), 2);
        }
        other => panic!("esperava SearchScope::Cluster, obtido {other:?}"),
    }

    // 2) Arquivo aberto em proj_c (fora de cluster) -> resolve SearchScope::NoCluster
    assert!(app.open_path(proj_c.join("Gamma.java")));
    assert!(matches!(
        app.resolve_search_scope(),
        super::super::palette::SearchScope::NoCluster { .. }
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
fn collapsed_cluster_keeps_same_width_and_header_height_as_expanded_cluster() {
    use super::super::explorer::panel_ui::render_cluster_section;
    use super::super::explorer::tree::build_explorer_sections;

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

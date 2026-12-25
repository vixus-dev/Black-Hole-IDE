use super::*;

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
    use super::super::state::ClusterDraftState;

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
    use super::super::state::ClusterDraftState;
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

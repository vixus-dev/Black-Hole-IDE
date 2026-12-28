use super::super::explorer::tree::build_explorer_sections;
use super::*;
use crate::projects::{JavaVersionSpec, ProjectCreationMode};
use crate::runtime::JdkDiscoveryResult;
use crate::workspace::CLUSTER_COLOR_PRESETS;
use std::path::Path;

fn loaded_root_for(app: &BlackHoleApp, project_root: &Path) -> PathBuf {
    app.explorer
        .projects
        .iter()
        .find(|p| same_file_path(&p.path, project_root))
        .expect("projeto deve estar carregado no explorador")
        .path
        .clone()
}

#[test]
fn ca_is_01_wizard_auto_expands_new_java_and_maven_projects_and_parent_cluster() {
    let store = temp_workspace_store("reveal-wizard-store");
    let base_dir = temp_project_dir("reveal-wizard-base");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Wizard Reveal WS", false)
        .unwrap();

    let preset = &CLUSTER_COLOR_PRESETS[0];
    let cluster = app
        .workspace
        .store
        .create_cluster(
            "Wizard Cluster",
            preset.bg_color,
            preset.accent_color,
            Some(preset.id.to_owned()),
            Vec::new(),
        )
        .unwrap();
    {
        let manifest = app.workspace.active.as_mut().unwrap();
        crate::workspace::attach_cluster(manifest, &cluster.id).unwrap();
    }
    app.persist_active_workspace_and_flush();
    app.workspace.refresh_clusters();
    assert!(!app.explorer.expanded_clusters.contains(&cluster.id));

    // 1. Java Simples com Main.java dentro de cluster inicialmente recolhido
    app.open_java_project_wizard(Some(cluster.id.clone()));
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult::default());
    app.ui.project_wizard.project_name = "java-simples-reveal".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();
    app.ui.project_wizard.java_version = JavaVersionSpec::JAVA_17;
    app.ui.project_wizard.java_version_user_selected = true;

    let simple_root = app.create_project_from_wizard().unwrap();
    app.wait_for_tree_scan();
    let simple_loaded = loaded_root_for(&app, &simple_root);

    assert!(
        app.explorer.expanded_clusters.contains(&cluster.id),
        "cluster pai deve ser expandido após scan do projeto Java Simples"
    );
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&simple_loaded)),
        "raiz do projeto Java Simples deve ser expandida após scan"
    );
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&simple_loaded.join("src"))),
        "pasta src até Main.java deve ser expandida após scan"
    );

    // 2. Java Avançado com create_main_class = false (sem arquivo inicial) em cluster recolhido
    app.explorer.expanded_clusters.remove(&cluster.id);
    app.open_java_project_wizard(Some(cluster.id.clone()));
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult::default());
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.project_name = "java-adv-no-main".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();
    app.ui.project_wizard.create_main_class = false;
    app.ui.project_wizard.base_package = "org.acme.empty".to_owned();

    let adv_empty_root = app.create_project_from_wizard().unwrap();
    app.wait_for_tree_scan();
    let adv_empty_loaded = loaded_root_for(&app, &adv_empty_root);

    assert!(
        app.explorer.expanded_clusters.contains(&cluster.id),
        "cluster pai deve expandir mesmo quando create_main_class = false"
    );
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&adv_empty_loaded)),
        "raiz do projeto Java Avançado sem Main.java deve ser expandida após scan"
    );

    // 3. Maven Simples (sem Main.java -> pom.xml) fora de cluster e Maven Avançado em cluster
    app.open_maven_project_wizard(None);
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult::default());
    app.ui.project_wizard.mode = ProjectCreationMode::Simple;
    app.ui.project_wizard.project_name = "maven-simples-reveal".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();
    app.ui.project_wizard.create_main_class = false;

    let maven_simple_root = app.create_project_from_wizard().unwrap();
    app.wait_for_tree_scan();
    let maven_simple_loaded = loaded_root_for(&app, &maven_simple_root);
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&maven_simple_loaded)),
        "projeto Maven Simples deve expandir até pom.xml"
    );

    app.explorer.expanded_clusters.remove(&cluster.id);
    app.open_maven_project_wizard(Some(cluster.id.clone()));
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult::default());
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.project_name = "maven-adv-reveal".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();
    app.ui.project_wizard.create_main_class = true;
    app.ui.project_wizard.use_group = true;
    app.ui.project_wizard.group_id_input = "com.example.demo".to_owned();

    let maven_adv_root = app.create_project_from_wizard().unwrap();
    app.wait_for_tree_scan();
    let maven_adv_loaded = loaded_root_for(&app, &maven_adv_root);
    let maven_pkg_dir = maven_adv_loaded
        .join("src")
        .join("main")
        .join("java")
        .join("com")
        .join("example")
        .join("demo");
    assert!(app.explorer.expanded_clusters.contains(&cluster.id));
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&maven_adv_loaded))
    );
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&maven_pkg_dir))
    );

    let active_clusters = app.workspace.active_clusters();
    let sections = build_explorer_sections(
        &app.explorer.projects,
        &app.workspace.missing_projects,
        app.workspace.active.as_ref().map(|m| m.projects.as_slice()),
        &active_clusters,
        &app.editor.documents,
        app.workspace.should_show_sample_demo(),
    );
    let cluster_section = sections
        .clusters
        .iter()
        .find(|c| c.id == cluster.id)
        .expect("cluster do wizard presente nas seções");
    for proj in &cluster_section.projects {
        assert!(
            app.explorer.expanded_nodes.contains(&proj.key),
            "nó de projeto '{}' na seção do cluster deve estar expandido",
            proj.name
        );
    }
    let standalone_maven = sections
        .standalone_projects
        .iter()
        .find(|p| p.name == "maven-simples-reveal")
        .expect("maven-simples-reveal presente nos projetos independentes");
    assert!(
        app.explorer.expanded_nodes.contains(&standalone_maven.key),
        "nó do projeto Maven independente deve estar expandido"
    );
}

#[test]
fn ca_is_02_navigation_events_reveal_active_project_and_parent_cluster() {
    let store = temp_workspace_store("reveal-nav-store");
    let proj_a = temp_project_dir("reveal-nav-a");
    let proj_b = temp_project_dir("reveal-nav-b");
    let proj_c = temp_project_dir("reveal-nav-c");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    fs::create_dir_all(proj_b.join("src/pkg")).unwrap();
    fs::create_dir_all(proj_c.join("src")).unwrap();
    let file_a = proj_a.join("src/Alpha.java");
    let file_b = proj_b.join("src/pkg/Beta.java");
    let file_c = proj_c.join("src/Gamma.java");
    fs::write(&file_a, "public class Alpha {}\n").unwrap();
    fs::write(&file_b, "package pkg;\npublic class Beta {}\n").unwrap();
    fs::write(&file_c, "public class Gamma {}\n").unwrap();

    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Nav Reveal WS", false)
        .unwrap();
    app.add_project_path(&proj_a);
    app.add_project_path(&proj_b);
    app.add_project_path(&proj_c);
    app.wait_for_tree_scan();

    let canon_a = app.explorer.projects[0].path.clone();
    let canon_b = app.explorer.projects[1].path.clone();
    let canon_c = app.explorer.projects[2].path.clone();

    let preset = &CLUSTER_COLOR_PRESETS[1];
    let cluster_a = app
        .workspace
        .store
        .create_cluster(
            "Cluster A",
            preset.bg_color,
            preset.accent_color,
            Some(preset.id.to_owned()),
            vec![canon_a.clone()],
        )
        .unwrap();
    let cluster_b = app
        .workspace
        .store
        .create_cluster(
            "Cluster B",
            preset.bg_color,
            preset.accent_color,
            Some(preset.id.to_owned()),
            vec![canon_b.clone()],
        )
        .unwrap();
    {
        let manifest = app.workspace.active.as_mut().unwrap();
        crate::workspace::attach_cluster(manifest, &cluster_a.id).unwrap();
        crate::workspace::attach_cluster(manifest, &cluster_b.id).unwrap();
    }
    app.persist_active_workspace_and_flush();
    app.workspace.refresh_clusters();
    app.explorer.expanded_nodes.clear();
    app.explorer.expanded_clusters.clear();

    // 1. open_path revela projeto e cluster pai
    assert!(app.open_path(file_a.clone()));
    let doc_a = app.editor.active;
    assert!(app.explorer.expanded_clusters.contains(&cluster_a.id));
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_a))
    );
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_a.join("src")))
    );

    assert!(app.open_path(file_b.clone()));
    let doc_b = app.editor.active;
    assert!(app.explorer.expanded_clusters.contains(&cluster_b.id));
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_b.join("src/pkg")))
    );

    // 2. Troca de aba via activate_doc_in_pane revela projeto recolhido
    app.explorer.expanded_nodes.clear();
    app.explorer.expanded_clusters.clear();
    let pane_1 = app.editor.layout.focused_editor;
    app.activate_doc_in_pane(pane_1, doc_a);
    assert!(app.explorer.expanded_clusters.contains(&cluster_a.id));
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_a))
    );
    assert!(!app.explorer.expanded_clusters.contains(&cluster_b.id));

    // 3. Troca de foco entre split panes revela projeto do painel agora focado
    app.split_focused_pane(super::super::split::SplitAxis::Horizontal);
    let pane_2 = app.editor.layout.focused_editor;
    assert_ne!(pane_1, pane_2);
    assert!(app.open_path(file_c));
    let doc_c = app.editor.active;
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_c))
    );

    app.explorer.expanded_nodes.clear();
    app.explorer.expanded_clusters.clear();
    app.focus_editor_pane(pane_1);
    assert_eq!(app.editor.active, doc_a);
    assert!(app.explorer.expanded_clusters.contains(&cluster_a.id));
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_a))
    );

    // 4. jump_to_doc (Problemas / Paleta) revela o destino mesmo estando em outro painel
    app.activate_doc_in_pane(pane_2, doc_c);
    app.explorer.expanded_nodes.clear();
    app.explorer.expanded_clusters.clear();
    app.activate_doc_in_pane(pane_1, doc_b);
    app.activate_doc_in_pane(pane_2, doc_c);
    app.explorer.expanded_nodes.clear();
    app.explorer.expanded_clusters.clear();
    app.jump_to_doc(doc_b, 2, 1);
    assert!(app.explorer.expanded_clusters.contains(&cluster_b.id));
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_b))
    );

    // 5. Fechamento de aba revelando documento restante em outro projeto recolhido
    app.explorer.expanded_nodes.clear();
    app.explorer.expanded_clusters.clear();
    app.close_tab_and_reveal(doc_b);
    assert!(app.explorer.expanded_clusters.contains(&cluster_a.id));
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_a))
    );
}

#[test]
fn ca_is_03_manual_collapse_persists_across_frames_and_same_pane_focus() {
    let store = temp_workspace_store("reveal-event-driven-store");
    let proj_a = temp_project_dir("reveal-event-a");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    let file_a = proj_a.join("src/Main.java");
    fs::write(&file_a, "public class Main {}\n").unwrap();

    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Event Driven WS", false)
        .unwrap();
    app.add_project_path(&proj_a);
    app.wait_for_tree_scan();
    let canon_a = app.explorer.projects[0].path.clone();

    let preset = &CLUSTER_COLOR_PRESETS[2];
    let cluster_a = app
        .workspace
        .store
        .create_cluster(
            "Event Cluster",
            preset.bg_color,
            preset.accent_color,
            Some(preset.id.to_owned()),
            vec![canon_a.clone()],
        )
        .unwrap();
    {
        let manifest = app.workspace.active.as_mut().unwrap();
        crate::workspace::attach_cluster(manifest, &cluster_a.id).unwrap();
    }
    app.persist_active_workspace_and_flush();
    app.workspace.refresh_clusters();

    assert!(app.open_path(file_a));
    assert!(app.explorer.expanded_clusters.contains(&cluster_a.id));
    assert!(
        app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_a))
    );

    // Usuário recolhe manualmente projeto e cluster
    app.explorer.expanded_nodes.remove(&disk_node_key(&canon_a));
    app.explorer
        .expanded_nodes
        .remove(&disk_node_key(&canon_a.join("src")));
    app.explorer.expanded_clusters.remove(&cluster_a.id);

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let focused_pane = app.editor.layout.focused_editor;

    // Simula vários frames de renderização (incluindo clique no mesmo painel já focado)
    for frame in 0..4 {
        let events = if frame == 2 {
            vec![
                egui::Event::PointerMoved(egui::pos2(600.0, 300.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(600.0, 300.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        } else {
            Vec::new()
        };
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1280.0, 800.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            egui::Panel::left("explorer")
                .default_size(255.0)
                .show(ui, |ui| app.explorer_ui(ui));
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }

    // Re-focar o mesmo painel já focado também não deve forçar re-expansão
    app.focus_editor_pane(focused_pane);

    assert!(
        !app.explorer.expanded_clusters.contains(&cluster_a.id),
        "cluster recolhido manualmente deve permanecer recolhido entre frames"
    );
    assert!(
        !app.explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_a)),
        "projeto recolhido manualmente deve permanecer recolhido entre frames"
    );
}

#[test]
fn ca_is_04_workspace_restore_expands_active_file_project_and_cluster() {
    let store = temp_workspace_store("reveal-restore-store");
    let proj_a = temp_project_dir("reveal-restore-a");
    let proj_b = temp_project_dir("reveal-restore-b");
    fs::create_dir_all(proj_a.join("src")).unwrap();
    fs::create_dir_all(proj_b.join("src/nested")).unwrap();
    let file_a = proj_a.join("src/Alpha.java");
    let file_b = proj_b.join("src/nested/Beta.java");
    fs::write(&file_a, "public class Alpha {}\n").unwrap();
    fs::write(&file_b, "package nested;\npublic class Beta {}\n").unwrap();

    let (ws_id, cluster_a_id, cluster_b_id, canon_a, canon_b) = {
        let mut app = new_headless_app_with_store(store.clone());
        let ws = app
            .create_and_activate_workspace("Restore Reveal WS", true)
            .unwrap();
        app.add_project_path(&proj_a);
        app.add_project_path(&proj_b);
        app.wait_for_tree_scan();

        let canon_a = app.explorer.projects[0].path.clone();
        let canon_b = app.explorer.projects[1].path.clone();

        let preset = &CLUSTER_COLOR_PRESETS[0];
        let cluster_a = app
            .workspace
            .store
            .create_cluster(
                "Cluster Alpha",
                preset.bg_color,
                preset.accent_color,
                Some(preset.id.to_owned()),
                vec![canon_a.clone()],
            )
            .unwrap();
        let cluster_b = app
            .workspace
            .store
            .create_cluster(
                "Cluster Beta",
                preset.bg_color,
                preset.accent_color,
                Some(preset.id.to_owned()),
                vec![canon_b.clone()],
            )
            .unwrap();
        {
            let manifest = app.workspace.active.as_mut().unwrap();
            crate::workspace::attach_cluster(manifest, &cluster_a.id).unwrap();
            crate::workspace::attach_cluster(manifest, &cluster_b.id).unwrap();
        }
        app.workspace.refresh_clusters();

        assert!(app.open_path(file_a));
        assert!(app.open_path(file_b));
        app.persist_active_workspace_and_flush();
        (ws.id, cluster_a.id, cluster_b.id, canon_a, canon_b)
    };

    // Reabre a IDE restaurando o último workspace salvo
    let mut reopened = new_headless_app_with_store(store);
    assert_eq!(
        reopened
            .workspace
            .active
            .as_ref()
            .map(|m| m.id.as_str()),
        Some(ws_id.as_str())
    );
    reopened.wait_for_tree_scan();

    assert!(
        reopened.explorer.expanded_clusters.contains(&cluster_b_id),
        "cluster do arquivo ativo restaurado deve ser expandido após scan"
    );
    assert!(
        reopened
            .explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_b)),
        "projeto do arquivo ativo restaurado deve ser expandido após scan"
    );
    assert!(
        reopened
            .explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_b.join("src/nested"))),
        "subdiretórios até o arquivo ativo restaurado devem ser expandidos após scan"
    );
    assert!(
        !reopened.explorer.expanded_clusters.contains(&cluster_a_id),
        "cluster de projeto não ativo não deve ser expandido automaticamente"
    );
    assert!(
        !reopened
            .explorer
            .expanded_nodes
            .contains(&disk_node_key(&canon_a)),
        "projeto não ativo não deve ser expandido automaticamente"
    );
}

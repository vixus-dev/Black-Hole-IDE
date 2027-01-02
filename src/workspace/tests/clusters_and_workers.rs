use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::settings::{IdePreferences, ShortcutAction, ShortcutBinding, UiDensity};

use super::*;

#[test]
fn global_clusters_crud_colors_workspace_import_and_cleanup() {
    let root = temp_fixture("global-clusters");
    let store = WorkspaceStore::new(root.join("store"));

    let proj_ex1 = root.join("exercicios-1");
    let proj_ex2 = root.join("exercicios-2");
    fs::create_dir_all(&proj_ex1).unwrap();
    fs::create_dir_all(&proj_ex2).unwrap();

    let preset = find_cluster_preset("cosmic-violet").unwrap();
    let created = store
        .create_cluster(
            "Exercícios Faculdade",
            preset.bg_color,
            preset.accent_color,
            Some(preset.id.to_owned()),
            vec![proj_ex1.clone()],
        )
        .unwrap();
    assert_eq!(created.id, "exercicios-faculdade");
    assert_eq!(created.bg_color, preset.bg_color);
    assert_eq!(created.accent_color, preset.accent_color);
    assert_eq!(created.preset_id.as_deref(), Some("cosmic-violet"));
    assert!(created.contains_project(&proj_ex1));

    // Atualiza cores customizadas e adiciona segundo projeto
    let mut custom = created.clone();
    custom.preset_id = None;
    custom.bg_color = [12, 34, 56, 210];
    custom.accent_color = [200, 120, 255, 255];
    custom.add_project_path(&proj_ex2);
    store.save_cluster(&custom).unwrap();

    let reloaded = store.list_clusters();
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].bg_color, [12, 34, 56, 210]);
    assert_eq!(reloaded[0].accent_color, [200, 120, 255, 255]);
    assert_eq!(reloaded[0].project_paths.len(), 2);

    // Importa cluster global em um workspace novo -> traz cluster_id + projetos
    let mut ws = store.create_workspace("SPTech").unwrap();
    let added_count = import_cluster_into_workspace(&mut ws, &reloaded[0]).unwrap();
    assert_eq!(added_count, 2);
    assert_eq!(ws.cluster_ids, vec!["exercicios-faculdade"]);
    assert_eq!(ws.projects.len(), 2);
    store.save_workspace(&ws).unwrap();

    let summaries = store.list_workspaces();
    assert_eq!(summaries[0].cluster_count, 1);

    let ws_reloaded = store.load_workspace(&ws.id).unwrap();
    assert_eq!(ws_reloaded.cluster_ids, vec!["exercicios-faculdade"]);

    // Mover projeto para outro cluster dentro do escopo
    let (bg2, acc2) = default_cluster_colors();
    let aulas = store
        .create_cluster(
            "Aulas Faculdade",
            bg2,
            acc2,
            Some("nebula-cyan".into()),
            vec![],
        )
        .unwrap();
    let scope = vec![created.id.clone(), aulas.id.clone()];
    let after_move = store
        .move_project_to_cluster(&proj_ex2, Some(&aulas.id), &scope)
        .unwrap();
    let c1 = after_move.iter().find(|c| c.id == created.id).unwrap();
    let c2 = after_move.iter().find(|c| c.id == aulas.id).unwrap();
    assert!(!c1.contains_project(&proj_ex2));
    assert!(c2.contains_project(&proj_ex2));

    // Excluir cluster global remove também o cluster_id do workspace salvo
    assert!(store.delete_cluster(&created.id).unwrap());
    let ws_after_delete = store.load_workspace(&ws.id).unwrap();
    assert!(ws_after_delete.cluster_ids.is_empty());
    assert_eq!(ws_after_delete.projects.len(), 2);
}

#[test]
fn workspace_and_project_identity_editing_and_legacy_deserialization() {
    let root = temp_fixture("identity-edit");
    let store = WorkspaceStore::new(root.join("store"));
    let proj_a = root.join("proj-a");
    let proj_b = root.join("proj-b");
    fs::create_dir_all(&proj_a).unwrap();
    fs::create_dir_all(&proj_b).unwrap();

    let mut ws = store.create_workspace("Antigo").unwrap();
    let old_id = ws.id.clone();
    add_project(&mut ws, &proj_a).unwrap();
    add_project(&mut ws, &proj_b).unwrap();
    assert_eq!(ws.projects[0].id, "proj-a");
    assert_eq!(ws.projects[1].id, "proj-b");

    // Editar ID e nome do projeto + rejeitar duplicado
    update_project_identity(&mut ws, &proj_a, "core-api", Some("API Principal")).unwrap();
    assert_eq!(ws.projects[0].id, "core-api");
    assert_eq!(ws.projects[0].display_name(), "API Principal");
    assert!(update_project_identity(&mut ws, &proj_b, "core-api", None).is_err());
    store.save_workspace(&ws).unwrap();

    // Alterar ID e nome do workspace atualiza diretório e state.dat
    let updated = store
        .update_workspace_identity(&old_id, "sptech-2026", "SPTech 2026")
        .unwrap();
    assert_eq!(updated.id, "sptech-2026");
    assert_eq!(updated.name, "SPTech 2026");
    assert!(store.load_workspace(&old_id).is_err());
    let reloaded = store.load_workspace("sptech-2026").unwrap();
    assert_eq!(reloaded.projects[0].id, "core-api");
    assert_eq!(reloaded.projects[0].display_name(), "API Principal");
    let state = store.load_state().unwrap();
    assert_eq!(state.last_workspace_id.as_deref(), Some("sptech-2026"));
    assert!(
        state
            .recent_workspace_ids
            .contains(&"sptech-2026".to_owned())
    );
    assert!(!state.recent_workspace_ids.contains(&old_id));

    // Retrocompatibilidade: workspace.dat legado sem project.id nem cluster_id
    let legacy = format!(
        "schema_version=1\nid=legacy-ws\nname=Legado\ncreated_at_epoch_secs=1\nupdated_at_epoch_secs=1\nproject.start\nproject.path={}\nproject.end\n",
        escape_value(path_to_utf8(&proj_a).unwrap())
    );
    let parsed = deserialize_manifest(&legacy).unwrap();
    assert_eq!(parsed.projects.len(), 1);
    assert_eq!(parsed.projects[0].id, "proj-a");
    assert!(parsed.cluster_ids.is_empty());
}

#[test]
fn discover_projects_in_folder_handles_multi_project_and_single_project_dirs() {
    let root = temp_fixture("discover-projects");
    let parent = root.join("faculdade");
    fs::create_dir_all(parent.join("aula-01/src")).unwrap();
    fs::create_dir_all(parent.join("maven-api")).unwrap();
    fs::write(parent.join("maven-api/pom.xml"), "<project/>").unwrap();
    fs::create_dir_all(parent.join("gradle-lib")).unwrap();
    fs::write(parent.join("gradle-lib/build.gradle.kts"), "").unwrap();
    fs::create_dir_all(parent.join("notas-simples")).unwrap();
    // Pastas ocultas e de build devem ser ignoradas
    fs::create_dir_all(parent.join(".git")).unwrap();
    fs::create_dir_all(parent.join("target")).unwrap();
    fs::create_dir_all(parent.join("node_modules")).unwrap();

    let found = discover_projects_in_folder(&parent).unwrap();
    let names: Vec<(&str, Option<&str>)> = found
        .iter()
        .map(|p| (p.name.as_str(), p.kind_label.as_deref()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("aula-01", Some("Java")),
            ("gradle-lib", Some("Gradle")),
            ("maven-api", Some("Maven")),
            ("notas-simples", None),
        ]
    );

    // Escanear diretamente uma pasta que já é um projeto Maven retorna ela mesma
    let single = discover_projects_in_folder(&parent.join("maven-api")).unwrap();
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].name, "maven-api");
    assert_eq!(single[0].kind_label.as_deref(), Some("Maven"));
}

#[test]
fn cluster_scope_global_vs_local_single_cluster_invariant_and_new_presets() {
    // Verifica 8 paletas incluindo Branco e Cinza Claro
    assert_eq!(CLUSTER_COLOR_PRESETS.len(), 8);
    let white = find_cluster_preset("white").expect("white preset");
    assert_eq!(white.name, "Branco");
    let light_gray = find_cluster_preset("light-gray").expect("light-gray preset");
    assert_eq!(light_gray.name, "Cinza Claro");

    let root = temp_fixture("cluster-scope-and-invariant");
    let store = WorkspaceStore::new(root.join("store"));
    let proj_a = root.join("proj-a");
    let proj_b = root.join("proj-b");
    fs::create_dir_all(&proj_a).unwrap();
    fs::create_dir_all(&proj_b).unwrap();

    let mut ws1 = store.create_workspace("WS One").unwrap();
    let mut ws2 = store.create_workspace("WS Two").unwrap();
    add_project(&mut ws1, &proj_a).unwrap();
    add_project(&mut ws1, &proj_b).unwrap();
    store.save_workspace(&ws1).unwrap();
    store.save_workspace(&ws2).unwrap();

    // Cria cluster Global com proj_a e vincula em ws1 e ws2
    let mut global_c = store
        .create_cluster_with_scope(
            "Compartilhado",
            white.bg_color,
            white.accent_color,
            Some(white.id.to_owned()),
            vec![proj_a.clone()],
            None,
            &ws1.cluster_ids,
        )
        .unwrap();
    assert!(global_c.is_global());
    assert!(!global_c.is_local());
    assert!(global_c.can_export());
    assert!(global_c.is_visible_in_workspace(&ws1.id));
    assert!(global_c.is_visible_in_workspace(&ws2.id));
    assert!(global_c.is_importable_into_workspace(&ws2.id));

    import_cluster_into_workspace(&mut ws1, &global_c).unwrap();
    import_cluster_into_workspace(&mut ws2, &global_c).unwrap();
    store.save_workspace(&ws1).unwrap();
    store.save_workspace(&ws2).unwrap();

    // Cria segundo cluster em ws1 (Local) reivindicando proj_a -> strip de global_c!
    let local_c = store
        .create_cluster_with_scope(
            "Só WS1",
            light_gray.bg_color,
            light_gray.accent_color,
            Some(light_gray.id.to_owned()),
            vec![proj_a.clone(), proj_b.clone()],
            Some(ws1.id.clone()),
            &ws1.cluster_ids,
        )
        .unwrap();
    assert!(local_c.is_local());
    assert!(!local_c.is_global());
    assert!(!local_c.can_export());
    assert!(local_c.is_visible_in_workspace(&ws1.id));
    assert!(!local_c.is_visible_in_workspace(&ws2.id));
    assert!(!local_c.is_importable_into_workspace(&ws2.id));

    attach_cluster(&mut ws1, &local_c.id).unwrap();
    store.save_workspace(&ws1).unwrap();

    // Invariante de 1 cluster por projeto: proj_a foi removido de global_c
    let all_clusters = store.list_clusters();
    let reloaded_global = all_clusters.iter().find(|c| c.id == global_c.id).unwrap();
    assert!(!reloaded_global.contains_project(&proj_a));
    assert!(is_project_in_other_cluster(
        &all_clusters,
        &ws1.cluster_ids,
        Some(&global_c.id),
        &proj_a
    ));
    assert!(!is_project_in_other_cluster(
        &all_clusters,
        &ws1.cluster_ids,
        Some(&local_c.id),
        &proj_a
    ));
    let occupied = occupied_project_paths_in_other_clusters(
        &all_clusters,
        &ws1.cluster_ids,
        Some(&global_c.id),
    );
    assert_eq!(occupied.len(), 2);

    // Importar cluster local de ws1 em ws2 deve ser rejeitado
    assert!(import_cluster_into_workspace(&mut ws2, &local_c).is_err());

    // Converter global_c de Global -> Local em ws1 desvincula de ws2!
    global_c.local_workspace_id = Some(ws1.id.clone());
    store
        .save_cluster_for_workspace(&global_c, &ws1.id, &ws1.cluster_ids)
        .unwrap();
    let ws2_after = store.load_workspace(&ws2.id).unwrap();
    assert!(!ws2_after.cluster_ids.contains(&global_c.id));

    // Converter de volta para Global torna importável novamente
    global_c.local_workspace_id = None;
    store
        .save_cluster_for_workspace(&global_c, &ws1.id, &ws1.cluster_ids)
        .unwrap();
    assert!(
        store
            .list_clusters()
            .iter()
            .find(|c| c.id == global_c.id)
            .unwrap()
            .is_global()
    );

    // Renomear ID de ws1 migra local_workspace_id de local_c
    let renamed_ws1 = store
        .update_workspace_identity(&ws1.id, "ws-one-renamed", "WS One Renamed")
        .unwrap();
    let local_after_rename = store
        .list_clusters()
        .into_iter()
        .find(|c| c.id == local_c.id)
        .unwrap();
    assert_eq!(
        local_after_rename.local_workspace_id.as_deref(),
        Some(renamed_ws1.id.as_str())
    );

    // Excluir ws1 remove clusters locais dele e preserva globais
    store.delete_workspace(&renamed_ws1.id).unwrap();
    let remaining = store.list_clusters();
    assert!(!remaining.iter().any(|c| c.id == local_c.id));
    assert!(remaining.iter().any(|c| c.id == global_c.id));

    // Retrocompatibilidade: clusters.dat legado sem cluster.local_workspace_id -> Global (None)
    let legacy = "schema_version=1\ncluster.start\ncluster.id=legado\ncluster.name=Legado\ncluster.bg_color=20,46,58,220\ncluster.accent_color=79,209,232,255\ncluster.end\n";
    let parsed = deserialize_clusters(legacy).unwrap();
    assert_eq!(parsed.len(), 1);
    assert!(parsed[0].is_global());
    assert_eq!(parsed[0].local_workspace_id, None);
}

#[test]
fn preferences_roundtrip_and_missing_file_fallback() {
    let dir = temp_fixture("prefs-roundtrip");
    let store = WorkspaceStore::new(dir);

    let initial = store.load_preferences().unwrap();
    assert_eq!(initial, IdePreferences::default());

    let mut prefs = IdePreferences {
        last_seen_changelog_version: Some("0.6.9".to_owned()),
        default_projects_dir: Some(PathBuf::from(r"C:\Projetos\Órbita Java")),
        jdtls_manual_path: Some(PathBuf::from(r"C:\Ferramentas\Eclipse JDT LS")),
        jdtls_server_jdk_home: Some(PathBuf::from(r"C:\Java\jdk-21.0.4")),
        tab_size: 2,
        word_wrap: true,
        ui_density: UiDensity::Compact,
        ..IdePreferences::default()
    };
    prefs.shortcuts.set(
        ShortcutAction::Run,
        ShortcutBinding::new(false, false, false, eframe::egui::Key::F11),
    );

    store.save_preferences(&prefs).unwrap();
    let reloaded = store.load_preferences().unwrap();
    assert_eq!(reloaded, prefs);
    assert_eq!(
        reloaded.default_projects_dir.as_deref(),
        Some(std::path::Path::new(r"C:\Projetos\Órbita Java"))
    );
    assert_eq!(
        reloaded.jdtls_manual_path.as_deref(),
        Some(std::path::Path::new(r"C:\Ferramentas\Eclipse JDT LS"))
    );
    assert_eq!(
        reloaded.jdtls_server_jdk_home.as_deref(),
        Some(std::path::Path::new(r"C:\Java\jdk-21.0.4"))
    );
}

#[test]
fn persistence_worker_coalesces_writes_without_sync_all_on_caller_and_flushes_on_drop() {
    let dir = temp_fixture("persist-worker-coalesce");
    let store = WorkspaceStore::new(dir);
    let mut manifest = store.create_workspace("Async Persist").unwrap();
    let ws_id = manifest.id.clone();

    // 1. Múltiplos agendamentos rápidos na thread chamadora não executam sync_all localmente
    //    e coalescem em muito menos escritas em disco no worker.
    {
        let worker = WorkspacePersistenceWorker::with_debounce(
            store.clone(),
            Duration::from_millis(80),
            Arc::new(|| {}),
        );
        let syncs_before = sync_all_count_on_current_thread();
        for step in 1..=25u32 {
            manifest.settings.font_size = 12.0 + (step % 10) as f32;
            manifest.settings.explorer_open = step % 2 == 0;
            manifest.settings.console_open = step % 3 == 0;
            worker.schedule(manifest.clone()).unwrap();
        }
        assert_eq!(
            sync_all_count_on_current_thread(),
            syncs_before,
            "schedule() não pode chamar file.sync_all() na thread chamadora"
        );
        assert_eq!(worker.enqueued_count(), 25);

        // Flush explícito grava o estado final consolidado em disco.
        worker.flush().unwrap();
        assert_eq!(
            sync_all_count_on_current_thread(),
            syncs_before,
            "flush() delega sync_all() ao worker em vez de executar na thread chamadora"
        );
        assert!(
            worker.writes_completed() >= 1 && worker.writes_completed() <= 3,
            "25 updates rápidos devem coalescer (writes_completed={})",
            worker.writes_completed()
        );

        let after_flush = store.load_workspace(&ws_id).unwrap();
        assert!((after_flush.settings.font_size - 17.0).abs() < f32::EPSILON);
        assert!(!after_flush.settings.explorer_open);
        assert!(!after_flush.settings.console_open);

        // 2. Agenda alteração final com debounce longo e solta o worker sem flush explícito:
        //    Drop deve descarregar e preservar o manifesto antes de encerrar.
        manifest.settings.font_size = 21.0;
        manifest.settings.auto_save_run = true;
        worker.schedule(manifest.clone()).unwrap();
    }

    let after_drop = store.load_workspace(&ws_id).unwrap();
    assert!((after_drop.settings.font_size - 21.0).abs() < f32::EPSILON);
    assert!(after_drop.settings.auto_save_run);
}

#[test]
fn tree_worker_scans_in_background_and_drops_obsolete_generations() {
    let proj = temp_fixture("tree-worker-bg");
    fs::create_dir_all(proj.join(".gradle/caches")).unwrap();
    fs::write(proj.join(".gradle/caches/entry.bin"), b"0").unwrap();
    fs::create_dir_all(proj.join(".idea")).unwrap();
    fs::write(proj.join(".idea/misc.xml"), "<project/>").unwrap();
    fs::create_dir_all(proj.join("src/main/java")).unwrap();
    fs::write(proj.join("src/main/java/App.java"), "class App {}").unwrap();

    let notified = Arc::new(AtomicU64::new(0));
    let notified_clone = Arc::clone(&notified);
    let worker = WorkspaceTreeWorker::new(Arc::new(move || {
        notified_clone.fetch_add(1, Ordering::Relaxed);
    }));

    let reference = WorkspaceProjectRef {
        id: "proj".to_owned(),
        path: proj.clone(),
        label: Some("Projeto BG".to_owned()),
        jdk_home: None,
    };
    let gen1 = worker.submit(
        ProjectTreeFilter::default(),
        TreeScanJobKind::MountWorkspace {
            workspace_id: "ws-1".to_owned(),
            workspace_name: "WS 1".to_owned(),
            projects: vec![reference.clone()],
            prune_missing: false,
            show_refresh_notification: false,
            show_missing_notification: false,
        },
        None,
    );
    let gen2 = worker.submit(
        ProjectTreeFilter::default(),
        TreeScanJobKind::MountWorkspace {
            workspace_id: "ws-1".to_owned(),
            workspace_name: "WS 1".to_owned(),
            projects: vec![reference],
            prune_missing: false,
            show_refresh_notification: false,
            show_missing_notification: false,
        },
        None,
    );
    assert!(gen2 > gen1);

    let mut latest = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(resp) = worker.recv_timeout(Duration::from_millis(50))
            && resp.generation == gen2
        {
            latest = Some(resp);
            break;
        }
    }
    let resp = latest.expect("worker deve entregar resposta da geração mais recente");
    assert_eq!(resp.results.len(), 1);
    match &resp.results[0] {
        MountedProject::Loaded { root, .. } => {
            let names: Vec<&str> = root.children.iter().map(|c| c.name.as_str()).collect();
            assert!(names.contains(&"src"));
            assert!(!names.contains(&".gradle"));
            assert!(!names.contains(&".idea"));
        }
        MountedProject::Missing { reason, .. } => {
            panic!("projeto válido não deve vir como Missing: {reason}");
        }
    }
    drop(worker);
    assert!(notified.load(Ordering::Relaxed) >= 1);
}

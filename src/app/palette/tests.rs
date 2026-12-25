use super::super::BlackHoleApp;
use super::index::build_palette_index_for_scope;
use super::scope::relative_project_path;
use super::search::{build_palette_results, subsequence_match};
use super::symbols::extract_symbols_from_source;
use super::types::{ClassKind, PaletteSection, PaletteSymbolKind, SearchScope, SearchScopeMode};
use crate::{
    documents::{Document, FileNode},
    icons::Icon,
};
use eframe::egui::{self, Key, Vec2};
use std::path::PathBuf;

#[test]
fn subsequence_matches_same_letters_in_order_and_ranks_best() {
    assert!(subsequence_match("kuangli", "KuangLi.json").is_some());
    assert!(subsequence_match("kl", "KuangLi.json").is_some());
    assert!(subsequence_match("kln", "KuangLi.json").is_some());
    assert!(subsequence_match("lk", "KuangLi.json").is_none());

    let (exact_score, _) = subsequence_match("kuangli", "KuangLi.json").unwrap();
    let (sparse_score, _) = subsequence_match("kuangli", "x_k_u_a_n_g_l_i_file.json").unwrap();
    assert!(exact_score > sparse_score);
}

#[test]
fn relative_project_path_strips_windows_verbatim_prefix_and_root() {
    let root = PathBuf::from(r"\\?\C:\Users\vixus\RPGS\RPG_DANTES_MK5 - 3d Done");
    let file = PathBuf::from(
        r"\\?\C:\Users\vixus\RPGS\RPG_DANTES_MK5 - 3d Done\src\main\resources\data\players\KuangLi.json",
    );
    assert_eq!(
        relative_project_path(&root, &file),
        r"src\main\resources\data\players\KuangLi.json"
    );
}

#[test]
fn extract_java_classes_methods_and_variables_ignores_comments_and_controls() {
    let src = r#"package dev.demo;

// class FakeInComment { void fakeMethod() {} }
public class Player {
    private int health = 100, mana = 50;
    private final String title = "void fakeInString()";

    public static class Stats {
        public double critChance;
    }

    public int takeDamage(int amount) {
        var effective = amount - 2;
        if (effective > 0) {
            health -= effective;
        }
        for (int i = 0; i < 3; i++) {
            System.out.println(i);
        }
        return health;
    }
}
"#;
    let symbols = extract_symbols_from_source("java", src);
    let names: Vec<(&str, PaletteSymbolKind)> =
        symbols.iter().map(|s| (s.name.as_str(), s.kind)).collect();

    assert!(names.contains(&("Player", PaletteSymbolKind::Class(ClassKind::Class))));
    assert!(names.contains(&("Stats", PaletteSymbolKind::Class(ClassKind::Class))));
    assert!(names.contains(&("takeDamage", PaletteSymbolKind::Method)));
    assert!(names.contains(&("health", PaletteSymbolKind::Variable)));
    assert!(names.contains(&("mana", PaletteSymbolKind::Variable)));
    assert!(names.contains(&("title", PaletteSymbolKind::Variable)));
    assert!(names.contains(&("critChance", PaletteSymbolKind::Variable)));
    assert!(names.contains(&("effective", PaletteSymbolKind::Variable)));

    assert!(
        !names
            .iter()
            .any(|(n, _)| *n == "FakeInComment" || *n == "fakeMethod" || *n == "fakeInString")
    );
    assert!(
        !names
            .iter()
            .any(|(n, k)| *n == "if" && *k == PaletteSymbolKind::Method)
    );
    assert!(
        !names
            .iter()
            .any(|(n, k)| *n == "for" && *k == PaletteSymbolKind::Method)
    );
    assert!(
        !names
            .iter()
            .any(|(n, k)| *n == "println" && *k == PaletteSymbolKind::Method)
    );
}

#[test]
fn results_order_files_then_classes_then_methods_then_variables() {
    let root_a = PathBuf::from(r"C:\ws\ProjA");
    let root_b = PathBuf::from(r"C:\ws\ProjB");

    let proj_a = FileNode {
        name: "ProjA".to_owned(),
        path: root_a.clone(),
        is_dir: true,
        truncated: false,
        children: vec![FileNode {
            name: "src".to_owned(),
            path: root_a.join("src"),
            is_dir: true,
            truncated: false,
            children: vec![FileNode {
                name: "Attack.java".to_owned(),
                path: root_a.join("src").join("Attack.java"),
                is_dir: false,
                truncated: false,
                children: Vec::new(),
            }],
        }],
    };
    let proj_b = FileNode {
        name: "ProjB".to_owned(),
        path: root_b.clone(),
        is_dir: true,
        truncated: false,
        children: vec![FileNode {
            name: "OtherAttack.java".to_owned(),
            path: root_b.join("OtherAttack.java"),
            is_dir: false,
            truncated: false,
            children: Vec::new(),
        }],
    };

    let docs = [Document::sample(
        1,
        "Attack.java",
        "public class Attack { class AttackBonus {} void attackPower() { int attackSpeed = 10; } }",
    )];
    let mut doc_a = docs[0].clone();
    doc_a.path = Some(root_a.join("src").join("Attack.java"));

    let (local_index, _) = build_palette_index_for_scope(
        &SearchScope::Project {
            name: "ProjA".to_owned(),
            root: root_a.clone(),
        },
        &[doc_a.clone()],
        &[proj_a.clone(), proj_b.clone()],
        true,
    );
    assert!(
        local_index
            .files
            .iter()
            .all(|f| !f.file_name.contains("OtherAttack"))
    );
    assert_eq!(local_index.files[0].display_path, r"src\Attack.java");

    let results = build_palette_results(&local_index, "atk");
    let sections: Vec<PaletteSection> = results.iter().map(|r| r.section).collect();
    assert_eq!(
        sections,
        vec![
            PaletteSection::Files,
            PaletteSection::Classes,
            PaletteSection::Methods,
            PaletteSection::Variables,
        ]
    );
    assert_eq!(results[0].title, "Attack.java");
    assert_eq!(results[1].title, "AttackBonus");
    assert_eq!(results[2].title, "attackPower()");
    assert_eq!(results[2].icon, Icon::SymbolMethod);
    assert_eq!(results[3].title, "attackSpeed");
    assert_eq!(results[3].icon, Icon::SymbolVariable);

    // Em modo Global, projetos distintos incluem nome do projeto como prefixo relativo
    let (global_index, disk_jobs) =
        build_palette_index_for_scope(&SearchScope::Global, &[doc_a], &[proj_a, proj_b], true);
    assert_eq!(disk_jobs.len(), 1);
    assert!(
        global_index.files.iter().all(|f| !f.is_sample || f.is_open),
        "exemplos não abertos não devem poluir busca global quando há projetos em disco"
    );
    let global_results = build_palette_results(&global_index, "OtherAttack");
    assert!(
        global_results
            .iter()
            .any(|r| r.section == PaletteSection::Files && r.subtitle == r"ProjB\OtherAttack.java")
    );
}

#[test]
fn palette_ui_and_settings_render_without_panic() {
    let runtime = crate::runtime::ExecutionCoordinator::new(std::sync::Arc::new(|| {}));
    let mut app = BlackHoleApp::new_with_runtime(runtime);
    app.open_palette();
    app.ui.query = "main".to_owned();
    app.ui.settings_open = true;

    let ctx = egui::Context::default();
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(1280., 800.),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw_input, |ui| {
        let ctx = ui.ctx().clone();
        app.palette_ui(&ctx);
        app.settings_ui(&ctx);
    });
    output.textures_delta.clear();
    assert!(app.ui.palette.index.is_some());
    assert!(!app.ui.palette.preview_cache.is_empty());

    // Garante que a janela da paleta e a prévia não estouram horizontalmente para fora dos 900px esperados
    let palette_win_rect = ctx
        .memory(|m| m.area_rect(egui::Id::unique("palette")))
        .expect("palette window rect must exist");
    assert!(
        palette_win_rect.width() <= 920.0,
        "palette window overflowed horizontally: width={}",
        palette_win_rect.width()
    );
}

#[test]
fn search_scope_mode_cycles_with_ctrl_plus_and_ctrl_minus_without_zooming() {
    assert_eq!(SearchScopeMode::Project.next(), SearchScopeMode::Cluster);
    assert_eq!(SearchScopeMode::Cluster.next(), SearchScopeMode::Global);
    assert_eq!(SearchScopeMode::Global.next(), SearchScopeMode::Project);
    assert_eq!(SearchScopeMode::Global.prev(), SearchScopeMode::Cluster);
    assert_eq!(SearchScopeMode::Cluster.prev(), SearchScopeMode::Project);
    assert_eq!(SearchScopeMode::Project.prev(), SearchScopeMode::Global);

    let runtime = crate::runtime::ExecutionCoordinator::new(std::sync::Arc::new(|| {}));
    let mut app = BlackHoleApp::new_with_runtime(runtime);
    app.open_palette();
    assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Project);

    let ctx = egui::Context::default();
    let send_key = |app: &mut BlackHoleApp, key: Key, modifiers: egui::Modifiers| {
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280., 800.),
            )),
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| {
            let ctx = ui.ctx().clone();
            app.palette_ui(&ctx);
        });
        out.textures_delta.clear();
    };

    // Ctrl + (Equals) -> Cluster
    send_key(&mut app, Key::Equals, egui::Modifiers::CTRL);
    assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Cluster);
    assert_eq!(ctx.zoom_factor(), 1.0);

    // Ctrl + Plus -> Global
    send_key(&mut app, Key::Plus, egui::Modifiers::CTRL);
    assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Global);
    assert_eq!(ctx.zoom_factor(), 1.0);

    // Ctrl + Shift + Plus no último -> volta para o primeiro (Project)
    send_key(
        &mut app,
        Key::Plus,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    );
    assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Project);
    assert_eq!(ctx.zoom_factor(), 1.0);

    // Ctrl - no primeiro -> volta para o último (Global)
    send_key(&mut app, Key::Minus, egui::Modifiers::CTRL);
    assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Global);
    assert_eq!(ctx.zoom_factor(), 1.0);

    // Ctrl - novamente -> volta um (Cluster)
    send_key(&mut app, Key::Minus, egui::Modifiers::CTRL);
    assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Cluster);
    assert_eq!(ctx.zoom_factor(), 1.0);
}

#[test]
fn cluster_search_scope_indexes_only_projects_in_active_cluster() {
    let root_a = PathBuf::from(r"C:\ws\ProjA");
    let root_b = PathBuf::from(r"C:\ws\ProjB");
    let root_c = PathBuf::from(r"C:\ws\ProjC");

    let proj_a = FileNode {
        name: "ProjA".to_owned(),
        path: root_a.clone(),
        is_dir: true,
        truncated: false,
        children: vec![FileNode {
            name: "Alpha.java".to_owned(),
            path: root_a.join("Alpha.java"),
            is_dir: false,
            truncated: false,
            children: Vec::new(),
        }],
    };
    let proj_b = FileNode {
        name: "ProjB".to_owned(),
        path: root_b.clone(),
        is_dir: true,
        truncated: false,
        children: vec![FileNode {
            name: "Beta.java".to_owned(),
            path: root_b.join("Beta.java"),
            is_dir: false,
            truncated: false,
            children: Vec::new(),
        }],
    };
    let proj_c = FileNode {
        name: "ProjC".to_owned(),
        path: root_c.clone(),
        is_dir: true,
        truncated: false,
        children: vec![FileNode {
            name: "Gamma.java".to_owned(),
            path: root_c.join("Gamma.java"),
            is_dir: false,
            truncated: false,
            children: Vec::new(),
        }],
    };

    let scope = SearchScope::Cluster {
        name: "Backend".to_owned(),
        roots: vec![root_a.clone(), root_b.clone()],
    };
    let (index, _) = build_palette_index_for_scope(&scope, &[], &[proj_a, proj_b, proj_c], false);
    let names: Vec<&str> = index.files.iter().map(|f| f.file_name.as_str()).collect();
    assert_eq!(names, vec!["Alpha.java", "Beta.java"]);
    assert_eq!(index.files[0].display_path, r"ProjA\Alpha.java");
    assert_eq!(index.files[1].display_path, r"ProjB\Beta.java");

    let no_cluster = SearchScope::NoCluster {
        message: "O projeto atual não pertence a nenhum cluster.",
    };
    let (empty_index, jobs) = build_palette_index_for_scope(&no_cluster, &[], &[], false);
    assert!(empty_index.files.is_empty());
    assert!(jobs.is_empty());
}

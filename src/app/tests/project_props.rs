use super::*;
use crate::app::java_project_widgets::ClasspathItem;
use crate::app::project_props_ui::ProjectJdkSelectionMode;
use crate::projects::{
    ClasspathEntryKind, JavaProjectConfig, JavaVersionSpec, ProjectKind, load_project_metadata,
    scaffold_project,
};
use crate::runtime::{JdkDiscoveryResult, configure_child_command};
use std::path::Path;
use std::process::Command;

fn find_shape_text_pos_in_shape(shape: &egui::Shape, target: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == target => Some(t.pos),
        egui::Shape::Vec(vec) => vec
            .iter()
            .find_map(|inner| find_shape_text_pos_in_shape(inner, target)),
        _ => None,
    }
}

fn find_shape_text_pos(shapes: &[egui::epaint::ClippedShape], target: &str) -> Option<egui::Pos2> {
    shapes
        .iter()
        .find_map(|clipped| find_shape_text_pos_in_shape(&clipped.shape, target))
}

fn build_greeter_jar(jar_path: &Path, real_jdk: &crate::runtime::JdkInfo) {
    let build_dir = temp_project_dir("props-build-jar");
    let pkg_dir = build_dir.join("com/ext");
    let classes_dir = build_dir.join("classes");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::create_dir_all(&classes_dir).unwrap();

    let greeter_java = pkg_dir.join("Greeter.java");
    fs::write(
        &greeter_java,
        "package com.ext;\npublic class Greeter {\n    public static String greet() { return \"PROPS_RUNTIME_OK\"; }\n}\n",
    )
    .unwrap();

    let mut javac_cmd = Command::new(&real_jdk.javac_bin);
    configure_child_command(&mut javac_cmd);
    let javac_out = javac_cmd
        .args(["-source", "1.8", "-target", "1.8", "-d"])
        .arg(&classes_dir)
        .arg(&greeter_java)
        .output()
        .expect("javac deve executar");
    assert!(
        javac_out.status.success(),
        "javac falhou: {}",
        String::from_utf8_lossy(&javac_out.stderr)
    );

    let jar_bin = real_jdk
        .home
        .join("bin")
        .join(if cfg!(windows) { "jar.exe" } else { "jar" });
    let mut jar_cmd = Command::new(&jar_bin);
    configure_child_command(&mut jar_cmd);
    let jar_out = jar_cmd
        .arg("cf")
        .arg(jar_path)
        .arg("-C")
        .arg(&classes_dir)
        .arg(".")
        .output()
        .expect("jar deve executar");
    assert!(
        jar_out.status.success(),
        "jar falhou: {}",
        String::from_utf8_lossy(&jar_out.stderr)
    );
}

#[test]
fn context_menu_offers_project_properties_and_loads_existing_metadata() {
    let store = temp_workspace_store("props-ctx-menu");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Props Ctx WS", false)
        .unwrap();

    let proj_root = temp_project_dir("props-ctx-proj");
    let mut cfg = JavaProjectConfig::advanced("demo-props", JavaVersionSpec::JAVA_17);
    cfg.description = Some("Descrição inicial do projeto".to_owned());
    scaffold_project(&proj_root, &cfg).unwrap();
    app.add_project_path(&proj_root);
    app.wait_for_tree_scan();

    let canonical_root = crate::projects::canonicalize_project_root(&proj_root);
    {
        let manifest = app.workspace.active.as_mut().unwrap();
        crate::workspace::set_project_jdk_home(
            manifest,
            &canonical_root,
            Some(PathBuf::from(r"C:\jdks\jdk-17")),
        )
        .unwrap();
    }

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let proj_sel = ExplorerSelection {
        key: disk_node_key(&canonical_root),
        name: "demo-props".to_owned(),
        kind: ExplorerNodeKind::Project,
        disk_path: Some(canonical_root.clone()),
        sample_file: None,
    };
    app.explorer.context_menu = Some(super::super::state::ExplorerContextMenu {
        pos: egui::pos2(20.0, 20.0),
        target: Some(proj_sel),
        open_submenu: None,
        submenu_anchor_y: 0.0,
        open_nested: None,
        nested_anchor_y: 0.0,
        just_opened: false,
    });
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };
    let mut props_pos = None;
    for _ in 0..2 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.explorer_context_menu_ui(&ctx);
        });
        out.textures_delta.clear();
        props_pos = find_shape_text_pos(&out.shapes, "Propriedades do projeto...");
    }
    let props_pos = props_pos.expect("opção 'Propriedades do projeto...' deve aparecer");
    let click_pos = props_pos + egui::vec2(10.0, 6.0);
    for pressed in [true, false] {
        let click_raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1280.0, 800.0),
            )),
            events: vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut click_out = ctx.run_ui(click_raw, |ui| {
            let ctx = ui.ctx().clone();
            app.explorer_context_menu_ui(&ctx);
        });
        click_out.textures_delta.clear();
    }

    assert!(app.ui.project_props.open);
    assert_eq!(app.ui.project_props.kind, ProjectKind::Java);
    assert_eq!(app.ui.project_props.java_version, JavaVersionSpec::JAVA_17);
    assert_eq!(
        app.ui.project_props.description,
        "Descrição inicial do projeto"
    );
    assert_eq!(
        app.ui.project_props.jdk_mode,
        ProjectJdkSelectionMode::Manual
    );
    assert_eq!(app.ui.project_props.manual_jdk_input, r"C:\jdks\jdk-17");

    // Nó de arquivo não deve exibir "Propriedades do projeto..."
    app.close_project_properties_dialog();
    let file_sel = ExplorerSelection {
        key: disk_node_key(&canonical_root.join("src/Main.java")),
        name: "Main.java".to_owned(),
        kind: ExplorerNodeKind::File,
        disk_path: Some(canonical_root.join("src/Main.java")),
        sample_file: None,
    };
    app.explorer.context_menu = Some(super::super::state::ExplorerContextMenu {
        pos: egui::pos2(20.0, 20.0),
        target: Some(file_sel),
        open_submenu: None,
        submenu_anchor_y: 0.0,
        open_nested: None,
        nested_anchor_y: 0.0,
        just_opened: false,
    });
    let mut file_out = ctx.run_ui(raw, |ui| {
        let ctx = ui.ctx().clone();
        app.explorer_context_menu_ui(&ctx);
    });
    file_out.textures_delta.clear();
    assert!(find_shape_text_pos(&file_out.shapes, "Propriedades do projeto...").is_none());
}

#[test]
fn saving_project_properties_persists_metadata_workspace_and_updates_next_run() {
    let store = temp_workspace_store("props-e2e");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Props E2E WS", false)
        .unwrap();
    let real_jdk = app.exec.runtime.jdk_status().unwrap();

    let dep_dir = temp_project_dir("props-e2e-deps");
    let greeter_jar = dep_dir.join("greeter.jar");
    build_greeter_jar(&greeter_jar, &real_jdk);

    let proj_root = temp_project_dir("props-e2e-proj");
    let cfg = JavaProjectConfig::simple("props-runner", JavaVersionSpec::JAVA_8);
    scaffold_project(&proj_root, &cfg).unwrap();
    let canonical_root = crate::projects::canonicalize_project_root(&proj_root);

    // Atualiza Main.java para depender de com.ext.Greeter (ainda não está no classpath)
    let main_path = canonical_root.join("src/Main.java");
    fs::write(
        &main_path,
        "import com.ext.Greeter;\npublic class Main {\n    public static void main(String[] args) {\n        System.out.println(Greeter.greet());\n    }\n}\n",
    )
    .unwrap();

    app.add_project_path(&canonical_root);
    app.wait_for_tree_scan();
    assert!(app.open_path(main_path));

    // Abre propriedades, altera descrição, seleciona JDK real, adiciona greeter.jar (CopyToLib) e salva
    app.open_project_properties_dialog(&canonical_root);
    app.ui
        .project_props
        .set_detected_jdks_for_test(JdkDiscoveryResult {
            jdks: vec![real_jdk.clone()],
            preferred_index: Some(0),
        });
    app.ui.project_props.description = "Atualizado pós-criação".to_owned();
    app.ui.project_props.java_version = JavaVersionSpec::JAVA_8;
    app.ui.project_props.jdk_mode = ProjectJdkSelectionMode::Manual;
    app.ui.project_props.manual_jdk_input = real_jdk.home.display().to_string();
    app.ui.project_props.sync_manual_jdk_validation();
    app.ui.project_props.classpath.push(ClasspathItem {
        kind: ClasspathEntryKind::CopyToLib,
        path: greeter_jar,
        is_dir: false,
        already_in_lib: false,
    });

    app.save_project_properties().unwrap();
    assert!(!app.ui.project_props.open);
    app.persist_active_workspace_and_flush();

    // Verifica project.dat e WorkspaceProjectRef.jdk_home
    let saved_meta = load_project_metadata(&canonical_root).unwrap().unwrap();
    assert_eq!(
        saved_meta.description.as_deref(),
        Some("Atualizado pós-criação")
    );
    assert_eq!(saved_meta.java_version, JavaVersionSpec::JAVA_8);
    assert_eq!(
        saved_meta.jdk_home.as_deref(),
        Some(real_jdk.home.as_path())
    );
    assert!(canonical_root.join("lib/greeter.jar").is_file());

    let ws_ref = app
        .workspace
        .active
        .as_ref()
        .unwrap()
        .projects
        .iter()
        .find(|p| same_file_path(&p.path, &canonical_root))
        .unwrap();
    assert_eq!(ws_ref.jdk_home.as_deref(), Some(real_jdk.home.as_path()));

    // Próximo Executar usa imediatamente o novo classpath e JDK
    app.trigger_run();
    let inst_id = app
        .exec
        .active_instance
        .expect("execução após editar propriedades deve iniciar");
    assert!(wait_app_until(&mut app, Duration::from_secs(20), |a| {
        a.exec
            .instances
            .iter()
            .any(|s| s.id == inst_id && matches!(s.state, RunState::Exited { code: 0 }))
    }));
    let output = app
        .exec
        .runtime
        .instance_output(inst_id)
        .unwrap()
        .combined_text();
    assert!(
        output.contains("PROPS_RUNTIME_OK"),
        "saída inesperada: {output}"
    );

    // Reabre propriedades, alterna para "Usar padrão do Workspace" e remove o JAR -> limpa ambos
    app.open_project_properties_dialog(&canonical_root);
    assert_eq!(app.ui.project_props.classpath.len(), 1);
    assert!(app.ui.project_props.classpath[0].already_in_lib);
    app.ui.project_props.jdk_mode = ProjectJdkSelectionMode::WorkspaceDefault;
    app.ui.project_props.classpath.clear();
    app.save_project_properties().unwrap();

    let cleared_meta = load_project_metadata(&canonical_root).unwrap().unwrap();
    assert_eq!(cleared_meta.jdk_home, None);
    assert!(cleared_meta.classpath.is_empty());
    assert!(!canonical_root.join("lib/greeter.jar").exists());

    let cleared_ref = app
        .workspace
        .active
        .as_ref()
        .unwrap()
        .projects
        .iter()
        .find(|p| same_file_path(&p.path, &canonical_root))
        .unwrap();
    assert_eq!(cleared_ref.jdk_home, None);
}

#[test]
fn project_properties_dialog_keeps_stable_size_across_25_frames() {
    let store = temp_workspace_store("props-stability");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Props Stability WS", false)
        .unwrap();

    let proj_root = temp_project_dir("props-stability-proj");
    let mut cfg = JavaProjectConfig::advanced("stability-app", JavaVersionSpec::JAVA_21);
    cfg.description = Some(
        "Descrição extensa para garantir estabilidade dimensional sem crescimento contínuo"
            .to_owned(),
    );
    scaffold_project(&proj_root, &cfg).unwrap();

    app.open_project_properties_dialog(&proj_root);
    app.ui.project_props.jdk_mode = ProjectJdkSelectionMode::Manual;
    app.ui.project_props.manual_jdk_input =
        r"C:\jdks\caminho\muito\longo\para\testar\truncamento\sem\crescimento\jdk-21".to_owned();
    app.ui.project_props.classpath.push(ClasspathItem {
        kind: ClasspathEntryKind::Reference,
        path: PathBuf::from(r"C:\libs\dependencia-com-nome-muito-longo-para-truncamento-1.0.0.jar"),
        is_dir: false,
        already_in_lib: false,
    });
    app.ui.project_props.error =
        Some("Mensagem extensa de erro para testar banner de erro sem alterar altura".to_owned());

    for (w, h) in [(1440.0_f32, 900.0_f32), (960.0_f32, 640.0_f32)] {
        let ctx = egui::Context::default();
        theme::setup(&ctx);
        let mut widths = Vec::new();
        let mut heights = Vec::new();
        for _ in 0..25 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(w, h),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let ctx = ui.ctx().clone();
                app.project_props_ui(&ctx);
            });
            out.textures_delta.clear();
            let rect = ctx
                .memory(|m| m.area_rect(egui::Id::unique("project-properties-modal")))
                .expect("project-properties-modal rect must exist");
            assert!(
                rect.width() <= w && rect.height() <= h,
                "diálogo excedeu tela {w}x{h}: {rect:?}"
            );
            widths.push(rect.width());
            heights.push(rect.height());
        }
        let settled_w = widths[2];
        let settled_h = heights[2];
        for idx in 3..widths.len() {
            assert!(
                (widths[idx] - settled_w).abs() <= 0.5,
                "largura cresceu/oscilou no frame {idx} ({w}x{h}): {widths:?}"
            );
            assert!(
                (heights[idx] - settled_h).abs() <= 0.5,
                "altura cresceu/oscilou no frame {idx} ({w}x{h}): {heights:?}"
            );
        }
    }
}

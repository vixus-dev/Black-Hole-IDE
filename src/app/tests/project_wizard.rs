use super::super::java_project_widgets::ordered_java_versions_for_combo;
use super::super::project_wizard::WizardStep;
use super::*;
use crate::projects::{
    ClasspathEntryKind, CreationToolsAvailability, JavaVersionSpec, ProjectCreationMode,
    ProjectKind, ToolAvailability, load_project_metadata,
};
use crate::runtime::{JdkDiscoveryResult, JdkInfo, configure_child_command};
use crate::workspace::CLUSTER_COLOR_PRESETS;
use std::process::Command;

#[test]
fn wizard_opens_from_context_menu_preselects_cluster_and_updates_live_preview() {
    let store = temp_workspace_store("proj-wiz-ctx");
    let mut app = new_headless_app_with_store(store);
    let ws = app
        .create_and_activate_workspace("Wizard Ctx WS", false)
        .unwrap();
    let preset = &CLUSTER_COLOR_PRESETS[0];
    let cluster = app
        .workspace
        .store
        .create_cluster(
            "Backend Services",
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
    assert_eq!(app.workspace.active.as_ref().unwrap().id, ws.id);
    app.ui.notification = None;

    // Simula clique real em Novo -> Java -> Projeto Java com clique direito no Cluster
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let cluster_sel = ExplorerSelection {
        key: format!("cluster://{}", cluster.id),
        name: cluster.name.clone(),
        kind: ExplorerNodeKind::Cluster,
        disk_path: None,
        sample_file: None,
    };
    app.explorer.context_menu = Some(super::super::state::ExplorerContextMenu {
        pos: egui::pos2(20.0, 20.0),
        target: Some(cluster_sel),
        open_submenu: Some(super::super::state::ContextSubmenu::New),
        submenu_anchor_y: 40.0,
        open_nested: Some(super::super::state::NewNestedSubmenu::Java),
        nested_anchor_y: 60.0,
        just_opened: false,
    });
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };
    let mut proj_java_pos = None;
    for _ in 0..2 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.explorer_context_menu_ui(&ctx);
        });
        out.textures_delta.clear();
        proj_java_pos = find_text_pos(&out.shapes, "Projeto Java");
    }
    let proj_java_pos =
        proj_java_pos.expect("opção 'Projeto Java' deve aparecer no menu Novo -> Java");
    let click_pos = proj_java_pos + egui::vec2(10.0, 6.0);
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

    assert!(app.ui.project_wizard.open);
    assert_eq!(
        app.ui.project_wizard.selected_cluster_id.as_deref(),
        Some(cluster.id.as_str())
    );
    assert_eq!(app.ui.project_wizard.mode, ProjectCreationMode::Simple);
    assert!(
        app.ui.notification.is_none(),
        "não deve exibir toast [Mock] ao abrir o Wizard"
    );

    // Atualiza nome e alterna para Avançado -> preview ao vivo reflete pacote e arquivos
    app.ui.project_wizard.project_name = "order-service".to_owned();
    app.ui.project_wizard.refresh_preview_if_needed();
    let simple_plan = app
        .ui
        .project_wizard
        .cached_plan
        .as_ref()
        .expect("plano simples válido");
    let simple_paths: Vec<String> = simple_plan
        .iter()
        .map(|f| f.relative_display_path())
        .collect();
    assert!(simple_paths.contains(&"src/Main.java".to_owned()));
    assert!(!simple_paths.contains(&".gitignore".to_owned()));

    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.base_package = "com.blackhole.orders".to_owned();
    app.ui.project_wizard.refresh_preview_if_needed();
    let adv_plan = app
        .ui
        .project_wizard
        .cached_plan
        .as_ref()
        .expect("plano avançado válido");
    let adv_paths: Vec<String> = adv_plan.iter().map(|f| f.relative_display_path()).collect();
    assert!(adv_paths.contains(&"src/com/blackhole/orders/Main.java".to_owned()));
    assert!(adv_paths.contains(&".gitignore".to_owned()));
    assert!(adv_paths.contains(&"README.md".to_owned()));
    assert!(adv_paths.contains(&".black-hole/project.dat".to_owned()));

    // Indisponibilidade de git limpa e desabilita run_git_init
    app.ui.project_wizard.run_git_init = true;
    app.ui
        .project_wizard
        .set_tools_availability_for_test(CreationToolsAvailability {
            git: ToolAvailability {
                available: false,
                executable: None,
                version: None,
                message: "git ausente".to_owned(),
            },
            maven: ToolAvailability::default(),
        });
    assert!(!app.ui.project_wizard.run_git_init);
}

#[test]
fn wizard_creates_simple_and_advanced_java_projects_mounts_workspace_and_opens_main() {
    let store = temp_workspace_store("proj-wiz-e2e");
    let base_dir = temp_project_dir("wiz-projects-root");
    let libs_dir = temp_project_dir("wiz-jars");
    let copy_jar = libs_dir.join("helper-copy.jar");
    let ref_jar = libs_dir.join("helper-ref.jar");
    let ws_jar = libs_dir.join("ws-shared.jar");
    write_minimal_jar(&copy_jar);
    write_minimal_jar(&ref_jar);
    write_minimal_jar(&ws_jar);

    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Workspace Java Wizard", false)
        .unwrap();
    let preset = &CLUSTER_COLOR_PRESETS[1];
    let cluster = app
        .workspace
        .store
        .create_cluster(
            "Core Java",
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

    // 1. Fluxo Java Simples + salvar pasta-base padrão
    app.open_java_project_wizard(None);
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult::default());
    app.ui.project_wizard.project_name = "app-simples".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();
    app.ui.project_wizard.save_as_default_projects_dir = true;
    app.ui.project_wizard.java_version = JavaVersionSpec::JAVA_17;
    app.ui.project_wizard.java_version_user_selected = true;

    let simple_root = app
        .create_project_from_wizard()
        .expect("criação Java Simples deve concluir");
    app.wait_for_tree_scan();
    assert!(!app.ui.project_wizard.open);
    assert!(simple_root.join("src/Main.java").is_file());
    assert!(simple_root.join(".black-hole/project.dat").is_file());
    assert_eq!(
        app.ui.preferences.default_projects_dir.as_deref(),
        Some(base_dir.as_path())
    );
    assert_eq!(app.explorer.projects.len(), 1);
    let active_doc = app
        .editor
        .active_index()
        .map(|idx| &app.editor.documents[idx])
        .expect("Main.java aberta");
    assert_eq!(active_doc.name, "Main.java");

    // 2. Fluxo Java Avançado com pacote, descrição, classpath misto e Cluster
    let real_jdk = app.exec.runtime.jdk_status().unwrap();
    app.open_java_project_wizard(Some(cluster.id.clone()));
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult {
            jdks: vec![real_jdk.clone()],
            preferred_index: Some(0),
        });
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.project_name = "app-avancado".to_owned();
    app.ui.project_wizard.java_version = JavaVersionSpec::JAVA_21;
    app.ui.project_wizard.java_version_user_selected = true;
    app.ui.project_wizard.manual_jdk_input = real_jdk.home.display().to_string();
    app.ui.project_wizard.sync_manual_jdk_validation();
    app.ui.project_wizard.description = "Projeto avançado com classpath".to_owned();
    app.ui.project_wizard.base_package = "org.acme.service".to_owned();
    app.ui.project_wizard.add_classpath_jar(copy_jar.clone());
    app.ui.project_wizard.add_classpath_jar(ref_jar.clone());
    app.ui
        .project_wizard
        .set_classpath_kind(1, ClasspathEntryKind::Reference);
    app.ui.project_wizard.toggle_workspace_lib(ws_jar.clone());

    let adv_root = app
        .create_project_from_wizard()
        .expect("criação Java Avançado deve concluir");
    app.wait_for_tree_scan();

    let adv_main = adv_root.join("src/org/acme/service/Main.java");
    assert!(adv_main.is_file());
    assert!(adv_root.join("lib/helper-copy.jar").is_file());
    assert!(adv_root.join(".gitignore").is_file());
    assert!(adv_root.join("README.md").is_file());
    let readme = fs::read_to_string(adv_root.join("README.md")).unwrap();
    assert!(readme.contains("Projeto avançado com classpath"));

    let meta = load_project_metadata(&adv_root)
        .unwrap()
        .expect("project.dat deve existir");
    assert_eq!(meta.java_version, JavaVersionSpec::JAVA_21);
    assert_eq!(meta.jdk_home.as_deref(), Some(real_jdk.home.as_path()));
    assert_eq!(
        meta.description.as_deref(),
        Some("Projeto avançado com classpath")
    );
    assert_eq!(meta.classpath.len(), 3);
    assert_eq!(meta.classpath[0].kind, ClasspathEntryKind::CopyToLib);
    assert_eq!(
        meta.classpath[0].path,
        PathBuf::from("lib").join("helper-copy.jar")
    );
    assert_eq!(meta.classpath[1].kind, ClasspathEntryKind::Reference);
    assert_eq!(meta.classpath[2].kind, ClasspathEntryKind::WorkspaceLib);

    let ws_ref = app
        .workspace
        .active
        .as_ref()
        .unwrap()
        .projects
        .iter()
        .find(|p| same_file_path(&p.path, &adv_root))
        .expect("projeto avançado montado no manifesto");
    assert_eq!(ws_ref.jdk_home.as_deref(), Some(real_jdk.home.as_path()));
    assert!(
        app.workspace
            .find_cluster(&cluster.id)
            .unwrap()
            .contains_project(&adv_root)
    );
    let opened_adv = app
        .editor
        .active_index()
        .map(|idx| &app.editor.documents[idx])
        .unwrap();
    assert!(
        opened_adv
            .path
            .as_ref()
            .is_some_and(|p| same_file_path(p, &adv_main))
    );
}

#[test]
fn wizard_created_java_project_with_specific_java_and_jar_compiles_and_runs() {
    let mut app = new_headless_app();
    let real_jdk = app.exec.runtime.jdk_status().unwrap();
    let build_dir = temp_project_dir("wiz-build-jar");
    let pkg_dir = build_dir.join("com/ext");
    let classes_dir = build_dir.join("classes");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::create_dir_all(&classes_dir).unwrap();

    let greeter_java = pkg_dir.join("Greeter.java");
    fs::write(
        &greeter_java,
        "package com.ext;\npublic class Greeter {\n    public static String greet() { return \"WIZARD_JAR_RUNTIME_OK\"; }\n}\n",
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
    let dep_jar = build_dir.join("greeter.jar");
    let mut jar_cmd = Command::new(&jar_bin);
    configure_child_command(&mut jar_cmd);
    let jar_out = jar_cmd
        .arg("cf")
        .arg(&dep_jar)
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

    let projects_base = temp_project_dir("wiz-run-base");
    app.open_java_project_wizard(None);
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult {
            jdks: vec![real_jdk.clone()],
            preferred_index: Some(0),
        });
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.project_name = "runner-app".to_owned();
    app.ui.project_wizard.base_dir_input = projects_base.display().to_string();
    app.ui.project_wizard.java_version = JavaVersionSpec::JAVA_8;
    app.ui.project_wizard.java_version_user_selected = true;
    app.ui.project_wizard.manual_jdk_input = real_jdk.home.display().to_string();
    app.ui.project_wizard.sync_manual_jdk_validation();
    app.ui.project_wizard.base_package = "app.run".to_owned();
    app.ui.project_wizard.add_classpath_jar(dep_jar);

    let proj_root = app.create_project_from_wizard().unwrap();
    app.wait_for_tree_scan();

    let main_id = app.editor.active;
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == main_id)
        .unwrap()
        .text = "package app.run;\nimport com.ext.Greeter;\npublic class Main {\n    public static void main(String[] args) {\n        System.out.println(Greeter.greet());\n    }\n}\n".to_owned();
    assert!(app.save_document(main_id, false));

    app.trigger_run();
    let inst_id = app
        .exec
        .active_instance
        .expect("execução do projeto criado pelo wizard deve iniciar");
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
        output.contains("WIZARD_JAR_RUNTIME_OK"),
        "saída inesperada: {output}"
    );
    assert!(proj_root.join("lib/greeter.jar").is_file());
}

#[test]
fn wizard_window_keeps_stable_width_and_height_across_25_frames() {
    let store = temp_workspace_store("proj-wiz-stability");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Stability WS", false)
        .unwrap();
    let preset = &CLUSTER_COLOR_PRESETS[0];
    let cluster = app
        .workspace
        .store
        .create_cluster(
            "Cluster com Nome Muito Longo para Testar Layout Fixo",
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
    app.workspace.refresh_clusters();

    app.open_java_project_wizard(Some(cluster.id));
    app.ui.project_wizard.project_name = "projeto-estabilidade-wizard".to_owned();
    app.ui.project_wizard.base_dir_input =
        r"C:\projetos\muito\extensos\para\verificar\truncamento\sem\expansao\de\janela".to_owned();
    app.ui.project_wizard.description =
        "Descrição extensa para garantir que TextEdit e ScrollArea mantenham dimensões constantes"
            .to_owned();
    app.ui.project_wizard.base_package = "com.empresa.plataforma.servico.pedidos".to_owned();
    app.ui.project_wizard.add_classpath_jar(PathBuf::from(
        r"C:\libs\dependencia-com-nome-muito-longo-para-truncamento-1.2.3.jar",
    ));
    app.ui.project_wizard.error =
        Some("Mensagem de validação extensa para testar estabilização com banner de erro".into());

    for mode in [ProjectCreationMode::Simple, ProjectCreationMode::Advanced] {
        app.ui.project_wizard.mode = mode;
        app.ui.project_wizard.preview_selected_path = if mode == ProjectCreationMode::Advanced {
            Some("README.md".to_owned())
        } else {
            None
        };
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
                    app.project_wizard_ui(&ctx);
                });
                out.textures_delta.clear();
                let rect = ctx
                    .memory(|m| m.area_rect(egui::Id::unique("project-wizard-modal")))
                    .expect("project-wizard-modal rect must exist");
                assert!(
                    rect.width() <= w && rect.height() <= h,
                    "wizard excedeu tela {w}x{h} em {mode:?}: {rect:?}"
                );
                widths.push(rect.width());
                heights.push(rect.height());
            }
            let settled_w = widths[2];
            let settled_h = heights[2];
            for idx in 3..widths.len() {
                assert!(
                    (widths[idx] - settled_w).abs() <= 0.5,
                    "largura cresceu/oscilou no frame {idx} ({mode:?} {w}x{h}): {widths:?}"
                );
                assert!(
                    (heights[idx] - settled_h).abs() <= 0.5,
                    "altura cresceu/oscilou no frame {idx} ({mode:?} {w}x{h}): {heights:?}"
                );
            }
        }
    }
}

fn locate_wizard_text(
    ctx: &egui::Context,
    app: &mut BlackHoleApp,
    screen: egui::Vec2,
    target: &str,
) -> egui::Pos2 {
    let mut pos = None;
    for _ in 0..2 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| app.project_wizard_ui(&ui.ctx().clone()));
        out.textures_delta.clear();
        pos = find_text_pos(&out.shapes, target);
    }
    pos.unwrap_or_else(|| panic!("texto '{target}' não encontrado"))
}

fn render_wizard_once(
    ctx: &egui::Context,
    app: &mut BlackHoleApp,
    screen: egui::Vec2,
) -> Vec<String> {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
        ..Default::default()
    };
    let mut warm = ctx.run_ui(raw.clone(), |ui| app.project_wizard_ui(&ui.ctx().clone()));
    warm.textures_delta.clear();
    let mut out = ctx.run_ui(raw, |ui| app.project_wizard_ui(&ui.ctx().clone()));
    out.textures_delta.clear();
    collect_all_texts(&out.shapes)
}

fn send_wizard_clicks(
    ctx: &egui::Context,
    app: &mut BlackHoleApp,
    screen: egui::Vec2,
    target: &str,
    offset: egui::Vec2,
    clicks: usize,
) {
    let click_pos = locate_wizard_text(ctx, app, screen, target) + offset;
    let mut time = ctx.input(|i| i.time) + 0.5;
    let mut run = |t: f64, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            time: Some(t),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| app.project_wizard_ui(&ui.ctx().clone()));
        out.textures_delta.clear();
    };
    run(time, vec![egui::Event::PointerMoved(click_pos)]);
    for _ in 0..clicks {
        for pressed in [true, false] {
            time += 0.04;
            run(
                time,
                vec![egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
    }
}

fn click_wizard_text(ctx: &egui::Context, app: &mut BlackHoleApp, screen: egui::Vec2, target: &str) {
    send_wizard_clicks(ctx, app, screen, target, egui::vec2(6.0, 4.0), 1);
}

fn double_click_wizard_text(
    ctx: &egui::Context,
    app: &mut BlackHoleApp,
    screen: egui::Vec2,
    target: &str,
) {
    send_wizard_clicks(ctx, app, screen, target, egui::vec2(16.0, 4.0), 2);
}

fn fake_jdk(major_version: u16, version: &str) -> JdkInfo {
    let home = PathBuf::from(format!(r"C:\jdks\jdk-{major_version}"));
    JdkInfo {
        java_bin: home.join(r"bin\java.exe"),
        javac_bin: home.join(r"bin\javac.exe"),
        home,
        version: version.to_owned(),
        major_version,
        vendor: Some("Amazon Corretto".to_owned()),
    }
}

#[test]
fn wizard_java_version_combo_lists_detected_first_then_26_to_8_descending() {
    let fake_jdks = vec![fake_jdk(21, "21.0.5"), fake_jdk(11, "11.0.24")];
    let ordered = ordered_java_versions_for_combo(&fake_jdks);
    assert_eq!(ordered[0], (JavaVersionSpec::JAVA_21, true));
    assert_eq!(ordered[1], (JavaVersionSpec::JAVA_11, true));
    let non_detected: Vec<u16> = ordered[2..].iter().map(|(s, det)| {
        assert!(!det);
        s.major
    }).collect();
    assert_eq!(non_detected.first().copied(), Some(26));
    assert_eq!(non_detected.last().copied(), Some(8));
    assert!(non_detected.windows(2).all(|w| w[0] > w[1]));

    let mut app = new_headless_app();
    app.open_java_project_wizard(None);
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult {
            jdks: fake_jdks,
            preferred_index: Some(0),
        });
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Vec2::new(1280.0, 800.0);
    click_wizard_text(&ctx, &mut app, screen, "Amazon Corretto · Java 21");
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| app.project_wizard_ui(&ui.ctx().clone()));
    out.textures_delta.clear();
    let texts = collect_all_texts(&out.shapes);
    let pos_21 = texts
        .iter()
        .rposition(|t| t == "Amazon Corretto · Java 21")
        .expect("Amazon Corretto Java 21 detectado no popup");
    let pos_11 = texts
        .iter()
        .position(|t| t == "Amazon Corretto · Java 11")
        .expect("Amazon Corretto Java 11 detectado no popup");
    let pos_26 = texts
        .iter()
        .position(|t| t == "Java 26")
        .expect("Java 26 após detectados");
    let pos_25 = texts
        .iter()
        .position(|t| t == "Java 25 (LTS)")
        .expect("Java 25 em ordem decrescente");
    assert!(
        pos_21 < pos_11 && pos_11 < pos_26 && pos_26 < pos_25,
        "ordem: {texts:?}"
    );
}

#[test]
fn wizard_extras_toggle_reveals_base_dir_workspace_option_cluster_and_manual_jdk() {
    let store = temp_workspace_store("proj-wiz-extras");
    let mut app = new_headless_app_with_store(store);
    let ws = app.create_and_activate_workspace("Extras WS", false).unwrap();
    let preset = &CLUSTER_COLOR_PRESETS[0];
    let cluster = app
        .workspace
        .store
        .create_cluster("Core", preset.bg_color, preset.accent_color, None, Vec::new())
        .unwrap();
    {
        let manifest = app.workspace.active.as_mut().unwrap();
        crate::workspace::attach_cluster(manifest, &cluster.id).unwrap();
    }
    app.workspace.refresh_clusters();
    app.open_java_project_wizard(Some(cluster.id));

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Vec2::new(1280.0, 800.0);
    assert!(!app.ui.project_wizard.extras_expanded);
    let collapsed = render_wizard_once(&ctx, &mut app, screen);
    assert!(collapsed.iter().any(|t| t == "Extras"));
    assert!(!collapsed.iter().any(|t| t.contains('▾') || t.contains('▴')));
    assert!(!collapsed.iter().any(|t| t == "Pasta-base"));
    assert!(!collapsed.iter().any(|t| t == "Pasta JDK manual (opcional)"));

    click_wizard_text(&ctx, &mut app, screen, "Extras");
    assert!(app.ui.project_wizard.extras_expanded);
    let expanded = render_wizard_once(&ctx, &mut app, screen);
    assert!(expanded.iter().any(|t| t == "Pasta-base"));
    assert!(expanded.iter().any(|t| t.contains("BlackHoleProjects")));
    assert!(expanded.iter().any(|t| t == "Definir como padrão para novos projetos"));
    assert!(expanded.iter().any(|t| t == "Criar na pasta do workspace (Extras WS)"));
    assert!(expanded.iter().any(|t| t == "Cluster:"));
    assert!(expanded.iter().any(|t| t == "Pasta JDK manual (opcional)"));

    let prev_base = app.ui.project_wizard.base_dir_input.clone();
    click_wizard_text(&ctx, &mut app, screen, "Criar na pasta do workspace (Extras WS)");
    assert!(app.ui.project_wizard.create_in_workspace_dir);
    assert!(app.ui.project_wizard.base_dir_input.ends_with(&ws.id));
    click_wizard_text(&ctx, &mut app, screen, "Criar na pasta do workspace (Extras WS)");
    assert!(!app.ui.project_wizard.create_in_workspace_dir);
    assert_eq!(app.ui.project_wizard.base_dir_input, prev_base);
}

#[test]
fn wizard_advanced_stepper_continue_finish_and_fullscreen_without_legacy_corner_text() {
    let store = temp_workspace_store("proj-wiz-flow");
    let base_dir = temp_project_dir("proj-wiz-flow-base");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Flow WS", false).unwrap();
    app.open_java_project_wizard(None);
    app.ui.project_wizard.project_name = "fluxo-multi-etapa".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Vec2::new(1280.0, 800.0);

    let simple_texts = render_wizard_once(&ctx, &mut app, screen);
    assert!(simple_texts.iter().any(|t| t == "Novo projeto"));
    assert!(!simple_texts.iter().any(|t| t == "×"));
    assert!(simple_texts.iter().any(|t| t == "Criar projeto"));
    assert!(!simple_texts.iter().any(|t| t == "1. Início"));
    let simple_joined = simple_texts.join(" ");
    assert!(!simple_joined.contains("Java 21 · Avançado"));
    assert!(!simple_joined.contains("Maven 21 · Simples"));
    assert!(!simple_joined.contains("Simples / Avançado"));

    // Alterna para Avançado e navega pelas abas 1 -> 2 -> 3 -> 2
    click_wizard_text(&ctx, &mut app, screen, "Avançado");
    assert_eq!(app.ui.project_wizard.mode, ProjectCreationMode::Advanced);
    assert_eq!(app.ui.project_wizard.step, WizardStep::Start);
    let step1_texts = render_wizard_once(&ctx, &mut app, screen);
    for expected in ["1. Início", "2. Organização", "3. Bibliotecas", "Continuar", "Finalizar"] {
        assert!(step1_texts.iter().any(|t| t == expected), "faltando '{expected}': {step1_texts:?}");
    }
    assert!(!step1_texts.join(" ").contains("Java 21 · Avançado"));

    click_wizard_text(&ctx, &mut app, screen, "Continuar");
    assert_eq!(app.ui.project_wizard.step, WizardStep::Organization);
    let step2_texts = render_wizard_once(&ctx, &mut app, screen);
    assert!(step2_texts.iter().any(|t| t == "Pacote base (opcional)"));
    assert!(step2_texts.iter().any(|t| t == "Voltar"));
    assert!(step2_texts.iter().any(|t| t == "Continuar"));
    assert!(step2_texts.iter().any(|t| t == "Finalizar"));

    click_wizard_text(&ctx, &mut app, screen, "Continuar");
    assert_eq!(app.ui.project_wizard.step, WizardStep::Modules);
    let step3_texts = render_wizard_once(&ctx, &mut app, screen);
    assert!(step3_texts.iter().any(|t| t == "Criar projeto"));
    assert!(step3_texts.iter().any(|t| t == "Voltar"));

    // Confere aba "3. Módulos" no modo Maven
    click_wizard_text(&ctx, &mut app, screen, "Maven");
    assert_eq!(app.ui.project_wizard.kind, ProjectKind::Maven);
    let maven_step3 = render_wizard_once(&ctx, &mut app, screen);
    assert!(maven_step3.iter().any(|t| t == "3. Módulos"));
    click_wizard_text(&ctx, &mut app, screen, "Java");

    // Tela cheia via duplo clique na barra superior e estabilidade por 25 frames
    double_click_wizard_text(&ctx, &mut app, screen, "Novo projeto");
    assert!(app.ui.project_wizard.maximized);
    for _ in 0..25 {
        let texts = render_wizard_once(&ctx, &mut app, screen);
        let joined = texts.join(" ");
        assert!(!joined.contains("Java 21 · Avançado"));
        assert!(!joined.contains("Simples / Avançado"));
        let max_rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("project-wizard-modal-max")))
            .expect("project-wizard-modal-max rect deve existir");
        assert!((max_rect.width() - screen.x).abs() <= 0.5);
        assert!((max_rect.height() - screen.y).abs() <= 0.5);
    }
    double_click_wizard_text(&ctx, &mut app, screen, "Novo projeto");
    assert!(!app.ui.project_wizard.maximized);

    // Finalizar na Etapa 2 cria o projeto imediatamente com padrões e fecha o modal
    click_wizard_text(&ctx, &mut app, screen, "Voltar");
    assert_eq!(app.ui.project_wizard.step, WizardStep::Organization);
    click_wizard_text(&ctx, &mut app, screen, "Finalizar");
    assert!(!app.ui.project_wizard.open);
    assert!(base_dir.join("fluxo-multi-etapa/src/Main.java").is_file());

    // Finalizar direto da Etapa 1 também cria o projeto com padrões e fecha o modal
    app.open_java_project_wizard(None);
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.project_name = "finalizar-etapa1".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();
    assert_eq!(app.ui.project_wizard.step, WizardStep::Start);
    click_wizard_text(&ctx, &mut app, screen, "Finalizar");
    assert!(!app.ui.project_wizard.open);
    assert!(base_dir.join("finalizar-etapa1/src/Main.java").is_file());
}

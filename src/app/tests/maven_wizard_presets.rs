use super::super::project_wizard::{PresetEditorMode, WizardPreviewTab, WizardStep};
use super::*;
use crate::projects::{
    BUILTIN_SPRING_BOOT_WEB_21_ID, CreationToolsAvailability, JavaVersionSpec, MavenScope,
    ProjectCreationMode, ProjectKind, ToolAvailability, load_project_metadata,
};
use crate::workspace::CLUSTER_COLOR_PRESETS;

#[test]
fn maven_wizard_opens_from_context_menu_warns_group_dots_and_previews_pom() {
    let store = temp_workspace_store("maven-wiz-ctx");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Maven Ctx WS", false)
        .unwrap();
    let preset = &CLUSTER_COLOR_PRESETS[0];
    let cluster = app
        .workspace
        .store
        .create_cluster(
            "Serviços Maven",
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
    app.ui.notification = None;

    // Simula clique real em Novo -> Java -> Projeto Maven sobre o Cluster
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
    let mut maven_pos = None;
    for _ in 0..2 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let ctx = ui.ctx().clone();
            app.explorer_context_menu_ui(&ctx);
        });
        out.textures_delta.clear();
        maven_pos = find_text_pos(&out.shapes, "Projeto Maven");
    }
    let maven_pos = maven_pos.expect("opção 'Projeto Maven' deve aparecer no menu Novo -> Java");
    let click_pos = maven_pos + egui::vec2(10.0, 6.0);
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
    assert_eq!(app.ui.project_wizard.kind, ProjectKind::Maven);
    assert_eq!(app.ui.project_wizard.mode, ProjectCreationMode::Simple);
    assert_eq!(
        app.ui.project_wizard.selected_cluster_id.as_deref(),
        Some(cluster.id.as_str())
    );
    assert!(
        app.ui.notification.is_none(),
        "não deve exibir toast [Mock] ao abrir o Wizard Maven"
    );

    // Atualiza nome -> artifactId sincroniza e Avançado (Etapa 2) exibe aviso explícito de '.' -> subpasta
    app.ui.project_wizard.project_name = "Pedidos API".to_owned();
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.step = WizardStep::Organization;
    app.ui.project_wizard.use_group = true;
    app.ui.project_wizard.group_id_input = "com.gemini.inc".to_owned();
    app.ui.project_wizard.preview_tab = WizardPreviewTab::PomXml;
    app.ui.project_wizard.refresh_preview_if_needed();

    assert_eq!(app.ui.project_wizard.artifact_id_input, "pedidos-api");
    let plan_paths: Vec<String> = app
        .ui
        .project_wizard
        .cached_plan
        .as_ref()
        .expect("plano Maven válido")
        .iter()
        .map(|f| f.relative_display_path())
        .collect();
    assert!(plan_paths.contains(&"src/main/java/com/gemini/inc/Main.java".to_owned()));
    assert!(plan_paths.contains(&"pom.xml".to_owned()));

    let pom_xml = app
        .ui
        .project_wizard
        .cached_pom_xml
        .as_ref()
        .expect("preview do pom.xml válido");
    assert!(pom_xml.contains("<groupId>com.gemini.inc</groupId>"));
    assert!(pom_xml.contains("<artifactId>pedidos-api</artifactId>"));
    assert!(pom_xml.contains("<version>0.0.1-SNAPSHOT</version>"));

    // Renderiza UI (rolando a coluna esquerda para percorrer Coordenadas/groupId) e verifica aviso e pom.xml
    let _ = raw;
    let texts = scroll_at_and_render(
        &ctx,
        egui::Vec2::new(1280.0, 800.0),
        egui::pos2(360.0, 400.0),
        8,
        |c| app.project_wizard_ui(c),
    );
    let joined = texts.join(" ");
    assert!(
        joined.contains("Cada '.' no groupId cria uma subpasta"),
        "aviso de subpastas no groupId deve ser exibido: {texts:?}"
    );
    assert!(
        joined.contains("<groupId>com.gemini.inc</groupId>"),
        "preview do pom.xml deve ser renderizado quando aba pom.xml está ativa: {texts:?}"
    );

    // Edição manual de artifactId não é sobrescrita quando nome muda depois
    app.ui.project_wizard.artifact_id_input = "custom-orders".to_owned();
    app.ui.project_wizard.artifact_id_user_edited = true;
    app.ui.project_wizard.project_name = "Outro Nome".to_owned();
    app.ui.project_wizard.refresh_preview_if_needed();
    assert_eq!(app.ui.project_wizard.artifact_id_input, "custom-orders");

    // Indisponibilidade de mvn limpa e desabilita generate_maven_wrapper
    app.ui.project_wizard.generate_maven_wrapper = true;
    app.ui
        .project_wizard
        .set_tools_availability_for_test(CreationToolsAvailability {
            git: ToolAvailability::default(),
            maven: ToolAvailability {
                available: false,
                executable: None,
                version: None,
                message: "mvn não encontrado".to_owned(),
            },
        });
    assert!(!app.ui.project_wizard.generate_maven_wrapper);
}

#[test]
fn maven_modules_catalog_compatibility_alert_and_disk_generation() {
    let store = temp_workspace_store("maven-wiz-modules");
    let base_dir = temp_project_dir("maven-wiz-root");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Maven Modules WS", false)
        .unwrap();

    app.open_maven_project_wizard(None);
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.step = WizardStep::Modules;
    app.ui.project_wizard.project_name = "loja-spring".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();
    app.ui.project_wizard.java_version = JavaVersionSpec::JAVA_8;
    app.ui.project_wizard.java_version_user_selected = true;
    app.ui.project_wizard.use_group = true;
    app.ui.project_wizard.group_id_input = "br.com.exemplo".to_owned();
    app.ui.project_wizard.description = "Sistema Maven completo".to_owned();
    app.ui.project_wizard.toggle_maven_module("spring-boot-web");
    app.ui.project_wizard.toggle_maven_module("lombok");
    app.ui.project_wizard.toggle_maven_module("dotenv-java");
    app.ui.project_wizard.manual_dep_input = "org.apache.commons:commons-lang3:3.17.0".to_owned();
    app.ui.project_wizard.manual_dep_scope = MavenScope::Compile;
    app.ui.project_wizard.manual_dep_description = "Utilitários Apache para strings".to_owned();
    app.ui.project_wizard.manual_dep_expanded = true;
    app.ui
        .project_wizard
        .add_manual_dependency_from_input()
        .expect("coordenada manual válida");

    // Incompatibilidade Java 8 vs Spring Boot Web aparece no estado e na UI
    let issues = app.ui.project_wizard.maven_compatibility_issues();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].min_java, JavaVersionSpec::JAVA_17);

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };
    let _ = raw;
    let texts = scroll_at_and_render(
        &ctx,
        egui::Vec2::new(1280.0, 800.0),
        egui::pos2(360.0, 400.0),
        10,
        |c| app.project_wizard_ui(c),
    );
    let joined = texts.join(" ");
    assert!(
        joined.contains("Spring Boot Web") && joined.contains("Java 17"),
        "alerta inline de incompatibilidade deve aparecer: {texts:?}"
    );
    assert!(
        joined.contains("Ajustar para Java 17"),
        "botão de correção em 1 clique deve aparecer: {texts:?}"
    );
    assert!(
        joined.contains("Descrição (opcional)"),
        "campo 'Descrição (opcional)' de dependência manual deve aparecer em Módulos: {texts:?}"
    );
    assert!(
        joined.contains("Utilitários Apache para strings"),
        "descrição da dependência manual deve aparecer na lista de Módulos: {texts:?}"
    );

    // Aplica correção em 1 clique -> Java 17 e 0 incompatibilidades
    app.ui.project_wizard.apply_recommended_java_for_modules();
    app.ui.project_wizard.refresh_preview_if_needed();
    assert_eq!(app.ui.project_wizard.java_version, JavaVersionSpec::JAVA_17);
    assert!(
        app.ui
            .project_wizard
            .maven_compatibility_issues()
            .is_empty()
    );

    let pom_preview = app.ui.project_wizard.cached_pom_xml.as_ref().unwrap();
    assert!(pom_preview.contains("spring-boot-starter-parent"));
    assert!(pom_preview.contains("spring-boot-starter-web"));
    assert!(pom_preview.contains("annotationProcessorPaths"));
    assert!(pom_preview.contains("dotenv-java"));
    assert!(pom_preview.contains("commons-lang3"));
    assert!(pom_preview.contains("<!-- Utilitários Apache para strings -->"));
    assert!(pom_preview.contains("<description>Sistema Maven completo</description>"));

    // Materializa no disco e verifica arquivos acompanhantes e metadados
    let proj_root = app
        .create_project_from_wizard()
        .expect("criação Maven Avançado deve concluir");
    app.wait_for_tree_scan();

    let pom_disk = fs::read_to_string(proj_root.join("pom.xml")).unwrap();
    assert!(pom_disk.contains("<groupId>br.com.exemplo</groupId>"));
    assert!(pom_disk.contains("spring-boot-starter-web"));
    assert!(pom_disk.contains("commons-lang3"));

    let main_disk =
        fs::read_to_string(proj_root.join("src/main/java/br/com/exemplo/Main.java")).unwrap();
    assert!(main_disk.contains("@SpringBootApplication"));
    assert!(
        proj_root
            .join("src/main/resources/application.properties")
            .is_file()
    );
    assert!(proj_root.join(".env.example").is_file());
    assert!(proj_root.join(".env").is_file());
    let gitignore = fs::read_to_string(proj_root.join(".gitignore")).unwrap();
    assert!(gitignore.contains(".env"));
    let readme = fs::read_to_string(proj_root.join("README.md")).unwrap();
    assert!(readme.contains("Sistema Maven completo"));

    let meta = load_project_metadata(&proj_root)
        .unwrap()
        .expect("project.dat deve existir");
    assert_eq!(meta.kind, ProjectKind::Maven);
    assert_eq!(meta.java_version, JavaVersionSpec::JAVA_17);

    // Modo Maven Simples sem Main.java abre pom.xml automaticamente
    app.open_maven_project_wizard(None);
    app.ui.project_wizard.mode = ProjectCreationMode::Simple;
    app.ui.project_wizard.project_name = "maven-sem-main".to_owned();
    app.ui.project_wizard.base_dir_input = base_dir.display().to_string();
    app.ui.project_wizard.create_main_class = false;
    let simple_root = app.create_project_from_wizard().unwrap();
    assert!(!simple_root.join("src/main/java/Main.java").exists());
    assert!(simple_root.join("pom.xml").is_file());
    let active_doc = app
        .editor
        .active_index()
        .map(|idx| &app.editor.documents[idx])
        .expect("pom.xml deve abrir quando Main.java não é criada");
    assert_eq!(active_doc.name, "pom.xml");
}

#[test]
fn wizard_presets_save_load_edit_duplicate_delete_and_bhpreset_round_trip() {
    let store = temp_workspace_store("maven-wiz-presets");
    let custom_base = temp_project_dir("preset-faculdade-base");
    let export_dir = temp_project_dir("preset-exports");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Presets WS", false)
        .unwrap();

    // 1. Configura preset "Faculdade" no Wizard e salva globalmente
    app.open_maven_project_wizard(None);
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.base_dir_input = custom_base.display().to_string();
    app.ui.project_wizard.java_version = JavaVersionSpec::JAVA_21;
    app.ui.project_wizard.java_version_user_selected = true;
    app.ui.project_wizard.description = "Projetos da Faculdade".to_owned();
    app.ui.project_wizard.use_group = true;
    app.ui.project_wizard.group_id_input = "faculdade.school".to_owned();
    app.ui.project_wizard.maven_version_input = "1.0-SNAPSHOT".to_owned();
    app.ui.project_wizard.toggle_maven_module("lombok");
    app.ui.project_wizard.toggle_maven_module("junit5");
    app.ui.project_wizard.toggle_maven_module("postgresql-jdbc");
    app.ui.project_wizard.manual_dep_input = "com.acme:academic-utils:1.2.3".to_owned();
    app.ui.project_wizard.manual_dep_scope = MavenScope::Runtime;
    app.ui
        .project_wizard
        .add_manual_dependency_from_input()
        .unwrap();
    app.ui.project_wizard.create_gitignore = true;
    app.ui.project_wizard.create_readme = true;

    let saved = app
        .save_wizard_as_new_preset("Faculdade")
        .expect("salvar preset Faculdade");
    assert_eq!(saved.id, "faculdade");
    assert_eq!(
        app.ui.project_wizard.selected_preset_id.as_deref(),
        Some("faculdade")
    );

    // 2. Reabre Wizard em Java Simples e carrega "Faculdade" -> restaura tudo
    app.open_java_project_wizard(None);
    assert_eq!(app.ui.project_wizard.kind, ProjectKind::Java);
    app.select_wizard_preset(Some("faculdade"))
        .expect("carregar preset Faculdade");
    assert_eq!(app.ui.project_wizard.kind, ProjectKind::Maven);
    assert_eq!(app.ui.project_wizard.mode, ProjectCreationMode::Advanced);
    assert_eq!(app.ui.project_wizard.java_version, JavaVersionSpec::JAVA_21);
    assert!(app.ui.project_wizard.use_group);
    assert_eq!(app.ui.project_wizard.group_id_input, "faculdade.school");
    assert_eq!(app.ui.project_wizard.maven_version_input, "1.0-SNAPSHOT");
    assert_eq!(
        app.ui.project_wizard.selected_modules,
        vec!["lombok", "junit5", "postgresql-jdbc"]
    );
    assert_eq!(app.ui.project_wizard.manual_dependencies.len(), 1);
    assert_eq!(
        app.ui.project_wizard.manual_dependencies[0].artifact_id,
        "academic-utils"
    );
    assert_eq!(
        app.ui.project_wizard.base_dir_input,
        custom_base.display().to_string()
    );

    // 3. Editar, duplicar, exportar e excluir preset
    app.ui.project_wizard.java_version = JavaVersionSpec::JAVA_17;
    let edited = app
        .update_selected_wizard_preset("Faculdade Atualizado")
        .expect("atualizar preset selecionado");
    assert_eq!(edited.name, "Faculdade Atualizado");
    assert_eq!(edited.java_version, JavaVersionSpec::JAVA_17);

    let duplicated = app
        .duplicate_selected_wizard_preset()
        .expect("duplicar preset");
    assert_ne!(duplicated.id, edited.id);
    assert!(!duplicated.is_builtin);

    let bhpreset_path = export_dir.join("faculdade.bhpreset");
    app.export_selected_wizard_preset_to(&bhpreset_path)
        .expect("exportar .bhpreset");
    assert!(bhpreset_path.is_file());

    assert!(
        app.delete_selected_wizard_preset()
            .expect("excluir cópia duplicada")
    );
    assert!(app.ui.project_wizard.selected_preset_id.is_none());

    // 4. Importar .bhpreset em outro WorkspaceStore restaura a configuração
    let store_b = temp_workspace_store("maven-wiz-presets-import");
    let mut app_b = new_headless_app_with_store(store_b);
    app_b.open_java_project_wizard(None);
    let imported = app_b
        .import_wizard_preset_from(&bhpreset_path)
        .expect("importar .bhpreset");
    assert_eq!(imported.group_id.as_deref(), Some("faculdade.school"));
    assert_eq!(app_b.ui.project_wizard.kind, ProjectKind::Maven);
    assert_eq!(app_b.ui.project_wizard.group_id_input, "faculdade.school");
    assert_eq!(
        app_b.ui.project_wizard.java_version,
        JavaVersionSpec::JAVA_17
    );

    // 5. Preset nativo é protegido contra exclusão, mas pode ser duplicado
    app_b
        .select_wizard_preset(Some(BUILTIN_SPRING_BOOT_WEB_21_ID))
        .expect("selecionar preset nativo");
    assert!(app_b.delete_selected_wizard_preset().is_err());
    let cloned_builtin = app_b
        .duplicate_selected_wizard_preset()
        .expect("duplicar preset nativo");
    assert!(!cloned_builtin.is_builtin);
    assert_eq!(cloned_builtin.selected_modules, vec!["spring-boot-web"]);
}

#[test]
fn settings_default_projects_dir_persists_prefills_wizard_and_25_frame_stability() {
    let store = temp_workspace_store("maven-wiz-settings-stability");
    let custom_projects_dir = temp_project_dir("default-projects-root");
    let mut app = new_headless_app_with_store(store.clone());
    app.create_and_activate_workspace("Settings Projects WS", false)
        .unwrap();

    // 1. Configurações exibe "Pasta padrão de projetos" com botão "Procurar..." e persiste
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        )),
        ..Default::default()
    };

    app.open_settings();
    app.ui.settings_tab = super::super::state::SettingsTab::General;
    let _ = raw;
    let settings_texts = scroll_at_and_render(
        &ctx,
        egui::Vec2::new(1280.0, 800.0),
        egui::pos2(700.0, 420.0),
        5,
        |c| app.settings_ui(c),
    );
    assert!(
        settings_texts
            .iter()
            .any(|t| t == "Pasta padrão de projetos"),
        "campo 'Pasta padrão de projetos' deve aparecer em Geral: {settings_texts:?}"
    );
    assert!(
        settings_texts.iter().any(|t| t == "Procurar..."),
        "botão 'Procurar...' deve aparecer em Geral: {settings_texts:?}"
    );

    {
        let draft = app.ui.settings_draft.as_mut().unwrap();
        draft.default_projects_dir_input = custom_projects_dir.display().to_string();
    }
    let draft = app.ui.settings_draft.clone().unwrap();
    app.apply_settings_draft(draft, true);
    assert_eq!(
        app.ui.preferences.default_projects_dir.as_deref(),
        Some(custom_projects_dir.as_path())
    );

    // Nova sessão restaura preferences.dat e pré-preenche o Wizard
    let mut reopened = new_headless_app_with_store(store);
    assert_eq!(
        reopened.ui.preferences.default_projects_dir.as_deref(),
        Some(custom_projects_dir.as_path())
    );
    reopened.open_maven_project_wizard(None);
    assert_eq!(
        reopened.ui.project_wizard.base_dir_input,
        custom_projects_dir.display().to_string()
    );

    // 2. Estabilidade dimensional por 25+ frames em Maven Simples e Avançado (com alertas, preset editor e pom.xml)
    reopened.ui.project_wizard.project_name = "estabilidade-maven".to_owned();
    reopened.ui.project_wizard.use_group = true;
    reopened.ui.project_wizard.group_id_input = "com.empresa.plataforma.servico".to_owned();
    reopened.ui.project_wizard.java_version = JavaVersionSpec::JAVA_8;
    reopened.ui.project_wizard.java_version_user_selected = true;
    reopened
        .ui
        .project_wizard
        .toggle_maven_module("spring-boot-web");
    reopened.ui.project_wizard.preset_editor_mode = PresetEditorMode::SaveNew;
    reopened.ui.project_wizard.preset_name_input = "Preset Estabilidade".to_owned();
    reopened.ui.project_wizard.error =
        Some("Banner de erro extenso para validar estabilidade de layout".to_owned());

    for (mode, tab) in [
        (ProjectCreationMode::Simple, WizardPreviewTab::Tree),
        (ProjectCreationMode::Advanced, WizardPreviewTab::PomXml),
    ] {
        reopened.ui.project_wizard.mode = mode;
        reopened.ui.project_wizard.preview_tab = tab;
        for (w, h) in [(1440.0_f32, 900.0_f32), (960.0_f32, 640.0_f32)] {
            let mut widths = Vec::new();
            let mut heights = Vec::new();
            for _ in 0..25 {
                let frame_raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::Vec2::new(w, h),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(frame_raw, |ui| {
                    let ctx = ui.ctx().clone();
                    reopened.project_wizard_ui(&ctx);
                });
                out.textures_delta.clear();
                let frame_texts = collect_all_texts(&out.shapes).join(" ");
                assert!(!frame_texts.contains("Java 21 · Avançado"));
                assert!(!frame_texts.contains("Maven 21 · Simples"));
                assert!(!frame_texts.contains("Simples / Avançado"));
                let rect = ctx
                    .memory(|m| m.area_rect(egui::Id::unique("project-wizard-modal")))
                    .expect("project-wizard-modal rect must exist");
                assert!(
                    rect.width() <= w && rect.height() <= h,
                    "wizard Maven excedeu {w}x{h} em {mode:?}: {rect:?}"
                );
                widths.push(rect.width());
                heights.push(rect.height());
            }
            let settled_w = widths[2];
            let settled_h = heights[2];
            for idx in 3..widths.len() {
                assert!(
                    (widths[idx] - settled_w).abs() <= 0.5,
                    "largura oscilou no frame {idx} ({mode:?} {w}x{h}): {widths:?}"
                );
                assert!(
                    (heights[idx] - settled_h).abs() <= 0.5,
                    "altura oscilou no frame {idx} ({mode:?} {w}x{h}): {heights:?}"
                );
            }
        }
    }
}

fn click_wizard_label(
    ctx: &egui::Context,
    app: &mut BlackHoleApp,
    screen: egui::Vec2,
    target: &str,
) {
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
    let click_pos =
        pos.unwrap_or_else(|| panic!("texto '{target}' não encontrado")) + egui::vec2(6.0, 4.0);
    for pressed in [true, false] {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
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
        let mut out = ctx.run_ui(raw, |ui| app.project_wizard_ui(&ui.ctx().clone()));
        out.textures_delta.clear();
    }
}

fn render_wizard_texts(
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

#[test]
fn presets_popover_hidden_by_default_opens_and_saves_named_preset() {
    let store = temp_workspace_store("maven-wiz-popover");
    let mut app = new_headless_app_with_store(store);
    app.create_and_activate_workspace("Popover WS", false)
        .unwrap();
    app.open_maven_project_wizard(None);
    app.ui.project_wizard.project_name = "api-popover".to_owned();

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Vec2::new(1280.0, 800.0);

    assert!(!app.ui.project_wizard.presets_popover_open);
    let closed_texts = render_wizard_texts(&ctx, &mut app, screen);
    assert!(closed_texts.iter().any(|t| t == "Presets"));
    assert!(
        !closed_texts
            .iter()
            .any(|t| t.contains('▾') || t.contains('▴'))
    );
    assert!(!closed_texts.iter().any(|t| t == "Presets salvos"));
    assert!(!closed_texts.iter().any(|t| t == "Salvar preset atual…"));

    click_wizard_label(&ctx, &mut app, screen, "Presets");
    assert!(app.ui.project_wizard.presets_popover_open);
    let open_texts = render_wizard_texts(&ctx, &mut app, screen);
    assert!(open_texts.iter().any(|t| t == "Presets salvos"));
    assert!(open_texts.iter().any(|t| t == "Salvar preset atual…"));

    click_wizard_label(&ctx, &mut app, screen, "Salvar preset atual…");
    assert_eq!(
        app.ui.project_wizard.preset_editor_mode,
        PresetEditorMode::SaveNew
    );
    app.ui.project_wizard.preset_name_input = "Preset Popover UI".to_owned();
    click_wizard_label(&ctx, &mut app, screen, "Salvar");

    assert_eq!(
        app.ui.project_wizard.selected_preset_id.as_deref(),
        Some("preset-popover-ui")
    );
    let persisted = app
        .preset_store()
        .load_preset("preset-popover-ui")
        .expect("preset salvo pelo popover deve persistir");
    assert_eq!(persisted.name, "Preset Popover UI");
}

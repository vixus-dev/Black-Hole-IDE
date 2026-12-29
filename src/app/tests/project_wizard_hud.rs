use super::super::project_wizard::{WizardPreviewTab, WizardStep};
use super::*;
use crate::projects::{DEFAULT_MAVEN_VERSION, JavaVersionSpec, ProjectCreationMode, ProjectKind};
use crate::runtime::{JdkDiscoveryResult, JdkInfo};

fn make_vendor_jdk(major: u16, version: &str, vendor: &str, folder: &str) -> JdkInfo {
    let home = PathBuf::from(format!(r"C:\Program Files\{vendor}\{folder}"));
    JdkInfo {
        java_bin: home.join(r"bin\java.exe"),
        javac_bin: home.join(r"bin\javac.exe"),
        home,
        version: version.to_owned(),
        major_version: major,
        vendor: Some(vendor.to_owned()),
    }
}

fn render_wizard_shapes(
    ctx: &egui::Context,
    app: &mut BlackHoleApp,
    screen: egui::Vec2,
) -> Vec<egui::epaint::ClippedShape> {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
        ..Default::default()
    };
    let mut warm = ctx.run_ui(raw.clone(), |ui| app.project_wizard_ui(&ui.ctx().clone()));
    warm.textures_delta.clear();
    let mut out = ctx.run_ui(raw, |ui| app.project_wizard_ui(&ui.ctx().clone()));
    out.textures_delta.clear();
    out.shapes
}

fn find_text_rect_in_shape(shape: &egui::Shape, target: &str) -> Option<egui::Rect> {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == target => {
            Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
        }
        egui::Shape::Vec(vec) => vec
            .iter()
            .find_map(|inner| find_text_rect_in_shape(inner, target)),
        _ => None,
    }
}

fn find_text_rect(shapes: &[egui::epaint::ClippedShape], target: &str) -> Option<egui::Rect> {
    shapes
        .iter()
        .find_map(|clipped| find_text_rect_in_shape(&clipped.shape, target))
}

fn collect_rect_shapes_in_shape(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
    match shape {
        egui::Shape::Rect(r) => out.push(r.rect),
        egui::Shape::Vec(vec) => {
            for inner in vec {
                collect_rect_shapes_in_shape(inner, out);
            }
        }
        _ => {}
    }
}

#[test]
fn wizard_hud_has_zero_missing_unicode_glyphs_and_removes_redundant_copy() {
    let mut app = new_headless_app();
    app.open_maven_project_wizard(None);
    let corretto = make_vendor_jdk(21, "21.0.13.1", "Amazon Corretto", "jdk21.0.13_1");
    let adoptium = make_vendor_jdk(21, "21.0.5", "Eclipse Adoptium", "jdk-21.0.5");
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult {
            jdks: vec![corretto.clone(), adoptium.clone()],
            preferred_index: Some(0),
        });

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Vec2::new(1440.0, 900.0);

    for (mode, step) in [
        (ProjectCreationMode::Simple, WizardStep::Start),
        (ProjectCreationMode::Advanced, WizardStep::Start),
        (ProjectCreationMode::Advanced, WizardStep::Organization),
        (ProjectCreationMode::Advanced, WizardStep::Modules),
    ] {
        app.ui.project_wizard.mode = mode;
        app.ui.project_wizard.step = step;
        let shapes = render_wizard_shapes(&ctx, &mut app, screen);
        let texts = collect_all_texts(&shapes);
        let joined = texts.join(" | ");

        // Zero glifos Unicode quebrados/substituídos por vetoriais (CA-IS-01)
        for forbidden in ['▾', '▴', '›', '✓', '×'] {
            assert!(
                !joined.contains(forbidden),
                "glifo Unicode '{forbidden}' não deve aparecer no Wizard ({mode:?}/{step:?}): {texts:?}"
            );
        }

        // Redundâncias removidas
        assert!(!joined.contains("Pasta final:"), "Pasta final deve ser removida: {texts:?}");
        assert!(!joined.contains("Detectado"), "Detectado deve ser removido: {texts:?}");
        assert!(!joined.contains("JDK 21 Auto"), "resumo Extras redundante deve ser removido: {texts:?}");
        assert!(!joined.contains("· 8 itens"), "contador de itens do preview deve ser removido");

        // Resumo inferior enxuto: Runtime como "Amazon Corretto 21" + Destino
        assert!(
            texts.iter().any(|t| t == "Amazon Corretto 21"),
            "Runtime deve exibir 'Amazon Corretto 21': {texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Destino"));
        assert!(!texts.iter().any(|t| t == "Coordenada"));
    }

    // Versão padrão Maven agora é 0.0.1-SNAPSHOT
    assert_eq!(DEFAULT_MAVEN_VERSION, "0.0.1-SNAPSHOT");
    assert_eq!(app.ui.project_wizard.maven_version_input, "0.0.1-SNAPSHOT");
}

#[test]
fn wizard_inline_stepper_keeps_body_alignment_stable_and_preview_tabs_never_overlap_card() {
    let mut app = new_headless_app();
    app.open_maven_project_wizard(None);
    app.ui.project_wizard.preview_tab = WizardPreviewTab::PomXml;

    let ctx = egui::Context::default();
    theme::setup(&ctx);

    for screen in [egui::Vec2::new(1440.0, 900.0), egui::Vec2::new(960.0, 640.0)] {
        app.ui.project_wizard.mode = ProjectCreationMode::Simple;
        let simple_shapes = render_wizard_shapes(&ctx, &mut app, screen);
        let simple_name_rect = find_text_rect(&simple_shapes, "Nome do projeto")
            .expect("label 'Nome do projeto' em Simples");
        let simple_preview_rect = find_text_rect(&simple_shapes, "Preview ao vivo")
            .expect("label 'Preview ao vivo' em Simples");

        // Topo das duas colunas alinhado na mesma baseline vertical (CA-IS-03)
        assert!(
            (simple_name_rect.center().y - simple_preview_rect.center().y).abs() <= 2.0,
            "colunas desalinhadas em {screen:?}: left={simple_name_rect:?}, right={simple_preview_rect:?}"
        );

        // Ativar Avançado coloca o stepper no subheader e NÃO empurra o corpo para baixo
        app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
        app.ui.project_wizard.step = WizardStep::Start;
        let adv_shapes = render_wizard_shapes(&ctx, &mut app, screen);
        let adv_name_rect = find_text_rect(&adv_shapes, "Nome do projeto")
            .expect("label 'Nome do projeto' em Avançado");
        let adv_preview_rect = find_text_rect(&adv_shapes, "Preview ao vivo")
            .expect("label 'Preview ao vivo' em Avançado");
        assert!(
            (adv_name_rect.top() - simple_name_rect.top()).abs() <= 1.0,
            "ativar Avançado não deve empurrar o formulário para baixo ({screen:?}): simples={} vs avançado={}",
            simple_name_rect.top(),
            adv_name_rect.top()
        );
        assert!(
            (adv_preview_rect.top() - simple_preview_rect.top()).abs() <= 1.0,
            "ativar Avançado não deve empurrar o preview para baixo ({screen:?})"
        );

        // Abas Árvore e pom.xml ficam acima do card de preview sem sobrepor a borda (CA-IS-02)
        let tree_tab = find_text_rect(&adv_shapes, "Árvore").expect("aba Árvore");
        let pom_tab = find_text_rect(&adv_shapes, "pom.xml").expect("aba pom.xml");
        let root_title = find_text_rect(&adv_shapes, "<nome-do-projeto>").expect("título no card");
        assert!(
            tree_tab.bottom() < root_title.top() && pom_tab.bottom() < root_title.top(),
            "abas do preview devem ficar estritamente acima do conteúdo do card ({screen:?}): tree={tree_tab:?}, pom={pom_tab:?}, card_title={root_title:?}"
        );

        // Verifica que o card de preview (retângulo largo que contém <nome-do-projeto>) começa abaixo das abas
        let mut rects = Vec::new();
        for clipped in &adv_shapes {
            collect_rect_shapes_in_shape(&clipped.shape, &mut rects);
        }
        let preview_card = rects
            .iter()
            .copied()
            .filter(|r| r.contains(root_title.center()) && r.height() > 120.0 && r.width() > 200.0)
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("card de preview deve existir");
        assert!(
            tree_tab.bottom() < preview_card.top() && pom_tab.bottom() < preview_card.top(),
            "abas Árvore/pom.xml não podem colidir com a borda superior do card ({screen:?}): tree_bottom={}, pom_bottom={}, card_top={}",
            tree_tab.bottom(),
            pom_tab.bottom(),
            preview_card.top()
        );
    }
}

#[test]
fn wizard_jdk_selector_lists_same_major_vendors_separately_and_modules_are_compact_expandable() {
    let mut app = new_headless_app();
    app.open_maven_project_wizard(None);
    let corretto = make_vendor_jdk(21, "21.0.13.1", "Amazon Corretto", "jdk21.0.13_1");
    let adoptium = make_vendor_jdk(21, "21.0.5", "Eclipse Adoptium", "jdk-21.0.5");
    app.ui
        .project_wizard
        .set_detected_jdks_for_test(JdkDiscoveryResult {
            jdks: vec![corretto.clone(), adoptium.clone()],
            preferred_index: Some(0),
        });

    // Seleção explícita de segundo JDK 21 preserva seu jdk_home específico
    assert_eq!(app.ui.project_wizard.effective_jdk_home(), Some(corretto.home.clone()));
    app.ui.project_wizard.selected_detected_jdk_home = Some(adoptium.home.clone());
    assert_eq!(app.ui.project_wizard.effective_jdk_home(), Some(adoptium.home.clone()));

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Vec2::new(1280.0, 800.0);
    let start_texts = collect_all_texts(&render_wizard_shapes(&ctx, &mut app, screen));
    assert!(
        start_texts.iter().any(|t| t == "Eclipse Adoptium · Java 21"),
        "seletor deve exibir fornecedor selecionado: {start_texts:?}"
    );
    assert!(
        start_texts.iter().any(|t| t == "Eclipse Adoptium 21"),
        "resumo Runtime deve exibir fornecedor selecionado: {start_texts:?}"
    );

    // Módulos Maven: recolhidos não mostram badges/coordenadas extras e Dotenv não tem '.env'
    app.ui.project_wizard.mode = ProjectCreationMode::Advanced;
    app.ui.project_wizard.step = WizardStep::Modules;
    app.ui.project_wizard.kind = ProjectKind::Maven;
    app.ui.project_wizard.java_version = JavaVersionSpec::JAVA_21;
    let collapsed_texts = collect_all_texts(&render_wizard_shapes(&ctx, &mut app, screen));
    let collapsed_joined = collapsed_texts.join(" | ");
    assert!(collapsed_texts.iter().any(|t| t == "@Lombok"));
    assert!(collapsed_texts.iter().any(|t| t == "Dotenv"));
    assert!(!collapsed_joined.contains(".env (dotenv-java)"));
    assert!(!collapsed_texts.iter().any(|t| t == "Produtividade"));
    assert!(!collapsed_texts.iter().any(|t| t == "Java 17+"));
    assert!(!collapsed_joined.contains("org.projectlombok:lombok"));

    // Ao expandir um módulo, os detalhes (descrição + coordenada) aparecem
    app.ui.project_wizard.expanded_modules.insert("lombok".to_owned());
    let expanded_texts = collect_all_texts(&render_wizard_shapes(&ctx, &mut app, screen));
    let expanded_joined = expanded_texts.join(" | ");
    assert!(expanded_joined.contains("org.projectlombok:lombok"));
    assert!(expanded_joined.contains("annotationProcessorPaths"));
}

#[test]
fn editor_open_tabs_stay_vertically_aligned_within_tab_bar_bounds() {
    let mut app = new_headless_app();
    app.sample("Main.java");
    app.sample("pom.xml");

    let ctx = egui::Context::default();
    theme::setup(&ctx);
    let screen = egui::Vec2::new(1280.0, 800.0);
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::EDITOR).inner_margin(0))
            .show(ui, |ui| {
                app.workspace_area_ui(ui);
            });
    });
    out.textures_delta.clear();

    let main_tab = find_text_rect(&out.shapes, "Main.java").expect("aba Main.java visível");
    let pom_tab = find_text_rect(&out.shapes, "pom.xml").expect("aba pom.xml visível");

    // Barra de abas começa em y=0 com altura 36px; rótulos devem ficar centralizados e contidos em [0, 36]
    assert!(
        main_tab.top() >= 2.0 && main_tab.bottom() <= 35.0,
        "aba Main.java fora da faixa vertical da barra de abas [0, 36]: {main_tab:?}"
    );
    assert!(
        (main_tab.center().y - 18.0).abs() <= 2.0,
        "aba Main.java desalinhada verticalmente do centro da barra (y=18): {main_tab:?}"
    );
    assert!(
        (main_tab.center().y - pom_tab.center().y).abs() <= 0.5,
        "abas devem compartilhar exatamente o mesmo alinhamento vertical: {main_tab:?} vs {pom_tab:?}"
    );
}

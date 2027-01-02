use super::*;

const ALL_ICONS: [Icon; 52] = [
    Icon::Files,
    Icon::Search,
    Icon::Console,
    Icon::Settings,
    Icon::Plus,
    Icon::Close,
    Icon::Save,
    Icon::Folder,
    Icon::Project,
    Icon::Workspace,
    Icon::Cluster,
    Icon::Package,
    Icon::File,
    Icon::Code,
    Icon::Play,
    Icon::Stop,
    Icon::StatusActive,
    Icon::StatusStopped,
    Icon::StatusError,
    Icon::Copy,
    Icon::Paste,
    Icon::Import,
    Icon::Refresh,
    Icon::Export,
    Icon::Archive,
    Icon::ChevronRight,
    Icon::ChevronDown,
    Icon::ChevronUp,
    Icon::JavaClass,
    Icon::JavaAbstractClass,
    Icon::JavaInterface,
    Icon::JavaRecord,
    Icon::JavaEnum,
    Icon::Trash,
    Icon::RemoveFromWorkspace,
    Icon::Check,
    Icon::FileJava,
    Icon::FileXml,
    Icon::FileJson,
    Icon::FileMarkdown,
    Icon::FileConfig,
    Icon::FileImage,
    Icon::SymbolMethod,
    Icon::SymbolField,
    Icon::SymbolVariable,
    Icon::SymbolParameter,
    Icon::SymbolKeyword,
    Icon::SymbolConstant,
    Icon::TemplatePrefix,
    Icon::TemplatePostfix,
    Icon::LayoutGrid,
    Icon::Grip,
];

fn run_test_ui(ctx: &egui::Context, body: impl FnMut(&mut Ui)) -> Vec<egui::epaint::ClippedShape> {
    let mut output = ctx.run_ui(egui::RawInput::default(), body);
    output.textures_delta.clear();
    output.shapes
}

#[test]
fn all_icons_fit_within_draw_rect_across_sizes() {
    let ctx = egui::Context::default();
    for size in [12.0_f32, 14.0, 16.0, 20.0, 32.0] {
        let mut rects = Vec::new();
        let shapes = run_test_ui(&ctx, |ui| {
            for icon in ALL_ICONS {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
                draw(ui.painter(), rect, icon, theme::TEXT);
                rects.push(rect);
            }
        });
        assert!(!shapes.is_empty(), "expected shapes for icon size {size}");
        for clipped in &shapes {
            match &clipped.shape {
                egui::Shape::Path(path) => {
                    for pt in &path.points {
                        assert!(
                            rects.iter().any(|r| r.contains(*pt)),
                            "path point {pt:?} outside icon rects at size {size}"
                        );
                    }
                }
                egui::Shape::Circle(circle) => {
                    assert!(circle.radius > 0.0 && circle.radius <= size * 0.45);
                }
                egui::Shape::Rect(rect_shape) => {
                    assert!(
                        rect_shape.rect.width() <= size * 0.8
                            && rect_shape.rect.height() <= size * 0.8
                    );
                }
                _ => {}
            }
        }
    }
}

#[test]
fn helpers_allocate_expected_sizes_and_return_responses() {
    let ctx = egui::Context::default();
    let shapes = run_test_ui(&ctx, |ui| {
        draw_inline(ui, Icon::Project, 14.0, theme::ACCENT);
        let close_resp = small_button(ui, Icon::Close, "Fechar", 16.0, theme::SECONDARY);
        assert_eq!(close_resp.rect.size(), Vec2::splat(16.0));
        let btn_resp = button(ui, Icon::Files, "Explorador", true);
        assert!(btn_resp.rect.width() >= 32.0 && btn_resp.rect.height() >= 32.0);
        let logo_resp = logo(ui, 32.0);
        assert_eq!(logo_resp.rect.size(), Vec2::splat(32.0));
    });
    assert!(!shapes.is_empty());
}

#[test]
fn logo_assets_are_valid_and_decode_to_square_rgba_icon() {
    let trimmed = LOGO_SVG.trim();
    assert!(
        trimmed.starts_with("<svg"),
        "LOGO_SVG deve começar com <svg"
    );
    assert!(
        trimmed.ends_with("</svg>"),
        "LOGO_SVG deve terminar com </svg>"
    );
    let icon = window_icon();
    assert_eq!(icon.width, 256);
    assert_eq!(icon.height, 256);
    assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
}

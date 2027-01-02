use super::console::presentation::{TerminalTabStatusKind, classify_terminal_tab};
use super::explorer::tree::{
    ExplorerNode, ExplorerNodeKind, build_disk_tree, build_sample_tree, default_expanded_nodes,
    disk_node_key, file_icon_for_name, is_java_explorer_selection,
};
use super::state::{ExplorerSelection, NewItemMockKind};
use super::*;
use crate::{
    documents::{read_project_tree, same_file_path},
    icons::Icon,
    theme::ERROR,
};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

mod clusters;
mod code_assist;
mod code_assist_lsp;
mod code_editor_engine;
mod code_editor_highlight;
mod code_editor_widget;
mod console;
mod diagnostics_hud;
mod editor;
mod explorer_layout;
mod explorer_ops;
mod explorer_reveal;
mod explorer_tree;
mod linked_edit;
mod markdown;
mod maven_wizard_presets;
mod media_checkerboard;
mod media_viewer;
mod project_props;
mod project_wizard;
mod project_wizard_hud;
mod runtime;
mod settings;
mod settings_assistant;
mod settings_templates;
mod split_screen;
mod workspace;
mod workspace_dialogs;

static NEXT_APP_TEST: AtomicU64 = AtomicU64::new(1);

fn new_headless_app() -> BlackHoleApp {
    let runtime = ExecutionCoordinator::new(Arc::new(|| {}));
    BlackHoleApp::new_with_runtime(runtime)
}

fn temp_project_dir(label: &str) -> PathBuf {
    let id = NEXT_APP_TEST.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::current_dir()
        .unwrap()
        .join("target/app-tests")
        .join(format!("{label}-{}-{id}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn wait_app_until<F>(app: &mut BlackHoleApp, timeout: Duration, mut cond: F) -> bool
where
    F: FnMut(&mut BlackHoleApp) -> bool,
{
    let start = Instant::now();
    while start.elapsed() < timeout {
        app.process_runtime_events();
        if cond(app) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    app.process_runtime_events();
    cond(app)
}

fn temp_workspace_store(label: &str) -> WorkspaceStore {
    let dir = temp_project_dir(label);
    WorkspaceStore::new(dir)
}

fn new_headless_app_with_store(store: WorkspaceStore) -> BlackHoleApp {
    let runtime = ExecutionCoordinator::new(Arc::new(|| {}));
    BlackHoleApp::new_with_runtime_and_store(runtime, store)
}

fn write_minimal_jar(path: &std::path::Path) {
    // Minimal valid empty ZIP/JAR End-Of-Central-Directory (22 bytes)
    let eocd: [u8; 22] = [
        0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    fs::write(path, eocd).unwrap();
}

fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut texts = Vec::new();
    for clipped in shapes {
        if let egui::Shape::Text(t) = &clipped.shape {
            texts.push(t.galley.text().to_owned());
        }
    }
    texts
}

fn collect_all_texts_in_shape(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
        egui::Shape::Vec(vec) => {
            for inner in vec {
                collect_all_texts_in_shape(inner, out);
            }
        }
        _ => {}
    }
}

pub(super) fn collect_all_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut out = Vec::new();
    for clipped in shapes {
        collect_all_texts_in_shape(&clipped.shape, &mut out);
    }
    out
}

fn find_text_pos_in_shape(shape: &egui::Shape, target: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == target => Some(t.pos),
        egui::Shape::Vec(vec) => vec
            .iter()
            .find_map(|inner| find_text_pos_in_shape(inner, target)),
        _ => None,
    }
}

pub(super) fn find_text_pos(
    shapes: &[egui::epaint::ClippedShape],
    target: &str,
) -> Option<egui::Pos2> {
    shapes
        .iter()
        .find_map(|clipped| find_text_pos_in_shape(&clipped.shape, target))
}

pub(super) fn scroll_at_and_render(
    ctx: &egui::Context,
    screen: egui::Vec2,
    hover_pos: egui::Pos2,
    steps: usize,
    mut draw: impl FnMut(&egui::Context),
) -> Vec<String> {
    let mut collected = Vec::new();
    let hover_raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
        events: vec![egui::Event::PointerMoved(hover_pos)],
        ..Default::default()
    };
    let mut warm = ctx.run_ui(hover_raw.clone(), |ui| draw(&ui.ctx().clone()));
    warm.textures_delta.clear();
    let mut first = ctx.run_ui(hover_raw, |ui| draw(&ui.ctx().clone()));
    first.textures_delta.clear();
    collected.extend(collect_all_texts(&first.shapes));

    for _ in 0..steps {
        let scroll_raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
            events: vec![
                egui::Event::PointerMoved(hover_pos),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -4.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut step_out = ctx.run_ui(scroll_raw, |ui| draw(&ui.ctx().clone()));
        step_out.textures_delta.clear();
        collected.extend(collect_all_texts(&step_out.shapes));
    }
    collected
}

fn run_workspace_until<F>(
    app: &mut BlackHoleApp,
    ctx: &egui::Context,
    raw: &egui::RawInput,
    timeout: std::time::Duration,
    mut predicate: F,
) -> Vec<String>
where
    F: FnMut(&BlackHoleApp, &[String]) -> bool,
{
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
        let texts = collect_shape_texts(&out.shapes);
        if predicate(app, &texts) {
            return texts;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for async UI condition; last texts: {texts:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn collect_frame_geometry_and_texture_meshes(
    shapes: &[egui::epaint::ClippedShape],
    target_tex_id: egui::TextureId,
) -> (usize, usize, usize, Vec<egui::epaint::Mesh>) {
    fn visit_shape(
        shape: &egui::Shape,
        target_tex_id: egui::TextureId,
        vertices: &mut usize,
        indices: &mut usize,
        matching_meshes: &mut Vec<egui::epaint::Mesh>,
    ) {
        match shape {
            egui::Shape::Vec(list) => {
                for s in list {
                    visit_shape(s, target_tex_id, vertices, indices, matching_meshes);
                }
            }
            egui::Shape::Mesh(mesh) => {
                *vertices += mesh.vertices.len();
                *indices += mesh.indices.len();
                if mesh.texture_id == target_tex_id {
                    matching_meshes.push((**mesh).clone());
                }
            }
            _ => {}
        }
    }

    let mut total_vertices = 0usize;
    let mut total_indices = 0usize;
    let mut matching_meshes = Vec::new();
    for clipped in shapes {
        visit_shape(
            &clipped.shape,
            target_tex_id,
            &mut total_vertices,
            &mut total_indices,
            &mut matching_meshes,
        );
    }
    (shapes.len(), total_vertices, total_indices, matching_meshes)
}

fn mesh_pos_and_uv_bounds(mesh: &egui::epaint::Mesh) -> (egui::Rect, egui::Rect) {
    let mut min_pos = egui::pos2(f32::INFINITY, f32::INFINITY);
    let mut max_pos = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut min_uv = egui::pos2(f32::INFINITY, f32::INFINITY);
    let mut max_uv = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for v in &mesh.vertices {
        min_pos.x = min_pos.x.min(v.pos.x);
        min_pos.y = min_pos.y.min(v.pos.y);
        max_pos.x = max_pos.x.max(v.pos.x);
        max_pos.y = max_pos.y.max(v.pos.y);
        min_uv.x = min_uv.x.min(v.uv.x);
        min_uv.y = min_uv.y.min(v.uv.y);
        max_uv.x = max_uv.x.max(v.uv.x);
        max_uv.y = max_uv.y.max(v.uv.y);
    }
    (
        egui::Rect::from_min_max(min_pos, max_pos),
        egui::Rect::from_min_max(min_uv, max_uv),
    )
}

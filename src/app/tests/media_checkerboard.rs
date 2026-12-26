use super::*;

#[test]
fn draw_checkerboard_clips_to_visible_rect_and_preserves_uv_phase() {
    let ctx = egui::Context::default();
    let tex_id = egui::TextureId::User(42);
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 1200.0));
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };

    // 1. Quando `rect` está totalmente fora de `clip_rect` (ou apenas tangencia), 0 shapes são emitidos.
    let clip = egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(800.0, 600.0));
    for outside_rect in [
        egui::Rect::from_min_size(egui::pos2(900.0, 100.0), egui::vec2(16384.0, 16384.0)),
        egui::Rect::from_min_size(egui::pos2(100.0, 700.0), egui::vec2(16384.0, 16384.0)),
        egui::Rect::from_min_size(egui::pos2(-17000.0, 100.0), egui::vec2(16384.0, 16384.0)),
        egui::Rect::from_min_size(egui::pos2(2000.0, 2000.0), egui::vec2(16384.0, 16384.0)),
    ] {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let painter = ui.painter().with_clip_rect(clip);
            super::super::media::draw_checkerboard(&painter, outside_rect, tex_id);
        });
        out.textures_delta.clear();
        assert_eq!(
            out.shapes.len(),
            0,
            "rect fora de clip_rect ({outside_rect:?}) não pode emitir shapes"
        );
    }

    // 2. Quando `rect` (16384x16384) é recortado por diferentes `clip_rect` simulando scroll,
    // emite exatamente 1 Shape::Mesh (4 vértices, 6 índices) com fase e escala UV exatas.
    let period = 16.0_f32;
    let rect_origin = egui::pos2(40.0, 24.0);
    let large_rect = egui::Rect::from_min_size(rect_origin, egui::vec2(16384.0, 16384.0));
    let scroll_offsets = [0.0_f32, 5.0, 8.0, 20.0, 123.5];

    for sx in scroll_offsets {
        for sy in scroll_offsets {
            let vis_clip = egui::Rect::from_min_size(
                egui::pos2(rect_origin.x + sx, rect_origin.y + sy),
                egui::vec2(720.0, 480.0),
            );
            let expected_vis = large_rect.intersect(vis_clip);
            assert!(expected_vis.is_positive());

            let mut out = ctx.run_ui(raw.clone(), |ui| {
                let painter = ui.painter().with_clip_rect(vis_clip);
                super::super::media::draw_checkerboard(&painter, large_rect, tex_id);
            });
            out.textures_delta.clear();

            assert_eq!(
                out.shapes.len(),
                1,
                "scroll ({sx}, {sy}) deve emitir exatamente 1 shape"
            );
            let egui::Shape::Mesh(mesh) = &out.shapes[0].shape else {
                panic!(
                    "expected Shape::Mesh for scroll ({sx}, {sy}), got {:?}",
                    out.shapes[0].shape
                );
            };
            assert_eq!(mesh.texture_id, tex_id);
            assert_eq!(mesh.vertices.len(), 4);
            assert_eq!(mesh.indices.len(), 6);

            let (pos_bounds, uv_bounds) = mesh_pos_and_uv_bounds(mesh);
            assert!((pos_bounds.left() - expected_vis.left()).abs() < 1e-4);
            assert!((pos_bounds.top() - expected_vis.top()).abs() < 1e-4);
            assert!((pos_bounds.right() - expected_vis.right()).abs() < 1e-4);
            assert!((pos_bounds.bottom() - expected_vis.bottom()).abs() < 1e-4);

            let expected_u0 = ((expected_vis.left() - large_rect.left()) / period).rem_euclid(1.0);
            let expected_v0 = ((expected_vis.top() - large_rect.top()) / period).rem_euclid(1.0);
            let expected_uw = expected_vis.width() / period;
            let expected_vh = expected_vis.height() / period;

            assert!(
                (uv_bounds.left() - expected_u0).abs() < 1e-5,
                "scroll ({sx}, {sy}): u0={} != {expected_u0}",
                uv_bounds.left()
            );
            assert!(
                (uv_bounds.top() - expected_v0).abs() < 1e-5,
                "scroll ({sx}, {sy}): v0={} != {expected_v0}",
                uv_bounds.top()
            );
            assert!(
                (uv_bounds.width() - expected_uw).abs() < 1e-4,
                "scroll ({sx}, {sy}): uw={} != {expected_uw}",
                uv_bounds.width()
            );
            assert!(
                (uv_bounds.height() - expected_vh).abs() < 1e-4,
                "scroll ({sx}, {sy}): vh={} != {expected_vh}",
                uv_bounds.height()
            );
        }
    }

    // 3. Recorte assimétrico (bordas esquerda/topo ou direita/base parcialmente fora do clip_rect)
    // também mantém alinhamento exato da fase UV em relação a `rect.left_top()`.
    let asym_rect = egui::Rect::from_min_size(egui::pos2(200.0, 150.0), egui::vec2(500.0, 400.0));
    for asym_clip in [
        egui::Rect::from_min_size(egui::pos2(120.0, 90.0), egui::vec2(260.0, 210.0)),
        egui::Rect::from_min_size(egui::pos2(450.0, 330.0), egui::vec2(400.0, 320.0)),
    ] {
        let expected_vis = asym_rect.intersect(asym_clip);
        assert!(expected_vis.is_positive());
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let painter = ui.painter().with_clip_rect(asym_clip);
            super::super::media::draw_checkerboard(&painter, asym_rect, tex_id);
        });
        out.textures_delta.clear();
        assert_eq!(out.shapes.len(), 1);
        let egui::Shape::Mesh(mesh) = &out.shapes[0].shape else {
            panic!("expected Shape::Mesh for asymmetric clip");
        };
        let (pos_bounds, uv_bounds) = mesh_pos_and_uv_bounds(mesh);
        assert!((pos_bounds.left() - expected_vis.left()).abs() < 1e-4);
        assert!((pos_bounds.top() - expected_vis.top()).abs() < 1e-4);
        assert!((pos_bounds.right() - expected_vis.right()).abs() < 1e-4);
        assert!((pos_bounds.bottom() - expected_vis.bottom()).abs() < 1e-4);
        let expected_u0 = ((expected_vis.left() - asym_rect.left()) / period).rem_euclid(1.0);
        let expected_v0 = ((expected_vis.top() - asym_rect.top()) / period).rem_euclid(1.0);
        assert!((uv_bounds.left() - expected_u0).abs() < 1e-5);
        assert!((uv_bounds.top() - expected_v0).abs() < 1e-5);
        assert!((uv_bounds.width() - expected_vis.width() / period).abs() < 1e-4);
        assert!((uv_bounds.height() - expected_vis.height() / period).abs() < 1e-4);
    }
}

#[test]
fn media_viewer_large_image_1600_zoom_checkerboard_is_o1_across_scroll_and_toggle() {
    let proj_root = temp_project_dir("media-checkerboard-1600");
    fs::create_dir_all(&proj_root).unwrap();

    let img_path = proj_root.join("large_1024.png");
    let width = 1024u32;
    let height = 1024u32;
    let rgba = [80u8, 180, 220, 128].repeat((width * height) as usize);
    image::save_buffer_with_format(
        &img_path,
        &rgba,
        width,
        height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(img_path));
    let doc_id = app.editor.active;

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };

    // Carrega a imagem e captura deltas de textura para validar `media:checkerboard`.
    let mut recorded_deltas: Vec<(egui::TextureId, egui::epaint::ImageDelta)> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        for (id, deltas) in out.textures_delta.set.drain() {
            for delta in deltas {
                recorded_deltas.push((id, delta));
            }
        }
        out.textures_delta.clear();
        if app.editor.media.pane_loaded_state(doc_id) == Some((1024, 1024, false))
            && app
                .editor
                .media
                .checkerboard_texture_id_for_test()
                .is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "tempo esgotado aguardando carregamento da imagem 1024x1024"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let checker_tex_id = app
        .editor
        .media
        .checkerboard_texture_id_for_test()
        .expect("checkerboard texture must be registered");
    let checker_deltas: Vec<_> = recorded_deltas
        .iter()
        .filter(|(id, _)| *id == checker_tex_id)
        .collect();
    assert_eq!(
        checker_deltas.len(),
        1,
        "media:checkerboard deve ser enviada em textures_delta.set exatamente uma vez"
    );
    let (_, checker_delta) = checker_deltas[0];
    assert_eq!(
        checker_delta.options,
        egui::TextureOptions::NEAREST_REPEAT,
        "checkerboard deve usar TextureOptions::NEAREST_REPEAT"
    );
    assert_eq!(checker_delta.image.size(), [2, 2]);
    let egui::ImageData::Color(color_img) = &checker_delta.image;
    assert_eq!(
        color_img.pixels,
        vec![
            crate::theme::RAISED,
            crate::theme::SURFACE,
            crate::theme::SURFACE,
            crate::theme::RAISED,
        ]
    );

    // Ativa zoom 1600% (16.0 -> 16384x16384 px em tela) com checkerboard ligado.
    app.editor.media.set_zoom_for_test(doc_id, Some(16.0));
    let mut zoom_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    assert!(!zoom_out.textures_delta.set.contains_key(&checker_tex_id));
    zoom_out.textures_delta.clear();
    let mut zoom_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    assert!(!zoom_out.textures_delta.set.contains_key(&checker_tex_id));
    zoom_out.textures_delta.clear();

    let (shapes_before, verts_before, indices_before, meshes_before) =
        collect_frame_geometry_and_texture_meshes(&zoom_out.shapes, checker_tex_id);
    assert!(
        shapes_before < 200,
        "contagem de shapes no frame inteiro deve ser O(1), obtido {shapes_before}"
    );
    assert!(
        verts_before < 2000,
        "contagem de vértices no frame inteiro deve ser O(1), obtido {verts_before}"
    );
    assert!(
        indices_before < 3000,
        "contagem de índices no frame inteiro deve ser O(1), obtido {indices_before}"
    );
    assert_eq!(
        meshes_before.len(),
        1,
        "deve haver exatamente 1 mesh para o checkerboard"
    );
    assert_eq!(meshes_before[0].vertices.len(), 4);
    assert_eq!(meshes_before[0].indices.len(), 6);
    let (_, uv_before) = mesh_pos_and_uv_bounds(&meshes_before[0]);

    // Simula scroll na ScrollArea via MouseWheel e confirma geometria O(1) e avanço de UV.
    let hover_raw = egui::RawInput {
        events: vec![egui::Event::PointerMoved(egui::pos2(512.0, 360.0))],
        ..raw.clone()
    };
    let mut hover_out = ctx.run_ui(hover_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    hover_out.textures_delta.clear();

    let scroll_raw = egui::RawInput {
        events: vec![
            egui::Event::PointerMoved(egui::pos2(512.0, 360.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-323.5, -217.5),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..raw.clone()
    };
    let mut scroll_out = ctx.run_ui(scroll_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    assert!(!scroll_out.textures_delta.set.contains_key(&checker_tex_id));
    scroll_out.textures_delta.clear();
    let mut scroll_settled = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    assert!(
        !scroll_settled
            .textures_delta
            .set
            .contains_key(&checker_tex_id)
    );
    scroll_settled.textures_delta.clear();

    let (shapes_after, verts_after, indices_after, meshes_after) =
        collect_frame_geometry_and_texture_meshes(&scroll_settled.shapes, checker_tex_id);
    assert!(
        shapes_after < 200,
        "shapes após scroll devem permanecer O(1), obtido {shapes_after}"
    );
    assert!(
        verts_after < 2000,
        "vértices após scroll devem permanecer O(1), obtido {verts_after}"
    );
    assert!(
        indices_after < 3000,
        "índices após scroll devem permanecer O(1), obtido {indices_after}"
    );
    assert_eq!(meshes_after.len(), 1);
    assert_eq!(meshes_after[0].vertices.len(), 4);
    assert_eq!(meshes_after[0].indices.len(), 6);
    let (_, uv_after) = mesh_pos_and_uv_bounds(&meshes_after[0]);
    assert_ne!(
        uv_after, uv_before,
        "UV do checkerboard deve refletir o deslocamento após scroll"
    );

    // Desligar o fundo checkerboard remove o mesh da textura do checkerboard.
    app.editor.media.toggle_checkerboard_for_test(doc_id);
    let mut off_out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    off_out.textures_delta.clear();
    let (shapes_off, verts_off, _, meshes_off) =
        collect_frame_geometry_and_texture_meshes(&off_out.shapes, checker_tex_id);
    assert!(
        meshes_off.is_empty(),
        "desligar o fundo deve remover o mesh do checkerboard"
    );
    assert!(shapes_off < 200);
    assert!(verts_off < 2000);
}

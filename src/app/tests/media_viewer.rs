use super::*;

#[test]
fn media_viewer_loads_large_image_async_and_handles_eviction_and_errors() {
    let proj_root = temp_project_dir("media-async-large");
    fs::create_dir_all(&proj_root).unwrap();

    // Multi-megabyte uncompressed BMP (2048x1536 RGB ~= 9.4 MiB) exercises non-blocking load.
    let large_path = proj_root.join("backdrop_2k.bmp");
    let width = 2048u32;
    let height = 1536u32;
    let rgb = vec![42u8; (width * height * 3) as usize];
    image::save_buffer_with_format(
        &large_path,
        &rgb,
        width,
        height,
        image::ColorType::Rgb8,
        image::ImageFormat::Bmp,
    )
    .unwrap();
    assert!(fs::metadata(&large_path).unwrap().len() > 8 * 1024 * 1024);

    let broken_path = proj_root.join("corrupted.png");
    fs::write(&broken_path, b"not-a-valid-png-payload").unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(large_path.clone()));
    let large_doc_id = app.editor.active;

    // Opening must not synchronously decode or read dimensions on the UI thread.
    assert_eq!(app.editor.media.pane_decode_count(), 0);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == large_doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 0,
                    height: 0,
                    ..
                }
            ))
    );

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };

    // First frame immediately displays loading state while background worker decodes.
    let mut first_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    first_out.textures_delta.clear();
    let first_texts = collect_shape_texts(&first_out.shapes);
    assert!(
        app.editor.media.pane_is_loading(large_doc_id)
            || app.editor.media.pane_loaded_state(large_doc_id).is_some()
    );
    if app.editor.media.pane_is_loading(large_doc_id) {
        assert!(
            first_texts
                .iter()
                .any(|t| t.contains("Carregando imagem...")),
            "expected non-blocking loading message on first frame, got: {first_texts:?}"
        );
    }

    // Subsequent frames pick up the decoded 2048x1536 image and sync Document dimensions.
    let loaded_texts = run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(10),
        |app, texts| {
            app.editor.media.pane_loaded_state(large_doc_id).is_some()
                && texts.iter().any(|t| t.contains("2048×1536 px"))
        },
    );
    assert!(loaded_texts.iter().any(|t| t.contains("2048×1536 px")));
    assert_eq!(
        app.editor.media.pane_loaded_state(large_doc_id),
        Some((2048, 1536, false))
    );
    assert_eq!(app.editor.media.pane_decode_count(), 1);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == large_doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 2048,
                    height: 1536,
                    ..
                }
            ))
    );

    // Corrupted image transitions to non-blocking error state.
    assert!(app.open_path(broken_path));
    let broken_doc_id = app.editor.active;
    let err_texts = run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_error(broken_doc_id).is_some()
                && texts
                    .iter()
                    .any(|t| t.contains("Não foi possível decodificar a imagem"))
        },
    );
    assert!(
        err_texts
            .iter()
            .any(|t| t.contains("Não foi possível decodificar a imagem"))
    );

    // Oversized image (> MAX_IMAGE_BYTES) fails fast without invoking image::open.
    let oversized_path = proj_root.join("oversized.png");
    fs::File::create(&oversized_path)
        .unwrap()
        .set_len(crate::documents::MAX_IMAGE_BYTES + 1)
        .unwrap();
    let decodes_before_oversized = app.editor.media.pane_decode_count();
    assert!(app.open_path(oversized_path));
    let oversized_doc_id = app.editor.active;
    let oversized_texts = run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_error(oversized_doc_id).is_some()
                && texts
                    .iter()
                    .any(|t| t.contains("excede o limite de prévia"))
        },
    );
    assert!(
        oversized_texts
            .iter()
            .any(|t| t.contains("excede o limite de prévia"))
    );
    assert_eq!(
        app.editor.media.pane_decode_count(),
        decodes_before_oversized
    );

    // Closing a tab immediately after queuing discards stale worker responses deterministically.
    app.editor.close_tab(large_doc_id);
    let decodes_before_evict = app.editor.media.pane_decode_count();
    assert!(app.open_path(large_path));
    let evicted_doc_id = app.editor.active;
    let mut queue_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    queue_out.textures_delta.clear();
    app.editor.close_tab(evicted_doc_id);
    let evict_deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.editor.media.pane_decode_count() <= decodes_before_evict {
        assert!(std::time::Instant::now() < evict_deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut drain_out = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    drain_out.textures_delta.clear();
    assert!(!app.editor.media.has_pane_entry(evicted_doc_id));
}

#[test]
fn media_viewer_small_image_decodes_once_and_filter_toggle_skips_disk() {
    let proj_root = temp_project_dir("media-small-filter");
    fs::create_dir_all(&proj_root).unwrap();

    let sprite_path = proj_root.join("sprite_64.png");
    let rgba = vec![120u8; 64 * 64 * 4];
    image::save_buffer_with_format(
        &sprite_path,
        &rgba,
        64,
        64,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(sprite_path.clone()));
    let doc_id = app.editor.active;

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };

    run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, _| app.editor.media.pane_loaded_state(doc_id).is_some(),
    );

    // Small <=256px image defaults to pixelated=true on first upload without a second decode.
    assert_eq!(
        app.editor.media.pane_loaded_state(doc_id),
        Some((64, 64, true))
    );
    assert_eq!(app.editor.media.pane_decode_count(), 1);

    // Remove the file from disk to prove filter toggles use only the in-memory ColorImage.
    fs::remove_file(&sprite_path).unwrap();

    for expected_pixelated in [false, true, false, true] {
        app.editor.media.toggle_pixelated_for_test(doc_id);
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
        assert_eq!(
            app.editor.media.pane_loaded_state(doc_id),
            Some((64, 64, expected_pixelated))
        );
        assert_eq!(app.editor.media.pane_decode_count(), 1);
    }
}

#[test]
fn media_viewer_idle_frames_do_not_stat_disk_and_reload_picks_up_changes() {
    let proj_root = temp_project_dir("media-reload");
    fs::create_dir_all(&proj_root).unwrap();

    let img_path = proj_root.join("tile.png");
    image::save_buffer_with_format(
        &img_path,
        &[200u8; 4 * 4 * 4],
        4,
        4,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(img_path.clone()));
    let doc_id = app.editor.active;

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };

    run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, _| app.editor.media.pane_loaded_state(doc_id) == Some((4, 4, true)),
    );
    assert_eq!(app.editor.media.pane_decode_count(), 1);

    // Replace the file on disk with a new 12x8 PNG.
    image::save_buffer_with_format(
        &img_path,
        &[90u8; 12 * 8 * 4],
        12,
        8,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    // Idle frames must not poll fs::metadata or re-decode automatically.
    for _ in 0..15 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(
        app.editor.media.pane_loaded_state(doc_id),
        Some((4, 4, true))
    );
    assert_eq!(app.editor.media.pane_decode_count(), 1);

    // Clicking Recarregar queues a fresh async decode and picks up 12x8.
    let canonical = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .and_then(|d| d.path.clone())
        .unwrap();
    app.editor
        .media
        .trigger_reload_for_test(&ctx, doc_id, &canonical);

    run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_loaded_state(doc_id) == Some((12, 8, true))
                && texts.iter().any(|t| t.contains("12×8 px"))
        },
    );
    assert_eq!(app.editor.media.pane_decode_count(), 2);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 12,
                    height: 8,
                    ..
                }
            ))
    );

    // Rapid consecutive reloads bump epoch and settle on the latest disk version (20x10).
    let alt_path = proj_root.join("tile_v2.png");
    image::save_buffer_with_format(
        &alt_path,
        &[30u8; 6 * 6 * 4],
        6,
        6,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();
    image::save_buffer_with_format(
        &img_path,
        &[60u8; 20 * 10 * 4],
        20,
        10,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();
    app.editor
        .media
        .trigger_reload_for_test(&ctx, doc_id, &alt_path);
    app.editor
        .media
        .trigger_reload_for_test(&ctx, doc_id, &canonical);
    run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_loaded_state(doc_id) == Some((20, 10, true))
                && texts.iter().any(|t| t.contains("20×10 px"))
        },
    );

    // Removing the file and clicking Recarregar clears stale dimensions and shows error state.
    fs::remove_file(&img_path).unwrap();
    app.editor
        .media
        .trigger_reload_for_test(&ctx, doc_id, &canonical);
    let err_texts = run_workspace_until(
        &mut app,
        &ctx,
        &raw,
        std::time::Duration::from_secs(5),
        |app, texts| {
            app.editor.media.pane_error(doc_id).is_some()
                && texts
                    .iter()
                    .any(|t| t.contains("Não foi possível decodificar a imagem"))
        },
    );
    assert!(
        !err_texts.iter().any(|t| t.contains("20×10 px")),
        "stale dimensions must not remain after reload failure: {err_texts:?}"
    );
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 0,
                    height: 0,
                    file_size: 0,
                    ..
                }
            ))
    );
}

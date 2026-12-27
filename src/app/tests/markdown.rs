use super::*;

#[test]
fn markdown_preview_media_viewer_and_clean_relative_paths_render_without_error() {
    let proj_root = temp_project_dir("RPG_DANTES_MK5");
    let effects_dir = proj_root.join("src/main/resources/effects");
    fs::create_dir_all(&effects_dir).unwrap();

    let png_path = effects_dir.join("armadura_quebrada.png");
    let rgba = [
        255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 128,
    ];
    image::save_buffer_with_format(
        &png_path,
        &rgba,
        2,
        2,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();

    let md_path = proj_root.join("README.md");
    fs::write(
        &md_path,
        "# RPG Dantes\n\nTexto com **negrito** e `código`.\n\n- [x] Pronto\n\n```java\nclass X {}\n```\n",
    )
    .unwrap();

    let cp1252_path = proj_root.join("notas.txt");
    fs::write(&cp1252_path, [b'o', b'p', 0xE7, 0xE3, b'o']).unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    app.add_project_path(&proj_root);
    app.wait_for_tree_scan();
    app.explorer.projects[0].name = "RPG_DANTES_MK5".to_owned();

    // Opening PNG succeeds with no UTF-8 error modal
    assert!(app.open_path(png_path.clone()));
    assert!(app.ui.error.is_none());
    let img_doc_id = app.editor.active;
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == img_doc_id)
            .is_some_and(|d| d.is_image())
    );

    let ctx = egui::Context::default();
    let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
        let mut texts = Vec::new();
        for clipped in shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.text().to_owned());
            }
        }
        texts
    };

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 680.0),
        )),
        ..Default::default()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let img_texts = loop {
        let mut out_img = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out_img.textures_delta.clear();
        let texts = collect_texts(&out_img.shapes);
        if texts.iter().any(|t| t.contains("2×2 px")) {
            break texts;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for async media decode; last texts: {texts:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert!(
        img_texts
            .iter()
            .any(|t| t.contains(r"RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png")),
        "expected clean project-relative path in media viewer, got: {img_texts:?}"
    );
    assert!(
        img_texts.iter().any(|t| t.contains("2×2 px")),
        "expected image dimensions in media viewer toolbar, got: {img_texts:?}"
    );
    assert!(
        !img_texts.iter().any(|t| t.contains(r"\\?\")),
        "verbatim prefix must not leak in UI: {img_texts:?}"
    );
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == img_doc_id)
            .is_some_and(|d| matches!(
                d.kind,
                crate::documents::DocumentKind::Image {
                    width: 2,
                    height: 2,
                    ..
                }
            )),
        "expected async decode to sync image dimensions back into Document"
    );

    // Opening Markdown defaults to Preview and renders cleanly in Preview, Split, and Source modes
    assert!(app.open_path(md_path));
    assert!(app.ui.error.is_none());
    let md_doc_id = app.editor.active;
    for mode in [
        super::super::markdown::MarkdownViewMode::Preview,
        super::super::markdown::MarkdownViewMode::Split,
        super::super::markdown::MarkdownViewMode::Source,
    ] {
        app.editor.markdown_modes.insert(md_doc_id, mode);
        let mut out_md = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out_md.textures_delta.clear();
        let md_texts = collect_texts(&out_md.shapes);
        assert!(
            md_texts.iter().any(|t| t.contains("Markdown")),
            "expected Markdown toolbar in mode {mode:?}"
        );
    }

    // Opening Windows-1252 text file succeeds with decoded text and zero error
    assert!(app.open_path(cp1252_path));
    assert!(app.ui.error.is_none());
    let txt_doc_id = app.editor.active;
    let txt_doc = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == txt_doc_id)
        .unwrap();
    assert_eq!(txt_doc.text, "opção");
    assert_eq!(txt_doc.encoding_label(), "Windows-1252");

    // Explorer hover paths must be clean relative paths without verbatim prefixes
    let sections = super::super::explorer::tree::build_explorer_sections(
        &app.explorer.projects,
        &[],
        None,
        &[],
        &[],
        false,
    );
    let mut stack = sections.standalone_projects;
    let mut found_png_hover = None;
    while let Some(node) = stack.pop() {
        if node.name == "armadura_quebrada.png" {
            found_png_hover = node.hover;
            break;
        }
        stack.extend(node.children);
    }
    assert_eq!(
        found_png_hover.as_deref(),
        Some(r"RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png")
    );
}

#[test]
fn markdown_inline_images_async_lru_handles_more_than_24_images_without_thrashing() {
    let proj_root = temp_project_dir("md-inline-lru");
    fs::create_dir_all(&proj_root).unwrap();

    let mut image_paths = Vec::new();
    let mut md_content = String::from("# Galeria com 30 imagens\n\n");
    let pixel = vec![180u8; 16 * 16 * 4];
    for idx in 0..30 {
        let filename = format!("img_{idx:02}.png");
        let path = proj_root.join(&filename);
        image::save_buffer_with_format(
            &path,
            &pixel,
            16,
            16,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
        image_paths.push(path);
        md_content.push_str(&format!("![img-{idx:02}]({filename})\n\n"));
    }

    let md_path = proj_root.join("GALLERY.md");
    fs::write(&md_path, &md_content).unwrap();

    let mut app = BlackHoleApp::new_with_runtime(ExecutionCoordinator::new(Arc::new(|| {})));
    assert!(app.open_path(md_path));
    let ctx = egui::Context::default();
    let tall_raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1024.0, 3200.0),
        )),
        ..Default::default()
    };

    // Wait for all 30 inline images to finish decoding asynchronously.
    run_workspace_until(
        &mut app,
        &ctx,
        &tall_raw,
        std::time::Duration::from_secs(10),
        |app, texts| {
            app.editor.media.inline_decode_count() >= 30
                && !texts.iter().any(|t| t.contains("Carregando imagem:"))
        },
    );
    assert_eq!(app.editor.media.inline_cache_len(), 30);
    assert_eq!(app.editor.media.inline_decode_count(), 30);

    // Rendering 10 additional frames must not clear cache or re-decode any image.
    for _ in 0..10 {
        let mut out = ctx.run_ui(tall_raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.media.inline_cache_len(), 30);
    assert_eq!(app.editor.media.inline_decode_count(), 30);

    // Direct LRU unit verification with capacity 24: evicts only the single least-recently-used key.
    let mut lru = super::super::media::MediaViewerState::with_inline_capacity(24);
    for path in &image_paths[..24] {
        let _ = lru.load_inline_image(&ctx, path);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let ready_count = image_paths[..24]
            .iter()
            .filter(|p| {
                matches!(
                    lru.peek_inline_image(&ctx, p, false),
                    Some(super::super::media::InlineImageStatus::Ready(_))
                )
            })
            .count();
        if ready_count == 24 {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(lru.inline_cache_len(), 24);

    // Offscreen peek (touch_lru = false) must NOT refresh recency of image 0 or 1.
    assert!(matches!(
        lru.peek_inline_image(&ctx, &image_paths[1], false),
        Some(super::super::media::InlineImageStatus::Ready(_))
    ));
    // Touch image 0 as visible (touch_lru = true) so image 1 remains the oldest LRU entry.
    assert!(matches!(
        lru.peek_inline_image(&ctx, &image_paths[0], true),
        Some(super::super::media::InlineImageStatus::Ready(_))
    ));

    // Requesting the 25th image must evict ONLY image 1 and keep the other 23 entries intact.
    let _ = lru.load_inline_image(&ctx, &image_paths[24]);
    assert_eq!(lru.inline_cache_len(), 24);
    assert!(!lru.inline_cache_contains(&image_paths[1]));
    assert!(lru.inline_cache_contains(&image_paths[0]));
    assert!(lru.inline_cache_contains(&image_paths[24]));
    for path in &image_paths[2..24] {
        assert!(lru.inline_cache_contains(path));
    }
}

#[test]
fn markdown_preview_caches_ast_and_code_highlights_and_invalidates_on_split_edit() {
    let dir = temp_project_dir("md-cache-issue-06");
    let md_path = dir.join("README.md");
    let initial_md = "\
# Guia Inicial

Texto explicativo inicial.

```rust
fn main() {
    println!(\"ola\");
}
```

> Exemplo em citacao:
> ```java
> class App {}
> ```
";
    fs::write(&md_path, initial_md).unwrap();

    let store = temp_workspace_store("md-cache-issue-06-store");
    let mut app = new_headless_app_with_store(store);
    let ctx = egui::Context::default();
    theme::setup(&ctx);

    assert!(app.open_path(md_path));
    let doc_id = app.editor.active;
    app.editor
        .markdown_modes
        .insert(doc_id, super::super::markdown::MarkdownViewMode::Preview);

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1200.0, 800.0));
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };

    let collect_texts_with_x = |shapes: &[egui::epaint::ClippedShape]| -> Vec<(f32, String)> {
        let mut out = Vec::new();
        for clipped in shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                out.push((t.pos.x, t.galley.text().to_owned()));
            }
        }
        out
    };

    // Frame 1 (Preview): parseia AST uma vez e destaca os 2 blocos de código (incluindo o de citação).
    let mut out1 = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out1.textures_delta.clear();
    let texts1 = collect_texts_with_x(&out1.shapes);
    assert!(texts1.iter().any(|(_, t)| t.contains("Guia Inicial")));
    assert_eq!(app.editor.markdown_cache.parse_count(), 1);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 2);
    assert_eq!(
        app.editor
            .markdown_cache
            .cached_code_highlight_count(doc_id),
        2
    );

    // 10 frames estáticos em Preview: nenhum re-parse nem re-highlight.
    for _ in 0..10 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.markdown_cache.parse_count(), 1);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 2);

    // Alterar font_size invalida apenas o cache de highlight, sem re-parsear a AST.
    app.ui.font_size = 18.0;
    for _ in 0..3 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.markdown_cache.parse_count(), 1);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 4);

    // Modo Source não executa parse_markdown mesmo quando o texto muda.
    app.editor
        .markdown_modes
        .insert(doc_id, super::super::markdown::MarkdownViewMode::Source);
    app.editor
        .documents
        .iter_mut()
        .find(|d| d.id == doc_id)
        .unwrap()
        .text
        .push_str("\nParagrafo adicionado em Source.\n");
    let mut out_src = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out_src.textures_delta.clear();
    assert_eq!(app.editor.markdown_cache.parse_count(), 1);

    // Modo Dividido: parseia o texto atualizado, mantém hit em frames estáticos e atualiza
    // imediatamente no mesmo frame quando o usuário edita o texto no editor à esquerda.
    app.editor
        .markdown_modes
        .insert(doc_id, super::super::markdown::MarkdownViewMode::Split);
    app.editor.jump_to(doc_id, 1, 3);
    let mut out_split_init = ctx.run_ui(raw.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out_split_init.textures_delta.clear();
    assert_eq!(app.editor.markdown_cache.parse_count(), 2);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 6);

    for _ in 0..5 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.markdown_cache.parse_count(), 2);
    assert_eq!(app.editor.markdown_cache.highlight_count(), 6);

    // Digita no editor (painel esquerdo) dentro do modo Dividido: preview à direita deve refletir
    // imediatamente no mesmo frame.
    let edit_raw = egui::RawInput {
        events: vec![egui::Event::Text("SPLIT_ATUALIZADO ".to_owned())],
        ..raw.clone()
    };
    let mut out_split_edit = ctx.run_ui(edit_raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
    });
    out_split_edit.textures_delta.clear();
    assert_eq!(app.editor.markdown_cache.parse_count(), 3);
    assert!(
        app.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text
            .contains("SPLIT_ATUALIZADO")
    );
    let right_texts: Vec<String> = collect_texts_with_x(&out_split_edit.shapes)
        .into_iter()
        .filter(|(x, _)| *x > screen.center().x)
        .map(|(_, t)| t)
        .collect();
    assert!(
        right_texts.iter().any(|t| t.contains("SPLIT_ATUALIZADO")),
        "preview no modo Dividido deve refletir a edição imediatamente no mesmo frame: {right_texts:?}"
    );

    // Frames estáticos seguintes mantêm hit sem re-parsear novamente.
    for _ in 0..3 {
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.workspace_area_ui(ui));
        });
        out.textures_delta.clear();
    }
    assert_eq!(app.editor.markdown_cache.parse_count(), 3);

    // Fechar a aba remove as entradas do cache.
    app.editor.close_tab(doc_id);
    assert!(!app.editor.markdown_cache.has_doc(doc_id));
    assert!(!app.editor.metrics_cache.has_doc(doc_id));
    assert!(!app.editor.highlight_cache.has_doc(doc_id));
}

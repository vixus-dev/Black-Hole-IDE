use super::code_editor::{
    buffer::LineIndex, highlight::CodeEditorHighlightCache, highlight_worker::CHECKPOINT_INTERVAL,
};
use super::*;
use crate::documents::Document;
use crate::theme::MUTED;
use eframe::egui;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn make_java_doc(id: u64, name: &str, lines: usize) -> Document {
    let mut text = String::with_capacity(lines * 42);
    text.push_str("package demo;\npublic class Sample {\n");
    for i in 2..lines.saturating_sub(1) {
        if i % 10 == 0 {
            text.push_str(&format!("    // comentario linha {i}\n"));
        } else {
            text.push_str(&format!("    int valor_{i} = {i}; // inline\n"));
        }
    }
    text.push_str("}\n");
    Document::sample(id, name, text)
}

fn wait_worker_until(cache: &mut CodeEditorHighlightCache, doc_id: u64, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        cache.poll();
        if cache.is_worker_finished(doc_id) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    cache.poll();
    cache.is_worker_finished(doc_id)
}

fn run_ui_frame(ctx: &egui::Context, f: impl FnMut(&mut egui::Ui)) {
    let mut out = ctx.run_ui(egui::RawInput::default(), f);
    out.textures_delta.clear();
}

#[test]
fn tab_switch_reuses_persistent_cache_with_zero_rehighlight_and_zero_galley_builds() {
    let doc_a = make_java_doc(101, "Alpha.java", 2_000);
    let doc_b = make_java_doc(102, "Beta.java", 2_000);
    let idx_a = LineIndex::build(&doc_a.text, doc_a.revision);
    let idx_b = LineIndex::build(&doc_b.text, doc_b.revision);

    let mut cache = CodeEditorHighlightCache::default();
    let ctx = egui::Context::default();

    // Frame 1..=2 na aba A (linhas 0..40) e aguarda conclusão do worker.
    run_ui_frame(&ctx, |ui| {
        for line in 0..40 {
            let galley = cache.line_galley(ui, &doc_a, &idx_a, line, 14.0);
            assert_eq!(galley.text(), idx_a.line_str(&doc_a.text, line));
        }
    });
    assert!(wait_worker_until(
        &mut cache,
        doc_a.id,
        Duration::from_secs(20)
    ));

    // Alterna para aba B (linhas 0..40) e aguarda conclusão do worker.
    run_ui_frame(&ctx, |ui| {
        for line in 0..40 {
            let _ = cache.line_galley(ui, &doc_b, &idx_b, line, 14.0);
        }
    });
    assert!(wait_worker_until(
        &mut cache,
        doc_b.id,
        Duration::from_secs(20)
    ));

    let stats_before_switch_back = cache.stats();

    // Volta para aba A em múltiplos frames: 0 re-tokenizações e 0 recriações de Galley.
    for _ in 0..3 {
        run_ui_frame(&ctx, |ui| {
            for line in 0..40 {
                let galley = cache.line_galley(ui, &doc_a, &idx_a, line, 14.0);
                assert_eq!(galley.text(), idx_a.line_str(&doc_a.text, line));
            }
        });
    }

    let stats_after_switch_back = cache.stats();
    assert_eq!(
        stats_after_switch_back.syntect_line_highlights,
        stats_before_switch_back.syntect_line_highlights,
        "alternar de volta para aba já cacheada não deve re-tokenizar com syntect"
    );
    assert_eq!(
        stats_after_switch_back.galley_builds, stats_before_switch_back.galley_builds,
        "alternar de volta para aba já cacheada não deve recriar Galleys"
    );
    assert!(
        stats_after_switch_back.cache_hits >= stats_before_switch_back.cache_hits + 120,
        "esperava >= 120 cache hits em 3 frames x 40 linhas"
    );
}

#[test]
fn large_file_jump_renders_immediately_then_converges_multiline_blocks() {
    let total_lines = 3_200usize;
    let mut text = String::with_capacity(total_lines * 40);
    for i in 0..total_lines {
        match i {
            0 => text.push_str("package big;\n"),
            1 => text.push_str("public class Huge {\n"),
            10 => text.push_str("/* inicio do bloco de comentario longo\n"),
            11..=1599 => text.push_str(&format!("   linha comentada {i} dentro do bloco\n")),
            1600 => text.push_str("fim do bloco */\n"),
            1610 => text.push_str("    String sql = \"\"\"\n"),
            1611..=1749 => text.push_str(&format!("        SELECT col_{i} FROM tabela\n")),
            1750 => text.push_str("    \"\"\";\n"),
            _ if i + 1 == total_lines => text.push_str("}\n"),
            _ => text.push_str(&format!("    int item_{i} = {i};\n")),
        }
    }
    let doc = Document::sample(201, "Huge.java", text);
    let idx = LineIndex::build(&doc.text, doc.revision);
    assert!(idx.line_count() >= 3_000);

    let notify_count = Arc::new(AtomicUsize::new(0));
    let notify_flag = Arc::clone(&notify_count);
    let mut cache = CodeEditorHighlightCache::new(Arc::new(move || {
        notify_flag.fetch_add(1, Ordering::Relaxed);
    }));

    let ctx = egui::Context::default();

    // Salto imediato no frame 1 para a linha 1.500 sem bloquear a UI.
    let frame1_start = Instant::now();
    run_ui_frame(&ctx, |ui| {
        for line in 1500..1510 {
            let galley = cache.line_galley(ui, &doc, &idx, line, 14.0);
            assert_eq!(galley.text(), idx.line_str(&doc.text, line));
        }
    });
    assert!(
        frame1_start.elapsed() < Duration::from_millis(500),
        "frame 1 no viewport distante não deve bloquear aguardando arquivo inteiro"
    );
    assert!(cache.has_cached_galley(doc.id, 1500));

    // Aguarda worker concluir checkpoints em background e notificar UI.
    assert!(wait_worker_until(
        &mut cache,
        doc.id,
        Duration::from_secs(20)
    ));
    assert!(notify_count.load(Ordering::Relaxed) >= 1);

    let checkpoints = cache.checkpoint_lines(doc.id);
    assert!(checkpoints.contains(&0));
    assert!(checkpoints.contains(&1472));
    assert!(checkpoints.contains(&1664));
    assert!(checkpoints.contains(&3136));

    // Após convergência, linha 1.500 deve usar checkpoint exato e cor MUTED de comentário /* ... */.
    run_ui_frame(&ctx, |ui| {
        let galley_comment = cache.line_galley(ui, &doc, &idx, 1500, 14.0);
        assert_eq!(cache.is_line_exact(doc.id, 1500), Some(true));
        assert!(
            galley_comment
                .job
                .sections
                .iter()
                .all(|sec| sec.format.color == MUTED),
            "linha dentro de /* ... */ após checkpoint deve herdar cor MUTED: {:?}",
            galley_comment
                .job
                .sections
                .iter()
                .map(|s| s.format.color)
                .collect::<Vec<_>>()
        );

        // Linha dentro de text block """...""" após 1664 convergiu com checkpoint exato.
        let galley_text_block = cache.line_galley(ui, &doc, &idx, 1680, 14.0);
        assert_eq!(cache.is_line_exact(doc.id, 1680), Some(true));
        assert!(!galley_text_block.job.sections.is_empty());

        // Linha normal após o fechamento de """ também converge com cor de código (não comentário).
        let galley_code = cache.line_galley(ui, &doc, &idx, 1800, 14.0);
        assert_eq!(cache.is_line_exact(doc.id, 1800), Some(true));
        assert!(
            galley_code
                .job
                .sections
                .iter()
                .any(|sec| sec.format.color != MUTED),
            "linha após fechamento dos blocos deve recuperar cores de código Java"
        );
    });
}

#[test]
fn surgical_edit_invalidation_preserves_prefix_and_rehighlights_tail() {
    let mut doc = make_java_doc(301, "Surgical.java", 2_000);
    let mut idx = LineIndex::build(&doc.text, doc.revision);
    let mut cache = CodeEditorHighlightCache::default();
    let ctx = egui::Context::default();

    run_ui_frame(&ctx, |ui| {
        let _ = cache.line_galley(ui, &doc, &idx, 10, 14.0);
        let _ = cache.line_galley(ui, &doc, &idx, 1190, 14.0);
        let _ = cache.line_galley(ui, &doc, &idx, 1210, 14.0);
    });
    assert!(wait_worker_until(
        &mut cache,
        doc.id,
        Duration::from_secs(20)
    ));
    run_ui_frame(&ctx, |ui| {
        let _ = cache.line_galley(ui, &doc, &idx, 10, 14.0);
        let _ = cache.line_galley(ui, &doc, &idx, 1190, 14.0);
        let _ = cache.line_galley(ui, &doc, &idx, 1210, 14.0);
    });

    // Edita na linha 1.200 abrindo um comentário multilinha `/*`.
    let edit_byte = idx.line_range(&doc.text, 1200).unwrap().start;
    let insert = "/* comentario aberto na 1200\n";
    let new_rev = doc.replace_text_range(edit_byte..edit_byte, insert);
    idx.apply_edit(&doc.text, new_rev, edit_byte, 0, insert.len());
    cache.invalidate_from_line(&doc, &idx, 1200, 14.0, 1.0);

    // Checkpoints <= 1200 e linhas cacheadas < 1200 permanecem intactos; >= 1200 são invalidados.
    let cps = cache.checkpoint_lines(doc.id);
    assert!(cps.contains(&0));
    assert!(cps.contains(&1152));
    assert!(cps.iter().all(|&c| c <= 1200));
    assert!(cache.has_cached_line_job(doc.id, 10));
    assert!(cache.has_cached_galley(doc.id, 10));
    assert!(cache.has_cached_line_job(doc.id, 1190));
    assert!(cache.has_cached_galley(doc.id, 1190));
    assert!(!cache.has_cached_line_job(doc.id, 1210));
    assert!(!cache.has_cached_galley(doc.id, 1210));

    // Renderizar linhas anteriores à edição não gera nenhuma re-tokenização nem Galley novo.
    let before_prefix = cache.stats();
    run_ui_frame(&ctx, |ui| {
        let _ = cache.line_galley(ui, &doc, &idx, 10, 14.0);
        let _ = cache.line_galley(ui, &doc, &idx, 1190, 14.0);
    });
    let after_prefix = cache.stats();
    assert_eq!(
        after_prefix.syntect_line_highlights,
        before_prefix.syntect_line_highlights
    );
    assert_eq!(after_prefix.galley_builds, before_prefix.galley_builds);

    // Aguarda worker recalcular tail a partir de 1.152 e valida nova cor na linha 1.210.
    assert!(wait_worker_until(
        &mut cache,
        doc.id,
        Duration::from_secs(20)
    ));
    assert!(cache.checkpoint_lines(doc.id).contains(&1216));

    run_ui_frame(&ctx, |ui| {
        let galley_1210 = cache.line_galley(ui, &doc, &idx, 1210, 14.0);
        assert!(
            galley_1210
                .job
                .sections
                .iter()
                .all(|sec| sec.format.color == MUTED),
            "linha 1210 deve refletir o `/*` inserido na linha 1200"
        );
    });
}

#[test]
fn cache_lifecycle_eviction_on_scale_close_workspace_and_lru() {
    let doc1 = make_java_doc(401, "One.java", 120);
    let doc2 = make_java_doc(402, "Two.java", 120);
    let doc3 = make_java_doc(403, "Three.java", 120);
    let idx1 = LineIndex::build(&doc1.text, doc1.revision);
    let idx2 = LineIndex::build(&doc2.text, doc2.revision);
    let idx3 = LineIndex::build(&doc3.text, doc3.revision);

    let mut cache = CodeEditorHighlightCache::with_capacity(Arc::new(|| {}), 2);
    let ctx = egui::Context::default();

    run_ui_frame(&ctx, |ui| {
        let _ = cache.line_galley(ui, &doc1, &idx1, 5, 14.0);
    });
    assert!(wait_worker_until(
        &mut cache,
        doc1.id,
        Duration::from_secs(20)
    ));

    // Mudança de font_size invalida apenas Galleys, preservando tokens do syntect.
    let before_font = cache.stats();
    run_ui_frame(&ctx, |ui| {
        let galley_big = cache.line_galley(ui, &doc1, &idx1, 5, 18.0);
        assert!(
            galley_big
                .job
                .sections
                .iter()
                .all(|s| (s.format.font_id.size - 18.0).abs() < f32::EPSILON)
        );
    });
    let after_font = cache.stats();
    assert_eq!(after_font.galley_builds, before_font.galley_builds + 1);
    assert_eq!(
        after_font.syntect_line_highlights,
        before_font.syntect_line_highlights
    );

    // Mudança de pixels_per_point invalida apenas Galleys, preservando tokens do syntect.
    ctx.set_pixels_per_point(2.0);
    let before_ppp = cache.stats();
    run_ui_frame(&ctx, |ui| {
        let _ = cache.line_galley(ui, &doc1, &idx1, 5, 18.0);
    });
    let after_ppp = cache.stats();
    assert_eq!(after_ppp.galley_builds, before_ppp.galley_builds + 1);
    assert_eq!(
        after_ppp.syntect_line_highlights,
        before_ppp.syntect_line_highlights
    );

    // Política LRU: insere doc2, re-toca doc1, insere doc3 -> doc2 deve ser evictado.
    run_ui_frame(&ctx, |ui| {
        let _ = cache.line_galley(ui, &doc2, &idx2, 0, 18.0);
        let _ = cache.line_galley(ui, &doc1, &idx1, 5, 18.0);
        let _ = cache.line_galley(ui, &doc3, &idx3, 0, 18.0);
    });
    assert_eq!(cache.cached_doc_count(), 2);
    assert!(cache.has_doc(doc1.id));
    assert!(!cache.has_doc(doc2.id));
    assert!(cache.has_doc(doc3.id));

    // Evicção explícita ao fechar aba e limpeza ao trocar workspace.
    cache.evict_doc(doc1.id);
    assert!(!cache.has_doc(doc1.id));
    cache.clear();
    assert_eq!(cache.cached_doc_count(), 0);
}

#[test]
fn rapid_edits_cancel_superseded_worker_generations_and_integrate_with_app() {
    let mut app = new_headless_app();
    let doc_id = app.editor.active;
    let doc = app
        .editor
        .documents
        .iter()
        .find(|d| d.id == doc_id)
        .unwrap()
        .clone();
    let idx = LineIndex::build(&doc.text, doc.revision);

    app.editor
        .highlight_cache
        .sync_document(&doc, &idx, 15.0, 1.0);
    assert!(app.editor.highlight_cache.has_doc(doc_id));

    // Fechar aba na IDE evicta entrada no highlight_cache.
    app.editor.close_tab(doc_id);
    assert!(!app.editor.highlight_cache.has_doc(doc_id));

    // Abrir documento grande e enfileirar múltiplas gerações rapidamente.
    let mut big_doc = make_java_doc(999, "FastEdits.java", CHECKPOINT_INTERVAL * 40);
    let mut big_idx = LineIndex::build(&big_doc.text, big_doc.revision);
    let mut cache = CodeEditorHighlightCache::default();
    for step in 0..8 {
        let pos = big_idx.line_range(&big_doc.text, 100 + step).unwrap().start;
        let rev = big_doc.replace_text_range(pos..pos, "/*x*/ ");
        big_idx.apply_edit(&big_doc.text, rev, pos, 0, 6);
        cache.invalidate_from_line(&big_doc, &big_idx, 100 + step, 14.0, 1.0);
    }
    assert!(wait_worker_until(
        &mut cache,
        big_doc.id,
        Duration::from_secs(20)
    ));
    assert!(cache.stats().worker_jobs_cancelled >= 1);
    let job = cache.line_job(&big_doc, &big_idx, 107, 14.0, 1.0);
    assert!(job.text.starts_with("/*x*/ "));
}

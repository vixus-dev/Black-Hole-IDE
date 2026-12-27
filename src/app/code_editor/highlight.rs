//! Cache persistente de syntax highlighting por aba (`LayoutJob` e `Arc<egui::Galley>` por linha)
//! com checkpoints multilinha em background, fallback imediato e invalidação cirúrgica.

use super::buffer::LineIndex;
use super::highlight_worker::{
    CHECKPOINT_INTERVAL, HighlightCacheStats, HighlightJob, HighlightWorker, ParserCheckpoint,
    SyntaxAssets, highlight_line_to_job, plain_line_job,
};
use crate::documents::Document;
use eframe::egui::{self, text::LayoutJob};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use syntect::highlighting::HighlightState;
use syntect::parsing::ParseState;

const DEFAULT_MAX_CACHED_DOCS: usize = 32;

#[derive(Clone)]
struct CachedLineJob {
    job: Arc<LayoutJob>,
    from_exact_checkpoint: bool,
}

struct RollingCursor {
    next_line: usize,
    parse_state: ParseState,
    highlight_state: HighlightState,
    from_exact_checkpoint: bool,
}

struct DocHighlightEntry {
    doc_id: u64,
    revision: u64,
    lang: String,
    font_size_bits: u32,
    pixels_per_point_bits: u32,
    generation: u64,
    latest_generation: Arc<AtomicU64>,
    checkpoints: Vec<ParserCheckpoint>,
    worker_finished: bool,
    line_jobs: HashMap<usize, CachedLineJob>,
    galleys: HashMap<usize, Arc<egui::Galley>>,
    rolling_cursor: Option<RollingCursor>,
    last_used_tick: u64,
}

impl DocHighlightEntry {
    fn new(
        doc_id: u64,
        revision: u64,
        lang: String,
        font_size_bits: u32,
        pixels_per_point_bits: u32,
        tick: u64,
    ) -> Self {
        Self {
            doc_id,
            revision,
            lang,
            font_size_bits,
            pixels_per_point_bits,
            generation: 0,
            latest_generation: Arc::new(AtomicU64::new(0)),
            checkpoints: Vec::new(),
            worker_finished: false,
            line_jobs: HashMap::new(),
            galleys: HashMap::new(),
            rolling_cursor: None,
            last_used_tick: tick,
        }
    }

    fn bump_generation(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.latest_generation
            .store(self.generation, Ordering::Release);
        self.generation
    }

    fn update_scale(&mut self, font_size: f32, pixels_per_point: f32) {
        let font_bits = font_size.to_bits();
        let ppp_bits = pixels_per_point.to_bits();
        if self.font_size_bits != font_bits {
            self.font_size_bits = font_bits;
            self.galleys.clear();
            for cached in self.line_jobs.values_mut() {
                let mut updated_job = (*cached.job).clone();
                for section in &mut updated_job.sections {
                    section.format.font_id.size = font_size;
                }
                cached.job = Arc::new(updated_job);
            }
        }
        if self.pixels_per_point_bits != ppp_bits {
            self.pixels_per_point_bits = ppp_bits;
            self.galleys.clear();
        }
    }

    fn nearest_checkpoint(&self, line: usize) -> Option<&ParserCheckpoint> {
        nearest_checkpoint_in(&self.checkpoints, line)
    }

    fn merge_checkpoints(&mut self, incoming: Vec<ParserCheckpoint>) -> Option<usize> {
        let mut earliest_new_line: Option<usize> = None;
        for cp in incoming {
            match self.checkpoints.binary_search_by_key(&cp.line, |c| c.line) {
                Ok(idx) => {
                    self.checkpoints[idx] = cp;
                }
                Err(idx) => {
                    earliest_new_line = Some(match earliest_new_line {
                        Some(prev) => prev.min(cp.line),
                        None => cp.line,
                    });
                    self.checkpoints.insert(idx, cp);
                }
            }
        }
        earliest_new_line
    }
}

fn nearest_checkpoint_in(checkpoints: &[ParserCheckpoint], line: usize) -> Option<&ParserCheckpoint> {
    let idx = checkpoints.partition_point(|cp| cp.line <= line);
    idx.checked_sub(1).and_then(|i| checkpoints.get(i))
}

/// Cache persistente por documento/aba (fora do `egui::FrameCache`),
/// armazenando checkpoints de parser, `LayoutJob` por linha e `Arc<egui::Galley>` por linha.
pub(crate) struct CodeEditorHighlightCache {
    entries: HashMap<u64, DocHighlightEntry>,
    lru_counter: u64,
    max_cached_docs: usize,
    assets: Arc<SyntaxAssets>,
    worker: HighlightWorker,
    stats: HighlightCacheStats,
}

impl Default for CodeEditorHighlightCache {
    fn default() -> Self {
        Self::new(Arc::new(|| {}))
    }
}

impl CodeEditorHighlightCache {
    pub(crate) fn new(notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::with_capacity(notify, DEFAULT_MAX_CACHED_DOCS)
    }

    pub(crate) fn with_capacity(
        notify: Arc<dyn Fn() + Send + Sync>,
        max_cached_docs: usize,
    ) -> Self {
        let assets = SyntaxAssets::global();
        let worker = HighlightWorker::new(Arc::clone(&assets), notify);
        Self {
            entries: HashMap::new(),
            lru_counter: 0,
            max_cached_docs: max_cached_docs.max(1),
            assets,
            worker,
            stats: HighlightCacheStats::default(),
        }
    }

    /// Drena checkpoints produzidos pelo worker em background.
    /// Retorna `true` se algum documento ativo recebeu novos checkpoints ou concluiu.
    pub(crate) fn poll(&mut self) -> bool {
        let mut updated = false;
        for event in self.worker.drain_events() {
            if event.cancelled {
                self.stats.worker_jobs_cancelled += 1;
                continue;
            }
            let Some(entry) = self.entries.get_mut(&event.doc_id) else {
                continue;
            };
            if entry.generation != event.generation || entry.revision != event.revision {
                continue;
            }
            let first_cp_line = entry.merge_checkpoints(event.checkpoints);
            if first_cp_line.is_some() || event.finished {
                let checkpoints = &entry.checkpoints;
                let finished = event.finished;
                entry.line_jobs.retain(|&line, job| {
                    if job.from_exact_checkpoint {
                        return true;
                    }
                    let has_near_cp = nearest_checkpoint_in(checkpoints, line)
                        .is_some_and(|cp| line.saturating_sub(cp.line) <= CHECKPOINT_INTERVAL);
                    !(has_near_cp || finished)
                });
                entry
                    .galleys
                    .retain(|&line, _| entry.line_jobs.contains_key(&line));
                if entry.rolling_cursor.as_ref().is_some_and(|cursor| {
                    !cursor.from_exact_checkpoint
                        && (finished
                            || nearest_checkpoint_in(&entry.checkpoints, cursor.next_line)
                                .is_some_and(|cp| {
                                    cursor.next_line.saturating_sub(cp.line) <= CHECKPOINT_INTERVAL
                                }))
                }) {
                    entry.rolling_cursor = None;
                }
                updated = true;
            }
            if event.finished {
                entry.worker_finished = true;
                self.stats.worker_jobs_completed += 1;
                updated = true;
            }
        }
        updated
    }

    /// Sincroniza metadados do documento, parâmetros de escala e reagenda worker se necessário.
    pub(crate) fn sync_document(
        &mut self,
        doc: &Document,
        line_index: &LineIndex,
        font_size: f32,
        pixels_per_point: f32,
    ) {
        let tick = self.next_tick();
        let lang = doc.language();
        let font_bits = font_size.to_bits();
        let ppp_bits = pixels_per_point.to_bits();

        if !self.entries.contains_key(&doc.id) {
            self.evict_lru_if_needed();
            let mut entry = DocHighlightEntry::new(
                doc.id,
                doc.revision,
                lang.to_owned(),
                font_bits,
                ppp_bits,
                tick,
            );
            Self::submit_job_for_entry(
                &self.assets,
                &self.worker,
                &mut self.stats,
                &mut entry,
                doc,
                line_index,
                None,
            );
            self.entries.insert(doc.id, entry);
            return;
        }

        let mut reschedule_from_start = false;
        if let Some(entry) = self.entries.get_mut(&doc.id) {
            entry.last_used_tick = tick;
            if entry.lang != lang || entry.revision != doc.revision {
                entry.lang = lang.to_owned();
                entry.revision = doc.revision;
                entry.font_size_bits = font_bits;
                entry.pixels_per_point_bits = ppp_bits;
                entry.checkpoints.clear();
                entry.line_jobs.clear();
                entry.galleys.clear();
                entry.rolling_cursor = None;
                entry.worker_finished = false;
                reschedule_from_start = true;
            } else {
                entry.update_scale(font_size, pixels_per_point);
            }
        }

        if reschedule_from_start
            && let Some(entry) = self.entries.get_mut(&doc.id)
        {
            Self::submit_job_for_entry(
                &self.assets,
                &self.worker,
                &mut self.stats,
                entry,
                doc,
                line_index,
                None,
            );
        }
    }

    /// Invalidação cirúrgica após edição em `edited_line`: preserva checkpoints e linhas `< edited_line`
    /// e reagenda o worker a partir do checkpoint mais próximo `<= edited_line`.
    pub(crate) fn invalidate_from_line(
        &mut self,
        doc: &Document,
        line_index: &LineIndex,
        edited_line: usize,
        font_size: f32,
        pixels_per_point: f32,
    ) {
        if self
            .entries
            .get(&doc.id)
            .is_none_or(|entry| entry.lang != doc.language())
        {
            self.sync_document(doc, line_index, font_size, pixels_per_point);
            return;
        }

        let tick = self.next_tick();
        if let Some(entry) = self.entries.get_mut(&doc.id) {
            entry.last_used_tick = tick;
            entry.update_scale(font_size, pixels_per_point);
            entry.revision = doc.revision;
            entry.checkpoints.retain(|cp| cp.line <= edited_line);
            entry.line_jobs.retain(|&line, _| line < edited_line);
            entry.galleys.retain(|&line, _| line < edited_line);
            entry.rolling_cursor = None;
            entry.worker_finished = false;

            let seed = entry.checkpoints.last().cloned();
            Self::submit_job_for_entry(
                &self.assets,
                &self.worker,
                &mut self.stats,
                entry,
                doc,
                line_index,
                seed,
            );
        }
    }

    /// Obtém o `LayoutJob` cacheado para `line` (sem criar `Galley`), usando o melhor checkpoint disponível
    /// ou fallback instantâneo de 0 ms caso o worker ainda não tenha alcançado o viewport.
    pub(crate) fn line_job(
        &mut self,
        doc: &Document,
        line_index: &LineIndex,
        line: usize,
        font_size: f32,
        pixels_per_point: f32,
    ) -> Arc<LayoutJob> {
        self.sync_document(doc, line_index, font_size, pixels_per_point);
        self.ensure_line_job(doc, line_index, line, font_size)
    }

    /// Obtém `Arc<egui::Galley>` persistente para `line`, reaproveitando hit de cache sem re-tokenizar
    /// nem refazer layout quando `revision`, `lang`, `font_size` e `pixels_per_point` não mudaram.
    pub(crate) fn line_galley(
        &mut self,
        ui: &egui::Ui,
        doc: &Document,
        line_index: &LineIndex,
        line: usize,
        font_size: f32,
    ) -> Arc<egui::Galley> {
        let ppp = ui.ctx().pixels_per_point();
        self.sync_document(doc, line_index, font_size, ppp);

        if let Some(galley) = self
            .entries
            .get(&doc.id)
            .and_then(|entry| entry.galleys.get(&line))
        {
            self.stats.cache_hits += 1;
            return Arc::clone(galley);
        }

        let job = self.ensure_line_job(doc, line_index, line, font_size);
        let galley = ui.fonts_mut(|f| f.layout_job((*job).clone()));
        self.stats.galley_builds += 1;
        if let Some(entry) = self.entries.get_mut(&doc.id) {
            entry.galleys.insert(line, Arc::clone(&galley));
        }
        galley
    }

    pub(crate) fn evict_doc(&mut self, doc_id: u64) {
        if let Some(mut entry) = self.entries.remove(&doc_id) {
            entry.bump_generation();
        }
    }

    pub(crate) fn clear(&mut self) {
        for entry in self.entries.values_mut() {
            entry.bump_generation();
        }
        self.entries.clear();
    }

    pub(crate) fn stats(&self) -> HighlightCacheStats {
        self.stats
    }

    #[allow(dead_code)]
    pub(crate) fn has_doc(&self, doc_id: u64) -> bool {
        self.entries.contains_key(&doc_id)
    }

    #[allow(dead_code)]
    pub(crate) fn cached_doc_count(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub(crate) fn checkpoint_lines(&self, doc_id: u64) -> Vec<usize> {
        self.entries
            .get(&doc_id)
            .map(|entry| entry.checkpoints.iter().map(|cp| cp.line).collect())
            .unwrap_or_default()
    }

    #[allow(dead_code)]
    pub(crate) fn has_cached_line_job(&self, doc_id: u64, line: usize) -> bool {
        self.entries
            .get(&doc_id)
            .is_some_and(|entry| entry.line_jobs.contains_key(&line))
    }

    #[allow(dead_code)]
    pub(crate) fn has_cached_galley(&self, doc_id: u64, line: usize) -> bool {
        self.entries
            .get(&doc_id)
            .is_some_and(|entry| entry.galleys.contains_key(&line))
    }

    #[allow(dead_code)]
    pub(crate) fn is_line_exact(&self, doc_id: u64, line: usize) -> Option<bool> {
        self.entries
            .get(&doc_id)
            .and_then(|entry| entry.line_jobs.get(&line))
            .map(|cached| cached.from_exact_checkpoint)
    }

    #[allow(dead_code)]
    pub(crate) fn is_worker_finished(&self, doc_id: u64) -> bool {
        self.entries
            .get(&doc_id)
            .is_some_and(|entry| entry.worker_finished)
    }

    fn next_tick(&mut self) -> u64 {
        self.lru_counter = self.lru_counter.saturating_add(1);
        self.lru_counter
    }

    fn evict_lru_if_needed(&mut self) {
        while self.entries.len() >= self.max_cached_docs {
            let Some((&oldest_id, _)) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used_tick)
            else {
                break;
            };
            self.evict_doc(oldest_id);
        }
    }

    fn submit_job_for_entry(
        assets: &SyntaxAssets,
        worker: &HighlightWorker,
        stats: &mut HighlightCacheStats,
        entry: &mut DocHighlightEntry,
        doc: &Document,
        line_index: &LineIndex,
        seed: Option<ParserCheckpoint>,
    ) {
        let seed_checkpoint = match seed {
            Some(cp) => Some(cp),
            None => assets
                .resolve_syntax(&entry.lang)
                .map(|syntax| {
                    let cp0 = assets.initial_checkpoint(syntax);
                    if entry.checkpoints.is_empty() {
                        entry.checkpoints.push(cp0.clone());
                    }
                    cp0
                }),
        };
        let start_line = seed_checkpoint.as_ref().map_or(0, |cp| cp.line);
        let start_byte = line_index
            .line_range(&doc.text, start_line)
            .map_or(0, |r| r.start);
        let generation = entry.bump_generation();
        if worker.submit(HighlightJob {
            doc_id: entry.doc_id,
            generation,
            revision: doc.revision,
            lang: entry.lang.clone(),
            start_line,
            seed_checkpoint,
            text_tail: doc.text[start_byte..].to_owned(),
            latest_generation: Arc::clone(&entry.latest_generation),
        }) {
            stats.worker_jobs_submitted += 1;
        }
    }

    fn ensure_line_job(
        &mut self,
        doc: &Document,
        line_index: &LineIndex,
        line: usize,
        font_size: f32,
    ) -> Arc<LayoutJob> {
        if let Some(cached) = self
            .entries
            .get(&doc.id)
            .and_then(|entry| entry.line_jobs.get(&line))
        {
            return Arc::clone(&cached.job);
        }

        let Some(entry) = self.entries.get_mut(&doc.id) else {
            return Arc::new(plain_line_job(line_index.line_str(&doc.text, line), font_size));
        };

        let Some(syntax) = self.assets.resolve_syntax(&entry.lang) else {
            let job = Arc::new(plain_line_job(line_index.line_str(&doc.text, line), font_size));
            entry.line_jobs.insert(
                line,
                CachedLineJob {
                    job: Arc::clone(&job),
                    from_exact_checkpoint: true,
                },
            );
            return job;
        };

        let (start_line, mut parse_state, mut highlight_state, is_exact) =
            if let Some(cursor) = entry.rolling_cursor.take()
                && cursor.next_line == line
            {
                (
                    line,
                    cursor.parse_state,
                    cursor.highlight_state,
                    cursor.from_exact_checkpoint,
                )
            } else if let Some(cp) = entry.nearest_checkpoint(line)
                && line.saturating_sub(cp.line) <= CHECKPOINT_INTERVAL
            {
                (
                    cp.line,
                    cp.parse_state.clone(),
                    cp.highlight_state.clone(),
                    true,
                )
            } else {
                // Viewport-first fallback de 0 ms enquanto o worker ainda calcula checkpoints anteriores.
                let initial = self.assets.initial_checkpoint(syntax);
                (line, initial.parse_state, initial.highlight_state, false)
            };

        let mut target_job: Option<Arc<LayoutJob>> = None;
        for cur_line in start_line..=line {
            let full_range = line_index
                .line_full_range(&doc.text, cur_line)
                .unwrap_or(doc.text.len()..doc.text.len());
            let content_range = line_index
                .line_range(&doc.text, cur_line)
                .unwrap_or(doc.text.len()..doc.text.len());
            let line_with_ending = &doc.text[full_range];
            let visible_len = content_range.end.saturating_sub(content_range.start);

            let job = Arc::new(highlight_line_to_job(
                &self.assets,
                &mut parse_state,
                &mut highlight_state,
                line_with_ending,
                visible_len,
                font_size,
            ));
            self.stats.syntect_line_highlights += 1;
            entry.line_jobs.insert(
                cur_line,
                CachedLineJob {
                    job: Arc::clone(&job),
                    from_exact_checkpoint: is_exact,
                },
            );
            if cur_line == line {
                target_job = Some(job);
            }
        }

        entry.rolling_cursor = Some(RollingCursor {
            next_line: line + 1,
            parse_state,
            highlight_state,
            from_exact_checkpoint: is_exact,
        });

        target_job.unwrap_or_else(|| Arc::new(plain_line_job("", font_size)))
    }
}

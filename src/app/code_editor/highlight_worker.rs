//! Worker em segundo plano para geração incremental de checkpoints de syntax highlighting.

use crate::theme::{MUTED, TEXT};
use eframe::egui::{
    Color32, FontId, Stroke,
    text::{ByteIndex, LayoutJob, LayoutSection, TextFormat},
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use syntect::highlighting::{
    FontStyle, HighlightState, Highlighter, RangedHighlightIterator, Theme, ThemeSet,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

/// Intervalo padrão de linhas entre checkpoints consecutivos de parser/highlighting.
pub(crate) const CHECKPOINT_INTERVAL: usize = 64;
const CHECKPOINT_BATCH_SIZE: usize = 8;
const CANCELLATION_POLL_LINES: usize = 16;
const DEFAULT_THEME_KEY: &str = "base16-mocha.dark";
const BASE16_MOCHA_COMMENT: Color32 = Color32::from_rgb(126, 112, 90);

/// Contadores observáveis do subsistema de syntax highlighting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HighlightCacheStats {
    pub(crate) syntect_line_highlights: u64,
    pub(crate) galley_builds: u64,
    pub(crate) cache_hits: u64,
    pub(crate) worker_jobs_submitted: u64,
    pub(crate) worker_jobs_completed: u64,
    pub(crate) worker_jobs_cancelled: u64,
}

/// Recursos imutáveis do `syntect` compartilhados entre a UI e o worker em background.
#[derive(Debug)]
pub(crate) struct SyntaxAssets {
    pub(crate) ps: SyntaxSet,
    pub(crate) ts: ThemeSet,
}

impl SyntaxAssets {
    pub(crate) fn global() -> Arc<Self> {
        static ASSETS: OnceLock<Arc<SyntaxAssets>> = OnceLock::new();
        Arc::clone(ASSETS.get_or_init(|| {
            Arc::new(Self {
                ps: SyntaxSet::load_defaults_newlines(),
                ts: ThemeSet::load_defaults(),
            })
        }))
    }

    pub(crate) fn theme(&self) -> &Theme {
        self.ts
            .themes
            .get(DEFAULT_THEME_KEY)
            .or_else(|| self.ts.themes.values().next())
            .expect("syntect default ThemeSet always contains at least one theme")
    }

    pub(crate) fn resolve_syntax(&self, lang: &str) -> Option<&SyntaxReference> {
        if lang.is_empty() || lang.eq_ignore_ascii_case("txt") {
            return None;
        }
        self.ps
            .find_syntax_by_name(lang)
            .or_else(|| self.ps.find_syntax_by_extension(lang))
    }

    pub(crate) fn initial_checkpoint(&self, syntax: &SyntaxReference) -> ParserCheckpoint {
        let highlighter = Highlighter::new(self.theme());
        ParserCheckpoint {
            line: 0,
            parse_state: ParseState::new(syntax),
            highlight_state: HighlightState::new(&highlighter, ScopeStack::new()),
        }
    }
}

/// Estado completo do `syntect` imediatamente antes de processar `line`.
#[derive(Clone, Debug)]
pub(crate) struct ParserCheckpoint {
    pub(crate) line: usize,
    pub(crate) parse_state: ParseState,
    pub(crate) highlight_state: HighlightState,
}

/// Trabalho enviado ao worker em background para calcular checkpoints a partir de `start_line`.
pub(crate) struct HighlightJob {
    pub(crate) doc_id: u64,
    pub(crate) generation: u64,
    pub(crate) revision: u64,
    pub(crate) lang: String,
    pub(crate) start_line: usize,
    pub(crate) seed_checkpoint: Option<ParserCheckpoint>,
    pub(crate) text_tail: String,
    pub(crate) latest_generation: Arc<AtomicU64>,
}

/// Lote incremental de checkpoints ou notificação de término/cancelamento do worker.
#[derive(Debug)]
pub(crate) struct HighlightWorkerEvent {
    pub(crate) doc_id: u64,
    pub(crate) generation: u64,
    pub(crate) revision: u64,
    pub(crate) checkpoints: Vec<ParserCheckpoint>,
    pub(crate) finished: bool,
    pub(crate) cancelled: bool,
}

/// Worker dedicado em thread separada com cancelamento cooperativo por `(doc_id, generation)`.
pub(crate) struct HighlightWorker {
    tx: Option<Sender<HighlightJob>>,
    rx: Receiver<HighlightWorkerEvent>,
    join_handle: Option<JoinHandle<()>>,
}

impl HighlightWorker {
    pub(crate) fn new(assets: Arc<SyntaxAssets>, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, job_rx) = mpsc::channel::<HighlightJob>();
        let (event_tx, event_rx) = mpsc::channel::<HighlightWorkerEvent>();

        let join_handle = thread::Builder::new()
            .name("bh-highlight-worker".to_owned())
            .spawn(move || {
                worker_loop(assets, job_rx, event_tx, notify);
            })
            .ok();

        Self {
            tx: Some(tx),
            rx: event_rx,
            join_handle,
        }
    }

    pub(crate) fn submit(&self, job: HighlightJob) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|sender| sender.send(job).is_ok())
    }

    pub(crate) fn drain_events(&self) -> Vec<HighlightWorkerEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            events.push(event);
        }
        events
    }
}

impl Drop for HighlightWorker {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

/// Constrói um `LayoutJob` simples de texto plano sem tokenização `syntect`.
pub(crate) fn plain_line_job(line_text: &str, font_size: f32) -> LayoutJob {
    LayoutJob::simple(
        line_text.to_owned(),
        FontId::monospace(font_size),
        TEXT,
        f32::INFINITY,
    )
}

/// Tokeniza uma única linha (com terminador `\n`/`\r\n` se houver) e produz `LayoutJob` sem terminador.
pub(crate) fn highlight_line_to_job(
    assets: &SyntaxAssets,
    parse_state: &mut ParseState,
    highlight_state: &mut HighlightState,
    line_with_ending: &str,
    visible_len: usize,
    font_size: f32,
) -> LayoutJob {
    let clamped_len = visible_len.min(line_with_ending.len());
    let visible_text = &line_with_ending[..clamped_len];
    let Ok(ops) = parse_state.parse_line(line_with_ending, &assets.ps) else {
        return plain_line_job(visible_text, font_size);
    };

    let highlighter = Highlighter::new(assets.theme());
    let font_id = FontId::monospace(font_size);
    let mut job = LayoutJob {
        text: visible_text.to_owned(),
        ..Default::default()
    };
    job.wrap.max_width = f32::INFINITY;

    for (style, _slice, byte_range) in
        RangedHighlightIterator::new(highlight_state, &ops, line_with_ending, &highlighter)
    {
        let start = byte_range.start.min(clamped_len);
        let end = byte_range.end.min(clamped_len);
        if start >= end {
            continue;
        }
        let color = map_syntect_color(style.foreground);
        let italics = style.font_style.contains(FontStyle::ITALIC);
        let underline = if style.font_style.contains(FontStyle::UNDERLINE) {
            Stroke::new(1.0, color)
        } else {
            Stroke::NONE
        };
        job.sections.push(LayoutSection {
            leading_space: 0.0,
            byte_range: ByteIndex(start)..ByteIndex(end),
            format: TextFormat {
                font_id: font_id.clone(),
                color,
                italics,
                underline,
                ..Default::default()
            },
        });
    }

    if clamped_len > 0 && job.sections.is_empty() {
        return plain_line_job(visible_text, font_size);
    }
    job
}

fn map_syntect_color(fg: syntect::highlighting::Color) -> Color32 {
    let color = Color32::from_rgb(fg.r, fg.g, fg.b);
    if color == BASE16_MOCHA_COMMENT {
        MUTED
    } else {
        color
    }
}

fn worker_loop(
    assets: Arc<SyntaxAssets>,
    job_rx: Receiver<HighlightJob>,
    event_tx: Sender<HighlightWorkerEvent>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    while let Ok(first_job) = job_rx.recv() {
        let mut latest_by_doc: HashMap<u64, HighlightJob> = HashMap::new();
        let mut order: Vec<u64> = vec![first_job.doc_id];
        latest_by_doc.insert(first_job.doc_id, first_job);

        while let Ok(next_job) = job_rx.try_recv() {
            let doc_id = next_job.doc_id;
            if let Some(prev) = latest_by_doc.insert(doc_id, next_job) {
                let _ = event_tx.send(HighlightWorkerEvent {
                    doc_id: prev.doc_id,
                    generation: prev.generation,
                    revision: prev.revision,
                    checkpoints: Vec::new(),
                    finished: false,
                    cancelled: true,
                });
            } else {
                order.push(doc_id);
            }
        }

        for doc_id in order {
            if let Some(job) = latest_by_doc.remove(&doc_id) {
                process_job(&assets, job, &event_tx, &notify);
            }
        }
    }
}

fn process_job(
    assets: &SyntaxAssets,
    job: HighlightJob,
    event_tx: &Sender<HighlightWorkerEvent>,
    notify: &Arc<dyn Fn() + Send + Sync>,
) {
    if is_cancelled(&job) {
        let _ = event_tx.send(HighlightWorkerEvent {
            doc_id: job.doc_id,
            generation: job.generation,
            revision: job.revision,
            checkpoints: Vec::new(),
            finished: false,
            cancelled: true,
        });
        return;
    }

    let Some(syntax) = assets.resolve_syntax(&job.lang) else {
        let _ = event_tx.send(HighlightWorkerEvent {
            doc_id: job.doc_id,
            generation: job.generation,
            revision: job.revision,
            checkpoints: Vec::new(),
            finished: true,
            cancelled: false,
        });
        notify();
        return;
    };

    let highlighter = Highlighter::new(assets.theme());
    let mut batch = Vec::new();
    let (mut parse_state, mut highlight_state) = match job.seed_checkpoint.clone() {
        Some(seed) => (seed.parse_state, seed.highlight_state),
        None => {
            let initial = assets.initial_checkpoint(syntax);
            batch.push(initial.clone());
            (initial.parse_state, initial.highlight_state)
        }
    };

    for (rel_idx, line) in LinesWithEndings::from(job.text_tail.as_str()).enumerate() {
        if rel_idx % CANCELLATION_POLL_LINES == 0 && is_cancelled(&job) {
            let _ = event_tx.send(HighlightWorkerEvent {
                doc_id: job.doc_id,
                generation: job.generation,
                revision: job.revision,
                checkpoints: Vec::new(),
                finished: false,
                cancelled: true,
            });
            return;
        }

        let Ok(ops) = parse_state.parse_line(line, &assets.ps) else {
            break;
        };
        for _ in RangedHighlightIterator::new(&mut highlight_state, &ops, line, &highlighter) {}

        let next_line = job.start_line + rel_idx + 1;
        if next_line.is_multiple_of(CHECKPOINT_INTERVAL) {
            batch.push(ParserCheckpoint {
                line: next_line,
                parse_state: parse_state.clone(),
                highlight_state: highlight_state.clone(),
            });
            if batch.len() >= CHECKPOINT_BATCH_SIZE {
                let _ = event_tx.send(HighlightWorkerEvent {
                    doc_id: job.doc_id,
                    generation: job.generation,
                    revision: job.revision,
                    checkpoints: std::mem::take(&mut batch),
                    finished: false,
                    cancelled: false,
                });
                notify();
            }
        }
    }

    if is_cancelled(&job) {
        let _ = event_tx.send(HighlightWorkerEvent {
            doc_id: job.doc_id,
            generation: job.generation,
            revision: job.revision,
            checkpoints: Vec::new(),
            finished: false,
            cancelled: true,
        });
        return;
    }

    let _ = event_tx.send(HighlightWorkerEvent {
        doc_id: job.doc_id,
        generation: job.generation,
        revision: job.revision,
        checkpoints: batch,
        finished: true,
        cancelled: false,
    });
    notify();
}

fn is_cancelled(job: &HighlightJob) -> bool {
    job.latest_generation.load(Ordering::Acquire) != job.generation
}

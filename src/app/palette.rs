use super::BlackHoleApp;
use super::explorer::tree::{collect_paths, file_icon_for_name};
use super::samples::sample_text;
use crate::{
    documents::{
        Document, DocumentKind, FileNode, MAX_FILE_BYTES, clean_display_path, decode_text_bytes,
        format_project_display_path, is_image_extension, is_known_binary_extension,
        normalized_key_is_same_or_descendant, normalized_path_key as doc_normalized_path_key,
        same_normalized_path,
    },
    icons::{self, Icon},
    runtime::jvm_safe_path,
    theme::{ACCENT, BORDER, EDITOR, MUTED, RAISED, SECONDARY, TEXT, WARNING, label},
};
use eframe::egui::{self, Color32, FontId, Key, Sense, Stroke, TextEdit, Vec2};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MAX_FILES_PER_SEARCH: usize = 30;
const MAX_CLASSES_PER_SEARCH: usize = 16;
const MAX_METHODS_PER_SEARCH: usize = 24;
const MAX_VARIABLES_PER_SEARCH: usize = 24;
const MAX_INDEXED_CODE_FILES: usize = 1500;
const MAX_SYMBOL_FILE_BYTES: u64 = 512 * 1024;
const PREVIEW_MAX_BYTES: u64 = 256 * 1024;
const PREVIEW_WINDOW_LINES: usize = 36;
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(160);
const PREVIEW_CACHE_CAP: usize = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SearchScopeMode {
    #[default]
    Project,
    Cluster,
    Global,
}

impl SearchScopeMode {
    pub(super) const ALL: [Self; 3] = [Self::Project, Self::Cluster, Self::Global];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Project => "Projeto",
            Self::Cluster => "Cluster",
            Self::Global => "Global",
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Project => "Projeto atual",
            Self::Cluster => "Cluster do projeto atual",
            Self::Global => "Todos os projetos do workspace",
        }
    }

    pub(super) fn next(self) -> Self {
        match self {
            Self::Project => Self::Cluster,
            Self::Cluster => Self::Global,
            Self::Global => Self::Project,
        }
    }

    pub(super) fn prev(self) -> Self {
        match self {
            Self::Project => Self::Global,
            Self::Cluster => Self::Project,
            Self::Global => Self::Cluster,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SearchScope {
    Project { name: String, root: PathBuf },
    Cluster { name: String, roots: Vec<PathBuf> },
    NoCluster { message: &'static str },
    Sample,
    Standalone { doc_id: u64, name: String },
    Global,
}

impl SearchScope {
    fn label(&self) -> String {
        match self {
            Self::Project { name, .. } => format!("Projeto: {name}"),
            Self::Cluster { name, .. } => format!("Cluster: {name}"),
            Self::NoCluster { .. } => "Cluster: nenhum".to_owned(),
            Self::Sample => "Projeto: orbit-demo".to_owned(),
            Self::Standalone { name, .. } => format!("Arquivo atual: {name}"),
            Self::Global => "Global: todos os projetos".to_owned(),
        }
    }
}

#[derive(Clone, Debug)]
enum PaletteFileTarget {
    OpenDoc(u64),
    Sample(&'static str),
    Disk(PathBuf),
}

#[derive(Clone, Debug)]
struct PaletteFileEntry {
    file_name: String,
    display_path: String,
    target: PaletteFileTarget,
    is_open: bool,
    is_sample: bool,
    language: &'static str,
    icon: (Icon, Color32),
    primary_class_line: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClassKind {
    Class,
    Interface,
    Record,
    Enum,
}

impl ClassKind {
    fn icon(self) -> (Icon, Color32) {
        match self {
            Self::Class => (Icon::JavaClass, ACCENT),
            Self::Interface => (Icon::JavaInterface, Color32::from_rgb(148, 215, 176)),
            Self::Record => (Icon::JavaRecord, Color32::from_rgb(176, 152, 240)),
            Self::Enum => (Icon::JavaEnum, WARNING),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Class => "Classe",
            Self::Interface => "Interface",
            Self::Record => "Record",
            Self::Enum => "Enum",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteSymbolKind {
    Class(ClassKind),
    Method,
    Variable,
}

#[derive(Clone, Debug)]
struct PaletteSymbolEntry {
    name: String,
    display_title: String,
    detail: String,
    kind: PaletteSymbolKind,
    file_index: usize,
    line: usize,
}

#[derive(Clone, Debug)]
struct PaletteIndex {
    scope: SearchScope,
    files: Vec<PaletteFileEntry>,
    symbols: Vec<PaletteSymbolEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteSection {
    Files,
    Classes,
    Methods,
    Variables,
}

impl PaletteSection {
    fn header(self) -> &'static str {
        match self {
            Self::Files => "ARQUIVOS",
            Self::Classes => "CLASSES",
            Self::Methods => "MÉTODOS",
            Self::Variables => "VARIÁVEIS",
        }
    }
}

#[derive(Clone, Debug)]
struct PaletteResultItem {
    section: PaletteSection,
    title: String,
    subtitle: String,
    badge: Option<String>,
    kind_label: &'static str,
    icon: Icon,
    icon_color: Color32,
    file_index: usize,
    line: Option<usize>,
    match_positions: Vec<usize>,
}

#[derive(Clone, Debug)]
enum PreviewContent {
    Text {
        text: String,
        language: &'static str,
    },
    Binary {
        summary: String,
    },
    Error(String),
}

#[derive(Clone, Debug)]
struct CachedPreview {
    file_index: usize,
    content: PreviewContent,
}

enum PreviewStatus {
    Ready(PreviewContent),
    Pending(&'static str),
}

struct SymbolBatch {
    generation: u64,
    symbols: Vec<PaletteSymbolEntry>,
    primary_class_lines: Vec<(usize, usize)>,
}

#[derive(Default)]
pub(super) struct PaletteState {
    generation: u64,
    index: Option<PaletteIndex>,
    index_rev: u64,
    symbol_rx: Option<mpsc::Receiver<SymbolBatch>>,
    cached_results: Vec<PaletteResultItem>,
    cached_query: String,
    cached_rev: u64,
    last_query: String,
    last_scope_mode: SearchScopeMode,
    selected_idx: usize,
    scroll_to_selected: bool,
    last_pointer_pos: Option<egui::Pos2>,
    preview_cache: Vec<CachedPreview>,
    pending_preview_file: Option<(usize, Instant)>,
    inflight_preview: Option<(u64, usize)>,
    preview_rx: Option<mpsc::Receiver<(u64, usize, PreviewContent)>>,
}

impl PaletteState {
    pub(super) fn reset_on_open(&mut self) {
        self.invalidate();
        self.selected_idx = 0;
        self.scroll_to_selected = true;
        self.last_pointer_pos = None;
    }

    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.index = None;
        self.index_rev = 0;
        self.symbol_rx = None;
        self.cached_results.clear();
        self.cached_query.clear();
        self.cached_rev = u64::MAX;
        self.preview_cache.clear();
        self.pending_preview_file = None;
        self.inflight_preview = None;
        self.preview_rx = None;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExtractedSymbol {
    name: String,
    display_title: String,
    detail: String,
    kind: PaletteSymbolKind,
    line: usize,
}

impl BlackHoleApp {
    pub(super) fn open_palette(&mut self) {
        self.ui.palette_open = true;
        self.ui.palette_focus = true;
        self.ui.palette.reset_on_open();
    }

    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.palette_open {
            if self.ui.palette.index.is_some()
                || self.ui.palette.symbol_rx.is_some()
                || self.ui.palette.preview_rx.is_some()
            {
                self.ui.palette.invalidate();
            }
            return;
        }

        let next_scope = ctx.input_mut(|i| {
            i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::CTRL,
                Key::Plus,
            )) || i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::CTRL,
                Key::Equals,
            )) || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Plus)
                || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Equals)
        });
        let prev_scope = ctx.input_mut(|i| {
            i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::CTRL,
                Key::Minus,
            )) || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Minus)
        });
        if next_scope {
            self.ui.search_scope_mode = self.ui.search_scope_mode.next();
            self.ui.palette_focus = true;
        } else if prev_scope {
            self.ui.search_scope_mode = self.ui.search_scope_mode.prev();
            self.ui.palette_focus = true;
        }

        if self.ui.palette.last_scope_mode != self.ui.search_scope_mode {
            self.ui.palette.last_scope_mode = self.ui.search_scope_mode;
            self.ui.palette.invalidate();
            self.ui.palette.selected_idx = 0;
            self.ui.palette.scroll_to_selected = true;
        }
        if self.ui.palette.index.is_none() {
            self.start_palette_index(ctx);
        }

        // Drena resultados assíncronos de símbolos e prévia sem travar a UI
        let current_gen = self.ui.palette.generation;
        if let Some(rx) = self.ui.palette.symbol_rx.as_ref() {
            let mut updated = false;
            while let Ok(batch) = rx.try_recv() {
                if batch.generation != current_gen {
                    continue;
                }
                if let Some(index) = self.ui.palette.index.as_mut() {
                    for (file_idx, line) in batch.primary_class_lines {
                        if let Some(file) = index.files.get_mut(file_idx)
                            && file.primary_class_line.is_none()
                        {
                            file.primary_class_line = Some(line);
                        }
                    }
                    index.symbols.extend(batch.symbols);
                    updated = true;
                }
            }
            if updated {
                self.ui.palette.index_rev = self.ui.palette.index_rev.wrapping_add(1);
            }
        }
        if let Some(rx) = self.ui.palette.preview_rx.as_ref() {
            while let Ok((gen_id, file_idx, content)) = rx.try_recv() {
                if gen_id != current_gen {
                    continue;
                }
                if self.ui.palette.inflight_preview == Some((gen_id, file_idx)) {
                    self.ui.palette.inflight_preview = None;
                }
                push_preview_cache(&mut self.ui.palette.preview_cache, file_idx, content);
            }
        }

        if self.ui.palette.last_query != self.ui.query {
            self.ui.palette.last_query = self.ui.query.clone();
            self.ui.palette.selected_idx = 0;
            self.ui.palette.scroll_to_selected = true;
        }

        if (self.ui.palette.cached_rev != self.ui.palette.index_rev
            || self.ui.palette.cached_query != self.ui.query)
            && let Some(index) = self.ui.palette.index.as_ref()
        {
            self.ui.palette.cached_results = build_palette_results(index, &self.ui.query);
            self.ui.palette.cached_query = self.ui.query.clone();
            self.ui.palette.cached_rev = self.ui.palette.index_rev;
        }
        let results = self.ui.palette.cached_results.clone();

        if results.is_empty() {
            self.ui.palette.selected_idx = 0;
        } else if self.ui.palette.selected_idx >= results.len() {
            self.ui.palette.selected_idx = results.len() - 1;
        }

        let move_down = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown));
        let move_up = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp));
        let enter_pressed = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));

        if !results.is_empty() {
            if move_down {
                self.ui.palette.selected_idx = (self.ui.palette.selected_idx + 1) % results.len();
                self.ui.palette.scroll_to_selected = true;
                self.ui.palette_focus = true;
            } else if move_up {
                self.ui.palette.selected_idx = if self.ui.palette.selected_idx == 0 {
                    results.len() - 1
                } else {
                    self.ui.palette.selected_idx - 1
                };
                self.ui.palette.scroll_to_selected = true;
                self.ui.palette_focus = true;
            }
        }

        let current_pointer = ctx.input(|i| i.pointer.hover_pos());
        let pointer_moved = match (self.ui.palette.last_pointer_pos, current_pointer) {
            (Some(prev), Some(curr)) => prev.distance(curr) > 0.5,
            (None, Some(_)) => true,
            _ => false,
        };
        if let Some(pos) = current_pointer {
            self.ui.palette.last_pointer_pos = Some(pos);
        }

        let scope_label = self
            .ui
            .palette
            .index
            .as_ref()
            .map(|idx| idx.scope.label())
            .unwrap_or_default();
        let no_cluster_message = self
            .ui
            .palette
            .index
            .as_ref()
            .and_then(|idx| match idx.scope {
                SearchScope::NoCluster { message } => Some(message),
                _ => None,
            });

        let viewport_w = ctx.input(|i| i.content_rect().width());
        let window_w = (viewport_w - 48.).clamp(520., 900.);
        let list_h = 352.;

        let mut open = self.ui.palette_open;
        let mut chosen_result: Option<PaletteResultItem> = if enter_pressed && !results.is_empty() {
            Some(results[self.ui.palette.selected_idx].clone())
        } else {
            None
        };
        let mut hovered_idx: Option<usize> = None;
        let mut clicked_scope_mode: Option<SearchScopeMode> = None;

        egui::Window::new("Ir para arquivo")
            .id(egui::Id::unique("palette"))
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(window_w, 460.))
            .anchor(egui::Align2::CENTER_TOP, [0., 76.])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let badge_est_w = (scope_label.chars().count() as f32 * 6.5 + 24.).clamp(120., 230.);
                    let response = ui.add(
                        TextEdit::singleline(&mut self.ui.query)
                            .hint_text("Buscar arquivo, classe, método ou variável…")
                            .desired_width((ui.available_width() - badge_est_w - 10.).max(180.)),
                    );
                    if self.ui.palette_focus {
                        response.request_focus();
                        self.ui.palette_focus = false;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::Frame::new()
                            .fill(RAISED)
                            .stroke(Stroke::new(1., BORDER))
                            .corner_radius(5)
                            .inner_margin(egui::Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                label(
                                    ui,
                                    truncate_left_for_width(&scope_label, 30),
                                    ACCENT,
                                    11.,
                                );
                            });
                    });
                });

                ui.add_space(6.);
                ui.separator();
                ui.add_space(4.);

                let total_w = ui.available_width();
                let left_w = (total_w * 0.45).clamp(220., 400.);
                let right_w = (total_w - left_w - 8.).max(220.);
                let selected_idx = self.ui.palette.selected_idx;
                let scroll_to_selected = self.ui.palette.scroll_to_selected;

                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, list_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("palette-results-scroll")
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.;
                                    if results.is_empty() {
                                        ui.add_space(12.);
                                        if let Some(msg) = no_cluster_message {
                                            label(ui, msg, SECONDARY, 12.);
                                            ui.add_space(4.);
                                            label(
                                                ui,
                                                "Use Ctrl+ / Ctrl- ou o seletor abaixo para alternar o escopo.",
                                                MUTED,
                                                11.,
                                            );
                                        } else {
                                            label(
                                                ui,
                                                "Nenhum arquivo ou símbolo encontrado neste escopo.",
                                                MUTED,
                                                12.,
                                            );
                                        }
                                        return;
                                    }

                                    let mut current_section: Option<PaletteSection> = None;
                                    for (idx, item) in results.iter().enumerate() {
                                        if current_section != Some(item.section) {
                                            if current_section.is_some() {
                                                ui.add_space(6.);
                                            }
                                            current_section = Some(item.section);
                                            label(ui, item.section.header(), MUTED, 10.5);
                                            ui.add_space(2.);
                                        }

                                        let is_selected = idx == selected_idx;
                                        let row_h = if item.subtitle.is_empty() { 26. } else { 38. };
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), row_h),
                                            Sense::click(),
                                        );
                                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                                        if pointer_moved && resp.hovered() {
                                            hovered_idx = Some(idx);
                                        }
                                        if scroll_to_selected && is_selected {
                                            resp.scroll_to_me(Some(egui::Align::Center));
                                        }

                                        let fill = if is_selected {
                                            Color32::from_rgb(31, 61, 76)
                                        } else if resp.hovered() {
                                            Color32::from_rgb(28, 43, 56)
                                        } else {
                                            Color32::TRANSPARENT
                                        };
                                        let stroke = if is_selected {
                                            Stroke::new(1., ACCENT.gamma_multiply(0.75))
                                        } else {
                                            Stroke::NONE
                                        };
                                        ui.painter().rect(
                                            rect,
                                            5.0,
                                            fill,
                                            stroke,
                                            egui::StrokeKind::Inside,
                                        );

                                        let icon_rect = egui::Rect::from_center_size(
                                            egui::pos2(rect.left() + 14., rect.center().y),
                                            Vec2::splat(15.),
                                        );
                                        icons::draw(
                                            ui.painter(),
                                            icon_rect,
                                            item.icon,
                                            item.icon_color,
                                        );

                                        let text_left = icon_rect.right() + 8.;
                                        let badge_w = item
                                            .badge
                                            .as_ref()
                                            .map(|b| (b.chars().count() as f32 * 6.8 + 16.).min(120.))
                                            .unwrap_or(0.);
                                        let text_max_w = (rect.right() - text_left - badge_w - 8.).max(60.);

                                        let title_job = build_highlighted_job(
                                            &item.title,
                                            &item.match_positions,
                                            FontId::proportional(13.),
                                            if is_selected {
                                                TEXT
                                            } else {
                                                Color32::from_rgb(214, 224, 234)
                                            },
                                            ACCENT,
                                        );
                                        let title_galley = ui.fonts_mut(|f| f.layout_job(title_job));
                                        let title_y = if item.subtitle.is_empty() {
                                            rect.center().y - title_galley.size().y * 0.5
                                        } else {
                                            rect.top() + 4.
                                        };
                                        ui.painter()
                                            .with_clip_rect(egui::Rect::from_min_max(
                                                egui::pos2(text_left, rect.top()),
                                                egui::pos2(text_left + text_max_w, rect.bottom()),
                                            ))
                                            .galley(egui::pos2(text_left, title_y), title_galley, TEXT);

                                        if !item.subtitle.is_empty() {
                                            let sub_text = truncate_left_for_width(
                                                &item.subtitle,
                                                (text_max_w / 6.2).floor().max(12.) as usize,
                                            );
                                            let sub_galley = ui.fonts_mut(|f| {
                                                f.layout_no_wrap(
                                                    sub_text,
                                                    FontId::proportional(11.),
                                                    if is_selected { SECONDARY } else { MUTED },
                                                )
                                            });
                                            ui.painter()
                                                .with_clip_rect(egui::Rect::from_min_max(
                                                    egui::pos2(text_left, rect.top()),
                                                    egui::pos2(text_left + text_max_w, rect.bottom()),
                                                ))
                                                .galley(
                                                    egui::pos2(
                                                        text_left,
                                                        rect.bottom() - sub_galley.size().y - 4.,
                                                    ),
                                                    sub_galley,
                                                    MUTED,
                                                );
                                        }

                                        if let Some(badge) = &item.badge {
                                            let badge_galley = ui.fonts_mut(|f| {
                                                f.layout_no_wrap(
                                                    badge.clone(),
                                                    FontId::proportional(10.5),
                                                    SECONDARY,
                                                )
                                            });
                                            ui.painter().galley(
                                                egui::pos2(
                                                    rect.right() - badge_galley.size().x - 8.,
                                                    rect.top() + 6.,
                                                ),
                                                badge_galley,
                                                SECONDARY,
                                            );
                                        }

                                        if resp.clicked() {
                                            chosen_result = Some(item.clone());
                                        }
                                    }
                                });
                        },
                    );

                    ui.add_space(8.);

                    let preview_idx = hovered_idx.unwrap_or(selected_idx);
                    let preview_item = results.get(preview_idx).cloned();
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, list_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            self.render_preview_pane(ui, right_w, list_h, preview_item.as_ref());
                        },
                    );
                });

                ui.add_space(4.);
                ui.separator();
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(18, 30, 41))
                        .stroke(Stroke::new(1., BORDER))
                        .corner_radius(5)
                        .inner_margin(egui::Margin::symmetric(5, 2))
                        .show(ui, |ui| {
                            ui.spacing_mut().button_padding = egui::vec2(6.0, 1.5);
                            ui.spacing_mut().interact_size.y = 18.0;
                            ui.spacing_mut().item_spacing.x = 3.0;
                            label(ui, "<", MUTED, 11.);
                            for (idx, mode) in SearchScopeMode::ALL.iter().copied().enumerate() {
                                if idx > 0 {
                                    label(ui, "/", MUTED, 11.);
                                }
                                let selected = self.ui.search_scope_mode == mode;
                                let btn = egui::Button::new(
                                    egui::RichText::new(mode.label())
                                        .size(11.0)
                                        .color(if selected { ACCENT } else { SECONDARY }),
                                )
                                .fill(if selected {
                                    Color32::from_rgb(31, 61, 76)
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(if selected {
                                    Stroke::new(1., ACCENT.gamma_multiply(0.6))
                                } else {
                                    Stroke::NONE
                                })
                                .corner_radius(4.0)
                                .min_size(Vec2::new(0., 18.));
                                let resp = ui
                                    .add(btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "Buscar em: {}\nClique para selecionar ou use Ctrl+ / Ctrl-",
                                        mode.description()
                                    ));
                                if resp.clicked() {
                                    clicked_scope_mode = Some(mode);
                                }
                            }
                            label(ui, ">", MUTED, 11.);
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        label(
                            ui,
                            "Ctrl+/- escopo · ↑↓ navegar · Enter abrir · Esc fechar",
                            MUTED,
                            11.,
                        );
                    });
                });
            });

        self.ui.palette.scroll_to_selected = false;
        if let Some(idx) = hovered_idx {
            self.ui.palette.selected_idx = idx;
        }
        if let Some(mode) = clicked_scope_mode
            && mode != self.ui.search_scope_mode
        {
            self.ui.search_scope_mode = mode;
            self.ui.palette_focus = true;
            ctx.request_repaint();
        }
        self.ui.palette_open = open;

        if let Some(item) = chosen_result {
            self.activate_palette_item(&item);
            self.ui.palette_open = false;
        }
    }

    fn render_preview_pane(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        height: f32,
        item: Option<&PaletteResultItem>,
    ) {
        let inner_w = (width - 20.).max(160.);
        let inner_h = (height - 20.).max(120.);

        egui::Frame::new()
            .fill(EDITOR)
            .stroke(Stroke::new(1., BORDER))
            .corner_radius(6)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, inner_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let Some(item) = item else {
                            ui.centered_and_justified(|ui| {
                                label(
                                    ui,
                                    "Passe o mouse ou use ↑↓ para pré-visualizar.",
                                    MUTED,
                                    12.,
                                );
                            });
                            return;
                        };

                        let file_entry = self
                            .ui
                            .palette
                            .index
                            .as_ref()
                            .and_then(|idx| idx.files.get(item.file_index))
                            .cloned();

                        let Some(file_entry) = file_entry else {
                            label(ui, "Prévia indisponível.", MUTED, 12.);
                            return;
                        };

                        // Cabeçalho compacto de 1 linha sem estourar largura
                        let (hdr_rect, _) =
                            ui.allocate_exact_size(Vec2::new(inner_w, 22.), Sense::hover());
                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(hdr_rect.left() + 8., hdr_rect.center().y),
                            Vec2::splat(14.),
                        );
                        icons::draw(ui.painter(), icon_rect, item.icon, item.icon_color);

                        let line_info = match item.line.or(file_entry.primary_class_line) {
                            Some(line) => format!("{} · linha {line}", item.kind_label),
                            None => item.kind_label.to_owned(),
                        };
                        let info_galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(line_info, FontId::proportional(11.), ACCENT)
                        });
                        let info_x = (hdr_rect.right() - info_galley.size().x - 2.)
                            .max(icon_rect.right() + 60.);
                        ui.painter().galley(
                            egui::pos2(info_x, hdr_rect.center().y - info_galley.size().y * 0.5),
                            info_galley,
                            ACCENT,
                        );

                        let title_left = icon_rect.right() + 8.;
                        let title_max_w = (info_x - title_left - 8.).max(40.);
                        let title_galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(item.title.clone(), FontId::proportional(12.5), TEXT)
                        });
                        ui.painter()
                            .with_clip_rect(egui::Rect::from_min_max(
                                egui::pos2(title_left, hdr_rect.top()),
                                egui::pos2(title_left + title_max_w, hdr_rect.bottom()),
                            ))
                            .galley(
                                egui::pos2(
                                    title_left,
                                    hdr_rect.center().y - title_galley.size().y * 0.5,
                                ),
                                title_galley,
                                TEXT,
                            );

                        ui.add_space(4.);
                        let sep_y = ui.cursor().top();
                        ui.painter().hline(
                            hdr_rect.left()..=hdr_rect.right(),
                            sep_y,
                            Stroke::new(1., BORDER),
                        );
                        ui.add_space(6.);

                        let content =
                            self.load_preview_content(ui.ctx(), item.file_index, &file_entry);
                        match content {
                            PreviewStatus::Pending(msg) => {
                                ui.add_space(16.);
                                ui.vertical_centered(|ui| {
                                    label(ui, msg, MUTED, 12.);
                                });
                            }
                            PreviewStatus::Ready(PreviewContent::Binary { summary }) => {
                                ui.add_space(16.);
                                ui.vertical_centered(|ui| {
                                    icons::draw_inline(
                                        ui,
                                        file_entry.icon.0,
                                        28.,
                                        file_entry.icon.1,
                                    );
                                    ui.add_space(8.);
                                    label(ui, summary, SECONDARY, 12.);
                                });
                            }
                            PreviewStatus::Ready(PreviewContent::Error(err)) => {
                                label(ui, err, WARNING, 12.);
                            }
                            PreviewStatus::Ready(PreviewContent::Text { text, language }) => {
                                let focus_line = item.line.or(file_entry.primary_class_line);
                                let lines: Vec<&str> = text.lines().collect();
                                let total_lines = lines.len().max(1);
                                let start_idx = match focus_line {
                                    Some(line) if line > 10 => {
                                        line.saturating_sub(7).min(total_lines.saturating_sub(1))
                                    }
                                    _ => 0,
                                };
                                let end_idx = (start_idx + PREVIEW_WINDOW_LINES).min(total_lines);
                                let slice_text = lines[start_idx..end_idx].join("\n");

                                let font_size = 12.0;
                                let theme =
                                    egui_extras::syntax_highlighting::CodeTheme::dark(font_size);
                                let scroll_h = (inner_h - 34.).max(80.);

                                egui::ScrollArea::both()
                                    .id_salt((
                                        "palette-preview-scroll",
                                        item.file_index,
                                        focus_line,
                                    ))
                                    .max_width(inner_w)
                                    .max_height(scroll_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        let code_font = FontId::monospace(font_size);
                                        let line_no_font = FontId::monospace(11.0);
                                        let row_h = ui.fonts_mut(|f| f.row_height(&code_font));
                                        let mut job = egui_extras::syntax_highlighting::highlight(
                                            ui.ctx(),
                                            ui.style(),
                                            &theme,
                                            &slice_text,
                                            language,
                                        );
                                        job.wrap.max_width = f32::INFINITY;
                                        for section in &mut job.sections {
                                            section.format.font_id = code_font.clone();
                                            if section.format.color
                                                == Color32::from_rgb(126, 112, 90)
                                            {
                                                section.format.color = MUTED;
                                            }
                                        }
                                        let galley = ui.fonts_mut(|f| f.layout_job(job));
                                        let gutter_w = 36.0;
                                        let desired_w =
                                            (gutter_w + galley.size().x + 12.).max(inner_w);
                                        let desired_h = galley.size().y.max(row_h);
                                        let (rect, _) = ui.allocate_exact_size(
                                            Vec2::new(desired_w, desired_h),
                                            Sense::hover(),
                                        );

                                        if let Some(target_line) = focus_line
                                            && target_line > start_idx
                                            && target_line <= end_idx
                                        {
                                            let rel = target_line - (start_idx + 1);
                                            let highlight_rect = egui::Rect::from_min_size(
                                                egui::pos2(
                                                    rect.left(),
                                                    rect.top() + rel as f32 * row_h,
                                                ),
                                                Vec2::new(rect.width(), row_h),
                                            );
                                            ui.painter().rect_filled(
                                                highlight_rect,
                                                3.0,
                                                Color32::from_rgba_unmultiplied(102, 221, 232, 26),
                                            );
                                            ui.painter().rect_filled(
                                                egui::Rect::from_min_size(
                                                    highlight_rect.left_top(),
                                                    Vec2::new(3.0, row_h),
                                                ),
                                                1.0,
                                                ACCENT,
                                            );
                                        }

                                        let mut logical_line = start_idx + 1;
                                        let mut is_line_start = true;
                                        for row in &galley.rows {
                                            if is_line_start {
                                                let y = rect.top() + row.rect().center().y;
                                                let is_target = focus_line == Some(logical_line);
                                                ui.painter().text(
                                                    egui::pos2(rect.left() + gutter_w - 8., y),
                                                    egui::Align2::RIGHT_CENTER,
                                                    logical_line.to_string(),
                                                    line_no_font.clone(),
                                                    if is_target {
                                                        ACCENT
                                                    } else {
                                                        MUTED.gamma_multiply(0.75)
                                                    },
                                                );
                                            }
                                            if row.ends_with_newline {
                                                logical_line += 1;
                                                is_line_start = true;
                                            } else {
                                                is_line_start = false;
                                            }
                                        }

                                        ui.painter().galley(
                                            egui::pos2(rect.left() + gutter_w, rect.top()),
                                            galley,
                                            TEXT,
                                        );
                                    });
                            }
                        }
                    },
                );
            });
    }

    fn load_preview_content(
        &mut self,
        ctx: &egui::Context,
        file_index: usize,
        file_entry: &PaletteFileEntry,
    ) -> PreviewStatus {
        if let Some(pos) = self
            .ui
            .palette
            .preview_cache
            .iter()
            .position(|c| c.file_index == file_index)
        {
            let entry = self.ui.palette.preview_cache.remove(pos);
            let content = entry.content.clone();
            self.ui.palette.preview_cache.push(entry);
            return PreviewStatus::Ready(content);
        }

        match &file_entry.target {
            PaletteFileTarget::OpenDoc(doc_id) => {
                if let Some(doc) = self.editor.documents.iter().find(|d| d.id == *doc_id) {
                    let content = match &doc.kind {
                        DocumentKind::Text => PreviewContent::Text {
                            text: doc.text.clone(),
                            language: doc.language(),
                        },
                        DocumentKind::Image {
                            format,
                            width,
                            height,
                            file_size,
                        } => {
                            let size_kb = (*file_size as f64 / 1024.0).max(0.1);
                            PreviewContent::Binary {
                                summary: format!(
                                    "Imagem {format} ({width}×{height} px · {size_kb:.1} KiB)"
                                ),
                            }
                        }
                        DocumentKind::Binary {
                            extension,
                            file_size,
                        } => {
                            let size_kb = (*file_size as f64 / 1024.0).max(0.1);
                            PreviewContent::Binary {
                                summary: format!("Arquivo {extension} ({size_kb:.1} KiB)"),
                            }
                        }
                    };
                    push_preview_cache(
                        &mut self.ui.palette.preview_cache,
                        file_index,
                        content.clone(),
                    );
                    PreviewStatus::Ready(content)
                } else {
                    PreviewStatus::Ready(PreviewContent::Error(
                        "Documento não está mais aberto.".to_owned(),
                    ))
                }
            }
            PaletteFileTarget::Sample(name) => {
                let content = PreviewContent::Text {
                    text: sample_text(name).to_owned(),
                    language: file_entry.language,
                };
                push_preview_cache(
                    &mut self.ui.palette.preview_cache,
                    file_index,
                    content.clone(),
                );
                PreviewStatus::Ready(content)
            }
            PaletteFileTarget::Disk(path) => {
                let gen_id = self.ui.palette.generation;
                if self.ui.palette.inflight_preview == Some((gen_id, file_index)) {
                    return PreviewStatus::Pending("Carregando prévia…");
                }
                let now = Instant::now();
                let since = match self.ui.palette.pending_preview_file {
                    Some((pending_idx, t)) if pending_idx == file_index => t,
                    _ => {
                        self.ui.palette.pending_preview_file = Some((file_index, now));
                        ctx.request_repaint_after(PREVIEW_DEBOUNCE);
                        return PreviewStatus::Pending("Aguardando prévia…");
                    }
                };
                let elapsed = now.duration_since(since);
                if elapsed < PREVIEW_DEBOUNCE {
                    ctx.request_repaint_after(PREVIEW_DEBOUNCE - elapsed);
                    return PreviewStatus::Pending("Aguardando prévia…");
                }

                let (tx, rx) = mpsc::channel();
                self.ui.palette.preview_rx = Some(rx);
                self.ui.palette.inflight_preview = Some((gen_id, file_index));
                let path = path.clone();
                let language = file_entry.language;
                let repaint_ctx = ctx.clone();
                std::thread::spawn(move || {
                    let content = read_disk_preview(&path, language);
                    let _ = tx.send((gen_id, file_index, content));
                    repaint_ctx.request_repaint();
                });
                PreviewStatus::Pending("Carregando prévia…")
            }
        }
    }

    fn activate_palette_item(&mut self, item: &PaletteResultItem) {
        let Some(file_entry) = self
            .ui
            .palette
            .index
            .as_ref()
            .and_then(|idx| idx.files.get(item.file_index))
            .cloned()
        else {
            return;
        };

        let target_line = item.line;
        match file_entry.target {
            PaletteFileTarget::OpenDoc(doc_id) => {
                if let Some(line) = target_line {
                    self.editor.jump_to(doc_id, line, 1);
                } else {
                    self.editor.activate(doc_id);
                }
            }
            PaletteFileTarget::Sample(name) => {
                self.sample(name);
                if let Some(line) = target_line {
                    let id = self.editor.active;
                    self.editor.jump_to(id, line, 1);
                }
            }
            PaletteFileTarget::Disk(path) => {
                if self.open_path(path)
                    && let Some(line) = target_line
                {
                    let id = self.editor.active;
                    self.editor.jump_to(id, line, 1);
                }
            }
        }
    }

    pub(super) fn resolve_search_scope(&self) -> SearchScope {
        match self.ui.search_scope_mode {
            SearchScopeMode::Global => SearchScope::Global,
            SearchScopeMode::Cluster => self.resolve_cluster_search_scope(),
            SearchScopeMode::Project => self.resolve_project_search_scope(),
        }
    }

    fn resolve_project_search_scope(&self) -> SearchScope {
        if let Some(active_doc) = self
            .editor
            .active_index()
            .and_then(|i| self.editor.documents.get(i))
        {
            if let Some(doc_path) = &active_doc.path {
                if let Some(project) = find_project_containing(&self.explorer.projects, doc_path) {
                    return SearchScope::Project {
                        name: project.name.clone(),
                        root: jvm_safe_path(&project.path),
                    };
                }
                return SearchScope::Standalone {
                    doc_id: active_doc.id,
                    name: active_doc.name.clone(),
                };
            }
            return SearchScope::Sample;
        }
        if let Some(sel) = &self.explorer.selected {
            if let Some(disk_path) = &sel.disk_path
                && let Some(project) = find_project_containing(&self.explorer.projects, disk_path)
            {
                return SearchScope::Project {
                    name: project.name.clone(),
                    root: jvm_safe_path(&project.path),
                };
            }
            if sel.key.starts_with("sample://") {
                return SearchScope::Sample;
            }
        }
        if let Some(first) = self.explorer.projects.first() {
            return SearchScope::Project {
                name: first.name.clone(),
                root: jvm_safe_path(&first.path),
            };
        }
        if self.workspace.should_show_sample_demo() {
            SearchScope::Sample
        } else {
            SearchScope::Global
        }
    }

    fn resolve_cluster_search_scope(&self) -> SearchScope {
        let active_clusters = self.workspace.active_clusters();
        if active_clusters.is_empty() {
            return SearchScope::NoCluster {
                message: "Nenhum cluster ativo neste workspace.",
            };
        }

        let cluster_for_project = |project_path: &Path| {
            let proj_key = normalized_path_key(project_path);
            active_clusters.iter().copied().find(|cluster| {
                cluster
                    .project_paths
                    .iter()
                    .any(|p| normalized_path_key(p) == proj_key)
            })
        };

        let build_cluster_scope = |cluster: &crate::workspace::Cluster| {
            let member_keys: HashSet<String> = cluster
                .project_paths
                .iter()
                .map(|p| normalized_path_key(p))
                .collect();
            let roots: Vec<PathBuf> = self
                .explorer
                .projects
                .iter()
                .filter(|p| member_keys.contains(&normalized_path_key(&p.path)))
                .map(|p| jvm_safe_path(&p.path))
                .collect();
            SearchScope::Cluster {
                name: cluster.name.clone(),
                roots,
            }
        };

        if let Some(active_doc) = self
            .editor
            .active_index()
            .and_then(|i| self.editor.documents.get(i))
            && let Some(doc_path) = &active_doc.path
        {
            if let Some(project) = find_project_containing(&self.explorer.projects, doc_path)
                && let Some(cluster) = cluster_for_project(&project.path)
            {
                return build_cluster_scope(cluster);
            }
            return SearchScope::NoCluster {
                message: "O projeto atual não pertence a nenhum cluster.",
            };
        }

        if let Some(sel) = &self.explorer.selected {
            if let Some(cluster_id) = sel.cluster_id()
                && let Some(cluster) = active_clusters.iter().copied().find(|c| c.id == cluster_id)
            {
                return build_cluster_scope(cluster);
            }
            if let Some(disk_path) = &sel.disk_path {
                if let Some(project) = find_project_containing(&self.explorer.projects, disk_path)
                    && let Some(cluster) = cluster_for_project(&project.path)
                {
                    return build_cluster_scope(cluster);
                }
                return SearchScope::NoCluster {
                    message: "O projeto selecionado não pertence a nenhum cluster.",
                };
            }
        }

        if let Some(first_cluster) = active_clusters.first().copied() {
            return build_cluster_scope(first_cluster);
        }

        SearchScope::NoCluster {
            message: "Nenhum cluster ativo neste workspace.",
        }
    }

    fn start_palette_index(&mut self, ctx: &egui::Context) {
        let scope = self.resolve_search_scope();
        let (index, mut disk_jobs) = build_palette_index_for_scope(
            &scope,
            &self.editor.documents,
            &self.explorer.projects,
            self.workspace.should_show_sample_demo(),
        );
        self.ui.palette.index = Some(index);
        self.ui.palette.index_rev = self.ui.palette.index_rev.wrapping_add(1);
        self.ui.palette.symbol_rx = None;

        if disk_jobs.is_empty() {
            return;
        }

        // Prioriza arquivos de código em src/ antes de diretórios secundários
        disk_jobs.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.file_index.cmp(&b.file_index))
        });
        disk_jobs.truncate(MAX_INDEXED_CODE_FILES);

        let generation = self.ui.palette.generation;
        let (tx, rx) = mpsc::channel();
        self.ui.palette.symbol_rx = Some(rx);
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            const BATCH_SIZE: usize = 20;
            let mut batch_syms = Vec::new();
            let mut batch_primary = Vec::new();
            let mut processed = 0usize;

            for job in disk_jobs {
                let Some(text) = read_small_code_file(&job.path) else {
                    continue;
                };
                let extracted = extract_symbols_from_source(job.language, &text);
                let mut first_class = None;
                for sym in extracted {
                    if first_class.is_none() && matches!(sym.kind, PaletteSymbolKind::Class(_)) {
                        first_class = Some(sym.line);
                    }
                    batch_syms.push(PaletteSymbolEntry {
                        name: sym.name,
                        display_title: sym.display_title,
                        detail: sym.detail,
                        kind: sym.kind,
                        file_index: job.file_index,
                        line: sym.line,
                    });
                }
                if let Some(line) = first_class {
                    batch_primary.push((job.file_index, line));
                }
                processed += 1;

                if processed.is_multiple_of(BATCH_SIZE)
                    && (!batch_syms.is_empty() || !batch_primary.is_empty())
                {
                    let msg = SymbolBatch {
                        generation,
                        symbols: std::mem::take(&mut batch_syms),
                        primary_class_lines: std::mem::take(&mut batch_primary),
                    };
                    if tx.send(msg).is_err() {
                        return;
                    }
                    repaint_ctx.request_repaint();
                }
            }

            if !batch_syms.is_empty() || !batch_primary.is_empty() {
                let _ = tx.send(SymbolBatch {
                    generation,
                    symbols: batch_syms,
                    primary_class_lines: batch_primary,
                });
                repaint_ctx.request_repaint();
            }
        });
    }
}

fn push_preview_cache(cache: &mut Vec<CachedPreview>, file_index: usize, content: PreviewContent) {
    if let Some(pos) = cache.iter().position(|c| c.file_index == file_index) {
        cache.remove(pos);
    } else if cache.len() >= PREVIEW_CACHE_CAP {
        cache.remove(0);
    }
    cache.push(CachedPreview {
        file_index,
        content,
    });
}

fn normalized_path_key(path: &Path) -> String {
    doc_normalized_path_key(path)
}

fn find_project_containing<'a>(projects: &'a [FileNode], path: &Path) -> Option<&'a FileNode> {
    let target_key = normalized_path_key(path);
    projects.iter().find(|project| {
        let root_key = normalized_path_key(&project.path);
        normalized_key_is_same_or_descendant(&root_key, &target_key)
    })
}

fn path_starts_with_ci(path: &Path, base: &Path) -> bool {
    if path.starts_with(base) {
        return true;
    }
    #[cfg(windows)]
    {
        let p_comps: Vec<String> = path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        let b_comps: Vec<String> = base
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        p_comps.len() >= b_comps.len() && p_comps[..b_comps.len()] == b_comps[..]
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub(super) fn relative_project_path(root: &Path, file: &Path) -> String {
    let safe_root = jvm_safe_path(root);
    let safe_file = jvm_safe_path(file);
    if let Ok(rel) = safe_file.strip_prefix(&safe_root) {
        return rel.display().to_string();
    }
    #[cfg(windows)]
    {
        let root_comps: Vec<String> = safe_root
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        let file_comps: Vec<std::path::Component<'_>> = safe_file.components().collect();
        if file_comps.len() >= root_comps.len() {
            let prefix_matches = file_comps[..root_comps.len()]
                .iter()
                .zip(&root_comps)
                .all(|(fc, rc)| fc.as_os_str().to_string_lossy().eq_ignore_ascii_case(rc));
            if prefix_matches {
                let mut rel = PathBuf::new();
                for comp in &file_comps[root_comps.len()..] {
                    rel.push(comp.as_os_str());
                }
                return rel.display().to_string();
            }
        }
    }
    safe_file.display().to_string()
}

fn sample_relative_path(name: &str) -> String {
    match name {
        "Main.java" => r"src\main\java\dev\blackhole\orbit\Main.java".to_owned(),
        "Greeter.java" => r"src\main\java\dev\blackhole\orbit\Greeter.java".to_owned(),
        _ => name.to_owned(),
    }
}

fn language_for_file_name(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "java" => "java",
        "xml" => "xml",
        "rs" => "rs",
        "md" | "markdown" => "md",
        "json" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "html" | "htm" => "html",
        "css" => "css",
        "js" | "jsx" => "js",
        "ts" | "tsx" => "ts",
        "py" => "py",
        "c" => "c",
        "h" => "h",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "sh" => "sh",
        _ => "txt",
    }
}

fn is_code_language_for_symbols(language: &str) -> bool {
    matches!(
        language,
        "java" | "rs" | "js" | "ts" | "py" | "c" | "cpp" | "h"
    )
}

fn read_disk_preview(path: &Path, language: &'static str) -> PreviewContent {
    let Ok(meta) = fs::metadata(path) else {
        return PreviewContent::Error("Não foi possível acessar o arquivo no disco.".to_owned());
    };
    if is_image_extension(path) {
        let size_kb = (meta.len() as f64 / 1024.0).max(0.1);
        let dims = image::image_dimensions(path)
            .map(|(w, h)| format!(" · {w}×{h} px"))
            .unwrap_or_default();
        let format = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_uppercase())
            .unwrap_or_else(|| "IMG".to_owned());
        return PreviewContent::Binary {
            summary: format!("Imagem {format} ({size_kb:.1} KiB{dims})"),
        };
    }
    if is_known_binary_extension(path) {
        let size_kb = (meta.len() as f64 / 1024.0).max(0.1);
        return PreviewContent::Binary {
            summary: format!("Arquivo binário/mídia ({size_kb:.1} KiB)"),
        };
    }
    if meta.len() > MAX_FILE_BYTES {
        return PreviewContent::Binary {
            summary: format!(
                "Arquivo grande ({:.1} MiB) — abra para visualizar.",
                meta.len() as f64 / (1024.0 * 1024.0)
            ),
        };
    }
    let Ok(file) = fs::File::open(path) else {
        return PreviewContent::Error("Não foi possível abrir o arquivo.".to_owned());
    };
    use std::io::Read;
    let mut bytes = Vec::with_capacity(meta.len().min(PREVIEW_MAX_BYTES) as usize);
    if file
        .take(PREVIEW_MAX_BYTES)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return PreviewContent::Error("Erro ao ler conteúdo para prévia.".to_owned());
    }
    match decode_text_bytes(&bytes) {
        Ok((text, _)) => PreviewContent::Text { text, language },
        Err(()) => PreviewContent::Binary {
            summary: "Arquivo binário — abra para visualizar informações.".to_owned(),
        },
    }
}

struct DiskSymbolJob {
    file_index: usize,
    path: PathBuf,
    language: &'static str,
    priority: u8,
}

fn is_build_output_rel_path(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    lower.starts_with("bin\\")
        || lower.starts_with("bin/")
        || lower.contains("\\bin\\")
        || lower.contains("/bin/")
        || lower.starts_with("build\\")
        || lower.starts_with("build/")
        || lower.starts_with("out\\")
        || lower.starts_with("out/")
        || lower.starts_with("dist\\")
        || lower.starts_with("dist/")
}

fn build_palette_index_for_scope(
    scope: &SearchScope,
    open_docs: &[Document],
    projects: &[FileNode],
    include_sample_demo: bool,
) -> (PaletteIndex, Vec<DiskSymbolJob>) {
    let mut files: Vec<PaletteFileEntry> = Vec::new();
    let mut symbols: Vec<PaletteSymbolEntry> = Vec::new();
    let mut seen_disk_keys: HashSet<String> = HashSet::new();
    let mut disk_jobs: Vec<DiskSymbolJob> = Vec::new();

    let mut push_in_memory_file_and_symbols =
        |entry: PaletteFileEntry, source_text: Option<&str>| {
            let file_index = files.len();
            let mut primary_class_line = None;
            if is_code_language_for_symbols(entry.language)
                && let Some(text) = source_text
            {
                let extracted = extract_symbols_from_source(entry.language, text);
                for sym in extracted {
                    if primary_class_line.is_none()
                        && matches!(sym.kind, PaletteSymbolKind::Class(_))
                    {
                        primary_class_line = Some(sym.line);
                    }
                    symbols.push(PaletteSymbolEntry {
                        name: sym.name,
                        display_title: sym.display_title,
                        detail: sym.detail,
                        kind: sym.kind,
                        file_index,
                        line: sym.line,
                    });
                }
            }
            let mut entry = entry;
            entry.primary_class_line = primary_class_line;
            files.push(entry);
        };

    let multi_project_scope = matches!(scope, SearchScope::Global | SearchScope::Cluster { .. });

    // 1. Documentos abertos que pertencem ao escopo (já estão em memória — 0 I/O)
    for doc in open_docs {
        let include = match (scope, &doc.path) {
            (SearchScope::Global, _) => true,
            (SearchScope::Sample, None) => true,
            (SearchScope::Standalone { doc_id, .. }, _) => doc.id == *doc_id,
            (SearchScope::Project { root, .. }, Some(doc_path)) => {
                path_starts_with_ci(&jvm_safe_path(doc_path), root)
            }
            (SearchScope::Cluster { roots, .. }, Some(doc_path)) => {
                let doc_key = normalized_path_key(doc_path);
                roots.iter().any(|root| {
                    normalized_key_is_same_or_descendant(&normalized_path_key(root), &doc_key)
                })
            }
            _ => false,
        };
        if !include {
            continue;
        }
        let display_path = match (scope, &doc.path) {
            (SearchScope::Project { root, .. }, Some(p)) => relative_project_path(root, p),
            (SearchScope::Global | SearchScope::Cluster { .. }, Some(p)) => {
                format_project_display_path(p, projects)
            }
            (SearchScope::Global, None) => {
                format!("orbit-demo\\{}", sample_relative_path(&doc.name))
            }
            (_, None) => sample_relative_path(&doc.name),
            (_, Some(_)) => doc.name.clone(),
        };
        if let Some(p) = &doc.path {
            seen_disk_keys.insert(normalized_path_key(p));
        }
        let language = doc.language();
        let entry = PaletteFileEntry {
            file_name: doc.name.clone(),
            display_path,
            target: PaletteFileTarget::OpenDoc(doc.id),
            is_open: true,
            is_sample: doc.path.is_none(),
            language,
            icon: file_icon_for_name(&doc.name),
            primary_class_line: None,
        };
        push_in_memory_file_and_symbols(entry, Some(&doc.text));
    }

    // 2. Exemplos padrão somente quando o demo está ativo no workspace e no escopo Sample ou sem projetos em disco
    if include_sample_demo
        && (matches!(scope, SearchScope::Sample)
            || (matches!(scope, SearchScope::Global) && projects.is_empty()))
    {
        for sample_name in ["Main.java", "Greeter.java", "pom.xml"] {
            let already_open = open_docs
                .iter()
                .any(|d| d.path.is_none() && d.name == sample_name);
            if already_open {
                continue;
            }
            let display_path = if matches!(scope, SearchScope::Global) {
                format!("orbit-demo\\{}", sample_relative_path(sample_name))
            } else {
                sample_relative_path(sample_name)
            };
            let entry = PaletteFileEntry {
                file_name: sample_name.to_owned(),
                display_path,
                target: PaletteFileTarget::Sample(sample_name),
                is_open: false,
                is_sample: true,
                language: language_for_file_name(sample_name),
                icon: file_icon_for_name(sample_name),
                primary_class_line: None,
            };
            push_in_memory_file_and_symbols(entry, Some(sample_text(sample_name)));
        }
    }

    // 3. Arquivos em disco do projeto atual, do cluster atual ou de todos os projetos no modo Global
    //    Nenhum arquivo em disco é lido na thread da UI; os caminhos já estão na árvore em memória.
    let scoped_projects: Vec<&FileNode> = match scope {
        SearchScope::Project { root, .. } => {
            let root_key = normalized_path_key(root);
            projects
                .iter()
                .filter(|p| {
                    let p_key = normalized_path_key(&p.path);
                    same_normalized_path(&p.path, root)
                        || normalized_key_is_same_or_descendant(&root_key, &p_key)
                })
                .collect()
        }
        SearchScope::Cluster { roots, .. } => {
            let root_keys: HashSet<String> = roots.iter().map(|r| normalized_path_key(r)).collect();
            projects
                .iter()
                .filter(|p| root_keys.contains(&normalized_path_key(&p.path)))
                .collect()
        }
        SearchScope::Global => projects.iter().collect(),
        SearchScope::Sample | SearchScope::Standalone { .. } | SearchScope::NoCluster { .. } => {
            Vec::new()
        }
    };

    for root in scoped_projects {
        let mut paths = Vec::new();
        collect_paths(root, &mut paths);
        for path in paths {
            if seen_disk_keys.contains(&normalized_path_key(&path)) {
                continue;
            }
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| clean_display_path(&path));
            let rel = relative_project_path(&root.path, &path);
            let display_path = if multi_project_scope {
                format!("{}\\{}", root.name, rel)
            } else {
                rel.clone()
            };
            let language = language_for_file_name(&file_name);
            let file_index = files.len();

            if is_code_language_for_symbols(language) && !is_build_output_rel_path(&rel) {
                let lower_rel = rel.to_ascii_lowercase();
                let priority = if lower_rel.contains("src\\") || lower_rel.contains("src/") {
                    2
                } else {
                    1
                };
                disk_jobs.push(DiskSymbolJob {
                    file_index,
                    path: path.clone(),
                    language,
                    priority,
                });
            }

            files.push(PaletteFileEntry {
                icon: file_icon_for_name(&file_name),
                file_name,
                display_path,
                target: PaletteFileTarget::Disk(path),
                is_open: false,
                is_sample: false,
                language,
                primary_class_line: None,
            });
        }
    }

    (
        PaletteIndex {
            scope: scope.clone(),
            files,
            symbols,
        },
        disk_jobs,
    )
}

fn read_small_code_file(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_SYMBOL_FILE_BYTES {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    if text.contains('\0') {
        return None;
    }
    Some(text)
}

fn build_palette_results(index: &PaletteIndex, raw_query: &str) -> Vec<PaletteResultItem> {
    let query = raw_query.trim();
    let has_query = !query.is_empty();

    // 1. ARQUIVOS (com nome parecido na mesma ordem das letras)
    let mut scored_files: Vec<(i32, usize, PaletteResultItem)> = Vec::new();
    let mut matched_file_stems: HashSet<String> = HashSet::new();

    for (file_idx, file) in index.files.iter().enumerate() {
        let match_res = if !has_query {
            Some((0, Vec::new()))
        } else if let Some((score, positions)) = subsequence_match(query, &file.file_name) {
            Some((score + 5_000, positions))
        } else if let Some((score, _)) = subsequence_match(query, &file.display_path) {
            Some((score, Vec::new()))
        } else {
            None
        };

        let Some((mut score, match_positions)) = match_res else {
            continue;
        };

        if file.is_open {
            score += 400;
        }
        let lower_path = file.display_path.to_ascii_lowercase();
        if lower_path.contains("src\\") || lower_path.contains("src/") {
            score += 250;
        } else if lower_path.starts_with("bin\\")
            || lower_path.starts_with("bin/")
            || lower_path.contains("\\bin\\")
            || lower_path.contains("/bin/")
            || lower_path.starts_with("build\\")
            || lower_path.starts_with("out\\")
        {
            score -= 220;
        }

        if let Some(stem) = Path::new(&file.file_name)
            .file_stem()
            .and_then(|s| s.to_str())
        {
            matched_file_stems.insert(stem.to_ascii_lowercase());
        }

        let badge = if file.is_sample && file.is_open {
            Some("exemplo · aberto".to_owned())
        } else if file.is_sample {
            Some("exemplo".to_owned())
        } else if file.is_open {
            Some("aberto".to_owned())
        } else {
            None
        };

        scored_files.push((
            score,
            file_idx,
            PaletteResultItem {
                section: PaletteSection::Files,
                title: file.file_name.clone(),
                subtitle: file.display_path.clone(),
                badge,
                kind_label: language_display_name(file.language),
                icon: file.icon.0,
                icon_color: file.icon.1,
                file_index: file_idx,
                line: None,
                match_positions,
            },
        ));
    }

    scored_files.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.2.subtitle.len().cmp(&b.2.subtitle.len()))
            .then_with(|| a.2.title.to_lowercase().cmp(&b.2.title.to_lowercase()))
            .then_with(|| a.1.cmp(&b.1))
    });
    scored_files.truncate(MAX_FILES_PER_SEARCH);

    let mut out: Vec<PaletteResultItem> = scored_files.into_iter().map(|x| x.2).collect();
    if !has_query {
        return out;
    }

    // 2. CLASSES / 3. MÉTODOS / 4. VARIÁVEIS
    let mut scored_classes: Vec<(i32, usize, PaletteResultItem)> = Vec::new();
    let mut scored_methods: Vec<(i32, usize, PaletteResultItem)> = Vec::new();
    let mut scored_vars: Vec<(i32, usize, PaletteResultItem)> = Vec::new();

    for (sym_idx, sym) in index.symbols.iter().enumerate() {
        let Some((score, match_positions)) = subsequence_match(query, &sym.name) else {
            continue;
        };
        let Some(file) = index.files.get(sym.file_index) else {
            continue;
        };

        match sym.kind {
            PaletteSymbolKind::Class(ck) => {
                // Evita duplicar exatamente a classe principal quando o arquivo de mesmo nome já está em Arquivos
                if matched_file_stems.contains(&sym.name.to_ascii_lowercase())
                    && file
                        .file_name
                        .split('.')
                        .next()
                        .is_some_and(|stem| stem.eq_ignore_ascii_case(&sym.name))
                {
                    continue;
                }
                let (icon, icon_color) = ck.icon();
                scored_classes.push((
                    score,
                    sym_idx,
                    PaletteResultItem {
                        section: PaletteSection::Classes,
                        title: sym.display_title.clone(),
                        subtitle: format!("{}:{}", file.display_path, sym.line),
                        badge: if sym.detail.is_empty() {
                            None
                        } else {
                            Some(sym.detail.clone())
                        },
                        kind_label: ck.label(),
                        icon,
                        icon_color,
                        file_index: sym.file_index,
                        line: Some(sym.line),
                        match_positions,
                    },
                ));
            }
            PaletteSymbolKind::Method => {
                scored_methods.push((
                    score,
                    sym_idx,
                    PaletteResultItem {
                        section: PaletteSection::Methods,
                        title: sym.display_title.clone(),
                        subtitle: format!("{}:{}", file.display_path, sym.line),
                        badge: if sym.detail.is_empty() {
                            None
                        } else {
                            Some(sym.detail.clone())
                        },
                        kind_label: "Método",
                        icon: Icon::SymbolMethod,
                        icon_color: Color32::from_rgb(176, 152, 240),
                        file_index: sym.file_index,
                        line: Some(sym.line),
                        match_positions,
                    },
                ));
            }
            PaletteSymbolKind::Variable => {
                scored_vars.push((
                    score,
                    sym_idx,
                    PaletteResultItem {
                        section: PaletteSection::Variables,
                        title: sym.display_title.clone(),
                        subtitle: format!("{}:{}", file.display_path, sym.line),
                        badge: if sym.detail.is_empty() {
                            None
                        } else {
                            Some(sym.detail.clone())
                        },
                        kind_label: "Variável",
                        icon: Icon::SymbolVariable,
                        icon_color: Color32::from_rgb(122, 198, 245),
                        file_index: sym.file_index,
                        line: Some(sym.line),
                        match_positions,
                    },
                ));
            }
        }
    }

    let sort_symbols = |list: &mut Vec<(i32, usize, PaletteResultItem)>, cap: usize| {
        list.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.2.title.len().cmp(&b.2.title.len()))
                .then_with(|| a.2.title.to_lowercase().cmp(&b.2.title.to_lowercase()))
                .then_with(|| a.1.cmp(&b.1))
        });
        list.truncate(cap);
    };

    sort_symbols(&mut scored_classes, MAX_CLASSES_PER_SEARCH);
    sort_symbols(&mut scored_methods, MAX_METHODS_PER_SEARCH);
    sort_symbols(&mut scored_vars, MAX_VARIABLES_PER_SEARCH);

    out.extend(scored_classes.into_iter().map(|x| x.2));
    out.extend(scored_methods.into_iter().map(|x| x.2));
    out.extend(scored_vars.into_iter().map(|x| x.2));
    out
}

fn language_display_name(lang: &str) -> &'static str {
    match lang {
        "java" => "Java",
        "xml" => "XML",
        "json" => "JSON",
        "rs" => "Rust",
        "md" => "Markdown",
        "toml" => "TOML",
        "yaml" => "YAML",
        "html" => "HTML",
        "css" => "CSS",
        "js" => "JavaScript",
        "ts" => "TypeScript",
        "py" => "Python",
        "c" | "h" => "C",
        "cpp" => "C++",
        "sh" => "Shell",
        _ => "Arquivo",
    }
}

/// Faz matching por subsequência (mesmas letras na mesma ordem, case-insensitive)
/// e retorna `(pontuação, índices_de_caracteres_combinados)`.
pub(super) fn subsequence_match(query: &str, candidate: &str) -> Option<(i32, Vec<usize>)> {
    let q_chars: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect();
    if q_chars.is_empty() {
        return Some((0, Vec::new()));
    }
    let cand_orig: Vec<char> = candidate.chars().collect();
    let cand_lower: Vec<char> = cand_orig
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();

    if cand_lower.len() < q_chars.len() {
        return None;
    }

    let q_str: String = q_chars.iter().collect();
    let cand_str: String = cand_lower.iter().collect();
    let stem_lower = Path::new(candidate)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    let mut best: Option<(i32, Vec<usize>)> = None;

    for start in 0..cand_lower.len() {
        if cand_lower[start] != q_chars[0] {
            continue;
        }
        let mut positions = Vec::with_capacity(q_chars.len());
        positions.push(start);
        let mut qi = 1usize;
        let mut ci = start + 1;
        while qi < q_chars.len() && ci < cand_lower.len() {
            if cand_lower[ci] == q_chars[qi] {
                positions.push(ci);
                qi += 1;
            }
            ci += 1;
        }
        if qi != q_chars.len() {
            break;
        }

        let mut score = 100i32;
        if cand_str == q_str {
            score += 10_000;
        } else if !stem_lower.is_empty() && stem_lower == q_str {
            score += 8_000;
        } else if cand_str.starts_with(&q_str) {
            score += 4_000;
        } else if cand_str.contains(&q_str) {
            score += 2_000;
        }

        score -= (start as i32) * 2;
        score -= cand_orig.len() as i32;

        for (k, &pos) in positions.iter().enumerate() {
            if is_word_boundary(&cand_orig, pos) {
                score += 45;
            }
            if k > 0 {
                let prev = positions[k - 1];
                if pos == prev + 1 {
                    score += 30;
                } else {
                    score -= ((pos - prev - 1) as i32) * 3;
                }
            }
        }

        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, positions));
        }
    }

    best
}

fn is_word_boundary(chars: &[char], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = chars[idx - 1];
    let curr = chars[idx];
    matches!(prev, '_' | '-' | '.' | '/' | '\\' | ' ')
        || (prev.is_lowercase() && curr.is_uppercase())
}

fn build_highlighted_job(
    text: &str,
    match_positions: &[usize],
    font_id: FontId,
    normal_color: Color32,
    highlight_color: Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut current = String::new();
    let mut current_hl = false;

    for (idx, ch) in text.chars().enumerate() {
        let is_hl = match_positions.contains(&idx);
        if idx > 0 && is_hl != current_hl && !current.is_empty() {
            job.append(
                &current,
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    color: if current_hl {
                        highlight_color
                    } else {
                        normal_color
                    },
                    ..Default::default()
                },
            );
            current.clear();
        }
        current_hl = is_hl;
        current.push(ch);
    }
    if !current.is_empty() {
        job.append(
            &current,
            0.0,
            egui::TextFormat {
                font_id,
                color: if current_hl {
                    highlight_color
                } else {
                    normal_color
                },
                ..Default::default()
            },
        );
    }
    job
}

fn truncate_left_for_width(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars || max_chars <= 3 {
        return text.to_owned();
    }
    let skip = count - (max_chars - 1);
    let tail: String = text.chars().skip(skip).collect();
    format!("…{tail}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ScopeKind {
    Class,
    Method,
    Other,
}

/// Extrai classes, métodos e variáveis de um arquivo de código-fonte preservando os números de linha (1-based).
fn extract_symbols_from_source(language: &str, source: &str) -> Vec<ExtractedSymbol> {
    if language == "py" {
        return extract_python_symbols(source);
    }
    extract_c_like_symbols(language, source)
}

fn strip_comments_and_strings_preserving_lines(source: &str, hash_comments: bool) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if hash_comments && ch == '#' {
            for c in chars.by_ref() {
                if c == '\n' {
                    out.push('\n');
                    break;
                }
            }
            continue;
        }
        if !hash_comments && ch == '/' {
            if let Some(&'/') = chars.peek() {
                chars.next();
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            } else if let Some(&'*') = chars.peek() {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\n' {
                        out.push('\n');
                    } else if c == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
        }
        if ch == '"' || ch == '\'' || ch == '`' {
            let quote = ch;
            out.push(' ');
            while let Some(c) = chars.next() {
                if c == '\n' {
                    out.push('\n');
                    if quote != '`' {
                        break;
                    }
                } else if c == '\\' {
                    if let Some(escaped) = chars.next()
                        && escaped == '\n'
                    {
                        out.push('\n');
                    }
                } else if c == quote {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn extract_c_like_symbols(language: &str, source: &str) -> Vec<ExtractedSymbol> {
    let cleaned = strip_comments_and_strings_preserving_lines(source, false);
    let mut out = Vec::new();
    let mut scopes: Vec<(usize, ScopeKind)> = Vec::new();
    let mut depth = 0usize;
    let mut paren_depth = 0usize;
    let mut stmt = String::new();
    let mut stmt_line = 1usize;
    let mut current_line = 1usize;

    let chars = cleaned.chars();
    for ch in chars {
        if ch == '\n' {
            current_line += 1;
            if !stmt.is_empty() && !stmt.ends_with(' ') {
                stmt.push(' ');
            }
            continue;
        }

        if ch == '(' {
            paren_depth += 1;
            if stmt.is_empty() {
                stmt_line = current_line;
            }
            stmt.push(ch);
            continue;
        }
        if ch == ')' {
            paren_depth = paren_depth.saturating_sub(1);
            if stmt.is_empty() {
                stmt_line = current_line;
            }
            stmt.push(ch);
            continue;
        }

        if paren_depth == 0 && (ch == '{' || ch == ';') {
            let opens_block = ch == '{';
            let trimmed = stmt.trim();
            if !trimmed.is_empty() {
                let in_class = matches!(scopes.last(), Some((_, ScopeKind::Class)));
                let in_method = scopes.iter().any(|(_, k)| *k == ScopeKind::Method);
                let new_scope = analyze_c_like_statement(
                    language,
                    trimmed,
                    stmt_line,
                    opens_block,
                    depth,
                    in_class,
                    in_method,
                    &mut out,
                );
                if opens_block {
                    depth += 1;
                    scopes.push((depth, new_scope));
                }
            } else if opens_block {
                depth += 1;
                scopes.push((depth, ScopeKind::Other));
            }
            stmt.clear();
            continue;
        }

        if ch == '}' {
            stmt.clear();
            if let Some((scope_depth, _)) = scopes.last()
                && *scope_depth == depth
            {
                scopes.pop();
            }
            depth = depth.saturating_sub(1);
            continue;
        }

        if stmt.is_empty() && ch.is_whitespace() {
            continue;
        }
        if stmt.is_empty() {
            stmt_line = current_line;
        }
        if ch.is_whitespace() {
            if !stmt.ends_with(' ') {
                stmt.push(' ');
            }
        } else {
            stmt.push(ch);
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn analyze_c_like_statement(
    language: &str,
    stmt: &str,
    line: usize,
    opens_block: bool,
    depth: usize,
    in_class: bool,
    in_method: bool,
    out: &mut Vec<ExtractedSymbol>,
) -> ScopeKind {
    let cleaned = strip_leading_annotations(stmt);
    if cleaned.is_empty() {
        return ScopeKind::Other;
    }

    // 1. Declarações de classes / interfaces / records / enums / structs / traits
    if opens_block
        && let Some((class_kind, name, record_params)) = detect_type_declaration(language, &cleaned)
    {
        out.push(ExtractedSymbol {
            name: name.clone(),
            display_title: name,
            detail: class_kind.label().to_owned(),
            kind: PaletteSymbolKind::Class(class_kind),
            line,
        });
        if let Some(params) = record_params {
            extract_param_variables(&params, line, out);
        }
        return ScopeKind::Class;
    }

    // 2. Métodos / Funções
    let can_be_method = match language {
        "java" => in_class || depth > 0,
        "rs" | "js" | "ts" | "c" | "cpp" | "h" => true,
        _ => false,
    };
    if can_be_method
        && let Some((name, sig, is_method_body)) =
            detect_method_declaration(language, &cleaned, opens_block, in_class)
    {
        out.push(ExtractedSymbol {
            name: name.clone(),
            display_title: format!("{name}{sig}"),
            detail: String::new(),
            kind: PaletteSymbolKind::Method,
            line,
        });
        return if is_method_body {
            ScopeKind::Method
        } else {
            ScopeKind::Other
        };
    }

    // 3. Variáveis (campos de classe ou variáveis locais)
    if !opens_block {
        match language {
            "rs" => extract_rust_variables(&cleaned, line, out),
            "js" | "ts" => extract_js_variables(&cleaned, line, out),
            _ => {
                if in_class || in_method || depth == 0 {
                    extract_java_like_variables(&cleaned, line, out);
                }
            }
        }
    }

    ScopeKind::Other
}

fn strip_leading_annotations(stmt: &str) -> String {
    let mut s = stmt.trim();
    loop {
        if s.starts_with("@interface") {
            break;
        }
        if let Some(rest) = s.strip_prefix('@') {
            let mut idx = 0usize;
            for (i, ch) in rest.char_indices() {
                if is_ident_char(ch) || ch == '.' {
                    idx = i + ch.len_utf8();
                } else {
                    break;
                }
            }
            let after_name = rest[idx..].trim_start();
            if let Some(after_paren) = after_name.strip_prefix('(') {
                let mut depth = 1usize;
                let mut end = after_paren.len();
                for (i, ch) in after_paren.char_indices() {
                    match ch {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                end = i + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                s = after_paren[end..].trim_start();
            } else {
                s = after_name;
            }
        } else {
            break;
        }
    }
    s.to_owned()
}

fn detect_type_declaration(
    language: &str,
    stmt: &str,
) -> Option<(ClassKind, String, Option<String>)> {
    let tokens = tokenize_words_and_punct(stmt);
    if tokens.iter().any(|t| t == "new" || t == "=") {
        return None;
    }
    for (idx, tok) in tokens.iter().enumerate() {
        let kind = match (language, tok.as_str()) {
            ("java", "class") => Some(ClassKind::Class),
            ("java", "interface") | ("java", "@interface") => Some(ClassKind::Interface),
            ("java", "record") => Some(ClassKind::Record),
            ("java", "enum") => Some(ClassKind::Enum),
            ("rs", "struct") => Some(ClassKind::Class),
            ("rs", "enum") => Some(ClassKind::Enum),
            ("rs", "trait") => Some(ClassKind::Interface),
            ("js" | "ts", "class") => Some(ClassKind::Class),
            ("js" | "ts", "interface") => Some(ClassKind::Interface),
            ("js" | "ts", "enum") => Some(ClassKind::Enum),
            ("c" | "cpp" | "h", "class") | ("c" | "cpp" | "h", "struct") => Some(ClassKind::Class),
            ("c" | "cpp" | "h", "enum") => Some(ClassKind::Enum),
            _ => None,
        };
        if let Some(ck) = kind
            && let Some(name) = tokens.get(idx + 1)
            && is_identifier(name)
        {
            let record_params = if ck == ClassKind::Record {
                extract_first_paren_group(stmt)
            } else {
                None
            };
            return Some((ck, name.clone(), record_params));
        }
    }
    None
}

fn detect_method_declaration(
    language: &str,
    stmt: &str,
    opens_block: bool,
    in_class: bool,
) -> Option<(String, String, bool)> {
    if !opens_block && !(language == "java" && in_class) {
        return None;
    }
    let trimmed = stmt.trim();
    if trimmed.starts_with("package ")
        || trimmed.starts_with("import ")
        || trimmed.starts_with("return ")
        || trimmed.starts_with("throw ")
        || trimmed.starts_with("new ")
        || trimmed.starts_with("else ")
    {
        return None;
    }

    if language == "rs" {
        let tokens = tokenize_words_and_punct(trimmed);
        if let Some(pos) = tokens.iter().position(|t| t == "fn")
            && let Some(name) = tokens.get(pos + 1)
            && is_identifier(name)
        {
            let sig = extract_paren_signature(trimmed, name).unwrap_or_else(|| "()".to_owned());
            return Some((name.clone(), sig, opens_block));
        }
        return None;
    }

    if matches!(language, "js" | "ts") && !in_class && !trimmed.contains("function ") {
        return None;
    }

    let paren_open = find_top_level_paren(trimmed)?;
    let before_paren = trimmed[..paren_open].trim();
    if before_paren.is_empty()
        || before_paren.contains('=')
        || before_paren.contains('.')
        || before_paren.contains("->")
        || before_paren.contains("::")
    {
        return None;
    }

    let cleaned_before = strip_angle_brackets(before_paren);
    let words: Vec<&str> = cleaned_before.split_whitespace().collect();
    let method_name = (*words.last()?)
        .trim_end_matches(|c: char| !is_ident_char(c))
        .trim_start_matches(|c: char| !is_ident_char(c));
    if !is_identifier(method_name) || is_control_or_expr_keyword(method_name) {
        return None;
    }
    if words
        .iter()
        .any(|w| matches!(*w, "new" | "return" | "throw" | "yield" | "case"))
    {
        return None;
    }

    // Em Java fora de cabeçalho de método, chamadas/abstract devem ter ou abertura `{` ou retorno/modificador
    if !opens_block && words.len() < 2 {
        return None;
    }

    let close_paren = find_matching_paren(trimmed, paren_open)?;
    let raw_params = trimmed[paren_open + 1..close_paren].trim();
    let compact_params = if raw_params.is_empty() {
        "()".to_owned()
    } else if raw_params.len() > 28 {
        format!("({}…)", raw_params[..26].trim_end())
    } else {
        format!("({raw_params})")
    };

    Some((method_name.to_owned(), compact_params, opens_block))
}

fn extract_java_like_variables(stmt: &str, line: usize, out: &mut Vec<ExtractedSymbol>) {
    let trimmed = stmt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("package ")
        || trimmed.starts_with("import ")
        || trimmed.starts_with("return")
        || trimmed.starts_with("throw")
        || trimmed.starts_with("break")
        || trimmed.starts_with("continue")
        || trimmed.starts_with("assert")
        || trimmed.starts_with("yield")
        || trimmed.starts_with("super")
        || trimmed.starts_with("this")
        || trimmed.starts_with("delete")
    {
        return;
    }

    // Divide múltiplas declarações separadas por vírgula no nível superior (ex: int a = 1, b = 2;)
    let parts = split_top_level_commas(trimmed);
    let mut base_type: Option<String> = None;

    for (idx, part) in parts.iter().enumerate() {
        let lhs = part.split('=').next().unwrap_or(part).trim();
        if lhs.is_empty() || lhs.contains('(') || lhs.contains('.') || lhs.contains("->") {
            if idx == 0 {
                return;
            }
            continue;
        }
        let no_generics = strip_angle_brackets(lhs);
        let tokens: Vec<&str> = no_generics
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .collect();
        if idx == 0 {
            if tokens.len() < 2 {
                return;
            }
            let Some(&last) = tokens.last() else {
                return;
            };
            let var_name = last.trim_end_matches("[]").trim();
            if !is_identifier(var_name) || is_control_or_expr_keyword(var_name) {
                return;
            }
            let type_tokens: Vec<&str> = tokens[..tokens.len() - 1]
                .iter()
                .copied()
                .filter(|t| !is_java_modifier(t))
                .collect();
            if type_tokens.is_empty() {
                return;
            }
            let type_str = type_tokens.join(" ");
            if is_control_or_expr_keyword(&type_str) {
                return;
            }
            base_type = Some(type_str.clone());
            out.push(ExtractedSymbol {
                name: var_name.to_owned(),
                display_title: var_name.to_owned(),
                detail: format!(": {type_str}"),
                kind: PaletteSymbolKind::Variable,
                line,
            });
        } else if let Some(type_str) = &base_type
            && tokens.len() == 1
        {
            let var_name = tokens[0].trim_end_matches("[]").trim();
            if is_identifier(var_name) && !is_control_or_expr_keyword(var_name) {
                out.push(ExtractedSymbol {
                    name: var_name.to_owned(),
                    display_title: var_name.to_owned(),
                    detail: format!(": {type_str}"),
                    kind: PaletteSymbolKind::Variable,
                    line,
                });
            }
        }
    }
}

fn extract_param_variables(params: &str, line: usize, out: &mut Vec<ExtractedSymbol>) {
    for part in split_top_level_commas(params) {
        let no_generics = strip_angle_brackets(part.trim());
        let tokens: Vec<&str> = no_generics.split_whitespace().collect();
        if tokens.len() >= 2
            && let Some(&name) = tokens.last()
            && is_identifier(name)
        {
            let type_str = tokens[..tokens.len() - 1].join(" ");
            out.push(ExtractedSymbol {
                name: name.to_owned(),
                display_title: name.to_owned(),
                detail: format!(": {type_str}"),
                kind: PaletteSymbolKind::Variable,
                line,
            });
        }
    }
}

fn extract_rust_variables(stmt: &str, line: usize, out: &mut Vec<ExtractedSymbol>) {
    let trimmed = stmt.trim();
    if let Some(rest) = trimmed.strip_prefix("let ") {
        let rest = rest
            .trim_start()
            .strip_prefix("mut ")
            .unwrap_or(rest)
            .trim_start();
        let lhs = rest.split('=').next().unwrap_or(rest);
        let name = lhs.split(':').next().unwrap_or(lhs).trim();
        if is_identifier(name) {
            let ty = lhs
                .split(':')
                .nth(1)
                .map(|t| format!(": {}", t.trim()))
                .unwrap_or_default();
            out.push(ExtractedSymbol {
                name: name.to_owned(),
                display_title: name.to_owned(),
                detail: ty,
                kind: PaletteSymbolKind::Variable,
                line,
            });
        }
    } else if let Some(rest) = trimmed
        .strip_prefix("const ")
        .or_else(|| trimmed.strip_prefix("pub const "))
        .or_else(|| trimmed.strip_prefix("static "))
        .or_else(|| trimmed.strip_prefix("pub static "))
    {
        let rest = rest
            .trim_start()
            .strip_prefix("mut ")
            .unwrap_or(rest)
            .trim_start();
        let name = rest.split(':').next().unwrap_or(rest).trim();
        if is_identifier(name) {
            out.push(ExtractedSymbol {
                name: name.to_owned(),
                display_title: name.to_owned(),
                detail: String::new(),
                kind: PaletteSymbolKind::Variable,
                line,
            });
        }
    }
}

fn extract_js_variables(stmt: &str, line: usize, out: &mut Vec<ExtractedSymbol>) {
    let trimmed = stmt.trim();
    let rest = trimmed
        .strip_prefix("const ")
        .or_else(|| trimmed.strip_prefix("let "))
        .or_else(|| trimmed.strip_prefix("var "))
        .or_else(|| trimmed.strip_prefix("export const "))
        .or_else(|| trimmed.strip_prefix("export let "));
    if let Some(rest) = rest {
        let lhs = rest.split('=').next().unwrap_or(rest);
        let name = lhs.split(':').next().unwrap_or(lhs).trim();
        if is_identifier(name) {
            out.push(ExtractedSymbol {
                name: name.to_owned(),
                display_title: name.to_owned(),
                detail: String::new(),
                kind: PaletteSymbolKind::Variable,
                line,
            });
        }
    }
}

fn extract_python_symbols(source: &str) -> Vec<ExtractedSymbol> {
    let cleaned = strip_comments_and_strings_preserving_lines(source, true);
    let mut out = Vec::new();
    for (idx, line_str) in cleaned.lines().enumerate() {
        let line = idx + 1;
        let trimmed = line_str.trim();
        if let Some(rest) = trimmed.strip_prefix("class ") {
            let name = rest.split(|c: char| !is_ident_char(c)).next().unwrap_or("");
            if is_identifier(name) {
                out.push(ExtractedSymbol {
                    name: name.to_owned(),
                    display_title: name.to_owned(),
                    detail: "Classe".to_owned(),
                    kind: PaletteSymbolKind::Class(ClassKind::Class),
                    line,
                });
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("def ")
            .or_else(|| trimmed.strip_prefix("async def "))
        {
            if let Some(paren) = rest.find('(') {
                let name = rest[..paren].trim();
                let sig = extract_paren_signature(rest, name).unwrap_or_else(|| "()".to_owned());
                if is_identifier(name) {
                    out.push(ExtractedSymbol {
                        name: name.to_owned(),
                        display_title: format!("{name}{sig}"),
                        detail: String::new(),
                        kind: PaletteSymbolKind::Method,
                        line,
                    });
                }
            }
        } else if let Some(eq_idx) = trimmed.find('=')
            && !trimmed[eq_idx..].starts_with("==")
        {
            let lhs = trimmed[..eq_idx].trim();
            let lhs = lhs.strip_prefix("self.").unwrap_or(lhs).trim();
            let name = lhs.split(':').next().unwrap_or(lhs).trim();
            if is_identifier(name) && !is_control_or_expr_keyword(name) {
                out.push(ExtractedSymbol {
                    name: name.to_owned(),
                    display_title: name.to_owned(),
                    detail: String::new(),
                    kind: PaletteSymbolKind::Variable,
                    line,
                });
            }
        }
    }
    out
}

fn tokenize_words_and_punct(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in input.chars() {
        if is_ident_char(ch) || ch == '@' {
            current.push(ch);
        } else {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            if !ch.is_whitespace() {
                tokens.push(ch.to_string());
            }
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn find_top_level_paren(s: &str) -> Option<usize> {
    let mut angle_depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '<' => angle_depth += 1,
            '>' => angle_depth = angle_depth.saturating_sub(1),
            '(' if angle_depth == 0 => return Some(idx),
            _ => {}
        }
    }
    None
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (rel_idx, ch) in s[open_idx..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_idx + rel_idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_first_paren_group(s: &str) -> Option<String> {
    let open = s.find('(')?;
    let close = find_matching_paren(s, open)?;
    Some(s[open + 1..close].trim().to_owned())
}

fn extract_paren_signature(s: &str, name: &str) -> Option<String> {
    let pos = s.find(name)?;
    let after = &s[pos + name.len()..];
    let open_rel = after.find('(')?;
    let close_rel = find_matching_paren(after, open_rel)?;
    let raw = after[open_rel + 1..close_rel].trim();
    if raw.is_empty() {
        Some("()".to_owned())
    } else if raw.len() > 28 {
        Some(format!("({}…)", raw[..26].trim_end()))
    } else {
        Some(format!("({raw})"))
    }
}

fn strip_angle_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '<' => depth += 1,
            '>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    out.push(' ');
                }
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut angle = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '<' => angle += 1,
            '>' => angle = angle.saturating_sub(1),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            ',' if angle == 0 && paren == 0 && bracket == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_alphabetic() || first == '_' || first == '$') && chars.all(is_ident_char)
}

fn is_control_or_expr_keyword(s: &str) -> bool {
    matches!(
        s,
        "if" | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "default"
            | "try"
            | "catch"
            | "finally"
            | "synchronized"
            | "return"
            | "throw"
            | "throws"
            | "new"
            | "assert"
            | "break"
            | "continue"
            | "yield"
            | "super"
            | "this"
            | "instanceof"
            | "class"
            | "interface"
            | "enum"
            | "record"
            | "package"
            | "import"
    )
}

fn is_java_modifier(s: &str) -> bool {
    matches!(
        s,
        "public"
            | "private"
            | "protected"
            | "static"
            | "final"
            | "volatile"
            | "transient"
            | "abstract"
            | "synchronized"
            | "native"
            | "strictfp"
            | "sealed"
            | "non-sealed"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsequence_matches_same_letters_in_order_and_ranks_best() {
        assert!(subsequence_match("kuangli", "KuangLi.json").is_some());
        assert!(subsequence_match("kl", "KuangLi.json").is_some());
        assert!(subsequence_match("kln", "KuangLi.json").is_some());
        assert!(subsequence_match("lk", "KuangLi.json").is_none());

        let (exact_score, _) = subsequence_match("kuangli", "KuangLi.json").unwrap();
        let (sparse_score, _) = subsequence_match("kuangli", "x_k_u_a_n_g_l_i_file.json").unwrap();
        assert!(exact_score > sparse_score);
    }

    #[test]
    fn relative_project_path_strips_windows_verbatim_prefix_and_root() {
        let root = PathBuf::from(r"\\?\C:\Users\vixus\RPGS\RPG_DANTES_MK5 - 3d Done");
        let file = PathBuf::from(
            r"\\?\C:\Users\vixus\RPGS\RPG_DANTES_MK5 - 3d Done\src\main\resources\data\players\KuangLi.json",
        );
        assert_eq!(
            relative_project_path(&root, &file),
            r"src\main\resources\data\players\KuangLi.json"
        );
    }

    #[test]
    fn extract_java_classes_methods_and_variables_ignores_comments_and_controls() {
        let src = r#"package dev.demo;

// class FakeInComment { void fakeMethod() {} }
public class Player {
    private int health = 100, mana = 50;
    private final String title = "void fakeInString()";

    public static class Stats {
        public double critChance;
    }

    public int takeDamage(int amount) {
        var effective = amount - 2;
        if (effective > 0) {
            health -= effective;
        }
        for (int i = 0; i < 3; i++) {
            System.out.println(i);
        }
        return health;
    }
}
"#;
        let symbols = extract_symbols_from_source("java", src);
        let names: Vec<(&str, PaletteSymbolKind)> =
            symbols.iter().map(|s| (s.name.as_str(), s.kind)).collect();

        assert!(names.contains(&("Player", PaletteSymbolKind::Class(ClassKind::Class))));
        assert!(names.contains(&("Stats", PaletteSymbolKind::Class(ClassKind::Class))));
        assert!(names.contains(&("takeDamage", PaletteSymbolKind::Method)));
        assert!(names.contains(&("health", PaletteSymbolKind::Variable)));
        assert!(names.contains(&("mana", PaletteSymbolKind::Variable)));
        assert!(names.contains(&("title", PaletteSymbolKind::Variable)));
        assert!(names.contains(&("critChance", PaletteSymbolKind::Variable)));
        assert!(names.contains(&("effective", PaletteSymbolKind::Variable)));

        assert!(
            !names
                .iter()
                .any(|(n, _)| *n == "FakeInComment" || *n == "fakeMethod" || *n == "fakeInString")
        );
        assert!(
            !names
                .iter()
                .any(|(n, k)| *n == "if" && *k == PaletteSymbolKind::Method)
        );
        assert!(
            !names
                .iter()
                .any(|(n, k)| *n == "for" && *k == PaletteSymbolKind::Method)
        );
        assert!(
            !names
                .iter()
                .any(|(n, k)| *n == "println" && *k == PaletteSymbolKind::Method)
        );
    }

    #[test]
    fn results_order_files_then_classes_then_methods_then_variables() {
        let root_a = PathBuf::from(r"C:\ws\ProjA");
        let root_b = PathBuf::from(r"C:\ws\ProjB");

        let proj_a = FileNode {
            name: "ProjA".to_owned(),
            path: root_a.clone(),
            is_dir: true,
            truncated: false,
            children: vec![FileNode {
                name: "src".to_owned(),
                path: root_a.join("src"),
                is_dir: true,
                truncated: false,
                children: vec![FileNode {
                    name: "Attack.java".to_owned(),
                    path: root_a.join("src").join("Attack.java"),
                    is_dir: false,
                    truncated: false,
                    children: Vec::new(),
                }],
            }],
        };
        let proj_b = FileNode {
            name: "ProjB".to_owned(),
            path: root_b.clone(),
            is_dir: true,
            truncated: false,
            children: vec![FileNode {
                name: "OtherAttack.java".to_owned(),
                path: root_b.join("OtherAttack.java"),
                is_dir: false,
                truncated: false,
                children: Vec::new(),
            }],
        };

        let docs = [Document::sample(
            1,
            "Attack.java",
            "public class Attack { class AttackBonus {} void attackPower() { int attackSpeed = 10; } }",
        )];
        let mut doc_a = docs[0].clone();
        doc_a.path = Some(root_a.join("src").join("Attack.java"));

        let (local_index, _) = build_palette_index_for_scope(
            &SearchScope::Project {
                name: "ProjA".to_owned(),
                root: root_a.clone(),
            },
            &[doc_a.clone()],
            &[proj_a.clone(), proj_b.clone()],
            true,
        );
        assert!(
            local_index
                .files
                .iter()
                .all(|f| !f.file_name.contains("OtherAttack"))
        );
        assert_eq!(local_index.files[0].display_path, r"src\Attack.java");

        let results = build_palette_results(&local_index, "atk");
        let sections: Vec<PaletteSection> = results.iter().map(|r| r.section).collect();
        assert_eq!(
            sections,
            vec![
                PaletteSection::Files,
                PaletteSection::Classes,
                PaletteSection::Methods,
                PaletteSection::Variables,
            ]
        );
        assert_eq!(results[0].title, "Attack.java");
        assert_eq!(results[1].title, "AttackBonus");
        assert_eq!(results[2].title, "attackPower()");
        assert_eq!(results[2].icon, Icon::SymbolMethod);
        assert_eq!(results[3].title, "attackSpeed");
        assert_eq!(results[3].icon, Icon::SymbolVariable);

        // Em modo Global, projetos distintos incluem nome do projeto como prefixo relativo
        let (global_index, disk_jobs) =
            build_palette_index_for_scope(&SearchScope::Global, &[doc_a], &[proj_a, proj_b], true);
        assert_eq!(disk_jobs.len(), 1);
        assert!(
            global_index.files.iter().all(|f| !f.is_sample || f.is_open),
            "exemplos não abertos não devem poluir busca global quando há projetos em disco"
        );
        let global_results = build_palette_results(&global_index, "OtherAttack");
        assert!(
            global_results
                .iter()
                .any(|r| r.section == PaletteSection::Files
                    && r.subtitle == r"ProjB\OtherAttack.java")
        );
    }

    #[test]
    fn palette_ui_and_settings_render_without_panic() {
        let runtime = crate::runtime::ExecutionCoordinator::new(std::sync::Arc::new(|| {}));
        let mut app = BlackHoleApp::new_with_runtime(runtime);
        app.open_palette();
        app.ui.query = "main".to_owned();
        app.ui.settings_open = true;

        let ctx = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280., 800.),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw_input, |ui| {
            let ctx = ui.ctx().clone();
            app.palette_ui(&ctx);
            app.settings_ui(&ctx);
        });
        output.textures_delta.clear();
        assert!(app.ui.palette.index.is_some());
        assert!(!app.ui.palette.preview_cache.is_empty());

        // Garante que a janela da paleta e a prévia não estouram horizontalmente para fora dos 900px esperados
        let palette_win_rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("palette")))
            .expect("palette window rect must exist");
        assert!(
            palette_win_rect.width() <= 920.0,
            "palette window overflowed horizontally: width={}",
            palette_win_rect.width()
        );
    }

    #[test]
    fn search_scope_mode_cycles_with_ctrl_plus_and_ctrl_minus_without_zooming() {
        assert_eq!(SearchScopeMode::Project.next(), SearchScopeMode::Cluster);
        assert_eq!(SearchScopeMode::Cluster.next(), SearchScopeMode::Global);
        assert_eq!(SearchScopeMode::Global.next(), SearchScopeMode::Project);
        assert_eq!(SearchScopeMode::Global.prev(), SearchScopeMode::Cluster);
        assert_eq!(SearchScopeMode::Cluster.prev(), SearchScopeMode::Project);
        assert_eq!(SearchScopeMode::Project.prev(), SearchScopeMode::Global);

        let runtime = crate::runtime::ExecutionCoordinator::new(std::sync::Arc::new(|| {}));
        let mut app = BlackHoleApp::new_with_runtime(runtime);
        app.open_palette();
        assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Project);

        let ctx = egui::Context::default();
        let send_key = |app: &mut BlackHoleApp, key: Key, modifiers: egui::Modifiers| {
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280., 800.),
                )),
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw_input, |ui| {
                let ctx = ui.ctx().clone();
                app.palette_ui(&ctx);
            });
            out.textures_delta.clear();
        };

        // Ctrl + (Equals) -> Cluster
        send_key(&mut app, Key::Equals, egui::Modifiers::CTRL);
        assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Cluster);
        assert_eq!(ctx.zoom_factor(), 1.0);

        // Ctrl + Plus -> Global
        send_key(&mut app, Key::Plus, egui::Modifiers::CTRL);
        assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Global);
        assert_eq!(ctx.zoom_factor(), 1.0);

        // Ctrl + Shift + Plus no último -> volta para o primeiro (Project)
        send_key(
            &mut app,
            Key::Plus,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        );
        assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Project);
        assert_eq!(ctx.zoom_factor(), 1.0);

        // Ctrl - no primeiro -> volta para o último (Global)
        send_key(&mut app, Key::Minus, egui::Modifiers::CTRL);
        assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Global);
        assert_eq!(ctx.zoom_factor(), 1.0);

        // Ctrl - novamente -> volta um (Cluster)
        send_key(&mut app, Key::Minus, egui::Modifiers::CTRL);
        assert_eq!(app.ui.search_scope_mode, SearchScopeMode::Cluster);
        assert_eq!(ctx.zoom_factor(), 1.0);
    }

    #[test]
    fn cluster_search_scope_indexes_only_projects_in_active_cluster() {
        let root_a = PathBuf::from(r"C:\ws\ProjA");
        let root_b = PathBuf::from(r"C:\ws\ProjB");
        let root_c = PathBuf::from(r"C:\ws\ProjC");

        let proj_a = FileNode {
            name: "ProjA".to_owned(),
            path: root_a.clone(),
            is_dir: true,
            truncated: false,
            children: vec![FileNode {
                name: "Alpha.java".to_owned(),
                path: root_a.join("Alpha.java"),
                is_dir: false,
                truncated: false,
                children: Vec::new(),
            }],
        };
        let proj_b = FileNode {
            name: "ProjB".to_owned(),
            path: root_b.clone(),
            is_dir: true,
            truncated: false,
            children: vec![FileNode {
                name: "Beta.java".to_owned(),
                path: root_b.join("Beta.java"),
                is_dir: false,
                truncated: false,
                children: Vec::new(),
            }],
        };
        let proj_c = FileNode {
            name: "ProjC".to_owned(),
            path: root_c.clone(),
            is_dir: true,
            truncated: false,
            children: vec![FileNode {
                name: "Gamma.java".to_owned(),
                path: root_c.join("Gamma.java"),
                is_dir: false,
                truncated: false,
                children: Vec::new(),
            }],
        };

        let scope = SearchScope::Cluster {
            name: "Backend".to_owned(),
            roots: vec![root_a.clone(), root_b.clone()],
        };
        let (index, _) =
            build_palette_index_for_scope(&scope, &[], &[proj_a, proj_b, proj_c], false);
        let names: Vec<&str> = index.files.iter().map(|f| f.file_name.as_str()).collect();
        assert_eq!(names, vec!["Alpha.java", "Beta.java"]);
        assert_eq!(index.files[0].display_path, r"ProjA\Alpha.java");
        assert_eq!(index.files[1].display_path, r"ProjB\Beta.java");

        let no_cluster = SearchScope::NoCluster {
            message: "O projeto atual não pertence a nenhum cluster.",
        };
        let (empty_index, jobs) = build_palette_index_for_scope(&no_cluster, &[], &[], false);
        assert!(empty_index.files.is_empty());
        assert!(jobs.is_empty());
    }
}

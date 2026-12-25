use crate::{
    icons::Icon,
    theme::{ACCENT, SECONDARY, WARNING},
};
use eframe::egui::{self, Color32};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(super) const MAX_FILES_PER_SEARCH: usize = 30;
pub(super) const MAX_CLASSES_PER_SEARCH: usize = 16;
pub(super) const MAX_METHODS_PER_SEARCH: usize = 24;
pub(super) const MAX_VARIABLES_PER_SEARCH: usize = 24;
pub(super) const MAX_INDEXED_CODE_FILES: usize = 1500;
pub(super) const MAX_SYMBOL_FILE_BYTES: u64 = 512 * 1024;
pub(super) const PREVIEW_MAX_BYTES: u64 = 256 * 1024;
pub(super) const PREVIEW_WINDOW_LINES: usize = 36;
pub(super) const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(160);
pub(super) const PREVIEW_CACHE_CAP: usize = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum SearchScopeMode {
    #[default]
    Project,
    Cluster,
    Global,
}

impl SearchScopeMode {
    pub(in crate::app) const ALL: [Self; 3] = [Self::Project, Self::Cluster, Self::Global];

    pub(in crate::app) fn label(self) -> &'static str {
        match self {
            Self::Project => "Projeto",
            Self::Cluster => "Cluster",
            Self::Global => "Global",
        }
    }

    pub(in crate::app) fn description(self) -> &'static str {
        match self {
            Self::Project => "Projeto atual",
            Self::Cluster => "Cluster do projeto atual",
            Self::Global => "Todos os projetos do workspace",
        }
    }

    pub(in crate::app) fn next(self) -> Self {
        match self {
            Self::Project => Self::Cluster,
            Self::Cluster => Self::Global,
            Self::Global => Self::Project,
        }
    }

    pub(in crate::app) fn prev(self) -> Self {
        match self {
            Self::Project => Self::Global,
            Self::Cluster => Self::Project,
            Self::Global => Self::Cluster,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum SearchScope {
    Project { name: String, root: PathBuf },
    Cluster { name: String, roots: Vec<PathBuf> },
    NoCluster { message: &'static str },
    Sample,
    Standalone { doc_id: u64, name: String },
    Global,
}

impl SearchScope {
    pub(super) fn label(&self) -> String {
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
pub(super) enum PaletteFileTarget {
    OpenDoc(u64),
    Sample(&'static str),
    Disk(PathBuf),
}

#[derive(Clone, Debug)]
pub(super) struct PaletteFileEntry {
    pub(super) file_name: String,
    pub(super) display_path: String,
    pub(super) target: PaletteFileTarget,
    pub(super) is_open: bool,
    pub(super) is_sample: bool,
    pub(super) language: &'static str,
    pub(super) icon: (Icon, Color32),
    pub(super) primary_class_line: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClassKind {
    Class,
    Interface,
    Record,
    Enum,
}

impl ClassKind {
    pub(super) fn icon(self) -> (Icon, Color32) {
        match self {
            Self::Class => (Icon::JavaClass, ACCENT),
            Self::Interface => (Icon::JavaInterface, SECONDARY),
            Self::Record => (Icon::JavaRecord, SECONDARY),
            Self::Enum => (Icon::JavaEnum, WARNING),
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Class => "Classe",
            Self::Interface => "Interface",
            Self::Record => "Record",
            Self::Enum => "Enum",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaletteSymbolKind {
    Class(ClassKind),
    Method,
    Variable,
}

#[derive(Clone, Debug)]
pub(super) struct PaletteSymbolEntry {
    pub(super) name: String,
    pub(super) display_title: String,
    pub(super) detail: String,
    pub(super) kind: PaletteSymbolKind,
    pub(super) file_index: usize,
    pub(super) line: usize,
}

#[derive(Clone, Debug)]
pub(super) struct PaletteIndex {
    pub(super) scope: SearchScope,
    pub(super) files: Vec<PaletteFileEntry>,
    pub(super) symbols: Vec<PaletteSymbolEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaletteSection {
    Files,
    Classes,
    Methods,
    Variables,
}

impl PaletteSection {
    pub(super) fn header(self) -> &'static str {
        match self {
            Self::Files => "Arquivos",
            Self::Classes => "Classes",
            Self::Methods => "Métodos",
            Self::Variables => "Variáveis",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct PaletteResultItem {
    pub(super) section: PaletteSection,
    pub(super) title: String,
    pub(super) subtitle: String,
    pub(super) badge: Option<String>,
    pub(super) kind_label: &'static str,
    pub(super) icon: Icon,
    pub(super) icon_color: Color32,
    pub(super) file_index: usize,
    pub(super) line: Option<usize>,
    pub(super) match_positions: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(super) enum PreviewContent {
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
pub(super) struct CachedPreview {
    pub(super) file_index: usize,
    pub(super) content: PreviewContent,
}

pub(super) enum PreviewStatus {
    Ready(PreviewContent),
    Pending(&'static str),
}

pub(super) struct SymbolBatch {
    pub(super) generation: u64,
    pub(super) symbols: Vec<PaletteSymbolEntry>,
    pub(super) primary_class_lines: Vec<(usize, usize)>,
}

#[derive(Default)]
pub(in crate::app) struct PaletteState {
    pub(super) generation: u64,
    pub(super) index: Option<PaletteIndex>,
    pub(super) index_rev: u64,
    pub(super) symbol_rx: Option<mpsc::Receiver<SymbolBatch>>,
    pub(super) cached_results: Vec<PaletteResultItem>,
    pub(super) cached_query: String,
    pub(super) cached_rev: u64,
    pub(super) last_query: String,
    pub(super) last_scope_mode: SearchScopeMode,
    pub(super) selected_idx: usize,
    pub(super) scroll_to_selected: bool,
    pub(super) last_pointer_pos: Option<egui::Pos2>,
    pub(super) preview_cache: Vec<CachedPreview>,
    pub(super) pending_preview_file: Option<(usize, Instant)>,
    pub(super) inflight_preview: Option<(u64, usize)>,
    pub(super) preview_rx: Option<mpsc::Receiver<(u64, usize, PreviewContent)>>,
}

impl PaletteState {
    pub(in crate::app) fn reset_on_open(&mut self) {
        self.invalidate();
        self.selected_idx = 0;
        self.scroll_to_selected = true;
        self.last_pointer_pos = None;
    }

    pub(in crate::app) fn invalidate(&mut self) {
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
pub(super) struct ExtractedSymbol {
    pub(super) name: String,
    pub(super) display_title: String,
    pub(super) detail: String,
    pub(super) kind: PaletteSymbolKind,
    pub(super) line: usize,
}

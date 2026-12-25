use super::explorer::tree::{ExplorerNodeKind, ExplorerSections, default_expanded_nodes};
use super::markdown::{MarkdownCache, MarkdownViewMode};
use super::media::MediaViewerState;
use super::palette::{PaletteState, SearchScopeMode};
use super::samples::{GREETER, MAIN, POM, sample_text};
use super::split::SplitLayout;
use crate::{
    documents::{Document, FileNode, same_normalized_path},
    runtime::{
        CompileDiagnostic, ExecutionCoordinator, InstanceOutputBuffer, InstanceTimingSnapshot,
        RunInstanceId, RunPreflight, RunState,
    },
    settings::{IdePreferences, ShortcutAction},
    workspace::{
        Cluster, ClusterColorPreset, DiscoveredProject, WorkspaceManifest,
        WorkspacePersistenceWorker, WorkspaceProjectRef, WorkspaceStore, WorkspaceSummary,
        WorkspaceTreeWorker, default_cluster_colors,
    },
};
use eframe::egui;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Compact 128-bit + length fingerprint used to invalidate UI text caches without cloning buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct TextFingerprint {
    pub(super) len: usize,
    pub(super) hash_a: u64,
    pub(super) hash_b: u64,
}

impl TextFingerprint {
    pub(super) fn of(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut sip = DefaultHasher::new();
        bytes.len().hash(&mut sip);
        bytes.hash(&mut sip);
        let hash_a = sip.finish();

        let mut fnv: u64 = 0xcbf29ce484222325 ^ (bytes.len() as u64);
        for &byte in bytes {
            fnv ^= u64::from(byte);
            fnv = fnv.wrapping_mul(0x00000100000001b3);
        }

        Self {
            len: bytes.len(),
            hash_a,
            hash_b: fnv,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedLineCount {
    fingerprint: TextFingerprint,
    line_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedCursorPos {
    doc_id: u64,
    fingerprint: TextFingerprint,
    char_index: usize,
    line: usize,
    col: usize,
}

/// Per-document line-count and per-pane cursor Ln/Col caches for the text editor.
#[derive(Clone, Debug, Default)]
pub(super) struct EditorMetricsCache {
    line_counts: HashMap<u64, CachedLineCount>,
    cursor_positions: HashMap<u64, CachedCursorPos>,
    #[cfg(test)]
    cursor_recompute_count: u64,
    #[cfg(test)]
    line_count_recompute_count: u64,
    #[cfg(test)]
    last_gutter_painted_rows: usize,
}

impl EditorMetricsCache {
    pub(super) fn line_count(
        &mut self,
        doc_id: u64,
        text: &str,
        fingerprint: TextFingerprint,
    ) -> usize {
        if let Some(entry) = self.line_counts.get(&doc_id)
            && entry.fingerprint == fingerprint
        {
            return entry.line_count;
        }
        let line_count = text.as_bytes().iter().filter(|&&b| b == b'\n').count() + 1;
        self.line_counts.insert(
            doc_id,
            CachedLineCount {
                fingerprint,
                line_count,
            },
        );
        #[cfg(test)]
        {
            self.line_count_recompute_count += 1;
        }
        line_count
    }

    pub(super) fn cursor_line_col(
        &mut self,
        pane_id: u64,
        doc_id: u64,
        text: &str,
        fingerprint: TextFingerprint,
        char_index: usize,
    ) -> (usize, usize) {
        if let Some(entry) = self.cursor_positions.get(&pane_id)
            && entry.doc_id == doc_id
            && entry.fingerprint == fingerprint
            && entry.char_index == char_index
        {
            return (entry.line, entry.col);
        }
        let mut line = 1usize;
        let mut col = 1usize;
        for ch in text.chars().take(char_index) {
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        self.cursor_positions.insert(
            pane_id,
            CachedCursorPos {
                doc_id,
                fingerprint,
                char_index,
                line,
                col,
            },
        );
        #[cfg(test)]
        {
            self.cursor_recompute_count += 1;
        }
        (line, col)
    }

    pub(super) fn record_cursor_pos(
        &mut self,
        pane_id: u64,
        doc_id: u64,
        fingerprint: TextFingerprint,
        char_index: usize,
        line: usize,
        col: usize,
    ) {
        self.cursor_positions.insert(
            pane_id,
            CachedCursorPos {
                doc_id,
                fingerprint,
                char_index,
                line,
                col,
            },
        );
    }

    #[cfg(test)]
    pub(super) fn set_last_gutter_painted_rows(&mut self, count: usize) {
        self.last_gutter_painted_rows = count;
    }

    pub(super) fn evict_doc(&mut self, doc_id: u64) {
        self.line_counts.remove(&doc_id);
        self.cursor_positions
            .retain(|_, entry| entry.doc_id != doc_id);
    }

    pub(super) fn evict_pane(&mut self, pane_id: u64) {
        self.cursor_positions.remove(&pane_id);
    }

    pub(super) fn clear(&mut self) {
        self.line_counts.clear();
        self.cursor_positions.clear();
        #[cfg(test)]
        {
            self.last_gutter_painted_rows = 0;
        }
    }

    #[cfg(test)]
    pub(super) fn cursor_recompute_count(&self) -> u64 {
        self.cursor_recompute_count
    }

    #[cfg(test)]
    pub(super) fn line_count_recompute_count(&self) -> u64 {
        self.line_count_recompute_count
    }

    #[cfg(test)]
    pub(super) fn last_gutter_painted_rows(&self) -> usize {
        self.last_gutter_painted_rows
    }

    #[cfg(test)]
    pub(super) fn has_doc(&self, doc_id: u64) -> bool {
        self.line_counts.contains_key(&doc_id)
            || self
                .cursor_positions
                .values()
                .any(|entry| entry.doc_id == doc_id)
    }
}

#[derive(Clone, Copy)]
pub(super) enum PendingClose {
    Tab(u64),
    Window,
}

#[derive(Default)]
pub(super) struct TerminalRowGalleyCache {
    pub(super) rev: Option<u64>,
    pub(super) pixels_per_point_bits: u32,
    pub(super) galleys: HashMap<usize, Arc<egui::Galley>>,
}

impl TerminalRowGalleyCache {
    pub(super) fn sync_context(&mut self, rev: Option<u64>, pixels_per_point: f32) {
        let ppp_bits = pixels_per_point.to_bits();
        if self.rev != rev || self.pixels_per_point_bits != ppp_bits {
            self.rev = rev;
            self.pixels_per_point_bits = ppp_bits;
            self.galleys.clear();
        }
    }
}

pub(super) struct TerminalSession {
    pub(super) id: RunInstanceId,
    pub(super) project_name: String,
    pub(super) main_class: String,
    pub(super) build_number: Option<u64>,
    pub(super) pid: Option<u32>,
    pub(super) state: RunState,
    pub(super) stdin_input: String,
    pub(super) focus_stdin: bool,
    pub(super) auto_stdin_sent: bool,
    pub(super) tab_label: String,
    pub(super) meta_left: String,
    pub(super) cached_output: Arc<InstanceOutputBuffer>,
    pub(super) cached_output_rev: Option<u64>,
    pub(super) row_galleys: TerminalRowGalleyCache,
}

impl TerminalSession {
    pub(super) fn format_tab_label(id: RunInstanceId, main_class: &str) -> String {
        let short_main = main_class.rsplit('.').next().unwrap_or(main_class);
        format!("#{id} {short_main}")
    }

    pub(super) fn format_meta_left(
        project_name: &str,
        main_class: &str,
        build_number: Option<u64>,
        pid: Option<u32>,
    ) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(project_name.len() + main_class.len() + 32);
        let _ = write!(out, "{project_name} · {main_class} · ");
        match build_number {
            Some(b) => {
                let _ = write!(out, "Build #{b}");
            }
            None => out.push_str("Build em preparação"),
        }
        if let Some(pid) = pid {
            let _ = write!(out, " · PID {pid}");
        }
        out
    }

    pub(super) fn refresh_labels(&mut self) {
        self.tab_label = Self::format_tab_label(self.id, &self.main_class);
        self.meta_left = Self::format_meta_left(
            &self.project_name,
            &self.main_class,
            self.build_number,
            self.pid,
        );
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(super) struct ExecutionHistoryEntry {
    pub(super) instance_id: RunInstanceId,
    pub(super) project_name: String,
    pub(super) main_class: String,
    pub(super) build_number: Option<u64>,
    pub(super) pid: Option<u32>,
    pub(super) state: RunState,
    pub(super) timing: InstanceTimingSnapshot,
    pub(super) diagnostics: Vec<CompileDiagnostic>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ExplorerSelection {
    pub(super) key: String,
    pub(super) name: String,
    pub(super) kind: ExplorerNodeKind,
    pub(super) disk_path: Option<PathBuf>,
    pub(super) sample_file: Option<&'static str>,
}

impl ExplorerSelection {
    #[allow(dead_code)]
    pub(super) fn cluster_id(&self) -> Option<&str> {
        self.key.strip_prefix("cluster://")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ExplorerClipboard {
    pub(super) name: String,
    pub(super) kind: ExplorerNodeKind,
    pub(super) path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(super) enum ContextSubmenu {
    New,
    Export,
    Delete,
    MoveToCluster,
    ImportCluster,
}

/// Terceiro nível do menu Novo (abre ao lado do submenu Novo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NewNestedSubmenu {
    Java,
    File,
}

#[derive(Clone, Debug)]
pub(super) struct PendingDelete {
    pub(super) name: String,
    pub(super) kind: ExplorerNodeKind,
    pub(super) path: PathBuf,
}

#[derive(Clone, Debug)]
pub(super) struct ExportToast {
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) expires_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NewItemMockKind {
    JavaProject,
    MavenProject,
    Package,
    Class,
    Interface,
    Record,
    Enum,
    FileWithExtension,
    Folder,
    FileOfType(&'static str),
}

#[derive(Clone, Debug)]
pub(super) struct ExplorerContextMenu {
    pub(super) pos: egui::Pos2,
    pub(super) target: Option<ExplorerSelection>,
    pub(super) open_submenu: Option<ContextSubmenu>,
    pub(super) submenu_anchor_y: f32,
    pub(super) open_nested: Option<NewNestedSubmenu>,
    pub(super) nested_anchor_y: f32,
    pub(super) just_opened: bool,
}

/// Estado do editor de código: documentos abertos, abas, divisões de tela e posição do cursor.
pub(super) struct EditorState {
    pub(super) documents: Vec<Document>,
    pub(super) tabs: Vec<u64>,
    pub(super) active: u64,
    pub(super) next_id: u64,
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) pending_jump: Option<(u64, usize, usize)>,
    pub(super) pending_jump_pane: Option<u64>,
    pub(super) layout: SplitLayout,
    pub(super) markdown_modes: HashMap<u64, MarkdownViewMode>,
    pub(super) markdown_cache: MarkdownCache,
    pub(super) metrics_cache: EditorMetricsCache,
    pub(super) media: MediaViewerState,
}

impl EditorState {
    pub(super) fn new_with_samples() -> Self {
        let tabs = vec![1, 2];
        let active = 1;
        Self {
            documents: vec![
                Document::sample(1, "Main.java", MAIN),
                Document::sample(2, "pom.xml", POM),
                Document::sample(3, "Greeter.java", GREETER),
            ],
            layout: SplitLayout::new_with_tabs(tabs.clone(), active, true),
            tabs,
            active,
            next_id: 4,
            line: 1,
            column: 1,
            pending_jump: None,
            pending_jump_pane: None,
            markdown_modes: HashMap::new(),
            markdown_cache: MarkdownCache::default(),
            metrics_cache: EditorMetricsCache::default(),
            media: MediaViewerState::default(),
        }
    }

    pub(super) fn active_index(&self) -> Option<usize> {
        self.documents.iter().position(|d| d.id == self.active)
    }

    pub(super) fn sync_from_layout(&mut self) {
        self.layout.ensure_valid_focus();
        self.tabs = self.layout.all_tab_ids_ordered();
        if let Some(pane) = self.layout.focused_pane() {
            self.active = pane.active;
            self.line = pane.line.max(1);
            self.column = pane.column.max(1);
        } else {
            self.active = 0;
            self.line = 1;
            self.column = 1;
        }
    }

    pub(super) fn activate(&mut self, id: u64) {
        self.layout.ensure_valid_focus();
        let target_pane = self.layout.focused_editor;
        self.activate_in_pane(target_pane, id);
    }

    pub(super) fn activate_in_pane(&mut self, pane_id: u64, id: u64) {
        if let Some(pane) = self.layout.editor_pane_mut(pane_id) {
            pane.activate(id);
            self.layout.focused_editor = pane_id;
        }
        self.sync_from_layout();
    }

    pub(super) fn focus_pane(&mut self, pane_id: u64) {
        if self.layout.editor_pane(pane_id).is_some() {
            self.layout.focused_editor = pane_id;
            self.sync_from_layout();
        }
    }

    pub(super) fn jump_to(&mut self, id: u64, line: usize, column: usize) {
        let target_pane = self
            .layout
            .find_pane_showing_doc(id)
            .unwrap_or(self.layout.focused_editor);
        self.activate_in_pane(target_pane, id);
        let line = line.max(1);
        let column = column.max(1);
        if let Some(pane) = self.layout.editor_pane_mut(target_pane) {
            pane.line = line;
            pane.column = column;
        }
        self.line = line;
        self.column = column;
        self.pending_jump = Some((id, line, column));
        self.pending_jump_pane = Some(target_pane);
    }

    pub(super) fn close_tab(&mut self, id: u64) {
        self.documents.retain(|d| d.id != id);
        self.markdown_modes.remove(&id);
        self.markdown_cache.evict_doc(id);
        self.metrics_cache.evict_doc(id);
        self.media.evict_doc(id);
        self.layout.remove_doc_from_all_panes(id);
        self.sync_from_layout();
        if self.pending_jump.is_some_and(|(target, _, _)| target == id) {
            self.pending_jump = None;
            self.pending_jump_pane = None;
        }
    }

    pub(super) fn close_tab_in_pane(&mut self, pane_id: u64, id: u64) {
        let mut became_empty = false;
        if let Some(pane) = self.layout.editor_pane_mut(pane_id) {
            pane.remove_tab(id);
            became_empty = pane.tabs.is_empty();
        }
        if became_empty
            && self.layout.editor_pane_count() > 1
            && self.layout.close_editor_pane(pane_id)
        {
            self.metrics_cache.evict_pane(pane_id);
        }
        if !self.layout.doc_open_in_other_pane(id, 0) {
            self.documents.retain(|d| d.id != id);
            self.markdown_modes.remove(&id);
            self.markdown_cache.evict_doc(id);
            self.metrics_cache.evict_doc(id);
            self.media.evict_doc(id);
            if self.pending_jump.is_some_and(|(target, _, _)| target == id) {
                self.pending_jump = None;
                self.pending_jump_pane = None;
            }
        }
        self.sync_from_layout();
    }

    pub(super) fn reset_layout_single(&mut self, tabs: Vec<u64>, active: u64, console_open: bool) {
        self.layout = SplitLayout::new_with_tabs(tabs, active, console_open);
        self.sync_from_layout();
    }

    pub(super) fn target_document(&self) -> Option<&Document> {
        self.active_index()
            .and_then(|i| self.documents.get(i))
            .filter(|d| d.is_text())
            .or_else(|| self.documents.iter().find(|d| d.language() == "java"))
            .or_else(|| self.documents.iter().find(|d| d.is_text()))
    }

    pub(super) fn sample_document_bytes(&self, name: &str) -> Vec<u8> {
        if let Some(doc) = self
            .documents
            .iter()
            .find(|d| d.path.is_none() && d.name == name)
        {
            return doc.text.as_bytes().to_vec();
        }
        sample_text(name).as_bytes().to_vec()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ClusterFingerprint {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) is_local: bool,
    pub(super) bg_color: [u8; 4],
    pub(super) accent_color: [u8; 4],
    pub(super) project_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ExplorerSectionsFingerprint {
    pub(super) tree_rev: u64,
    pub(super) show_sample_demo: bool,
    pub(super) active_ws_id: Option<String>,
    pub(super) manifest_projects: Vec<(String, PathBuf, Option<String>)>,
    pub(super) loaded_projects: Vec<(PathBuf, String)>,
    pub(super) missing_projects: Vec<(PathBuf, String)>,
    pub(super) clusters: Vec<ClusterFingerprint>,
    pub(super) open_docs: Vec<(u64, String, Option<PathBuf>)>,
}

pub(super) struct CachedExplorerSections {
    pub(super) fingerprint: ExplorerSectionsFingerprint,
    pub(super) sections: ExplorerSections,
}

/// Estado do explorador de projetos, seleção, clipboard e overlays do explorador.
pub(super) struct ExplorerState {
    pub(super) projects: Vec<FileNode>,
    pub(super) expanded_nodes: HashSet<String>,
    #[allow(dead_code)]
    pub(super) expanded_clusters: HashSet<String>,
    pub(super) selected: Option<ExplorerSelection>,
    pub(super) focused: bool,
    pub(super) clipboard: Option<ExplorerClipboard>,
    pub(super) context_menu: Option<ExplorerContextMenu>,
    pub(super) pending_delete: Option<PendingDelete>,
    pub(super) export_toast: Option<ExportToast>,
    pub(super) tree_rev: u64,
    pub(super) sections_cache: Option<CachedExplorerSections>,
    pub(super) tree_worker: WorkspaceTreeWorker,
    pub(super) tree_scan_gen: u64,
    pub(super) tree_scan_in_progress: bool,
}

impl ExplorerState {
    pub(super) fn new(on_notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            projects: Vec::new(),
            expanded_nodes: default_expanded_nodes(),
            expanded_clusters: HashSet::new(),
            selected: None,
            focused: false,
            clipboard: None,
            context_menu: None,
            pending_delete: None,
            export_toast: None,
            tree_rev: 0,
            sections_cache: None,
            tree_worker: WorkspaceTreeWorker::new(on_notify),
            tree_scan_gen: 0,
            tree_scan_in_progress: false,
        }
    }

    pub(super) fn invalidate_tree_cache(&mut self) {
        self.tree_rev = self.tree_rev.wrapping_add(1);
        self.sections_cache = None;
    }
}

impl Default for ExplorerState {
    fn default() -> Self {
        Self::new(Arc::new(|| {}))
    }
}

/// Estado do runtime Java, sessões de terminal, histórico e diagnósticos.
pub(super) struct ExecutionState {
    pub(super) runtime: ExecutionCoordinator,
    pub(super) instances: Vec<TerminalSession>,
    pub(super) history: Vec<ExecutionHistoryEntry>,
    pub(super) active_instance: Option<RunInstanceId>,
    pub(super) diagnostics: Vec<CompileDiagnostic>,
    pub(super) last_build_checked: Option<u64>,
    pub(super) pre_run_modal: Option<RunPreflight>,
    pub(super) pending_jdk_apply: bool,
    pub(super) jdk_path_input: String,
    pub(super) run_on_start: bool,
    pub(super) has_auto_run: bool,
    pub(super) auto_stdin_line: Option<String>,
}

impl ExecutionState {
    pub(super) fn new(runtime: ExecutionCoordinator) -> Self {
        Self {
            runtime,
            instances: Vec::new(),
            history: Vec::new(),
            active_instance: None,
            diagnostics: Vec::new(),
            last_build_checked: None,
            pre_run_modal: None,
            pending_jdk_apply: false,
            jdk_path_input: String::new(),
            run_on_start: false,
            has_auto_run: false,
            auto_stdin_line: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub(super) enum SettingsTab {
    #[default]
    General,
    Editor,
    Themes,
    Shortcuts,
}

impl SettingsTab {
    pub(super) const ALL: [Self; 4] = [Self::General, Self::Editor, Self::Themes, Self::Shortcuts];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::General => "Geral",
            Self::Editor => "Editor",
            Self::Themes => "Temas",
            Self::Shortcuts => "Atalhos",
        }
    }
}

/// Rascunho editável das configurações antes de confirmar via "Salvar" ou "Salvar e aplicar".
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SettingsDraft {
    pub(super) font_size: f32,
    pub(super) explorer_open: bool,
    pub(super) console_open: bool,
    pub(super) search_scope_mode: SearchScopeMode,
    pub(super) auto_save_run: bool,
    pub(super) jdk_path_input: String,
    pub(super) preferences: IdePreferences,
}

/// Estado de gravação de atalho multi-tecla nas Configurações.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ShortcutRecorder {
    pub(super) ctrl: bool,
    pub(super) shift: bool,
    pub(super) alt: bool,
    pub(super) keys: Vec<eframe::egui::Key>,
}

/// Estado de painéis, overlays globais, preferências e notificações da UI.
pub(super) struct UiState {
    pub(super) explorer_open: bool,
    pub(super) console_open: bool,
    pub(super) problems_open: bool,
    pub(super) settings_open: bool,
    pub(super) settings_maximized: bool,
    pub(super) settings_snap_top_preview: bool,
    pub(super) settings_pending_pos: Option<eframe::egui::Pos2>,
    pub(super) settings_sidebar_width: f32,
    pub(super) settings_sidebar_collapsed: bool,
    pub(super) settings_tab: SettingsTab,
    pub(super) settings_draft: Option<SettingsDraft>,
    pub(super) changelog_open: bool,
    pub(super) recording_shortcut: Option<ShortcutAction>,
    pub(super) shortcut_recorder: ShortcutRecorder,
    pub(super) shortcut_filter: String,
    pub(super) settings_saved_feedback: Option<Instant>,
    pub(super) palette_open: bool,
    pub(super) palette_focus: bool,
    pub(super) query: String,
    pub(super) search_scope_mode: SearchScopeMode,
    pub(super) palette: PaletteState,
    pub(super) font_size: f32,
    pub(super) auto_save_run: bool,
    pub(super) preferences: IdePreferences,
    pub(super) notification: Option<(String, bool)>,
    pub(super) error: Option<String>,
    pub(super) pending_close: Option<PendingClose>,
    pub(super) allow_close: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            explorer_open: true,
            console_open: true,
            problems_open: false,
            settings_open: false,
            settings_maximized: false,
            settings_snap_top_preview: false,
            settings_pending_pos: None,
            settings_sidebar_width: 152.0,
            settings_sidebar_collapsed: false,
            settings_tab: SettingsTab::General,
            settings_draft: None,
            changelog_open: false,
            recording_shortcut: None,
            shortcut_recorder: ShortcutRecorder::default(),
            shortcut_filter: String::new(),
            settings_saved_feedback: None,
            palette_open: false,
            palette_focus: false,
            query: String::new(),
            search_scope_mode: SearchScopeMode::Project,
            palette: PaletteState::default(),
            font_size: 15.,
            auto_save_run: false,
            preferences: IdePreferences::default(),
            notification: None,
            error: None,
            pending_close: None,
            allow_close: false,
        }
    }
}

/// Estado da captura automatizada de screenshot via CLI.
#[derive(Default)]
pub(super) struct CaptureState {
    pub(super) screenshot: Option<PathBuf>,
    pub(super) frames: usize,
    pub(super) ready_frames: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MissingProjectEntry {
    pub(super) reference: WorkspaceProjectRef,
    pub(super) reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingWorkspaceSwitch {
    pub(super) target_id: String,
    pub(super) target_name: String,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub(super) struct NewWorkspaceWizardState {
    pub(super) open: bool,
    pub(super) name: String,
    pub(super) scanned_folders: Vec<PathBuf>,
    pub(super) discovered_projects: Vec<DiscoveredProject>,
    pub(super) selected_project_paths: Vec<PathBuf>,
    pub(super) selected_cluster_ids: Vec<String>,
    pub(super) error: Option<String>,
}

#[allow(dead_code)]
impl NewWorkspaceWizardState {
    pub(super) fn reset(&mut self) {
        self.name.clear();
        self.scanned_folders.clear();
        self.discovered_projects.clear();
        self.selected_project_paths.clear();
        self.selected_cluster_ids.clear();
        self.error = None;
    }

    pub(super) fn is_project_selected(&self, path: &Path) -> bool {
        self.selected_project_paths
            .iter()
            .any(|p| same_normalized_path(p, path))
    }

    pub(super) fn toggle_project_selection(&mut self, path: &Path) {
        if self.is_project_selected(path) {
            self.selected_project_paths
                .retain(|p| !same_normalized_path(p, path));
        } else {
            self.selected_project_paths.push(path.to_path_buf());
        }
    }

    pub(super) fn add_discovered(&mut self, folder: PathBuf, projects: Vec<DiscoveredProject>) {
        if !self
            .scanned_folders
            .iter()
            .any(|existing| same_normalized_path(existing, &folder))
        {
            self.scanned_folders.push(folder);
        }
        for project in projects {
            if !self
                .discovered_projects
                .iter()
                .any(|existing| same_normalized_path(&existing.path, &project.path))
            {
                self.discovered_projects.push(project);
            }
        }
    }

    pub(super) fn is_cluster_selected(&self, cluster_id: &str) -> bool {
        self.selected_cluster_ids.iter().any(|id| id == cluster_id)
    }

    pub(super) fn toggle_cluster_selection(&mut self, cluster_id: &str) {
        if self.is_cluster_selected(cluster_id) {
            self.selected_cluster_ids.retain(|id| id != cluster_id);
        } else {
            self.selected_cluster_ids.push(cluster_id.to_owned());
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(super) struct EditableProjectEntry {
    pub(super) path: PathBuf,
    pub(super) original_id: String,
    pub(super) id_input: String,
    pub(super) name_input: String,
    pub(super) removed: bool,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(super) struct ClusterDraftState {
    pub(super) editing_cluster_id: Option<String>,
    pub(super) name_input: String,
    pub(super) is_local: bool,
    pub(super) preset_id: Option<String>,
    pub(super) bg_color: [u8; 4],
    pub(super) accent_color: [u8; 4],
    pub(super) selected_project_paths: Vec<PathBuf>,
    pub(super) error: Option<String>,
}

impl Default for ClusterDraftState {
    fn default() -> Self {
        let (bg_color, accent_color) = default_cluster_colors();
        Self {
            editing_cluster_id: None,
            name_input: String::new(),
            is_local: false,
            preset_id: Some("nebula-cyan".to_owned()),
            bg_color,
            accent_color,
            selected_project_paths: Vec::new(),
            error: None,
        }
    }
}

#[allow(dead_code)]
impl ClusterDraftState {
    pub(super) fn new_default() -> Self {
        Self::default()
    }

    pub(super) fn from_cluster(cluster: &Cluster) -> Self {
        Self {
            editing_cluster_id: Some(cluster.id.clone()),
            name_input: cluster.name.clone(),
            is_local: cluster.is_local(),
            preset_id: cluster.preset_id.clone(),
            bg_color: cluster.bg_color,
            accent_color: cluster.accent_color,
            selected_project_paths: cluster.project_paths.clone(),
            error: None,
        }
    }

    pub(super) fn apply_preset(&mut self, preset: &ClusterColorPreset) {
        self.preset_id = Some(preset.id.to_owned());
        self.bg_color = preset.bg_color;
        self.accent_color = preset.accent_color;
    }

    pub(super) fn is_project_selected(&self, path: &Path) -> bool {
        self.selected_project_paths
            .iter()
            .any(|p| same_normalized_path(p, path))
    }

    pub(super) fn toggle_project(&mut self, path: &Path) {
        if self.is_project_selected(path) {
            self.selected_project_paths
                .retain(|p| !same_normalized_path(p, path));
        } else {
            self.selected_project_paths.push(path.to_path_buf());
        }
    }
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub(super) struct EditWorkspaceState {
    pub(super) open: bool,
    pub(super) original_id: String,
    pub(super) id_input: String,
    pub(super) name_input: String,
    pub(super) projects: Vec<EditableProjectEntry>,
    pub(super) scanned_folders: Vec<PathBuf>,
    pub(super) discovered_projects: Vec<DiscoveredProject>,
    pub(super) selected_new_paths: Vec<PathBuf>,
    pub(super) attached_cluster_ids: Vec<String>,
    pub(super) cluster_draft_open: bool,
    pub(super) cluster_draft: ClusterDraftState,
    pub(super) error: Option<String>,
}

#[allow(dead_code)]
impl EditWorkspaceState {
    pub(super) fn reset(&mut self) {
        self.open = false;
        self.original_id.clear();
        self.id_input.clear();
        self.name_input.clear();
        self.projects.clear();
        self.scanned_folders.clear();
        self.discovered_projects.clear();
        self.selected_new_paths.clear();
        self.attached_cluster_ids.clear();
        self.cluster_draft_open = false;
        self.cluster_draft = ClusterDraftState::default();
        self.error = None;
    }

    pub(super) fn open_from_manifest(&mut self, manifest: &WorkspaceManifest) {
        self.reset();
        self.open = true;
        self.original_id = manifest.id.clone();
        self.id_input = manifest.id.clone();
        self.name_input = manifest.name.clone();
        self.projects = manifest
            .projects
            .iter()
            .map(|proj| EditableProjectEntry {
                path: proj.path.clone(),
                original_id: proj.id.clone(),
                id_input: proj.id.clone(),
                name_input: proj.display_name(),
                removed: false,
            })
            .collect();
        self.attached_cluster_ids = manifest.cluster_ids.clone();
    }

    pub(super) fn add_discovered(&mut self, folder: PathBuf, projects: Vec<DiscoveredProject>) {
        if !self
            .scanned_folders
            .iter()
            .any(|existing| same_normalized_path(existing, &folder))
        {
            self.scanned_folders.push(folder);
        }
        for project in projects {
            if !self
                .discovered_projects
                .iter()
                .any(|existing| same_normalized_path(&existing.path, &project.path))
            {
                self.discovered_projects.push(project);
            }
        }
    }

    pub(super) fn is_new_path_selected(&self, path: &Path) -> bool {
        self.selected_new_paths
            .iter()
            .any(|p| same_normalized_path(p, path))
    }

    pub(super) fn toggle_new_path(&mut self, path: &Path) {
        if self.is_new_path_selected(path) {
            self.selected_new_paths
                .retain(|p| !same_normalized_path(p, path));
        } else {
            self.selected_new_paths.push(path.to_path_buf());
        }
    }

    pub(super) fn is_cluster_attached(&self, cluster_id: &str) -> bool {
        self.attached_cluster_ids.iter().any(|id| id == cluster_id)
    }

    pub(super) fn toggle_cluster_attached(&mut self, cluster_id: &str) {
        if self.is_cluster_attached(cluster_id) {
            self.attached_cluster_ids.retain(|id| id != cluster_id);
        } else {
            self.attached_cluster_ids.push(cluster_id.to_owned());
        }
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(super) struct ClusterDialogState {
    pub(super) open: bool,
    pub(super) editing_cluster_id: Option<String>,
    pub(super) name_input: String,
    pub(super) is_local: bool,
    pub(super) preset_id: Option<String>,
    pub(super) bg_color: [u8; 4],
    pub(super) accent_color: [u8; 4],
    pub(super) selected_project_paths: Vec<PathBuf>,
    pub(super) error: Option<String>,
}

impl Default for ClusterDialogState {
    fn default() -> Self {
        let (bg_color, accent_color) = default_cluster_colors();
        Self {
            open: false,
            editing_cluster_id: None,
            name_input: String::new(),
            is_local: false,
            preset_id: Some("nebula-cyan".to_owned()),
            bg_color,
            accent_color,
            selected_project_paths: Vec::new(),
            error: None,
        }
    }
}

#[allow(dead_code)]
impl ClusterDialogState {
    pub(super) fn open_for_create(&mut self, initial_projects: Vec<PathBuf>) {
        let (bg_color, accent_color) = default_cluster_colors();
        self.open = true;
        self.editing_cluster_id = None;
        self.name_input.clear();
        self.is_local = false;
        self.preset_id = Some("nebula-cyan".to_owned());
        self.bg_color = bg_color;
        self.accent_color = accent_color;
        self.selected_project_paths = initial_projects;
        self.error = None;
    }

    pub(super) fn open_for_edit(&mut self, cluster: &Cluster) {
        self.open = true;
        self.editing_cluster_id = Some(cluster.id.clone());
        self.name_input = cluster.name.clone();
        self.is_local = cluster.is_local();
        self.preset_id = cluster.preset_id.clone();
        self.bg_color = cluster.bg_color;
        self.accent_color = cluster.accent_color;
        self.selected_project_paths = cluster.project_paths.clone();
        self.error = None;
    }

    pub(super) fn apply_preset(&mut self, preset: &ClusterColorPreset) {
        self.preset_id = Some(preset.id.to_owned());
        self.bg_color = preset.bg_color;
        self.accent_color = preset.accent_color;
    }

    pub(super) fn is_project_selected(&self, path: &Path) -> bool {
        self.selected_project_paths
            .iter()
            .any(|p| same_normalized_path(p, path))
    }

    pub(super) fn toggle_project(&mut self, path: &Path) {
        if self.is_project_selected(path) {
            self.selected_project_paths
                .retain(|p| !same_normalized_path(p, path));
        } else {
            self.selected_project_paths.push(path.to_path_buf());
        }
    }
}

/// Estado de workspaces persistentes, bibliotecas `libs/*.jar`, clusters globais e modais.
pub(super) struct WorkspaceState {
    pub(super) store: WorkspaceStore,
    pub(super) persister: WorkspacePersistenceWorker,
    pub(super) active: Option<WorkspaceManifest>,
    pub(super) show_sample_demo: bool,
    pub(super) missing_projects: Vec<MissingProjectEntry>,
    pub(super) libs: Vec<PathBuf>,
    pub(super) summaries: Vec<WorkspaceSummary>,
    pub(super) clusters: Vec<Cluster>,
    pub(super) dropdown_open: bool,
    pub(super) dropdown_anchor: Option<egui::Rect>,
    pub(super) dropdown_just_opened: bool,
    pub(super) dropdown_confirm_id: Option<String>,
    #[cfg(test)]
    pub(super) dropdown_confirm_rect: Option<egui::Rect>,
    pub(super) manager_open: bool,
    #[allow(dead_code)]
    pub(super) selected_workspace_id: Option<String>,
    #[allow(dead_code)]
    pub(super) create_name: String,
    #[allow(dead_code)]
    pub(super) create_adopt_current: bool,
    #[allow(dead_code)]
    pub(super) rename_target_id: Option<String>,
    #[allow(dead_code)]
    pub(super) rename_input: String,
    pub(super) confirm_delete_id: Option<String>,
    pub(super) pending_switch: Option<PendingWorkspaceSwitch>,
    pub(super) wizard: NewWorkspaceWizardState,
    pub(super) edit_modal: EditWorkspaceState,
    pub(super) cluster_dialog: ClusterDialogState,
}

impl WorkspaceState {
    pub(super) fn new(store: WorkspaceStore, on_notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let clusters = store.list_clusters();
        let persister = WorkspacePersistenceWorker::new(store.clone(), on_notify);
        Self {
            store,
            persister,
            active: None,
            show_sample_demo: true,
            missing_projects: Vec::new(),
            libs: Vec::new(),
            summaries: Vec::new(),
            clusters,
            dropdown_open: false,
            dropdown_anchor: None,
            dropdown_just_opened: false,
            dropdown_confirm_id: None,
            #[cfg(test)]
            dropdown_confirm_rect: None,
            manager_open: false,
            selected_workspace_id: None,
            create_name: String::new(),
            create_adopt_current: true,
            rename_target_id: None,
            rename_input: String::new(),
            confirm_delete_id: None,
            pending_switch: None,
            wizard: NewWorkspaceWizardState::default(),
            edit_modal: EditWorkspaceState::default(),
            cluster_dialog: ClusterDialogState::default(),
        }
    }

    pub(super) fn active_name(&self) -> Option<&str> {
        self.active.as_ref().map(|m| m.name.as_str())
    }

    pub(super) fn should_show_sample_demo(&self) -> bool {
        self.active
            .as_ref()
            .map_or(self.show_sample_demo, |m| m.settings.show_sample_demo)
    }

    #[allow(dead_code)]
    pub(super) fn refresh_clusters(&mut self) {
        self.clusters = self.store.list_clusters();
    }

    #[allow(dead_code)]
    pub(super) fn active_clusters(&self) -> Vec<&Cluster> {
        let Some(manifest) = self.active.as_ref() else {
            return Vec::new();
        };
        manifest
            .cluster_ids
            .iter()
            .filter_map(|id| {
                self.clusters
                    .iter()
                    .find(|c| &c.id == id && c.is_visible_in_workspace(&manifest.id))
            })
            .collect()
    }

    #[allow(dead_code)]
    pub(super) fn importable_global_clusters(&self, exclude_ids: &[String]) -> Vec<&Cluster> {
        self.clusters
            .iter()
            .filter(|c| c.is_global() && !exclude_ids.iter().any(|id| id == &c.id))
            .collect()
    }

    #[allow(dead_code)]
    pub(super) fn workspace_visible_clusters(&self, workspace_id: &str) -> Vec<&Cluster> {
        self.clusters
            .iter()
            .filter(|c| c.is_visible_in_workspace(workspace_id))
            .collect()
    }

    #[allow(dead_code)]
    pub(super) fn find_cluster(&self, id: &str) -> Option<&Cluster> {
        self.clusters.iter().find(|c| c.id == id)
    }

    #[allow(dead_code)]
    pub(super) fn any_modal_open(&self) -> bool {
        self.manager_open || self.wizard.open || self.edit_modal.open || self.cluster_dialog.open
    }
}

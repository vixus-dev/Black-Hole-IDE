use super::explorer::tree::{ExplorerNodeKind, default_expanded_nodes};
use super::palette::PaletteState;
use super::samples::{GREETER, MAIN, POM, sample_text};
use crate::{
    documents::{Document, FileNode},
    runtime::{
        CompileDiagnostic, ExecutionCoordinator, InstanceOutputBuffer, InstanceTimingSnapshot,
        RunInstanceId, RunPreflight, RunState,
    },
    workspace::{WorkspaceManifest, WorkspaceProjectRef, WorkspaceStore, WorkspaceSummary},
};
use eframe::egui;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) enum PendingClose {
    Tab(u64),
    Window,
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
    pub(super) cached_output: Arc<InstanceOutputBuffer>,
    pub(super) cached_output_rev: Option<u64>,
}

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ExplorerClipboard {
    pub(super) name: String,
    pub(super) kind: ExplorerNodeKind,
    pub(super) path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ContextSubmenu {
    New,
    Export,
    Delete,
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
    EmptyProject,
    Package,
    Class,
    Interface,
    Record,
    Enum,
    FileWithExtension,
}

#[derive(Clone, Debug)]
pub(super) struct ExplorerContextMenu {
    pub(super) pos: egui::Pos2,
    pub(super) target: Option<ExplorerSelection>,
    pub(super) open_submenu: Option<ContextSubmenu>,
    pub(super) submenu_anchor_y: f32,
    pub(super) just_opened: bool,
}

/// Estado do editor de código: documentos abertos, abas e posição do cursor.
pub(super) struct EditorState {
    pub(super) documents: Vec<Document>,
    pub(super) tabs: Vec<u64>,
    pub(super) active: u64,
    pub(super) next_id: u64,
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) pending_jump: Option<(u64, usize, usize)>,
}

impl EditorState {
    pub(super) fn new_with_samples() -> Self {
        Self {
            documents: vec![
                Document::sample(1, "Main.java", MAIN),
                Document::sample(2, "pom.xml", POM),
                Document::sample(3, "Greeter.java", GREETER),
            ],
            tabs: vec![1, 2],
            active: 1,
            next_id: 4,
            line: 1,
            column: 1,
            pending_jump: None,
        }
    }

    pub(super) fn active_index(&self) -> Option<usize> {
        self.documents.iter().position(|d| d.id == self.active)
    }

    pub(super) fn activate(&mut self, id: u64) {
        if !self.tabs.contains(&id) {
            self.tabs.push(id);
        }
        self.active = id;
        self.line = 1;
        self.column = 1;
    }

    pub(super) fn jump_to(&mut self, id: u64, line: usize, column: usize) {
        self.activate(id);
        let line = line.max(1);
        let column = column.max(1);
        self.line = line;
        self.column = column;
        self.pending_jump = Some((id, line, column));
    }

    pub(super) fn close_tab(&mut self, id: u64) {
        self.documents.retain(|d| d.id != id);
        self.tabs.retain(|&t| t != id);
        if self.active == id {
            self.active = self.tabs.last().copied().unwrap_or(0);
        }
    }

    pub(super) fn target_document(&self) -> Option<&Document> {
        self.active_index()
            .and_then(|i| self.documents.get(i))
            .or_else(|| self.documents.iter().find(|d| d.language() == "java"))
            .or_else(|| self.documents.first())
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

/// Estado do explorador de projetos, seleção, clipboard e overlays do explorador.
pub(super) struct ExplorerState {
    pub(super) projects: Vec<FileNode>,
    pub(super) expanded_nodes: HashSet<String>,
    pub(super) selected: Option<ExplorerSelection>,
    pub(super) focused: bool,
    pub(super) clipboard: Option<ExplorerClipboard>,
    pub(super) context_menu: Option<ExplorerContextMenu>,
    pub(super) pending_delete: Option<PendingDelete>,
    pub(super) export_toast: Option<ExportToast>,
}

impl Default for ExplorerState {
    fn default() -> Self {
        Self {
            projects: Vec::new(),
            expanded_nodes: default_expanded_nodes(),
            selected: None,
            focused: false,
            clipboard: None,
            context_menu: None,
            pending_delete: None,
            export_toast: None,
        }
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
            jdk_path_input: String::new(),
            run_on_start: false,
            has_auto_run: false,
            auto_stdin_line: None,
        }
    }
}

/// Estado de painéis, overlays globais, preferências e notificações da UI.
pub(super) struct UiState {
    pub(super) explorer_open: bool,
    pub(super) console_open: bool,
    pub(super) problems_open: bool,
    pub(super) settings_open: bool,
    pub(super) palette_open: bool,
    pub(super) palette_focus: bool,
    pub(super) query: String,
    pub(super) global_search: bool,
    pub(super) palette: PaletteState,
    pub(super) font_size: f32,
    pub(super) auto_save_run: bool,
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
            palette_open: false,
            palette_focus: false,
            query: String::new(),
            global_search: false,
            palette: PaletteState::default(),
            font_size: 15.,
            auto_save_run: false,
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

/// Estado de workspaces persistentes, bibliotecas `libs/*.jar` e modal gerenciador.
pub(super) struct WorkspaceState {
    pub(super) store: WorkspaceStore,
    pub(super) active: Option<WorkspaceManifest>,
    pub(super) show_sample_demo: bool,
    pub(super) missing_projects: Vec<MissingProjectEntry>,
    pub(super) libs: Vec<PathBuf>,
    pub(super) summaries: Vec<WorkspaceSummary>,
    pub(super) manager_open: bool,
    pub(super) create_name: String,
    pub(super) create_adopt_current: bool,
    pub(super) rename_target_id: Option<String>,
    pub(super) rename_input: String,
    pub(super) confirm_delete_id: Option<String>,
    pub(super) pending_switch: Option<PendingWorkspaceSwitch>,
}

impl WorkspaceState {
    pub(super) fn new(store: WorkspaceStore) -> Self {
        Self {
            store,
            active: None,
            show_sample_demo: true,
            missing_projects: Vec::new(),
            libs: Vec::new(),
            summaries: Vec::new(),
            manager_open: false,
            create_name: String::new(),
            create_adopt_current: true,
            rename_target_id: None,
            rename_input: String::new(),
            confirm_delete_id: None,
            pending_switch: None,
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
}

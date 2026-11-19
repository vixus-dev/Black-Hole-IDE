use crate::{
    documents::{Document, FileNode, read_project_tree, same_file_path},
    explorer_ops::{self, ExportFormat, ExportSource},
    icons::{self, Icon},
    runtime::{
        CompileDiagnostic, ExecutionCoordinator, InstanceTimingSnapshot, ProjectKey, RunInstanceId,
        RunState, RunTargetPlan, RuntimeEvent, SnapshotSummary, StreamKind,
    },
    theme::{self, *},
};
use eframe::egui::{
    self, Align, Color32, FontId, Key, Layout, RichText, Sense, Stroke, TextEdit, Vec2,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAIN: &str = r#"package dev.blackhole.orbit;

import java.util.Scanner;

/**
 * Um pequeno começo. Um universo de possibilidades.
 * Arquivo de exemplo — salve uma cópia para trabalhar.
 */
public class Main {

    public static void main(String[] args) {
        var scanner = new Scanner(System.in);
        var greeter = new Greeter("Black Hole");

        System.out.println(greeter.welcome());
        System.out.print("Como você se chama? ");

        String name = scanner.nextLine();
        System.out.printf("Bem-vindo à sua órbita, %s!%n", name);

        scanner.close();
    }
}
"#;
const POM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
    <modelVersion>4.0.0</modelVersion>

    <groupId>dev.blackhole</groupId>
    <artifactId>orbit-demo</artifactId>
    <version>1.0.0-SNAPSHOT</version>

    <properties>
        <maven.compiler.release>21</maven.compiler.release>
        <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
    </properties>
</project>
"#;
const GREETER: &str = r#"package dev.blackhole.orbit;

public record Greeter(String workspace) {

    public String welcome() {
        return "Sua próxima ideia começa em " + workspace + ".";
    }
}
"#;

#[derive(Clone, Copy)]
enum PendingClose {
    Tab(u64),
    Window,
}

struct TerminalSession {
    id: RunInstanceId,
    project_name: String,
    main_class: String,
    build_number: Option<u64>,
    pid: Option<u32>,
    state: RunState,
    stdin_input: String,
    focus_stdin: bool,
    auto_stdin_sent: bool,
}

#[derive(Clone, Debug)]
struct ExecutionHistoryEntry {
    instance_id: RunInstanceId,
    project_name: String,
    main_class: String,
    build_number: Option<u64>,
    pid: Option<u32>,
    state: RunState,
    timing: InstanceTimingSnapshot,
    diagnostics: Vec<CompileDiagnostic>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExplorerSelection {
    key: String,
    name: String,
    kind: ExplorerNodeKind,
    disk_path: Option<PathBuf>,
    sample_file: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExplorerClipboard {
    name: String,
    kind: ExplorerNodeKind,
    path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContextSubmenu {
    New,
    Export,
    Delete,
}

#[derive(Clone, Debug)]
struct PendingDelete {
    name: String,
    kind: ExplorerNodeKind,
    path: PathBuf,
}

#[derive(Clone, Debug)]
struct ExportToast {
    title: String,
    detail: String,
    expires_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NewItemMockKind {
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
struct ExplorerContextMenu {
    pos: egui::Pos2,
    target: Option<ExplorerSelection>,
    open_submenu: Option<ContextSubmenu>,
    submenu_anchor_y: f32,
    just_opened: bool,
}

pub struct BlackHoleApp {
    documents: Vec<Document>,
    tabs: Vec<u64>,
    active: u64,
    next_id: u64,
    projects: Vec<FileNode>,
    expanded_nodes: HashSet<String>,
    selected_explorer: Option<ExplorerSelection>,
    explorer_focused: bool,
    explorer_clipboard: Option<ExplorerClipboard>,
    context_menu: Option<ExplorerContextMenu>,
    pending_delete: Option<PendingDelete>,
    export_toast: Option<ExportToast>,
    explorer: bool,
    console: bool,
    problems: bool,
    settings: bool,
    palette: bool,
    palette_focus: bool,
    query: String,
    font_size: f32,
    auto_save_run: bool,
    line: usize,
    column: usize,
    notification: Option<(String, bool)>,
    error: Option<String>,
    pending_close: Option<PendingClose>,
    allow_close: bool,
    screenshot: Option<PathBuf>,
    frames: usize,
    ready_frames: usize,
    runtime: ExecutionCoordinator,
    instances: Vec<TerminalSession>,
    execution_history: Vec<ExecutionHistoryEntry>,
    active_instance: Option<RunInstanceId>,
    diagnostics: Vec<CompileDiagnostic>,
    last_build_checked: Option<u64>,
    pre_run_modal: Option<RunTargetPlan>,
    jdk_path_input: String,
    run_on_start: bool,
    has_auto_run: bool,
    auto_stdin_line: Option<String>,
}

impl BlackHoleApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::setup(&cc.egui_ctx);
        let repaint_ctx = cc.egui_ctx.clone();
        let runtime = ExecutionCoordinator::new(Arc::new(move || {
            repaint_ctx.request_repaint();
        }));
        let mut app = Self {
            documents: vec![
                Document::sample(1, "Main.java", MAIN),
                Document::sample(2, "pom.xml", POM),
                Document::sample(3, "Greeter.java", GREETER),
            ],
            tabs: vec![1, 2],
            active: 1,
            next_id: 4,
            projects: Vec::new(),
            expanded_nodes: default_expanded_nodes(),
            selected_explorer: None,
            explorer_focused: false,
            explorer_clipboard: None,
            context_menu: None,
            pending_delete: None,
            export_toast: None,
            explorer: true,
            console: true,
            problems: false,
            settings: false,
            palette: false,
            palette_focus: false,
            query: String::new(),
            font_size: 15.,
            auto_save_run: false,
            line: 1,
            column: 1,
            notification: None,
            error: None,
            pending_close: None,
            allow_close: false,
            screenshot: None,
            frames: 0,
            ready_frames: 0,
            runtime,
            instances: Vec::new(),
            execution_history: Vec::new(),
            active_instance: None,
            diagnostics: Vec::new(),
            last_build_checked: None,
            pre_run_modal: None,
            jdk_path_input: String::new(),
            run_on_start: false,
            has_auto_run: false,
            auto_stdin_line: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--screenshot" => app.screenshot = args.next().map(PathBuf::from),
                "--open" => {
                    if let Some(path) = args.next() {
                        app.open_cli_path(path.into());
                    }
                }
                "--run-on-start" => app.run_on_start = true,
                "--stdin-line" => app.auto_stdin_line = args.next(),
                _ => (),
            }
        }
        app
    }

    fn active_index(&self) -> Option<usize> {
        self.documents.iter().position(|d| d.id == self.active)
    }

    fn activate(&mut self, id: u64) {
        if !self.tabs.contains(&id) {
            self.tabs.push(id);
        }
        self.active = id;
        self.line = 1;
        self.column = 1;
    }

    fn failure(&mut self, message: String) {
        self.notification = Some(("A operação não foi concluída".into(), true));
        self.error = Some(message);
    }

    fn open_path(&mut self, path: PathBuf) -> bool {
        if let Some(id) = self
            .documents
            .iter()
            .find(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, &path)))
            .map(|d| d.id)
        {
            self.activate(id);
            expand_ancestors_for_file(&self.projects, &path, &mut self.expanded_nodes);
            return true;
        }
        match Document::open(self.next_id, &path) {
            Ok(document) => {
                let id = document.id;
                let opened_path = document.path.clone();
                self.next_id += 1;
                self.documents.push(document);
                self.activate(id);
                if let Some(opened_path) = opened_path {
                    expand_ancestors_for_file(
                        &self.projects,
                        &opened_path,
                        &mut self.expanded_nodes,
                    );
                }
                self.notification = Some(("Arquivo aberto".into(), false));
                true
            }
            Err(error) => {
                self.failure(error);
                false
            }
        }
    }

    fn run_explorer_java_target(&mut self, target: ExplorerSelection) {
        if let Some(path) = target.disk_path {
            if self.open_path(path) {
                self.trigger_run();
            }
        } else if let Some(sample_name) = target.sample_file {
            self.sample(sample_name);
            self.trigger_run();
        }
    }

    fn open_cli_path(&mut self, path: PathBuf) {
        if path.is_dir() {
            self.add_project_path(&path);
        } else {
            self.open_path(path);
        }
    }

    fn add_project_path(&mut self, path: &Path) {
        if self.projects.iter().any(|p| same_file_path(&p.path, path)) {
            self.notification = Some(("Este projeto já está no explorador".into(), false));
            return;
        }
        match read_project_tree(path) {
            Ok(root) => {
                expand_project_defaults(&root, &mut self.expanded_nodes);
                self.projects.push(root);
                self.explorer = true;
                self.notification =
                    Some(("Projeto importado para o explorador desta sessão".into(), false));
            }
            Err(error) => self.failure(error),
        }
    }

    fn refresh_projects(&mut self) {
        for project in &mut self.projects {
            if let Ok(fresh) = read_project_tree(&project.path) {
                *project = fresh;
            }
        }
    }

    fn copy_explorer_target(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.selected_explorer.clone()) else {
            self.notification =
                Some(("Selecione um arquivo, pasta ou projeto para copiar".into(), false));
            return;
        };
        let Some(path) = item.disk_path else {
            self.notification = Some((
                "Exemplo em memória: importe um projeto em disco para copiar e colar".into(),
                false,
            ));
            return;
        };
        let name = item.name.clone();
        self.explorer_clipboard = Some(ExplorerClipboard {
            name: item.name,
            kind: item.kind,
            path,
        });
        self.notification = Some((format!("Copiado: {name} (Ctrl+V para colar)"), false));
    }

    fn resolve_paste_destination(
        &self,
        clip: &ExplorerClipboard,
        target: Option<&ExplorerSelection>,
    ) -> Result<(PathBuf, bool), String> {
        let effective = target.or(self.selected_explorer.as_ref());
        match effective.and_then(|sel| sel.disk_path.as_ref().map(|p| (sel.kind, p))) {
            Some((ExplorerNodeKind::File, file_path)) => {
                let parent = file_path.parent().ok_or_else(|| {
                    "Não foi possível localizar a pasta pai do arquivo selecionado.".to_owned()
                })?;
                Ok((parent.to_path_buf(), false))
            }
            Some((kind, dir_path)) => {
                if same_file_path(&clip.path, dir_path) {
                    let parent = dir_path.parent().ok_or_else(|| {
                        "Não foi possível localizar a pasta pai para duplicar este item.".to_owned()
                    })?;
                    let add_project =
                        clip.kind == ExplorerNodeKind::Project || kind == ExplorerNodeKind::Project;
                    Ok((parent.to_path_buf(), add_project))
                } else {
                    Ok((dir_path.clone(), false))
                }
            }
            None => {
                if clip.kind == ExplorerNodeKind::Project {
                    let parent = clip.path.parent().ok_or_else(|| {
                        "Não foi possível localizar a pasta pai para duplicar o projeto.".to_owned()
                    })?;
                    Ok((parent.to_path_buf(), true))
                } else if self.projects.len() == 1 {
                    Ok((self.projects[0].path.clone(), false))
                } else {
                    Err(
                        "Selecione uma pasta ou projeto em disco no explorador antes de colar."
                            .to_owned(),
                    )
                }
            }
        }
    }

    fn paste_into_explorer_target(&mut self, target: Option<ExplorerSelection>) {
        let Some(clip) = self.explorer_clipboard.clone() else {
            self.notification = Some(("Nada copiado no explorador para colar".into(), false));
            return;
        };
        let (dest_dir, add_as_project) = match self.resolve_paste_destination(&clip, target.as_ref())
        {
            Ok(resolved) => resolved,
            Err(message) => {
                self.notification = Some((message, true));
                return;
            }
        };
        match explorer_ops::copy_entry_to_dir(&clip.path, &dest_dir) {
            Ok(created) => {
                let created_canon = std::fs::canonicalize(&created).unwrap_or(created);
                let created_name = created_canon
                    .file_name()
                    .unwrap_or(created_canon.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                if add_as_project {
                    self.add_project_path(&created_canon);
                } else {
                    self.expanded_nodes.insert(disk_node_key(&dest_dir));
                    self.refresh_projects();
                    expand_ancestors_for_file(
                        &self.projects,
                        &created_canon,
                        &mut self.expanded_nodes,
                    );
                }
                let created_kind = if created_canon.is_dir() {
                    if add_as_project {
                        ExplorerNodeKind::Project
                    } else if clip.kind == ExplorerNodeKind::Package {
                        ExplorerNodeKind::Package
                    } else {
                        ExplorerNodeKind::Folder
                    }
                } else {
                    ExplorerNodeKind::File
                };
                self.selected_explorer = Some(ExplorerSelection {
                    key: disk_node_key(&created_canon),
                    name: created_name.clone(),
                    kind: created_kind,
                    disk_path: Some(created_canon),
                    sample_file: None,
                });
                self.notification = Some((format!("Colado: {created_name}"), false));
            }
            Err(error) => self.failure(error),
        }
    }

    fn sample_document_bytes(&self, name: &str) -> Vec<u8> {
        if let Some(doc) = self
            .documents
            .iter()
            .find(|d| d.path.is_none() && d.name == name)
        {
            return doc.text.as_bytes().to_vec();
        }
        match name {
            "Main.java" => MAIN.as_bytes().to_vec(),
            "pom.xml" => POM.as_bytes().to_vec(),
            _ => GREETER.as_bytes().to_vec(),
        }
    }

    fn export_explorer_target(&mut self, target: Option<ExplorerSelection>, format: ExportFormat) {
        let Some(item) = target.or_else(|| self.selected_explorer.clone()) else {
            self.notification = Some((
                "Selecione um arquivo, pasta ou projeto para exportar".into(),
                false,
            ));
            return;
        };
        let source = if let Some(path) = item.disk_path {
            ExportSource::Disk(path)
        } else if let Some(sample_name) = item.sample_file {
            let base = Path::new(sample_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(sample_name)
                .to_owned();
            ExportSource::InMemory {
                base_name: base,
                files: vec![(
                    sample_name.to_owned(),
                    self.sample_document_bytes(sample_name),
                )],
            }
        } else {
            ExportSource::InMemory {
                base_name: "orbit-demo".to_owned(),
                files: vec![
                    (
                        "src/main/java/dev/blackhole/orbit/Main.java".to_owned(),
                        self.sample_document_bytes("Main.java"),
                    ),
                    (
                        "src/main/java/dev/blackhole/orbit/Greeter.java".to_owned(),
                        self.sample_document_bytes("Greeter.java"),
                    ),
                    ("pom.xml".to_owned(), self.sample_document_bytes("pom.xml")),
                ],
            }
        };

        let downloads = match explorer_ops::downloads_dir() {
            Ok(dir) => dir,
            Err(error) => {
                self.failure(error);
                return;
            }
        };
        match explorer_ops::export_to_archive(&source, format, &downloads) {
            Ok(archive_path) => {
                let archive_name = archive_path
                    .file_name()
                    .unwrap_or(archive_path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                self.export_toast = Some(ExportToast {
                    title: "Exportação concluída".to_owned(),
                    detail: format!("{archive_name} ({}) salvo em Downloads", format.label()),
                    expires_at: Instant::now() + Duration::from_secs(5),
                });
                self.notification = Some((
                    format!("Exportação concluída: {archive_name} em Downloads"),
                    false,
                ));
            }
            Err(error) => self.failure(error),
        }
    }

    fn remove_from_workspace(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.selected_explorer.clone()) else {
            return;
        };
        if let Some(path) = &item.disk_path {
            if item.kind == ExplorerNodeKind::Project {
                let before = self.projects.len();
                self.projects.retain(|p| !same_file_path(&p.path, path));
                if self.projects.len() < before {
                    if self
                        .selected_explorer
                        .as_ref()
                        .and_then(|s| s.disk_path.as_ref())
                        .is_some_and(|p| explorer_ops::is_same_or_descendant(path, p))
                    {
                        self.selected_explorer = None;
                    }
                    self.notification = Some((
                        format!(
                            "Projeto '{}' removido do workspace (arquivos mantidos no disco)",
                            item.name
                        ),
                        false,
                    ));
                }
                return;
            }
            if item.kind == ExplorerNodeKind::File {
                if let Some(doc_id) = self
                    .documents
                    .iter()
                    .find(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, path)))
                    .map(|d| d.id)
                {
                    self.request_tab_close(doc_id);
                    self.notification = Some((
                        format!("'{}' removido das abas abertas (mantido no disco)", item.name),
                        false,
                    ));
                } else {
                    self.notification = Some((
                        "Este arquivo não está aberto em abas; use 'Apagar do disco' para removê-lo permanentemente".into(),
                        false,
                    ));
                }
                return;
            }
            self.notification = Some((
                "Para remover do workspace sem apagar do disco, selecione o projeto raiz".into(),
                false,
            ));
        } else if let Some(sample_name) = item.sample_file {
            if let Some(doc_id) = self
                .documents
                .iter()
                .find(|d| d.path.is_none() && d.name == sample_name)
                .map(|d| d.id)
            {
                self.request_tab_close(doc_id);
            }
        } else {
            self.notification = Some((
                "O projeto de exemplo em memória não pode ser removido do workspace".into(),
                false,
            ));
        }
    }

    fn request_delete_from_disk(&mut self, target: Option<ExplorerSelection>) {
        let Some(item) = target.or_else(|| self.selected_explorer.clone()) else {
            return;
        };
        let Some(path) = item.disk_path else {
            self.notification = Some((
                "Exemplo em memória: não existe arquivo em disco para apagar".into(),
                false,
            ));
            return;
        };
        self.pending_delete = Some(PendingDelete {
            name: item.name,
            kind: item.kind,
            path,
        });
    }

    fn confirm_delete_from_disk(&mut self) {
        let Some(pending) = self.pending_delete.take() else {
            return;
        };
        match explorer_ops::delete_path_permanently(&pending.path) {
            Ok(()) => {
                // Fecha abas cujos arquivos estavam no caminho apagado
                let to_close: Vec<u64> = self
                    .documents
                    .iter()
                    .filter(|d| {
                        d.path
                            .as_ref()
                            .is_some_and(|p| explorer_ops::is_same_or_descendant(&pending.path, p))
                    })
                    .map(|d| d.id)
                    .collect();
                for id in to_close {
                    self.close_tab(id);
                }

                // Remove do workspace se era projeto raiz; senão recarrega árvores
                let before = self.projects.len();
                self.projects
                    .retain(|p| !explorer_ops::is_same_or_descendant(&pending.path, &p.path));
                if self.projects.len() == before {
                    self.refresh_projects();
                }

                // Limpa clipboard/seleção se apontavam para o caminho apagado
                if self
                    .explorer_clipboard
                    .as_ref()
                    .is_some_and(|c| explorer_ops::is_same_or_descendant(&pending.path, &c.path))
                {
                    self.explorer_clipboard = None;
                }
                if self
                    .selected_explorer
                    .as_ref()
                    .and_then(|s| s.disk_path.as_ref())
                    .is_some_and(|p| explorer_ops::is_same_or_descendant(&pending.path, p))
                {
                    self.selected_explorer = None;
                }

                self.notification = Some((format!("Apagado do disco: {}", pending.name), false));
            }
            Err(error) => self.failure(error),
        }
    }

    fn trigger_new_item_mock(&mut self, kind: NewItemMockKind, target: Option<ExplorerSelection>) {
        let base = match kind {
            NewItemMockKind::JavaProject => "Novo Projeto Java",
            NewItemMockKind::MavenProject => "Novo Projeto Maven",
            NewItemMockKind::EmptyProject => "Novo Projeto (pasta vazia)",
            NewItemMockKind::Package => "Novo Pacote Java",
            NewItemMockKind::Class => "Nova Classe Java",
            NewItemMockKind::Interface => "Nova Interface Java",
            NewItemMockKind::Record => "Novo Record Java",
            NewItemMockKind::Enum => "Novo Enum Java",
            NewItemMockKind::FileWithExtension => "Novo Arquivo (solicitará extensão)",
        };
        let msg = match target {
            Some(sel) => format!("[Mock] {base} em '{}' — em breve na criação de projetos", sel.name),
            None => format!("[Mock] {base} — em breve na criação de projetos"),
        };
        self.notification = Some((msg, false));
    }

    fn open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Abrir arquivo na Black Hole")
            .pick_file()
        {
            self.open_path(path);
        }
    }

    fn folder_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Importar projeto / pasta ao workspace")
            .pick_folder()
        {
            self.add_project_path(&path);
        }
    }

    fn save_document(&mut self, id: u64, save_as: bool) -> bool {
        let Some(index) = self.documents.iter().position(|d| d.id == id) else {
            return false;
        };
        let result = if save_as || self.documents[index].path.is_none() {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Salvar arquivo como")
                .set_file_name(&self.documents[index].name);
            if let Some(parent) = self.documents[index].path.as_ref().and_then(|p| p.parent()) {
                dialog = dialog.set_directory(parent);
            }
            let Some(path) = dialog.save_file() else {
                return false;
            };
            if self
                .documents
                .iter()
                .any(|d| d.id != id && d.path.as_ref().is_some_and(|p| same_file_path(p, &path)))
            {
                self.failure("Este destino já está aberto em outra aba. Salve o documento por essa aba ou escolha um novo nome.".into());
                return false;
            }
            self.documents[index].save_as(path)
        } else {
            self.documents[index].save()
        };
        match result {
            Ok(()) => {
                self.notification = Some((format!("{} salvo", self.documents[index].name), false));
                true
            }
            Err(error) => {
                self.failure(error);
                false
            }
        }
    }

    fn request_tab_close(&mut self, id: u64) {
        if self.documents.iter().any(|d| d.id == id && d.is_dirty()) {
            self.pending_close = Some(PendingClose::Tab(id));
        } else {
            self.close_tab(id);
        }
    }

    fn close_tab(&mut self, id: u64) {
        self.documents.retain(|d| d.id != id);
        self.tabs.retain(|&t| t != id);
        if self.active == id {
            self.active = self.tabs.last().copied().unwrap_or(0);
        }
    }

    fn discard_tab(&mut self, id: u64) {
        // A sample is recreated from its source when explicitly reopened.
        self.close_tab(id);
    }

    fn sample(&mut self, name: &str) {
        if let Some(id) = self
            .documents
            .iter()
            .find(|d| d.name == name && d.path.is_none())
            .map(|d| d.id)
        {
            self.activate(id);
            return;
        }
        let text = match name {
            "Main.java" => MAIN,
            "pom.xml" => POM,
            _ => GREETER,
        };
        let id = self.next_id;
        self.next_id += 1;
        self.documents.push(Document::sample(id, name, text));
        self.activate(id);
    }

    fn run_target_document(&self) -> Option<&Document> {
        self.active_index()
            .and_then(|i| self.documents.get(i))
            .or_else(|| self.documents.iter().find(|d| d.language() == "java"))
            .or_else(|| self.documents.first())
    }

    fn commit_dirty_documents_for_run(&mut self, ids: &[u64]) -> bool {
        for &id in ids {
            let is_in_memory = self
                .documents
                .iter()
                .find(|d| d.id == id)
                .is_some_and(|d| d.path.is_none());
            if is_in_memory {
                if let Some(doc) = self.documents.iter_mut().find(|d| d.id == id) {
                    *doc = Document::sample(doc.id, doc.name.clone(), doc.text.clone());
                }
            } else if !self.save_document(id, false) {
                return false;
            }
        }
        true
    }

    fn register_instance_session(
        &mut self,
        id: RunInstanceId,
        project_name: String,
        main_class: String,
        build_number: Option<u64>,
    ) {
        if !self.instances.iter().any(|s| s.id == id) {
            self.instances.push(TerminalSession {
                id,
                project_name: project_name.clone(),
                main_class: main_class.clone(),
                build_number,
                pid: None,
                state: RunState::Preparing,
                stdin_input: String::new(),
                focus_stdin: false,
                auto_stdin_sent: false,
            });
        }
        if !self.execution_history.iter().any(|h| h.instance_id == id) {
            self.execution_history.push(ExecutionHistoryEntry {
                instance_id: id,
                project_name,
                main_class,
                build_number,
                pid: None,
                state: RunState::Preparing,
                timing: InstanceTimingSnapshot::default(),
                diagnostics: Vec::new(),
            });
        }
        self.active_instance = Some(id);
        self.console = true;
        self.problems = false;
    }

    fn begin_build_and_run(&mut self, plan: RunTargetPlan) {
        let initial_main = plan
            .main_source_hint
            .as_deref()
            .and_then(|s| Path::new(s).file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("Main")
            .to_owned();
        let display_name = plan.display_name.clone();
        let instance_id = self.runtime.start_build_and_run(plan);
        self.register_instance_session(instance_id, display_name, initial_main, None);
    }

    fn begin_snapshot_run(&mut self, snapshot: SnapshotSummary) {
        match self.runtime.start_snapshot_run(snapshot.id) {
            Ok(instance_id) => {
                self.register_instance_session(
                    instance_id,
                    snapshot.project_name,
                    snapshot.main_class,
                    Some(snapshot.build_number),
                );
            }
            Err(error) => self.failure(error),
        }
    }

    fn trigger_run(&mut self) {
        if let Err(error) = self.runtime.jdk_status() {
            self.failure(error);
            return;
        }
        let Some(active_doc) = self.run_target_document().cloned() else {
            self.failure("Abra ou selecione um arquivo Java antes de executar.".into());
            return;
        };
        let plan = match self
            .runtime
            .plan_run(&active_doc, &self.documents, &self.projects)
        {
            Ok(plan) => plan,
            Err(error) => {
                self.failure(error);
                return;
            }
        };

        if !plan.dirty_doc_ids.is_empty() {
            if self.auto_save_run {
                let dirty_ids = plan.dirty_doc_ids.clone();
                if !self.commit_dirty_documents_for_run(&dirty_ids) {
                    return;
                }
                let Some(refreshed_active) = self.run_target_document().cloned() else {
                    return;
                };
                match self
                    .runtime
                    .plan_run(&refreshed_active, &self.documents, &self.projects)
                {
                    Ok(fresh_plan) => self.begin_build_and_run(fresh_plan),
                    Err(error) => self.failure(error),
                }
            } else {
                self.pre_run_modal = Some(plan);
            }
            return;
        }

        self.begin_build_and_run(plan);
    }

    fn process_runtime_events(&mut self) {
        for event in self.runtime.poll_events() {
            match event {
                RuntimeEvent::PreparationStarted {
                    instance_id,
                    project_key,
                    display_name,
                } => {
                    let fallback_name = if display_name.is_empty() {
                        project_key.display_name()
                    } else {
                        display_name
                    };
                    if let Some(session) = self.instances.iter_mut().find(|s| s.id == instance_id) {
                        session.project_name = fallback_name.clone();
                    }
                    if let Some(entry) = self
                        .execution_history
                        .iter_mut()
                        .find(|h| h.instance_id == instance_id)
                    {
                        entry.project_name = fallback_name;
                    }
                    self.console = true;
                }
                RuntimeEvent::BuildSucceeded {
                    instance_id,
                    snapshot,
                } => {
                    self.diagnostics.clear();
                    self.last_build_checked = Some(snapshot.build_number);
                    if let Some(session) = self.instances.iter_mut().find(|s| s.id == instance_id) {
                        session.project_name = snapshot.project_name.clone();
                        session.main_class = snapshot.main_class.clone();
                        session.build_number = Some(snapshot.build_number);
                    }
                    if let Some(entry) = self
                        .execution_history
                        .iter_mut()
                        .find(|h| h.instance_id == instance_id)
                    {
                        entry.project_name = snapshot.project_name;
                        entry.main_class = snapshot.main_class;
                        entry.build_number = Some(snapshot.build_number);
                    }
                }
                RuntimeEvent::BuildFailed {
                    instance_id,
                    project_key,
                    diagnostics,
                    raw_stderr,
                    preserved_snapshot,
                } => {
                    self.diagnostics = diagnostics.clone();
                    self.console = true;
                    let fail_state = RunState::Failed {
                        reason: if raw_stderr.is_empty() {
                            "Erro de compilação".into()
                        } else {
                            "Erro de compilação (javac)".into()
                        },
                    };
                    let project_display = project_key.display_name();
                    if let Some(session) = self.instances.iter_mut().find(|s| s.id == instance_id) {
                        session.project_name = project_display.clone();
                        if let Some(snap) = &preserved_snapshot {
                            session.build_number = Some(snap.build_number);
                        }
                        session.state = fail_state.clone();
                    }
                    if let Some(entry) = self
                        .execution_history
                        .iter_mut()
                        .find(|h| h.instance_id == instance_id)
                    {
                        entry.project_name = project_display;
                        if let Some(snap) = preserved_snapshot {
                            entry.build_number = Some(snap.build_number);
                        }
                        entry.state = fail_state;
                        entry.diagnostics = diagnostics;
                    }
                    self.notification = Some(("Falha na compilação Java (javac)".into(), true));
                }
                RuntimeEvent::InstanceStarted {
                    instance_id,
                    snapshot,
                    pid,
                } => {
                    if let Some(session) = self.instances.iter_mut().find(|s| s.id == instance_id) {
                        session.project_name = snapshot.project_name.clone();
                        session.main_class = snapshot.main_class.clone();
                        session.build_number = Some(snapshot.build_number);
                        session.pid = Some(pid);
                        session.state = RunState::Running { pid };
                    }
                    if let Some(entry) = self
                        .execution_history
                        .iter_mut()
                        .find(|h| h.instance_id == instance_id)
                    {
                        entry.project_name = snapshot.project_name;
                        entry.main_class = snapshot.main_class;
                        entry.build_number = Some(snapshot.build_number);
                        entry.pid = Some(pid);
                        entry.state = RunState::Running { pid };
                    }
                    self.notification = Some((
                        format!("Execução #{instance_id} iniciada (PID {pid})"),
                        false,
                    ));
                }
                RuntimeEvent::OutputUpdated { instance_id } => {
                    if let Some(auto_line) = self.auto_stdin_line.clone()
                        && let Some(session) =
                            self.instances.iter_mut().find(|s| s.id == instance_id)
                        && !session.auto_stdin_sent
                        && let Some(out) = self.runtime.instance_output(instance_id)
                    {
                        let has_process_stdout = out
                            .entries()
                            .iter()
                            .any(|e| matches!(e.stream, StreamKind::Stdout));
                        if has_process_stdout
                            && !out.combined_text().is_empty()
                            && self.runtime.send_stdin_line(instance_id, auto_line).is_ok()
                        {
                            session.auto_stdin_sent = true;
                        }
                    }
                }
                RuntimeEvent::InputWaitChanged {
                    instance_id,
                    waiting,
                } => {
                    if waiting
                        && let Some(session) =
                            self.instances.iter_mut().find(|s| s.id == instance_id)
                    {
                        session.focus_stdin = true;
                    }
                }
                RuntimeEvent::StateChanged { instance_id, state } => {
                    if let Some(session) = self.instances.iter_mut().find(|s| s.id == instance_id) {
                        if let RunState::Running { pid } = state {
                            session.pid = Some(pid);
                        }
                        session.state = state.clone();
                    }
                    if let Some(entry) = self
                        .execution_history
                        .iter_mut()
                        .find(|h| h.instance_id == instance_id)
                    {
                        if let RunState::Running { pid } = state {
                            entry.pid = Some(pid);
                        }
                        entry.state = state;
                    }
                }
            }
        }
        for session in &mut self.instances {
            if let Some(latest) = self.runtime.instance_state(session.id) {
                session.state = latest;
            }
        }
        for entry in &mut self.execution_history {
            if let Some(latest) = self.runtime.instance_state(entry.instance_id) {
                entry.state = latest;
            }
            if let Some(timing) = self.runtime.instance_timing(entry.instance_id) {
                entry.timing = timing;
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F5)) {
            self.trigger_run();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::O)) {
            self.open_dialog();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::S))
            && self.active != 0
        {
            self.save_document(self.active, true);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::S))
            && self.active != 0
        {
            self.save_document(self.active, false);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::P)) {
            self.palette = true;
            self.palette_focus = true;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::B)) {
            self.explorer = !self.explorer;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::J)) {
            self.console = !self.console;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Comma)) {
            self.settings = !self.settings;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::W)) && self.active != 0 {
            self.request_tab_close(self.active);
        }
        if self.explorer && self.explorer_focused && !ctx.egui_wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::C)) {
                self.copy_explorer_target(None);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::V)) {
                self.paste_into_explorer_target(None);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Delete)) {
                self.request_delete_from_disk(None);
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.palette = false;
            self.settings = false;
            self.context_menu = None;
            self.pending_delete = None;
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        theme::gradient(ui.painter(), rect, Color32::from_rgb(30, 47, 61), SURFACE);
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 1., Stroke::new(1., BORDER));
        ui.horizontal_centered(|ui| {
            ui.add_space(16.);
            icons::logo(ui, 32.).on_hover_text("Black Hole");
            let search_width = (ui.available_width() - 220.).clamp(220., 440.);
            let desired_left = rect.center().x - search_width * 0.5;
            let max_lead = (ui.available_width() - search_width - 185.).max(16.);
            let lead_space = (desired_left - ui.cursor().left()).clamp(16., max_lead);
            ui.add_space(lead_space);
            let search_shadow = ui.painter().add(egui::Shape::Noop);
            let response = ui.add_sized(
                [search_width, 34.],
                egui::Button::new(
                    RichText::new("Buscar arquivo ou comando      Ctrl P")
                        .color(SECONDARY)
                        .size(12.),
                )
                .fill(Color32::from_rgb(18, 30, 41))
                .stroke(Stroke::new(1., Color32::from_rgb(57, 77, 92)))
                .corner_radius(7),
            );
            ui.painter().set(
                search_shadow,
                egui::Shape::Rect(
                    egui::epaint::Shadow {
                        offset: [2, 3],
                        blur: 8,
                        spread: 0,
                        color: Color32::from_black_alpha(95),
                    }
                    .as_shape(response.rect, 7),
                ),
            );
            ui.painter().hline(
                (response.rect.left() + 7.)..=(response.rect.right() - 7.),
                response.rect.bottom(),
                Stroke::new(1., Color32::from_rgba_unmultiplied(109, 148, 171, 35)),
            );
            if response.clicked() {
                self.palette = true;
                self.palette_focus = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.);
                let jdk_ok = self.runtime.jdk_status().is_ok();
                let has_target =
                    self.run_target_document().is_some() || !self.projects.is_empty();
                let can_run = jdk_ok && has_target;
                let run_shadow = ui.painter().add(egui::Shape::Noop);
                let run_fg = if can_run { CANVAS } else { SECONDARY };
                let run_fill = if can_run { ACCENT } else { RAISED };
                let run_button = egui::Button::new(
                    RichText::new("    Executar")
                        .size(13.)
                        .strong()
                        .color(run_fg),
                )
                .fill(run_fill)
                .stroke(Stroke::new(1., if can_run { ACCENT } else { BORDER }))
                .corner_radius(7)
                .min_size(Vec2::new(106., 34.));
                let run_resp = ui
                    .add_enabled(can_run, run_button)
                    .on_hover_text(
                        "Executar código Java · F5\nInicia uma nova instância no Terminal Nativo",
                    )
                    .on_disabled_hover_text(if !jdk_ok {
                        "JDK 21 não encontrado. Configure o caminho do JDK em Configurações (Ctrl+,)."
                    } else {
                        "Abra ou selecione um arquivo/projeto Java para executar."
                    });
                if can_run {
                    ui.painter().set(
                        run_shadow,
                        egui::Shape::Rect(
                            egui::epaint::Shadow {
                                offset: [2, 3],
                                blur: 8,
                                spread: 0,
                                color: Color32::from_black_alpha(110),
                            }
                            .as_shape(run_resp.rect, 7),
                        ),
                    );
                }
                let play_rect = egui::Rect::from_center_size(
                    egui::pos2(run_resp.rect.left() + 20., run_resp.rect.center().y),
                    Vec2::splat(16.),
                );
                icons::draw(ui.painter(), play_rect, Icon::Play, run_fg);
                if run_resp.clicked() {
                    self.trigger_run();
                }
                ui.add_space(6.);
                let save_shadow = ui.painter().add(egui::Shape::Noop);
                let save = icons::button(ui, Icon::Save, "Salvar · Ctrl+S", false);
                ui.painter().set(
                    save_shadow,
                    egui::Shape::Rect(
                        egui::epaint::Shadow {
                            offset: [2, 3],
                            blur: 6,
                            spread: 0,
                            color: Color32::from_black_alpha(110),
                        }
                        .as_shape(save.rect, 5),
                    ),
                );
                if save.clicked() && self.active != 0 {
                    self.save_document(self.active, false);
                }
            });
        });
    }

    fn rail(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(12.);
            if icons::button(ui, Icon::Files, "Explorador · Ctrl+B", self.explorer).clicked() {
                self.explorer = !self.explorer;
            }
            ui.add_space(10.);
            if icons::button(ui, Icon::Search, "Buscar arquivos · Ctrl+P", self.palette).clicked()
            {
                self.palette = true;
                self.palette_focus = true;
            }
            ui.add_space(10.);
            if icons::button(ui, Icon::Console, "Console · Ctrl+J", self.console).clicked() {
                self.console = !self.console;
            }
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                ui.add_space(12.);
                if icons::button(ui, Icon::Settings, "Configurações", self.settings).clicked() {
                    self.settings = !self.settings;
                }
                ui.add_space(12.);
                ui.label(RichText::new("02").monospace().size(11.).color(MUTED))
                    .on_hover_text("Protótipo 02");
            });
        });
    }

    fn explorer_ui(&mut self, ui: &mut egui::Ui) {
        let panel_rect = ui.max_rect();
        if ui.ctx().input(|i| i.pointer.any_pressed()) {
            if let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                if panel_rect.contains(pos) {
                    self.explorer_focused = true;
                } else if self.context_menu.is_none() {
                    self.explorer_focused = false;
                }
            }
        }

        let can_copy = self
            .selected_explorer
            .as_ref()
            .is_some_and(|sel| sel.disk_path.is_some());
        let can_paste = self.explorer_clipboard.is_some();

        ui.horizontal(|ui| {
            label(ui, "EXPLORADOR", SECONDARY, 11.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if icons::small_button(
                    ui,
                    Icon::Import,
                    "Importar projeto / Adicionar pasta",
                    24.,
                    ACCENT,
                )
                .clicked()
                {
                    self.folder_dialog();
                }
                let paste_resp = ui.add_enabled_ui(can_paste, |ui| {
                    let tip = if let Some(clip) = &self.explorer_clipboard {
                        format!("Colar '{}' · Ctrl+V", clip.name)
                    } else {
                        "Colar · Ctrl+V (copie um arquivo, pasta ou projeto primeiro)".to_owned()
                    };
                    icons::small_button(
                        ui,
                        Icon::Paste,
                        &tip,
                        24.,
                        if can_paste { TEXT } else { MUTED },
                    )
                });
                if can_paste && paste_resp.inner.clicked() {
                    self.paste_into_explorer_target(None);
                }
                let copy_resp = ui.add_enabled_ui(can_copy, |ui| {
                    let tip = if let Some(sel) = &self.selected_explorer {
                        if sel.disk_path.is_some() {
                            format!("Copiar '{}' · Ctrl+C", sel.name)
                        } else {
                            "Copiar · Ctrl+C (disponível para projetos em disco)".to_owned()
                        }
                    } else {
                        "Copiar · Ctrl+C (selecione um arquivo, pasta ou projeto)".to_owned()
                    };
                    icons::small_button(
                        ui,
                        Icon::Copy,
                        &tip,
                        24.,
                        if can_copy { TEXT } else { MUTED },
                    )
                });
                if can_copy && copy_resp.inner.clicked() {
                    self.copy_explorer_target(None);
                }
            });
        });
        ui.add_space(8.);
        let mut sample_open = None;
        let mut path_open = None;
        let mut clicked_selection: Option<ExplorerSelection> = None;
        let mut right_clicked: Option<(egui::Pos2, ExplorerSelection)> = None;
        let trees = build_explorer_trees(&self.projects);
        let scroll_out = egui::ScrollArea::vertical()
            .id_salt("explorer-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for (index, root) in trees.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(8.);
                    }
                    render_explorer_node(
                        ui,
                        root,
                        0,
                        &[],
                        true,
                        &self.documents,
                        self.active,
                        self.selected_explorer.as_ref().map(|s| s.key.as_str()),
                        &mut self.expanded_nodes,
                        &mut sample_open,
                        &mut path_open,
                        &mut clicked_selection,
                        &mut right_clicked,
                    );
                }
                let remaining = ui.available_size_before_wrap();
                let empty_h = remaining.y.max(36.0);
                let (_, empty_resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width().max(100.0), empty_h),
                    Sense::click(),
                );
                if empty_resp.secondary_clicked() {
                    let pos = empty_resp
                        .interact_pointer_pos()
                        .unwrap_or(empty_resp.rect.left_top());
                    self.explorer_focused = true;
                    self.context_menu = Some(ExplorerContextMenu {
                        pos,
                        target: None,
                        open_submenu: None,
                        submenu_anchor_y: pos.y,
                        just_opened: true,
                    });
                } else if empty_resp.clicked() {
                    self.explorer_focused = true;
                }
            });
        let _ = scroll_out;
        if let Some(sel) = clicked_selection {
            self.selected_explorer = Some(sel);
            self.explorer_focused = true;
        }
        if let Some((pos, sel)) = right_clicked {
            self.selected_explorer = Some(sel.clone());
            self.explorer_focused = true;
            self.context_menu = Some(ExplorerContextMenu {
                pos,
                target: Some(sel),
                open_submenu: None,
                submenu_anchor_y: pos.y,
                just_opened: true,
            });
        }
        if let Some(name) = sample_open {
            self.sample(name);
        }
        if let Some(path) = path_open {
            self.open_path(path);
        }
    }

    fn tabs_ui(&mut self, ui: &mut egui::Ui) {
        let mut choose = None;
        let mut close = None;
        let bar_height = 34.0;
        let slant = 10.0;
        let bar_rect = egui::Rect::from_min_size(
            ui.cursor().min,
            Vec2::new(ui.available_width(), bar_height),
        );
        ui.painter()
            .rect_filled(bar_rect, 0.0, Color32::from_rgb(19, 28, 38));
        ui.painter()
            .hline(bar_rect.x_range(), bar_rect.top(), Stroke::new(1., BORDER));
        ui.painter().hline(
            bar_rect.x_range(),
            bar_rect.bottom() - 1.,
            Stroke::new(1., BORDER),
        );

        egui::ScrollArea::horizontal()
            .id_salt("tabs-scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.set_min_height(bar_height);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let tab_count = self.tabs.len();
                    for (idx, &id) in self.tabs.iter().enumerate() {
                        let Some(d) = self.documents.iter().find(|d| d.id == id) else {
                            continue;
                        };
                        let active = id == self.active;
                        let (tab_icon, tab_icon_color) = file_icon_for_name(&d.name);
                        let name = format!("{}{}", d.name, if d.is_dirty() { "  •" } else { "" });
                        let font_id = FontId::proportional(13.);
                        let galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(
                                name.clone(),
                                font_id,
                                if active { TEXT } else { SECONDARY },
                            )
                        });
                        let left_pad = if idx == 0 { 14. } else { 18. };
                        let tab_w = (left_pad + 14. + 8. + galley.size().x + 10. + 16. + 18.)
                            .max(116.);
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(tab_w, bar_height),
                            Sense::click(),
                        );
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = resp.hovered();

                        let left_top_x = if idx == 0 {
                            rect.left()
                        } else {
                            rect.left() + slant * 0.5
                        };
                        let left_bot_x = if idx == 0 {
                            rect.left()
                        } else {
                            rect.left() - slant * 0.5
                        };
                        let right_top_x = rect.right() + slant * 0.5;
                        let right_bot_x = rect.right() - slant * 0.5;

                        let poly = vec![
                            egui::pos2(left_top_x, rect.top() + 1.),
                            egui::pos2(right_top_x, rect.top() + 1.),
                            egui::pos2(right_bot_x, rect.bottom() - 1.),
                            egui::pos2(left_bot_x, rect.bottom() - 1.),
                        ];
                        let fill = if active {
                            EDITOR
                        } else if hovered {
                            Color32::from_rgb(28, 41, 54)
                        } else {
                            Color32::from_rgb(19, 28, 38)
                        };
                        ui.painter()
                            .add(egui::Shape::convex_polygon(poly, fill, Stroke::NONE));

                        if active {
                            ui.painter().line_segment(
                                [
                                    egui::pos2(left_top_x, rect.top() + 1.),
                                    egui::pos2(right_top_x, rect.top() + 1.),
                                ],
                                Stroke::new(2., ACCENT),
                            );
                        }

                        if idx + 1 < tab_count || active || hovered {
                            ui.painter().line_segment(
                                [
                                    egui::pos2(right_top_x, rect.top() + 1.),
                                    egui::pos2(right_bot_x, rect.bottom() - 1.),
                                ],
                                Stroke::new(
                                    1.2,
                                    if active || hovered {
                                        ACCENT.gamma_multiply(0.55)
                                    } else {
                                        BORDER
                                    },
                                ),
                            );
                        }

                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(rect.left() + left_pad + 7., rect.center().y),
                            Vec2::splat(15.),
                        );
                        icons::draw(ui.painter(), icon_rect, tab_icon, tab_icon_color);

                        let text_pos = egui::pos2(
                            icon_rect.right() + 8.,
                            rect.center().y - galley.size().y * 0.5,
                        );
                        let text_color = if active || hovered { TEXT } else { SECONDARY };
                        ui.painter().galley(text_pos, galley, text_color);

                        let close_rect = egui::Rect::from_center_size(
                            egui::pos2(rect.right() - 16., rect.center().y),
                            Vec2::splat(16.),
                        );
                        let close_resp = ui
                            .interact(
                                close_rect,
                                ui.scope_id().with(("editor-tab-close", id)),
                                Sense::click(),
                            )
                            .on_hover_text("Fechar aba · Ctrl+W")
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if close_resp.hovered() {
                            ui.painter().rect_filled(close_rect, 4.0, RAISED);
                        }
                        icons::draw(
                            ui.painter(),
                            close_rect.shrink(3.),
                            Icon::Close,
                            if active || close_resp.hovered() {
                                TEXT
                            } else {
                                SECONDARY
                            },
                        );

                        if close_resp.clicked() {
                            close = Some(id);
                        } else if resp.clicked() {
                            choose = Some(id);
                        }
                    }
                });
            });
        if let Some(id) = choose {
            self.activate(id);
        }
        if let Some(id) = close {
            self.request_tab_close(id);
        }
    }

    fn editor_ui(&mut self, ui: &mut egui::Ui) {
        self.tabs_ui(ui);
        let Some(index) = self.active_index() else {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    icons::logo(ui, 56.);
                    ui.add_space(12.);
                    ui.heading("Espaço para a próxima ideia");
                    label(
                        ui,
                        "Abra um arquivo com Ctrl+O ou explore os exemplos.",
                        SECONDARY,
                        14.,
                    );
                });
            });
            return;
        };
        let font_size = self.font_size;
        let lang = self.documents[index].language();
        let theme = egui_extras::syntax_highlighting::CodeTheme::dark(font_size);
        let doc_id = self.documents[index].id;
        let line_count = self.documents[index].text.split('\n').count();
        egui::ScrollArea::both()
            .id_salt(("editor-scroll", doc_id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(6.);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let font = FontId::monospace(font_size);
                    let row_height = ui.fonts_mut(|f| f.row_height(&font));
                    let (gutter, _) = ui.allocate_exact_size(
                        Vec2::new(
                            56.,
                            (line_count as f32 * row_height).max(ui.available_height()),
                        ),
                        egui::Sense::hover(),
                    );
                    ui.add_space(12.);
                    let mut layouter =
                        |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, _wrap_width: f32| {
                            let mut job = egui_extras::syntax_highlighting::highlight(
                                ui.ctx(),
                                ui.style(),
                                &theme,
                                buffer.as_str(),
                                lang,
                            );
                            job.wrap.max_width = f32::INFINITY;
                            for section in &mut job.sections {
                                section.format.font_id = FontId::monospace(font_size);
                                // Base16 Mocha's comment color is too dim on our editor surface.
                                if section.format.color == Color32::from_rgb(126, 112, 90) {
                                    section.format.color = MUTED;
                                }
                            }
                            ui.fonts_mut(|f| f.layout_job(job))
                        };
                    let output = TextEdit::multiline(&mut self.documents[index].text)
                        .id(egui::Id::unique(("document", doc_id)))
                        .font(font.clone())
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(line_count.max(24))
                        .frame(egui::Frame::NONE)
                        .layouter(&mut layouter)
                        .show(ui);
                    if let Some(range) = output.cursor_range {
                        let char_index: usize = range.primary.index.into();
                        let preceding: String = self.documents[index]
                            .text
                            .chars()
                            .take(char_index)
                            .collect();
                        self.line = preceding.bytes().filter(|&b| b == b'\n').count() + 1;
                        self.column =
                            preceding.rsplit('\n').next().unwrap_or("").chars().count() + 1;
                    }
                    let gutter_bottom = gutter.bottom().max(output.response.rect.bottom());
                    ui.painter().vline(
                        gutter.right() - 3.,
                        gutter.top()..=gutter_bottom,
                        Stroke::new(1., Color32::from_rgb(28, 40, 52)),
                    );
                    let mut logical_line = 1usize;
                    let mut is_start_of_logical_line = true;
                    for row in &output.galley.rows {
                        if is_start_of_logical_line {
                            let row_rect = row.rect();
                            let y = output.galley_pos.y + row_rect.center().y;
                            ui.painter().text(
                                egui::pos2(gutter.right() - 14., y),
                                egui::Align2::RIGHT_CENTER,
                                logical_line.to_string(),
                                font.clone(),
                                if logical_line == self.line {
                                    ACCENT
                                } else {
                                    MUTED.gamma_multiply(0.8)
                                },
                            );
                        }
                        if row.ends_with_newline {
                            logical_line += 1;
                            is_start_of_logical_line = true;
                        } else {
                            is_start_of_logical_line = false;
                        }
                    }
                });
            });
    }

    fn console_ui(&mut self, ui: &mut egui::Ui) {
        if self.active_instance.is_none()
            || !self
                .instances
                .iter()
                .any(|s| Some(s.id) == self.active_instance)
        {
            self.active_instance = self.instances.last().map(|s| s.id);
        }

        let active_id = self.active_instance;
        let active_is_running = active_id
            .and_then(|id| self.instances.iter().find(|s| s.id == id))
            .is_some_and(|s| matches!(s.state, RunState::Preparing | RunState::Running { .. }));
        let any_running = self
            .instances
            .iter()
            .any(|s| matches!(s.state, RunState::Preparing | RunState::Running { .. }));
        if any_running {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        let active_has_output = active_id
            .and_then(|id| self.runtime.instance_output(id))
            .is_some_and(|out| !out.is_empty());

        let mut select_instance = None;
        let mut close_instance = None;
        let mut stop_clicked = false;
        let mut clear_clicked = false;
        let mut clear_history_clicked = false;

        let header_h = 30.0;
        let slant = 10.0;
        let header_rect = egui::Rect::from_min_size(
            ui.cursor().min,
            Vec2::new(ui.available_width(), header_h),
        );
        ui.painter()
            .hline(header_rect.x_range(), header_rect.top(), Stroke::new(1., BORDER));
        ui.painter().hline(
            header_rect.x_range(),
            header_rect.bottom() - 1.,
            Stroke::new(1., BORDER),
        );

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), header_h),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                let term_title = if self.instances.is_empty() {
                    "Terminal".to_owned()
                } else {
                    format!("Terminal ({})", self.instances.len())
                };
                let prob_count = if !self.diagnostics.is_empty() {
                    self.diagnostics.len()
                } else {
                    self.execution_history.len()
                };
                let prob_title = if prob_count == 0 {
                    "Problemas".to_owned()
                } else {
                    format!("Problemas ({prob_count})")
                };
                let prob_color = if !self.diagnostics.is_empty() {
                    ERROR
                } else if self.problems {
                    TEXT
                } else {
                    SECONDARY
                };

                let term_clicked = draw_slanted_guide_tab(
                    ui,
                    &term_title,
                    !self.problems,
                    true,
                    header_h,
                    slant,
                    if !self.problems { TEXT } else { SECONDARY },
                );
                if term_clicked {
                    self.problems = false;
                }

                let prob_clicked = draw_slanted_guide_tab(
                    ui,
                    &prob_title,
                    self.problems,
                    false,
                    header_h,
                    slant,
                    prob_color,
                );
                if prob_clicked {
                    self.problems = true;
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    ui.add_space(4.);
                    if icons::button(ui, Icon::Close, "Recolher painel · Ctrl+J", false).clicked() {
                        self.console = false;
                    }
                    if self.problems {
                        if !self.execution_history.is_empty()
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Limpar histórico")
                                            .size(11.5)
                                            .color(SECONDARY),
                                    )
                                    .min_size(Vec2::new(98., 24.)),
                                )
                                .on_hover_text("Limpar histórico de execuções")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            clear_history_clicked = true;
                        }
                    } else if active_id.is_some() {
                        if ui
                            .add_enabled(
                                active_has_output,
                                egui::Button::new(
                                    RichText::new("Limpar").size(11.5).color(SECONDARY),
                                )
                                .min_size(Vec2::new(58., 24.)),
                            )
                            .on_hover_text("Limpar saída da instância ativa")
                            .clicked()
                        {
                            clear_clicked = true;
                        }
                        let stop_fg = if active_is_running { ERROR } else { SECONDARY };
                        let stop_fill = if active_is_running {
                            Color32::from_rgb(52, 28, 34)
                        } else {
                            SURFACE
                        };
                        let stop_stroke = if active_is_running { ERROR } else { BORDER };
                        let stop_btn = egui::Button::new(
                            RichText::new("   Parar").size(11.5).strong().color(stop_fg),
                        )
                        .fill(stop_fill)
                        .stroke(Stroke::new(1., stop_stroke))
                        .corner_radius(5)
                        .min_size(Vec2::new(68., 24.));
                        let stop_resp = ui
                            .add_enabled(active_is_running, stop_btn)
                            .on_hover_text("Encerrar processo Java desta instância")
                            .on_disabled_hover_text("Este processo já foi finalizado.");
                        let stop_icon_rect = egui::Rect::from_center_size(
                            egui::pos2(stop_resp.rect.left() + 14., stop_resp.rect.center().y),
                            Vec2::splat(12.),
                        );
                        icons::draw(ui.painter(), stop_icon_rect, Icon::Stop, stop_fg);
                        if stop_resp.clicked() {
                            stop_clicked = true;
                        }
                    }
                });
            },
        );

        if stop_clicked && let Some(id) = self.active_instance {
            self.runtime.stop_instance(id);
        }
        if clear_clicked && let Some(id) = self.active_instance {
            self.runtime.clear_instance_output(id);
        }
        if clear_history_clicked {
            self.execution_history.clear();
        }

        ui.add_space(6.);
        let body_height = ui.available_height().max(100.);

        if self.problems {
            self.problems_tab_ui(ui, body_height);
            return;
        }

        let Some(active_id) = self.active_instance else {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), body_height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.add_space(12.);
                    ui.horizontal(|ui| {
                        ui.add_space(14.);
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(36.), Sense::hover());
                        ui.painter().rect_filled(r, 8, RAISED);
                        icons::draw(ui.painter(), r, Icon::Console, SECONDARY);
                        ui.add_space(10.);
                        ui.vertical(|ui| {
                            label(ui, "Terminal Nativo Java pronto", TEXT, 13.);
                            ui.add_space(3.);
                            ui.label(
                                RichText::new(
                                    "Pressione Executar (F5) para compilar com javac e iniciar uma instância isolada.",
                                )
                                .size(12.)
                                .color(SECONDARY),
                            );
                        });
                    });
                },
            );
            return;
        };

        let Some(session_idx) = self.instances.iter().position(|s| s.id == active_id) else {
            return;
        };

        let timing = self.runtime.instance_timing(active_id).unwrap_or_default();
        let meta_left = {
            let session = &self.instances[session_idx];
            let build_str = session
                .build_number
                .map(|b| format!("Build #{b}"))
                .unwrap_or_else(|| "Build em preparação".to_owned());
            let pid_str = session
                .pid
                .map(|pid| format!(" · PID {pid}"))
                .unwrap_or_default();
            format!(
                "{} · {} · {}{}",
                session.project_name, session.main_class, build_str, pid_str
            )
        };
        let (status_badge, status_color) = match &self.instances[session_idx].state {
            RunState::Preparing => ("● Preparando compilação…".to_owned(), WARNING),
            RunState::Running { .. } if timing.waiting_for_input => {
                ("● Aguardando entrada".to_owned(), ACCENT)
            }
            RunState::Running { .. } => ("● Em execução".to_owned(), SUCCESS),
            RunState::Exited { code: 0 } => ("● Concluído (código 0)".to_owned(), SUCCESS),
            RunState::Exited { code } => (format!("● Finalizado (código {code})"), ERROR),
            RunState::StoppedByUser => ("● Interrompido pelo usuário".to_owned(), WARNING),
            RunState::Failed { reason } => (format!("● {reason}"), ERROR),
        };
        let is_running = matches!(self.instances[session_idx].state, RunState::Running { .. });
        let show_stdin_bar = is_running && timing.waiting_for_input;
        let output_buffer = self.runtime.instance_output(active_id).unwrap_or_default();

        let total_w = ui.available_width();
        let right_w = 196.0_f32
            .clamp(175.0, (total_w * 0.28).max(175.0))
            .min(205.0);
        let divider_space = 12.0;
        let main_w = (total_w - right_w - divider_space).max(200.0);
        let mut send_line = None;

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            ui.allocate_ui_with_layout(
                Vec2::new(main_w, body_height),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(SURFACE)
                        .corner_radius(5)
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&meta_left).size(11.5).color(SECONDARY),
                                    )
                                    .truncate(),
                                );
                                if timing.started {
                                    let exec_str = format_elapsed(timing.program_elapsed);
                                    let real_str = format_elapsed(timing.real_elapsed);
                                    let exec_label = if timing.waiting_for_input {
                                        format!("· Exec {exec_str} (pausado)")
                                    } else {
                                        format!("· Exec {exec_str}")
                                    };
                                    ui.label(
                                        RichText::new(exec_label)
                                            .font(FontId::monospace(11.))
                                            .color(if timing.waiting_for_input {
                                                WARNING
                                            } else {
                                                ACCENT
                                            }),
                                    )
                                    .on_hover_text(
                                        "Tempo de execução do programa (pausa enquanto aguarda input)",
                                    );
                                    ui.label(
                                        RichText::new(format!("· Real {real_str}"))
                                            .font(FontId::monospace(11.))
                                            .color(SECONDARY),
                                    )
                                    .on_hover_text("Tempo real (total) desde o início da execução");
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    label(ui, status_badge, status_color, 11.5);
                                });
                            });
                        });

                    ui.add_space(5.);
                    let stdin_reserved = if show_stdin_bar { 46.0 } else { 0.0 };
                    let output_height = (ui.available_height() - stdin_reserved).max(52.);

                    egui::Frame::new()
                        .fill(EDITOR)
                        .stroke(Stroke::new(1., BORDER))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            let inner_h = (output_height - 14.).max(36.);
                            ui.set_min_height(inner_h);
                            ui.set_max_height(inner_h);
                            egui::ScrollArea::vertical()
                                .id_salt(("terminal-output-scroll", active_id))
                                .max_height(inner_h)
                                .auto_shrink([false, false])
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.;
                                    if output_buffer.is_truncated() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(
                                                    "[sistema] Saída anterior truncada para preservar o limite da sessão.",
                                                )
                                                .font(FontId::monospace(12.5))
                                                .color(SECONDARY),
                                            )
                                            .selectable(true),
                                        );
                                    }
                                    for entry in output_buffer.entries() {
                                        if entry.complete_line {
                                            let (line_text, color) = match entry.stream {
                                                StreamKind::Stdout => (entry.text, TEXT),
                                                StreamKind::Stderr => (entry.text, ERROR),
                                                StreamKind::StdinEcho => {
                                                    (format!("> {}", entry.text), ACCENT)
                                                }
                                                StreamKind::System => {
                                                    (format!("[sistema] {}", entry.text), SECONDARY)
                                                }
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(line_text)
                                                        .font(FontId::monospace(13.))
                                                        .color(color),
                                                )
                                                .selectable(true),
                                            );
                                        } else {
                                            let color = match entry.stream {
                                                StreamKind::Stderr => ERROR,
                                                _ => TEXT,
                                            };
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 2.;
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(entry.text)
                                                            .font(FontId::monospace(13.))
                                                            .color(color),
                                                    )
                                                    .selectable(true),
                                                );
                                                if is_running {
                                                    let (cursor_rect, _) = ui.allocate_exact_size(
                                                        Vec2::new(7., 14.),
                                                        Sense::hover(),
                                                    );
                                                    ui.painter()
                                                        .rect_filled(cursor_rect, 1, ACCENT);
                                                }
                                            });
                                        }
                                    }
                                });
                        });

                    if show_stdin_bar {
                        ui.add_space(6.);
                        egui::Frame::new()
                            .fill(SURFACE)
                            .stroke(Stroke::new(1., ACCENT.gamma_multiply(0.55)))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.;
                                    ui.label(
                                        RichText::new(">")
                                            .font(FontId::monospace(14.))
                                            .strong()
                                            .color(ACCENT),
                                    );
                                    let input_width = (ui.available_width() - 82.).max(80.);
                                    let session = &mut self.instances[session_idx];
                                    let input_resp = ui.add(
                                        TextEdit::singleline(&mut session.stdin_input)
                                            .id(egui::Id::unique(("terminal-stdin", active_id)))
                                            .font(FontId::monospace(13.5))
                                            .hint_text(
                                                "Programa aguardando entrada — digite e pressione Enter…",
                                            )
                                            .desired_width(input_width),
                                    );
                                    if session.focus_stdin {
                                        input_resp.request_focus();
                                        session.focus_stdin = false;
                                    }
                                    let pressed_enter = input_resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter));
                                    let clicked_send = ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Enviar")
                                                    .size(12.)
                                                    .strong()
                                                    .color(CANVAS),
                                            )
                                            .fill(ACCENT)
                                            .corner_radius(5)
                                            .min_size(Vec2::new(68., 26.)),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked();
                                    if pressed_enter || clicked_send {
                                        send_line = Some(std::mem::take(&mut session.stdin_input));
                                        input_resp.request_focus();
                                    }
                                });
                            });
                    }
                },
            );

            let (div_rect, _) =
                ui.allocate_exact_size(Vec2::new(divider_space, body_height), Sense::hover());
            let div_x = div_rect.center().x.floor() + 0.5;
            ui.painter()
                .vline(div_x, div_rect.y_range(), Stroke::new(1., BORDER));

            ui.allocate_ui_with_layout(
                Vec2::new(right_w, body_height),
                Layout::top_down(Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(17, 25, 34))
                        .stroke(Stroke::new(1., BORDER))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            let inner_w = (right_w - 14.).max(140.);
                            let inner_h = (body_height - 14.).max(40.);
                            ui.set_min_size(Vec2::new(inner_w, inner_h));
                            ui.set_max_size(Vec2::new(inner_w, inner_h));
                            ui.horizontal(|ui| {
                                ui.add_space(2.);
                                label(ui, "EXECUÇÕES", MUTED, 10.);
                            });
                            ui.add_space(4.);
                            egui::ScrollArea::vertical()
                                .id_salt("terminal-instances-right-tabs")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 5.;
                                    for session in &self.instances {
                                        let is_active = Some(session.id) == self.active_instance;
                                        let pres = classify_terminal_tab(&session.state);
                                        let short_main = session
                                            .main_class
                                            .rsplit('.')
                                            .next()
                                            .unwrap_or(&session.main_class);
                                        let card_fill = match (is_active, pres.is_error) {
                                            (true, true) => Color32::from_rgb(48, 29, 38),
                                            (true, false) => RAISED,
                                            (false, true) => Color32::from_rgb(34, 22, 29),
                                            (false, false) => SURFACE,
                                        };
                                        let card_stroke = if pres.is_error {
                                            Stroke::new(1.5, ERROR)
                                        } else if is_active {
                                            Stroke::new(1.5, ACCENT)
                                        } else {
                                            Stroke::new(1.0, BORDER)
                                        };
                                        let shown = egui::Frame::new()
                                            .fill(card_fill)
                                            .stroke(card_stroke)
                                            .corner_radius(5)
                                            .inner_margin(egui::Margin::symmetric(8, 5))
                                            .show(ui, |ui| {
                                                let content_w = ui.available_width().max(110.);
                                                ui.set_min_width(content_w);
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.;
                                                    let body_w = (content_w - 22.).max(70.);
                                                    let body_resp = ui.allocate_ui_with_layout(
                                                        Vec2::new(body_w, 32.),
                                                        Layout::left_to_right(Align::Center),
                                                        |ui| {
                                                            ui.set_min_size(Vec2::new(body_w, 32.));
                                                            ui.set_max_size(Vec2::new(body_w, 32.));
                                                            ui.spacing_mut().item_spacing.x = 7.;
                                                            let status_icon = match pres.kind {
                                                                TerminalTabStatusKind::Active => {
                                                                    Icon::StatusActive
                                                                }
                                                                TerminalTabStatusKind::Stopped => {
                                                                    Icon::StatusStopped
                                                                }
                                                                TerminalTabStatusKind::Error => {
                                                                    Icon::StatusError
                                                                }
                                                            };
                                                            icons::draw_inline(
                                                                ui,
                                                                status_icon,
                                                                15.,
                                                                pres.status_color,
                                                            );
                                                            ui.vertical(|ui| {
                                                                ui.spacing_mut().item_spacing.y = 1.;
                                                                let title_text = RichText::new(
                                                                    format!(
                                                                        "#{} {}",
                                                                        session.id, short_main
                                                                    ),
                                                                )
                                                                .size(12.)
                                                                .color(if is_active {
                                                                    TEXT
                                                                } else {
                                                                    SECONDARY
                                                                });
                                                                let title_text = if is_active {
                                                                    title_text.strong()
                                                                } else {
                                                                    title_text
                                                                };
                                                                ui.add(
                                                                    egui::Label::new(title_text)
                                                                        .selectable(false)
                                                                        .truncate(),
                                                                );
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(
                                                                            &pres.status_label,
                                                                        )
                                                                        .size(10.5)
                                                                        .color(pres.status_color),
                                                                    )
                                                                    .selectable(false)
                                                                    .truncate(),
                                                                );
                                                            });
                                                        },
                                                    );
                                                    let click_resp = ui
                                                        .interact(
                                                            body_resp.response.rect,
                                                            ui.scope_id()
                                                                .with(("term-tab-select", session.id)),
                                                            Sense::click(),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    if click_resp.clicked() {
                                                        select_instance = Some(session.id);
                                                    }
                                                    if icons::small_button(
                                                        ui,
                                                        Icon::Close,
                                                        "Fechar aba desta instância",
                                                        16.,
                                                        if is_active { TEXT } else { SECONDARY },
                                                    )
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .clicked()
                                                    {
                                                        close_instance = Some(session.id);
                                                    }
                                                });
                                            });
                                        if is_active {
                                            let bar_rect = shown.response.rect;
                                            let bar_color =
                                                if pres.is_error { ERROR } else { ACCENT };
                                            ui.painter().vline(
                                                bar_rect.left() + 1.5,
                                                (bar_rect.top() + 4.)..=(bar_rect.bottom() - 4.),
                                                Stroke::new(2.5, bar_color),
                                            );
                                        }
                                    }
                                });
                        });
                },
            );
        });

        if let Some(line) = send_line
            && let Err(error) = self.runtime.send_stdin_line(active_id, line)
        {
            self.failure(error);
        }
        if let Some(id) = select_instance {
            self.active_instance = Some(id);
            ui.ctx().request_repaint();
        }
        if let Some(id) = close_instance {
            self.runtime.stop_instance(id);
            self.instances.retain(|s| s.id != id);
            if self.active_instance == Some(id) {
                self.active_instance = self.instances.last().map(|s| s.id);
            }
            ui.ctx().request_repaint();
        }
    }

    fn problems_tab_ui(&mut self, ui: &mut egui::Ui, body_height: f32) {
        let mut jump_target = None;
        let mut open_instance = None;
        let diagnostics = self.diagnostics.clone();
        let history = self.execution_history.clone();
        let open_ids: HashSet<RunInstanceId> = self.instances.iter().map(|s| s.id).collect();

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), body_height),
            Layout::top_down(Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(5)
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(16.), egui::Sense::hover());
                            icons::draw(ui.painter(), icon_rect, Icon::Code, SECONDARY);
                            label(
                                ui,
                                "Histórico de execuções e diagnósticos (javac)",
                                TEXT,
                                11.5,
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let summary = if !diagnostics.is_empty() {
                                    format!(
                                        "{} erro(s) · {} execução(ões)",
                                        diagnostics.len(),
                                        history.len()
                                    )
                                } else {
                                    format!("{} execução(ões) registrada(s)", history.len())
                                };
                                label(ui, summary, SECONDARY, 11.);
                            });
                        });
                    });
                ui.add_space(5.);

                let list_h = ui.available_height().max(48.);
                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(1., BORDER))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let inner_h = (list_h - 14.).max(36.);
                        ui.set_min_height(inner_h);
                        ui.set_max_height(inner_h);
                        egui::ScrollArea::vertical()
                            .id_salt("problems-diagnostics-scroll")
                            .max_height(inner_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 5.;
                                if !diagnostics.is_empty() {
                                    label(ui, "DIAGNÓSTICOS DE COMPILAÇÃO", ERROR, 10.5);
                                    for diag in &diagnostics {
                                        let file_name = diag
                                            .file
                                            .as_ref()
                                            .and_then(|p| p.file_name())
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| "javac".to_owned());
                                        let location = match (diag.line, diag.column) {
                                            (Some(line), Some(col)) => {
                                                format!("{file_name}:{line}:{col}")
                                            }
                                            (Some(line), None) => format!("{file_name}:{line}"),
                                            _ => file_name.clone(),
                                        };
                                        let row_text =
                                            format!("[ERRO]  {location}  —  {}", diag.message);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(row_text)
                                                        .font(FontId::monospace(12.5))
                                                        .color(ERROR),
                                                )
                                                .fill(Color32::from_rgb(36, 22, 28))
                                                .stroke(Stroke::new(1., ERROR.gamma_multiply(0.5))),
                                            )
                                            .on_hover_text(
                                                "Clique para posicionar o editor no arquivo/linha",
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            jump_target = Some((
                                                diag.file.clone(),
                                                file_name,
                                                diag.line.unwrap_or(1),
                                                diag.column.unwrap_or(1),
                                            ));
                                        }
                                    }
                                    ui.add_space(6.);
                                }

                                label(ui, "HISTÓRICO DE EXECUÇÕES", MUTED, 10.5);
                                if history.is_empty() {
                                    ui.add_space(4.);
                                    label(
                                        ui,
                                        "Nenhuma execução registrada nesta sessão. Pressione Executar (F5) para iniciar.",
                                        SECONDARY,
                                        12.,
                                    );
                                } else {
                                    for entry in history.iter().rev() {
                                        let pres = classify_terminal_tab(&entry.state);
                                        let short_main = entry
                                            .main_class
                                            .rsplit('.')
                                            .next()
                                            .unwrap_or(&entry.main_class);
                                        let build_part = entry
                                            .build_number
                                            .map(|b| format!("Build #{b}"))
                                            .unwrap_or_else(|| "Sem build".to_owned());
                                        let pid_part = entry
                                            .pid
                                            .map(|p| format!(" · PID {p}"))
                                            .unwrap_or_default();
                                        let time_part = if entry.timing.started {
                                            format!(
                                                " · Exec {} · Real {}",
                                                format_elapsed(entry.timing.program_elapsed),
                                                format_elapsed(entry.timing.real_elapsed)
                                            )
                                        } else {
                                            String::new()
                                        };
                                        let still_open = open_ids.contains(&entry.instance_id);
                                        let frame_resp = egui::Frame::new()
                                            .fill(if pres.is_error {
                                                Color32::from_rgb(34, 22, 29)
                                            } else {
                                                SURFACE
                                            })
                                            .stroke(Stroke::new(
                                                1.,
                                                if pres.is_error {
                                                    ERROR.gamma_multiply(0.55)
                                                } else {
                                                    BORDER
                                                },
                                            ))
                                            .corner_radius(5)
                                            .inner_margin(egui::Margin::symmetric(10, 6))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 8.;
                                                    let status_icon = match pres.kind {
                                                        TerminalTabStatusKind::Active => {
                                                            Icon::StatusActive
                                                        }
                                                        TerminalTabStatusKind::Stopped => {
                                                            Icon::StatusStopped
                                                        }
                                                        TerminalTabStatusKind::Error => {
                                                            Icon::StatusError
                                                        }
                                                    };
                                                    icons::draw_inline(
                                                        ui,
                                                        status_icon,
                                                        14.,
                                                        pres.status_color,
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "#{} {}",
                                                            entry.instance_id, short_main
                                                        ))
                                                        .size(12.)
                                                        .strong()
                                                        .color(TEXT),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} · {}{}{}",
                                                            entry.project_name,
                                                            build_part,
                                                            pid_part,
                                                            time_part
                                                        ))
                                                        .font(FontId::monospace(11.))
                                                        .color(SECONDARY),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            label(
                                                                ui,
                                                                &pres.status_label,
                                                                pres.status_color,
                                                                11.5,
                                                            );
                                                        },
                                                    );
                                                });
                                            });
                                        if still_open {
                                            let resp = ui
                                                .interact(
                                                    frame_resp.response.rect,
                                                    ui.scope_id()
                                                        .with(("history-open", entry.instance_id)),
                                                    Sense::click(),
                                                )
                                                .on_hover_text(
                                                    "Clique para abrir esta execução no Terminal",
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if resp.clicked() {
                                                open_instance = Some(entry.instance_id);
                                            }
                                        }
                                    }
                                }
                            });
                    });
            },
        );

        if let Some(id) = open_instance {
            self.active_instance = Some(id);
            self.problems = false;
        }

        if let Some((path_opt, file_name, line, col)) = jump_target {
            if let Some(doc_id) = self
                .documents
                .iter()
                .find(|d| {
                    (match (&d.path, &path_opt) {
                        (Some(a), Some(b)) => same_file_path(a, b),
                        _ => false,
                    }) || d.name.eq_ignore_ascii_case(&file_name)
                })
                .map(|d| d.id)
            {
                self.activate(doc_id);
                self.line = line;
                self.column = col;
            } else if let Some(path) = path_opt
                && path.is_file()
            {
                self.open_path(path);
                self.line = line;
                self.column = col;
            }
        }
    }

    fn status_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(12.);
            if let Err(error) = self.runtime.jdk_status() {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("● JDK não configurado (Ctrl+,)")
                                .size(11.)
                                .color(WARNING),
                        )
                        .frame(false),
                    )
                    .on_hover_text(error)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.settings = true;
                }
            }
            let running_count = self
                .instances
                .iter()
                .filter(|s| matches!(s.state, RunState::Preparing | RunState::Running { .. }))
                .count();
            if running_count > 0 {
                let active_badge = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    icons::draw_inline(ui, Icon::Play, 11., ACCENT);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{running_count} em execução"))
                                .size(11.)
                                .color(ACCENT),
                        )
                        .selectable(false),
                    );
                });
                let click_resp = ui
                    .interact(
                        active_badge.response.rect,
                        ui.scope_id().with("status-active-runs"),
                        Sense::click(),
                    )
                    .on_hover_text("Mostrar Terminal Nativo")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if click_resp.clicked() {
                    self.console = true;
                    self.problems = false;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(13.);
                label(
                    ui,
                    format!("Ln {}, Col {}", self.line, self.column),
                    SECONDARY,
                    11.,
                );
                ui.add_space(10.);
                let lang = self
                    .active_index()
                    .map(|i| self.documents[i].language())
                    .unwrap_or("—");
                label(ui, lang.to_uppercase(), SECONDARY, 11.);
                ui.add_space(10.);
                label(ui, "UTF-8", SECONDARY, 11.);
            });
        });
    }

    fn palette_ui(&mut self, ctx: &egui::Context) {
        if !self.palette {
            return;
        }
        let mut open = self.palette;
        let mut select_id = None;
        let mut select_path = None;
        egui::Window::new("Ir para arquivo")
            .id(egui::Id::unique("palette"))
            .collapsible(false)
            .resizable(false)
            .default_width(560.)
            .anchor(egui::Align2::CENTER_TOP, [0., 100.])
            .open(&mut open)
            .show(ctx, |ui| {
                let response = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("Digite o nome de um arquivo…")
                        .desired_width(f32::INFINITY),
                );
                if self.palette_focus {
                    response.request_focus();
                    self.palette_focus = false;
                }
                ui.add_space(6.);
                let query = self.query.to_lowercase();
                let mut count = 0;
                for doc in &self.documents {
                    if doc.name.to_lowercase().contains(&query) {
                        if ui
                            .selectable_label(
                                false,
                                format!(
                                    "{}     {}",
                                    doc.name,
                                    if doc.path.is_none() {
                                        "exemplo"
                                    } else {
                                        "aberto"
                                    }
                                ),
                            )
                            .clicked()
                        {
                            select_id = Some(doc.id);
                        }
                        count += 1;
                    }
                }
                let mut files = Vec::new();
                for root in &self.projects {
                    collect_paths(root, &mut files);
                }
                for path in files
                    .iter()
                    .filter(|p| {
                        p.file_name()
                            .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&query))
                    })
                    .take(30)
                {
                    if ui
                        .selectable_label(false, path.display().to_string())
                        .clicked()
                    {
                        select_path = Some(path.clone());
                    }
                    count += 1;
                }
                if count == 0 {
                    label(ui, "Nenhum arquivo encontrado nesta sessão.", MUTED, 12.);
                }
                ui.separator();
                label(
                    ui,
                    "Esc para fechar · Ctrl+O para abrir do disco",
                    MUTED,
                    11.,
                );
            });
        self.palette = open;
        if let Some(id) = select_id {
            self.activate(id);
            self.palette = false;
        }
        if let Some(path) = select_path {
            self.open_path(path);
            self.palette = false;
        }
    }

    fn apply_jdk_path(&mut self, custom: Option<PathBuf>) {
        match self.runtime.set_custom_jdk_home(custom) {
            Ok(info) => {
                self.notification = Some((
                    format!("JDK {} ativo em {}", info.version, info.home.display()),
                    false,
                ));
            }
            Err(error) => self.failure(error),
        }
    }

    fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.settings {
            return;
        }
        let mut open = self.settings;
        egui::Window::new("Seu espaço, seu ritmo")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                label(ui, "APARÊNCIA", MUTED, 11.);
                ui.add_space(8.);
                label(ui, "Obsidian / Glacier", TEXT, 15.);
                ui.label(
                    RichText::new("Vidro frio, relevo sutil e leitura sem distrações.")
                        .color(SECONDARY)
                        .size(12.),
                );
                ui.add_space(14.);
                ui.horizontal(|ui| {
                    ui.label("Tamanho do código");
                    ui.add(egui::Slider::new(&mut self.font_size, 12.0..=22.0).suffix(" px"));
                });
                ui.add_space(8.);
                ui.checkbox(&mut self.explorer, "Mostrar explorador");
                ui.checkbox(&mut self.console, "Mostrar painel de console");
                ui.add_space(15.);
                ui.separator();
                ui.add_space(12.);
                label(ui, "EXECUÇÃO JAVA (JDK 21)", MUTED, 11.);
                ui.add_space(6.);
                ui.checkbox(
                    &mut self.auto_save_run,
                    "Salvar arquivos do projeto antes de executar",
                );
                ui.label(
                    RichText::new(
                        "Quando desligado (padrão), a IDE pergunta se você deseja salvar ou executar a última compilação válida.",
                    )
                    .size(12.)
                    .color(SECONDARY),
                );
                ui.add_space(10.);
                label(ui, "Caminho do JDK 21 (JAVA_HOME)", TEXT, 13.);
                match self.runtime.jdk_status() {
                    Ok(info) => {
                        let mode = if self.runtime.custom_jdk_home().is_some() {
                            "customizado"
                        } else {
                            "automático"
                        };
                        ui.label(
                            RichText::new(format!(
                                "● Detectado ({mode}): JDK {} — {}",
                                info.version,
                                info.home.display()
                            ))
                            .size(11.5)
                            .color(SUCCESS),
                        );
                    }
                    Err(error) => {
                        ui.label(RichText::new(format!("● {error}")).size(11.5).color(WARNING));
                    }
                }
                ui.add_space(4.);
                ui.add(
                    TextEdit::singleline(&mut self.jdk_path_input)
                        .hint_text(
                            "Detecção automática (C:\\Program Files\\Java\\jdk-21.0.10 / JAVA_HOME)",
                        )
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    if ui.button("Aplicar caminho").clicked() {
                        let trimmed = self.jdk_path_input.trim();
                        if trimmed.is_empty() {
                            self.apply_jdk_path(None);
                        } else {
                            self.apply_jdk_path(Some(PathBuf::from(trimmed)));
                        }
                    }
                    if ui.button("Selecionar pasta…").clicked()
                        && let Some(folder) = rfd::FileDialog::new()
                            .set_title("Selecionar pasta raiz do JDK 21")
                            .pick_folder()
                    {
                        self.jdk_path_input = folder.display().to_string();
                        self.apply_jdk_path(Some(folder));
                    }
                    if ui.button("Automático").clicked() {
                        self.jdk_path_input.clear();
                        self.apply_jdk_path(None);
                    }
                });
                ui.add_space(6.);
                label(
                    ui,
                    "Artefatos .class e o diretório oculto .black-hole permanecem isolados fora do Explorador e do Ctrl+P.",
                    SECONDARY,
                    11.,
                );
                ui.add_space(12.);
                ui.separator();
                ui.add_space(8.);
                label(
                    ui,
                    "F5 executar  ·  Ctrl+O abrir  ·  Ctrl+S salvar  ·  Ctrl+P buscar",
                    SECONDARY,
                    12.,
                );
                label(
                    ui,
                    "Ctrl+B explorador  ·  Ctrl+J console  ·  Ctrl+W fechar aba",
                    SECONDARY,
                    12.,
                );
            });
        self.settings = open;
    }

    fn pre_run_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(plan) = self.pre_run_modal.clone() else {
            return;
        };
        let mut action = 0;
        egui::Modal::new(egui::Id::unique("pre-run-inv04-modal")).show(ctx, |ui| {
            ui.set_width(470.);
            ui.heading("Alterações não salvas no projeto");
            ui.add_space(8.);
            ui.label(
                RichText::new(plan.dirty_doc_names.join(", "))
                    .color(ACCENT)
                    .strong(),
            );
            ui.add_space(6.);
            ui.label(
                "Existem alterações não salvas antes da execução. Escolha como deseja prosseguir:",
            );
            ui.add_space(16.);
            ui.horizontal_wrapped(|ui| {
                let save_label = if plan.project_key == ProjectKey::InMemorySample {
                    "Salvar no exemplo e executar"
                } else {
                    "Salvar e executar"
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(save_label).strong().color(CANVAS))
                            .fill(ACCENT),
                    )
                    .clicked()
                {
                    action = 1;
                }
                if let Some(snapshot) = &plan.last_valid_snapshot {
                    let snap_label = format!(
                        "Executar última compilação válida (Build #{})",
                        snapshot.build_number
                    );
                    if ui
                        .add(
                            egui::Button::new(RichText::new(snap_label).color(TEXT))
                                .fill(RAISED)
                                .stroke(Stroke::new(1., BORDER)),
                        )
                        .clicked()
                    {
                        action = 2;
                    }
                }
                if ui.button("Cancelar").clicked() {
                    action = 3;
                }
            });
            ui.add_space(10.);
            label(
                ui,
                "Dica: você pode ativar 'Salvar arquivos do projeto antes de executar' em Configurações (Ctrl+,).",
                SECONDARY,
                11.,
            );
        });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            action = 3;
        }
        match action {
            1 => {
                self.pre_run_modal = None;
                if self.commit_dirty_documents_for_run(&plan.dirty_doc_ids)
                    && let Some(active_doc) = self.run_target_document().cloned()
                {
                    match self
                        .runtime
                        .plan_run(&active_doc, &self.documents, &self.projects)
                    {
                        Ok(fresh_plan) => self.begin_build_and_run(fresh_plan),
                        Err(error) => self.failure(error),
                    }
                }
            }
            2 => {
                self.pre_run_modal = None;
                if let Some(snapshot) = plan.last_valid_snapshot {
                    self.begin_snapshot_run(snapshot);
                }
            }
            3 => {
                self.pre_run_modal = None;
            }
            _ => (),
        }
    }

    fn close_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_close else {
            return;
        };
        let ids: Vec<u64> = match pending {
            PendingClose::Tab(id) => vec![id],
            PendingClose::Window => self
                .documents
                .iter()
                .filter(|d| d.is_dirty())
                .map(|d| d.id)
                .collect(),
        };
        let names = ids
            .iter()
            .filter_map(|id| {
                self.documents
                    .iter()
                    .find(|d| d.id == *id)
                    .map(|d| d.name.clone())
            })
            .collect::<Vec<_>>()
            .join(", ");
        let mut action = 0;
        egui::Modal::new(egui::Id::unique("unsaved-modal")).show(ctx, |ui| {
            ui.set_width(430.);
            ui.heading("Salvar suas alterações?");
            ui.add_space(8.);
            ui.label(RichText::new(names).color(ACCENT));
            ui.add_space(5.);
            ui.label("Você tem alterações não salvas. Escolha como continuar.");
            ui.add_space(18.);
            ui.horizontal(|ui| {
                if ui.button("Cancelar").clicked() {
                    action = 1;
                }
                if ui.button("Descartar").clicked() {
                    action = 2;
                }
                if ui
                    .add(egui::Button::new(RichText::new("Salvar").color(CANVAS)).fill(ACCENT))
                    .clicked()
                {
                    action = 3;
                }
            });
        });
        match action {
            1 => self.pending_close = None,
            2 => {
                self.pending_close = None;
                match pending {
                    PendingClose::Tab(id) => self.discard_tab(id),
                    PendingClose::Window => {
                        self.allow_close = true;
                        self.runtime.shutdown_all();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            3 => {
                let mut saved = true;
                for id in ids {
                    if !self.save_document(id, false) {
                        saved = false;
                        break;
                    }
                }
                if saved {
                    self.pending_close = None;
                    match pending {
                        PendingClose::Tab(id) => self.close_tab(id),
                        PendingClose::Window => {
                            self.allow_close = true;
                            self.runtime.shutdown_all();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
            }
            _ => (),
        }
    }
    fn explorer_context_menu_ui(&mut self, ctx: &egui::Context) {
        let Some(mut menu) = self.context_menu.clone() else {
            return;
        };

        let viewport = ctx.input(|i| i.content_rect());
        let menu_w = 228.0_f32;
        let est_menu_h = 252.0_f32;
        let clamped_x = menu
            .pos
            .x
            .clamp(viewport.left() + 6.0, (viewport.right() - menu_w - 6.0).max(6.0));
        let clamped_y = menu.pos.y.clamp(
            viewport.top() + 6.0,
            (viewport.bottom() - est_menu_h - 6.0).max(6.0),
        );
        let menu_pos = egui::pos2(clamped_x, clamped_y);

        let target = menu.target.clone();
        let can_run_java = target.as_ref().is_some_and(is_java_explorer_selection);
        let can_copy = target.as_ref().is_some_and(|t| t.disk_path.is_some());
        let can_paste = self.explorer_clipboard.is_some();
        let can_export = target.is_some();
        let can_delete_disk = target.as_ref().is_some_and(|t| t.disk_path.is_some());
        let can_remove_workspace = target.as_ref().is_some_and(|t| match t.kind {
            ExplorerNodeKind::Project => t.disk_path.is_some(),
            ExplorerNodeKind::File => {
                if let Some(p) = &t.disk_path {
                    self.documents
                        .iter()
                        .any(|d| d.path.as_ref().is_some_and(|dp| same_file_path(dp, p)))
                } else if let Some(s) = t.sample_file {
                    self.documents
                        .iter()
                        .any(|d| d.path.is_none() && d.name == s)
                } else {
                    false
                }
            }
            ExplorerNodeKind::Folder | ExplorerNodeKind::Package => false,
        });
        let can_delete_menu = can_delete_disk || can_remove_workspace;

        enum MenuAction {
            RunJava,
            NewMock(NewItemMockKind),
            ImportProject,
            Export(ExportFormat),
            Copy,
            Paste,
            RemoveWorkspace,
            DeleteFromDisk,
        }

        let mut chosen_action: Option<MenuAction> = None;

        let main_area = egui::Area::new(egui::Id::unique("explorer-context-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu_pos)
            .interactable(true)
            .show(ctx, |ui| {
                theme::context_menu_frame().show(ui, |ui| {
                    ui.set_width(menu_w - 10.0);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                    // Cabeçalho contextual discreto mostrando o alvo selecionado
                    let header_text = match &target {
                        Some(sel) => sel.name.as_str(),
                        None => "Workspace",
                    };
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(header_text)
                                .size(11.0)
                                .color(MUTED)
                                .strong(),
                        );
                    });
                    draw_context_menu_separator(ui);

                    if can_run_java {
                        let run_resp = draw_context_menu_row(
                            ui,
                            Icon::Play,
                            SUCCESS,
                            "Executar",
                            Some("F5"),
                            false,
                            true,
                            false,
                        );
                        if run_resp.hovered() {
                            menu.open_submenu = None;
                        }
                        if run_resp.clicked() {
                            chosen_action = Some(MenuAction::RunJava);
                        }
                        draw_context_menu_separator(ui);
                    }

                    // 1. Novo ▸ (mock)
                    let new_resp = draw_context_menu_row(
                        ui,
                        Icon::Plus,
                        ACCENT,
                        "Novo",
                        None,
                        true,
                        true,
                        menu.open_submenu == Some(ContextSubmenu::New),
                    );
                    if new_resp.hovered() || new_resp.clicked() {
                        menu.open_submenu = Some(ContextSubmenu::New);
                        menu.submenu_anchor_y = new_resp.rect.top();
                    }

                    draw_context_menu_separator(ui);

                    // 2. Importar projeto...
                    let import_resp = draw_context_menu_row(
                        ui,
                        Icon::Import,
                        ACCENT,
                        "Importar projeto...",
                        None,
                        false,
                        true,
                        false,
                    );
                    if import_resp.hovered() {
                        menu.open_submenu = None;
                    }
                    if import_resp.clicked() {
                        chosen_action = Some(MenuAction::ImportProject);
                    }

                    // 3. Exportar ▸
                    let export_resp = draw_context_menu_row(
                        ui,
                        Icon::Export,
                        WARNING,
                        "Exportar",
                        None,
                        true,
                        can_export,
                        menu.open_submenu == Some(ContextSubmenu::Export),
                    );
                    if can_export && (export_resp.hovered() || export_resp.clicked()) {
                        menu.open_submenu = Some(ContextSubmenu::Export);
                        menu.submenu_anchor_y = export_resp.rect.top();
                    } else if export_resp.hovered() {
                        menu.open_submenu = None;
                    }

                    draw_context_menu_separator(ui);

                    // 4. Copiar
                    let copy_resp = draw_context_menu_row(
                        ui,
                        Icon::Copy,
                        SECONDARY,
                        "Copiar",
                        Some("Ctrl+C"),
                        false,
                        can_copy,
                        false,
                    );
                    if copy_resp.hovered() {
                        menu.open_submenu = None;
                    }
                    if can_copy && copy_resp.clicked() {
                        chosen_action = Some(MenuAction::Copy);
                    }

                    // 5. Colar
                    let paste_resp = draw_context_menu_row(
                        ui,
                        Icon::Paste,
                        SECONDARY,
                        "Colar",
                        Some("Ctrl+V"),
                        false,
                        can_paste,
                        false,
                    );
                    if paste_resp.hovered() {
                        menu.open_submenu = None;
                    }
                    if can_paste && paste_resp.clicked() {
                        chosen_action = Some(MenuAction::Paste);
                    }

                    draw_context_menu_separator(ui);

                    // 6. Deletar ▸
                    let delete_resp = draw_context_menu_row(
                        ui,
                        Icon::Trash,
                        ERROR,
                        "Deletar",
                        None,
                        true,
                        can_delete_menu,
                        menu.open_submenu == Some(ContextSubmenu::Delete),
                    );
                    if can_delete_menu && (delete_resp.hovered() || delete_resp.clicked()) {
                        menu.open_submenu = Some(ContextSubmenu::Delete);
                        menu.submenu_anchor_y = delete_resp.rect.top();
                    } else if delete_resp.hovered() {
                        menu.open_submenu = None;
                    }
                });
            });

        let main_rect = main_area.response.rect;
        // Reflexo sutil no topo do painel glassmorphism
        ctx.layer_painter(main_area.response.layer_id).hline(
            (main_rect.left() + 9.0)..=(main_rect.right() - 9.0),
            main_rect.top() + 1.0,
            Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
        );

        let mut submenu_rect: Option<egui::Rect> = None;
        if let Some(sub) = menu.open_submenu {
            let sub_w = match sub {
                ContextSubmenu::New => 244.0_f32,
                ContextSubmenu::Export => 216.0_f32,
                ContextSubmenu::Delete => 246.0_f32,
            };
            let est_sub_h = match sub {
                ContextSubmenu::New => 296.0_f32,
                ContextSubmenu::Export => 78.0_f32,
                ContextSubmenu::Delete => 78.0_f32,
            };
            let sub_x = if main_rect.right() + 4.0 + sub_w <= viewport.right() - 6.0 {
                main_rect.right() + 4.0
            } else {
                (main_rect.left() - sub_w - 4.0).max(viewport.left() + 6.0)
            };
            let sub_y = (menu.submenu_anchor_y - 6.0).clamp(
                viewport.top() + 6.0,
                (viewport.bottom() - est_sub_h - 6.0).max(6.0),
            );

            let sub_area = egui::Area::new(egui::Id::unique("explorer-context-submenu"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(sub_x, sub_y))
                .interactable(true)
                .show(ctx, |ui| {
                    theme::context_menu_frame().show(ui, |ui| {
                        ui.set_width(sub_w - 10.0);
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        match sub {
                            ContextSubmenu::New => {
                                let project_items = [
                                    (
                                        Icon::Project,
                                        ACCENT,
                                        "Projeto Java",
                                        NewItemMockKind::JavaProject,
                                    ),
                                    (
                                        Icon::Project,
                                        WARNING,
                                        "Projeto Maven",
                                        NewItemMockKind::MavenProject,
                                    ),
                                    (
                                        Icon::Folder,
                                        SECONDARY,
                                        "Projeto (pasta vazia)",
                                        NewItemMockKind::EmptyProject,
                                    ),
                                ];
                                for (icon, color, label_txt, kind) in project_items {
                                    if draw_context_menu_row(
                                        ui,
                                        icon,
                                        color,
                                        label_txt,
                                        Some("mock"),
                                        false,
                                        true,
                                        false,
                                    )
                                    .clicked()
                                    {
                                        chosen_action = Some(MenuAction::NewMock(kind));
                                    }
                                }
                                draw_context_menu_separator(ui);
                                let java_items = [
                                    (
                                        Icon::Package,
                                        WARNING,
                                        "Novo Pacote",
                                        NewItemMockKind::Package,
                                    ),
                                    (
                                        Icon::JavaClass,
                                        ACCENT,
                                        "Nova Classe",
                                        NewItemMockKind::Class,
                                    ),
                                    (
                                        Icon::JavaInterface,
                                        SUCCESS,
                                        "Nova Interface",
                                        NewItemMockKind::Interface,
                                    ),
                                    (
                                        Icon::JavaRecord,
                                        WARNING,
                                        "Novo Record",
                                        NewItemMockKind::Record,
                                    ),
                                    (
                                        Icon::JavaEnum,
                                        ERROR,
                                        "Novo Enum",
                                        NewItemMockKind::Enum,
                                    ),
                                ];
                                for (icon, color, label_txt, kind) in java_items {
                                    if draw_context_menu_row(
                                        ui,
                                        icon,
                                        color,
                                        label_txt,
                                        Some("mock"),
                                        false,
                                        true,
                                        false,
                                    )
                                    .clicked()
                                    {
                                        chosen_action = Some(MenuAction::NewMock(kind));
                                    }
                                }
                                draw_context_menu_separator(ui);
                                if draw_context_menu_row(
                                    ui,
                                    Icon::File,
                                    TEXT,
                                    "Novo Arquivo...",
                                    Some("mock"),
                                    false,
                                    true,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action =
                                        Some(MenuAction::NewMock(NewItemMockKind::FileWithExtension));
                                }
                            }
                            ContextSubmenu::Export => {
                                if draw_context_menu_row(
                                    ui,
                                    Icon::Archive,
                                    ACCENT,
                                    "Exportar como ZIP",
                                    Some(".zip"),
                                    false,
                                    can_export,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::Export(ExportFormat::Zip));
                                }
                                if draw_context_menu_row(
                                    ui,
                                    Icon::Archive,
                                    WARNING,
                                    "Exportar como JAR",
                                    Some(".jar"),
                                    false,
                                    can_export,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::Export(ExportFormat::Jar));
                                }
                            }
                            ContextSubmenu::Delete => {
                                let remove_label = match target.as_ref().map(|t| t.kind) {
                                    Some(ExplorerNodeKind::Project) => "Remover projeto do workspace",
                                    _ => "Remover do workspace",
                                };
                                if draw_context_menu_row(
                                    ui,
                                    Icon::RemoveFromWorkspace,
                                    WARNING,
                                    remove_label,
                                    None,
                                    false,
                                    can_remove_workspace,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::RemoveWorkspace);
                                }
                                let erase_label = match target.as_ref().map(|t| t.kind) {
                                    Some(ExplorerNodeKind::Project) => "Apagar projeto do disco...",
                                    Some(ExplorerNodeKind::Folder | ExplorerNodeKind::Package) => {
                                        "Apagar pasta do disco..."
                                    }
                                    _ => "Apagar arquivo do disco...",
                                };
                                if draw_context_menu_row(
                                    ui,
                                    Icon::Trash,
                                    ERROR,
                                    erase_label,
                                    Some("Del"),
                                    false,
                                    can_delete_disk,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen_action = Some(MenuAction::DeleteFromDisk);
                                }
                            }
                        }
                    });
                });

            let srect = sub_area.response.rect;
            ctx.layer_painter(sub_area.response.layer_id).hline(
                (srect.left() + 9.0)..=(srect.right() - 9.0),
                srect.top() + 1.0,
                Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
            );
            submenu_rect = Some(srect);
        }

        if let Some(action) = chosen_action {
            self.context_menu = None;
            match action {
                MenuAction::RunJava => {
                    if let Some(sel) = target {
                        self.run_explorer_java_target(sel);
                    }
                }
                MenuAction::NewMock(kind) => self.trigger_new_item_mock(kind, target),
                MenuAction::ImportProject => self.folder_dialog(),
                MenuAction::Export(format) => self.export_explorer_target(target, format),
                MenuAction::Copy => self.copy_explorer_target(target),
                MenuAction::Paste => self.paste_into_explorer_target(target),
                MenuAction::RemoveWorkspace => self.remove_from_workspace(target),
                MenuAction::DeleteFromDisk => self.request_delete_from_disk(target),
            }
            return;
        }

        // Fecha ao clicar fora do menu e do submenu
        let clicked_outside = !menu.just_opened
            && ctx.input(|i| i.pointer.any_pressed())
            && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|pos| {
                let in_main = main_rect.contains(pos);
                let in_sub = submenu_rect.is_some_and(|r| r.contains(pos));
                !in_main && !in_sub
            });

        if clicked_outside {
            self.context_menu = None;
        } else {
            menu.just_opened = false;
            self.context_menu = Some(menu);
        }
    }

    fn delete_confirm_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_delete.clone() else {
            return;
        };
        let mut cancel = false;
        let mut confirm = false;
        let kind_label = match pending.kind {
            ExplorerNodeKind::Project => "projeto",
            ExplorerNodeKind::Folder => "pasta",
            ExplorerNodeKind::Package => "pacote",
            ExplorerNodeKind::File => "arquivo",
        };
        egui::Modal::new(egui::Id::unique("delete-confirm-modal")).show(ctx, |ui| {
            ui.set_width(470.);
            ui.horizontal(|ui| {
                icons::draw_inline(ui, Icon::Trash, 20.0, ERROR);
                ui.add_space(6.0);
                ui.heading(format!("Apagar {kind_label} permanentemente?"));
            });
            ui.add_space(8.);
            ui.label(
                RichText::new(format!("Item: {}", pending.name))
                    .size(14.)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(4.);
            ui.label(
                RichText::new(pending.path.display().to_string())
                    .monospace()
                    .size(12.)
                    .color(SECONDARY),
            );
            ui.add_space(10.);
            ui.label(
                RichText::new(
                    "Esta ação apaga permanentemente do disco e não pode ser desfeita.",
                )
                .color(ERROR),
            );
            ui.add_space(14.);
            ui.horizontal(|ui| {
                if ui.button("Cancelar").clicked() {
                    cancel = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let delete_btn = egui::Button::new(
                        RichText::new("Apagar permanentemente")
                            .strong()
                            .color(TEXT),
                    )
                    .fill(Color32::from_rgb(138, 42, 54))
                    .stroke(Stroke::new(1.0, ERROR));
                    if ui.add(delete_btn).clicked() {
                        confirm = true;
                    }
                });
            });
        });
        if cancel {
            self.pending_delete = None;
        } else if confirm {
            self.confirm_delete_from_disk();
        }
    }

    fn export_toast_ui(&mut self, ctx: &egui::Context) {
        let Some(toast) = self.export_toast.clone() else {
            return;
        };
        let now = Instant::now();
        if now >= toast.expires_at {
            self.export_toast = None;
            return;
        }
        ctx.request_repaint_after(toast.expires_at.saturating_duration_since(now).min(Duration::from_millis(250)));

        let viewport = ctx.input(|i| i.content_rect());
        let toast_w = 320.0_f32;
        let toast_pos = egui::pos2(
            (viewport.right() - toast_w - 18.0).max(12.0),
            (viewport.bottom() - 98.0).max(74.0),
        );
        let mut dismiss = false;

        let area = egui::Area::new(egui::Id::unique("export-toast"))
            .order(egui::Order::Foreground)
            .fixed_pos(toast_pos)
            .interactable(true)
            .show(ctx, |ui| {
                theme::context_menu_frame()
                    .stroke(Stroke::new(1.0, SUCCESS.gamma_multiply(0.65)))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(toast_w - 24.0);
                        ui.horizontal(|ui| {
                            let (badge_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                            ui.painter().circle_filled(
                                badge_rect.center(),
                                12.0,
                                SUCCESS.gamma_multiply(0.18),
                            );
                            icons::draw(ui.painter(), badge_rect.shrink(4.0), Icon::Check, SUCCESS);
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(&toast.title)
                                        .size(13.0)
                                        .strong()
                                        .color(SUCCESS),
                                );
                                ui.label(
                                    RichText::new(&toast.detail)
                                        .size(12.0)
                                        .color(SECONDARY),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                                if icons::small_button(ui, Icon::Close, "Fechar", 18.0, SECONDARY)
                                    .clicked()
                                {
                                    dismiss = true;
                                }
                            });
                        });
                    });
            });

        let rect = area.response.rect;
        ctx.layer_painter(area.response.layer_id).hline(
            (rect.left() + 9.0)..=(rect.right() - 9.0),
            rect.top() + 1.0,
            Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
        );

        if dismiss {
            self.export_toast = None;
        }
    }
}

impl eframe::App for BlackHoleApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_runtime_events();
        if self.run_on_start {
            self.run_on_start = false;
            self.has_auto_run = true;
            self.trigger_run();
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.allow_close && self.documents.iter().any(|d| d.is_dirty()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending_close = Some(PendingClose::Window);
            } else {
                self.runtime.shutdown_all();
            }
        }
        if self.pending_close.is_none()
            && self.pre_run_modal.is_none()
            && self.pending_delete.is_none()
            && self.error.is_none()
        {
            self.shortcuts(&ctx);
        }
        egui::Panel::top("toolbar")
            .exact_size(64.)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status")
            .exact_size(28.)
            .frame(egui::Frame::new().fill(Color32::from_rgb(19, 29, 39)))
            .show(ui, |ui| self.status_ui(ui));
        egui::Panel::left("rail")
            .exact_size(50.)
            .frame(egui::Frame::new().fill(Color32::from_rgb(18, 27, 37)))
            .show(ui, |ui| self.rail(ui));
        if self.explorer {
            egui::Panel::left("explorer")
                .default_size(255.)
                .min_size(190.)
                .max_size(400.)
                .resizable(true)
                .frame(theme::glass_frame())
                .show(ui, |ui| self.explorer_ui(ui));
        }
        if self.console {
            let viewport_h = ctx.input(|i| i.content_rect().height());
            let max_console_h = (viewport_h * 0.42).clamp(200., 390.);
            let default_console_h = if viewport_h < 700. { 210. } else { 255. };
            egui::Panel::bottom("console")
                .default_size(default_console_h)
                .min_size(165.)
                .max_size(max_console_h)
                .resizable(true)
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(20, 30, 41))
                        .inner_margin(egui::Margin {
                            left: 10,
                            right: 10,
                            top: 6,
                            bottom: 8,
                        }),
                )
                .show(ui, |ui| self.console_ui(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(EDITOR).inner_margin(0))
            .show(ui, |ui| self.editor_ui(ui));
        self.explorer_context_menu_ui(&ctx);
        self.export_toast_ui(&ctx);
        self.palette_ui(&ctx);
        self.settings_ui(&ctx);
        self.pre_run_modal_ui(&ctx);
        self.delete_confirm_modal_ui(&ctx);
        self.close_modal(&ctx);
        if let Some(message) = self.error.clone() {
            egui::Modal::new(egui::Id::unique("error-modal")).show(&ctx, |ui| {
                ui.set_width(470.);
                ui.heading("Não foi possível concluir");
                ui.add_space(8.);
                ui.label(RichText::new(message).color(ERROR));
                ui.add_space(8.);
                ui.label("Seu texto continua preservado no editor.");
                ui.add_space(12.);
                if ui.button("Entendi").clicked() {
                    self.error = None;
                }
            });
        }
        self.frames += 1;
        let ready_for_screenshot = if self.has_auto_run {
            let instance_ready = self.active_instance.is_some_and(|id| {
                let has_out = self
                    .runtime
                    .instance_output(id)
                    .is_some_and(|o| o.entries().iter().any(|e| e.stream == StreamKind::Stdout));
                if self.auto_stdin_line.is_some() {
                    matches!(
                        self.runtime.instance_state(id),
                        Some(RunState::Exited { .. } | RunState::Failed { .. })
                    )
                } else {
                    has_out
                }
            });
            if instance_ready {
                self.ready_frames += 1;
            }
            self.ready_frames >= 4 || self.frames >= 80
        } else {
            self.frames >= 8
        };
        if ready_for_screenshot {
            if let Some(path) = self.screenshot.take() {
                let close_ctx = ctx.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::ScreenshotCallback::new(move |image| {
                        let bytes: Vec<u8> =
                            image.pixels.iter().flat_map(|p| p.to_array()).collect();
                        match image::save_buffer_with_format(
                            &path,
                            &bytes,
                            image.size[0] as u32,
                            image.size[1] as u32,
                            image::ColorType::Rgba8,
                            image::ImageFormat::Png,
                        ) {
                            Ok(()) => eprintln!("Screenshot saved: {}", path.display()),
                            Err(error) => eprintln!("Screenshot failed: {error}"),
                        }
                        close_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }),
                ));
            }
        } else if self.screenshot.is_some() {
            ctx.request_repaint();
        }
    }
}

fn format_elapsed(duration: Duration) -> String {
    let total_secs = duration.as_secs_f64();
    if total_secs < 60.0 {
        format!("{total_secs:.2}s")
    } else {
        let mins = duration.as_secs() / 60;
        let rem = total_secs - (mins as f64 * 60.0);
        format!("{mins}m {rem:05.2}s")
    }
}

fn draw_slanted_guide_tab(
    ui: &mut egui::Ui,
    title: &str,
    active: bool,
    is_first: bool,
    height: f32,
    slant: f32,
    text_color: Color32,
) -> bool {
    let font_id = FontId::proportional(12.5);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(title.to_owned(), font_id, text_color));
    let left_pad = if is_first { 14.0 } else { 18.0 };
    let right_pad = 18.0;
    let width = (left_pad + galley.size().x + right_pad).max(94.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();

    let left_top_x = if is_first {
        rect.left()
    } else {
        rect.left() + slant * 0.5
    };
    let left_bot_x = if is_first {
        rect.left()
    } else {
        rect.left() - slant * 0.5
    };
    let right_top_x = rect.right() + slant * 0.5;
    let right_bot_x = rect.right() - slant * 0.5;

    let poly = vec![
        egui::pos2(left_top_x, rect.top() + 1.),
        egui::pos2(right_top_x, rect.top() + 1.),
        egui::pos2(right_bot_x, rect.bottom() - 1.),
        egui::pos2(left_bot_x, rect.bottom() - 1.),
    ];
    let fill = if active {
        Color32::from_rgb(31, 51, 66)
    } else if hovered {
        Color32::from_rgb(26, 40, 52)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .add(egui::Shape::convex_polygon(poly, fill, Stroke::NONE));
    }

    if active {
        ui.painter().line_segment(
            [
                egui::pos2(left_bot_x, rect.bottom() - 1.),
                egui::pos2(right_bot_x, rect.bottom() - 1.),
            ],
            Stroke::new(2.0, ACCENT),
        );
    }

    // Diagonal '/' guide separating tabs (matching the slanted guide design).
    ui.painter().line_segment(
        [
            egui::pos2(right_top_x, rect.top() + 1.),
            egui::pos2(right_bot_x, rect.bottom() - 1.),
        ],
        Stroke::new(
            1.3,
            if active || hovered {
                ACCENT.gamma_multiply(0.75)
            } else {
                BORDER
            },
        ),
    );

    let effective_color = if active || hovered {
        if text_color == SECONDARY {
            TEXT
        } else {
            text_color
        }
    } else {
        text_color
    };
    let text_x = rect.left() + left_pad + (rect.width() - left_pad - right_pad - galley.size().x) * 0.5;
    let text_pos = egui::pos2(text_x, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(text_pos, galley, effective_color);

    resp.clicked()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TerminalTabStatusKind {
    Active,
    Stopped,
    Error,
}

struct TerminalTabPresentation {
    kind: TerminalTabStatusKind,
    status_label: String,
    status_color: Color32,
    is_error: bool,
}

fn classify_terminal_tab(state: &RunState) -> TerminalTabPresentation {
    match state {
        RunState::Preparing => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Active,
            status_label: "Compilando".to_owned(),
            status_color: WARNING,
            is_error: false,
        },
        RunState::Running { .. } => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Active,
            status_label: "Rodando".to_owned(),
            status_color: SUCCESS,
            is_error: false,
        },
        RunState::Exited { code: 0 } => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Stopped,
            status_label: "Concluído (0)".to_owned(),
            status_color: SECONDARY,
            is_error: false,
        },
        RunState::StoppedByUser => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Stopped,
            status_label: "Interrompido".to_owned(),
            status_color: WARNING,
            is_error: false,
        },
        RunState::Exited { code } => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Error,
            status_label: format!("Falhou ({code})"),
            status_color: ERROR,
            is_error: true,
        },
        RunState::Failed { .. } => TerminalTabPresentation {
            kind: TerminalTabStatusKind::Error,
            status_label: "Erro".to_owned(),
            status_color: ERROR,
            is_error: true,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExplorerNodeKind {
    Project,
    Folder,
    Package,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ExplorerAction {
    Sample(&'static str),
    Path(PathBuf),
}

fn draw_context_menu_separator(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 7.0), Sense::hover());
    ui.painter().hline(
        (rect.left() + 6.0)..=(rect.right() - 6.0),
        rect.center().y,
        Stroke::new(1.0, GLASS_POPUP_SEPARATOR),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_context_menu_row(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_color: Color32,
    label_text: &str,
    hint: Option<&str>,
    has_submenu: bool,
    enabled: bool,
    active_submenu: bool,
) -> egui::Response {
    let row_h = 28.0;
    let width = ui.available_width().max(120.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, row_h), sense);
    if enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    let highlighted = enabled && (resp.hovered() || active_submenu);
    if highlighted {
        ui.painter().rect_filled(rect, 6.0, GLASS_POPUP_HOVER);
        ui.painter().rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0, ACCENT.gamma_multiply(0.32)),
            egui::StrokeKind::Inside,
        );
    }

    let effective_icon_color = if enabled {
        icon_color
    } else {
        MUTED.gamma_multiply(0.55)
    };
    let effective_text_color = if !enabled {
        MUTED.gamma_multiply(0.6)
    } else if highlighted {
        TEXT
    } else {
        SECONDARY
    };

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 16.0, rect.center().y),
        Vec2::splat(15.0),
    );
    icons::draw(ui.painter(), icon_rect, icon, effective_icon_color);

    let text_galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            label_text.to_owned(),
            FontId::proportional(13.0),
            effective_text_color,
        )
    });
    ui.painter().galley(
        egui::pos2(
            icon_rect.right() + 9.0,
            rect.center().y - text_galley.size().y * 0.5,
        ),
        text_galley,
        effective_text_color,
    );

    if has_submenu {
        let chev_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            Vec2::splat(12.0),
        );
        icons::draw(
            ui.painter(),
            chev_rect,
            Icon::ChevronRight,
            if highlighted { ACCENT } else { MUTED },
        );
    } else if let Some(hint_text) = hint {
        let hint_color = if !enabled {
            MUTED.gamma_multiply(0.5)
        } else if hint_text == "mock" {
            MUTED.gamma_multiply(0.85)
        } else {
            MUTED
        };
        let hint_galley = ui.fonts_mut(|f| {
            f.layout_no_wrap(hint_text.to_owned(), FontId::proportional(11.0), hint_color)
        });
        ui.painter().galley(
            egui::pos2(
                rect.right() - hint_galley.size().x - 8.0,
                rect.center().y - hint_galley.size().y * 0.5,
            ),
            hint_galley,
            hint_color,
        );
    }

    resp
}

struct ExplorerNode {
    key: String,
    name: String,
    kind: ExplorerNodeKind,
    #[cfg_attr(not(test), allow(dead_code))]
    is_java_file: bool,
    disk_path: Option<PathBuf>,
    hover: Option<String>,
    action: Option<ExplorerAction>,
    children: Vec<ExplorerNode>,
    truncated: bool,
}

fn default_expanded_nodes() -> HashSet<String> {
    HashSet::from([
        "sample://orbit-demo".to_owned(),
        "sample://orbit-demo/src/main/java".to_owned(),
        "sample://orbit-demo/src/main/java/dev.blackhole.orbit".to_owned(),
    ])
}

fn disk_node_key(path: &Path) -> String {
    format!("path://{}", path.to_string_lossy())
}

fn is_java_source_root_path(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    let len = parts.len();
    len >= 3
        && parts[len - 3] == "src"
        && matches!(parts[len - 2].as_str(), "main" | "test")
        && parts[len - 1] == "java"
}

fn has_direct_java_file(node: &FileNode) -> bool {
    node.children.iter().any(|c| {
        !c.is_dir
            && c.path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("java"))
    })
}

fn classify_disk_dir(
    node: &FileNode,
    depth: usize,
    under_java_source_root: bool,
) -> ExplorerNodeKind {
    if depth == 0 {
        return ExplorerNodeKind::Project;
    }
    if under_java_source_root {
        return ExplorerNodeKind::Package;
    }
    let lower = node.name.to_ascii_lowercase();
    let structural = matches!(
        lower.as_str(),
        "src" | "main" | "test" | "java" | "resources"
    ) || node.name.starts_with('.');
    if !structural && has_direct_java_file(node) {
        ExplorerNodeKind::Package
    } else {
        ExplorerNodeKind::Folder
    }
}

fn expand_project_defaults(root: &FileNode, expanded: &mut HashSet<String>) {
    expanded.insert(disk_node_key(&root.path));
    if root.children.iter().any(|c| c.name == "pom.xml") {
        expand_java_source_chain(root, is_java_source_root_path(&root.path), expanded);
    }
}

fn expand_java_source_chain(
    node: &FileNode,
    under_java_source_root: bool,
    expanded: &mut HashSet<String>,
) {
    for child in &node.children {
        if !child.is_dir {
            continue;
        }
        let lower = child.name.to_ascii_lowercase();
        let next_under_root = under_java_source_root || is_java_source_root_path(&child.path);
        if !under_java_source_root && matches!(lower.as_str(), "src" | "main" | "java") {
            expanded.insert(disk_node_key(&child.path));
            expand_java_source_chain(child, next_under_root, expanded);
        } else if under_java_source_root
            && (has_direct_java_file(child)
                || child.children.iter().filter(|c| c.is_dir).count() == 1)
        {
            expanded.insert(disk_node_key(&child.path));
            expand_java_source_chain(child, true, expanded);
        }
    }
}

fn expand_ancestors_for_file(
    projects: &[FileNode],
    file_path: &Path,
    expanded: &mut HashSet<String>,
) -> bool {
    for root in projects {
        if expand_matching_ancestors(root, file_path, expanded) {
            return true;
        }
    }
    false
}

fn expand_matching_ancestors(
    node: &FileNode,
    file_path: &Path,
    expanded: &mut HashSet<String>,
) -> bool {
    if !node.is_dir {
        return same_file_path(&node.path, file_path);
    }
    let contains = node
        .children
        .iter()
        .any(|child| expand_matching_ancestors(child, file_path, expanded));
    if contains {
        expanded.insert(disk_node_key(&node.path));
    }
    contains
}

fn build_sample_tree() -> ExplorerNode {
    ExplorerNode {
        key: "sample://orbit-demo".to_owned(),
        name: "orbit-demo".to_owned(),
        kind: ExplorerNodeKind::Project,
        is_java_file: false,
        disk_path: None,
        hover: None,
        action: None,
        truncated: false,
        children: vec![
            ExplorerNode {
                key: "sample://orbit-demo/src/main/java".to_owned(),
                name: "src / main / java".to_owned(),
                kind: ExplorerNodeKind::Folder,
                is_java_file: false,
                disk_path: None,
                hover: None,
                action: None,
                truncated: false,
                children: vec![ExplorerNode {
                    key: "sample://orbit-demo/src/main/java/dev.blackhole.orbit".to_owned(),
                    name: "dev.blackhole.orbit".to_owned(),
                    kind: ExplorerNodeKind::Package,
                    is_java_file: false,
                    disk_path: None,
                    hover: None,
                    action: None,
                    truncated: false,
                    children: vec![
                        ExplorerNode {
                            key: "sample://orbit-demo/Main.java".to_owned(),
                            name: "Main.java".to_owned(),
                            kind: ExplorerNodeKind::File,
                            is_java_file: true,
                            disk_path: None,
                            hover: None,
                            action: Some(ExplorerAction::Sample("Main.java")),
                            children: Vec::new(),
                            truncated: false,
                        },
                        ExplorerNode {
                            key: "sample://orbit-demo/Greeter.java".to_owned(),
                            name: "Greeter.java".to_owned(),
                            kind: ExplorerNodeKind::File,
                            is_java_file: true,
                            disk_path: None,
                            hover: None,
                            action: Some(ExplorerAction::Sample("Greeter.java")),
                            children: Vec::new(),
                            truncated: false,
                        },
                    ],
                }],
            },
            ExplorerNode {
                key: "sample://orbit-demo/pom.xml".to_owned(),
                name: "pom.xml".to_owned(),
                kind: ExplorerNodeKind::File,
                is_java_file: false,
                disk_path: None,
                hover: None,
                action: Some(ExplorerAction::Sample("pom.xml")),
                children: Vec::new(),
                truncated: false,
            },
        ],
    }
}

fn build_disk_tree(node: &FileNode, depth: usize, under_java_source_root: bool) -> ExplorerNode {
    if node.is_dir {
        let kind = classify_disk_dir(node, depth, under_java_source_root);
        let child_under_java_root = under_java_source_root || is_java_source_root_path(&node.path);
        let children = node
            .children
            .iter()
            .map(|child| build_disk_tree(child, depth + 1, child_under_java_root))
            .collect();
        ExplorerNode {
            key: disk_node_key(&node.path),
            name: node.name.clone(),
            kind,
            is_java_file: false,
            disk_path: Some(node.path.clone()),
            hover: Some(node.path.display().to_string()),
            action: None,
            children,
            truncated: node.truncated,
        }
    } else {
        let is_java_file = node
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("java"));
        ExplorerNode {
            key: disk_node_key(&node.path),
            name: node.name.clone(),
            kind: ExplorerNodeKind::File,
            is_java_file,
            disk_path: Some(node.path.clone()),
            hover: Some(node.path.display().to_string()),
            action: Some(ExplorerAction::Path(node.path.clone())),
            children: Vec::new(),
            truncated: false,
        }
    }
}

fn build_explorer_trees(projects: &[FileNode]) -> Vec<ExplorerNode> {
    let mut trees = Vec::with_capacity(1 + projects.len());
    trees.push(build_sample_tree());
    for root in projects {
        trees.push(build_disk_tree(root, 0, false));
    }
    trees
}

fn is_explorer_node_selected(
    action: Option<&ExplorerAction>,
    documents: &[Document],
    active: u64,
) -> bool {
    let Some(doc) = documents.iter().find(|d| d.id == active) else {
        return false;
    };
    match action {
        Some(ExplorerAction::Sample(name)) => doc.path.is_none() && doc.name == *name,
        Some(ExplorerAction::Path(path)) => {
            doc.path.as_ref().is_some_and(|p| same_file_path(p, path))
        }
        None => false,
    }
}

fn is_java_explorer_selection(sel: &ExplorerSelection) -> bool {
    sel.kind == ExplorerNodeKind::File && sel.name.to_ascii_lowercase().ends_with(".java")
}

fn file_icon_for_name(name: &str) -> (Icon, Color32) {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "java" => (Icon::FileJava, Color32::from_rgb(106, 168, 255)),
        "xml" => (Icon::FileXml, Color32::from_rgb(242, 158, 56)),
        "json" => (Icon::FileJson, Color32::from_rgb(240, 204, 102)),
        "md" | "markdown" => (Icon::FileMarkdown, Color32::from_rgb(122, 198, 245)),
        "toml" | "yaml" | "yml" | "properties" | "ini" => {
            (Icon::FileConfig, Color32::from_rgb(176, 152, 240))
        }
        "zip" | "jar" => (Icon::Archive, WARNING),
        "rs" => (Icon::Code, Color32::from_rgb(235, 134, 92)),
        _ => (Icon::File, SECONDARY),
    }
}

fn explorer_node_icon_and_color(node: &ExplorerNode, selected: bool) -> (Icon, Color32, Color32) {
    match node.kind {
        ExplorerNodeKind::Project => (Icon::Project, ACCENT, TEXT),
        ExplorerNodeKind::Folder => (Icon::Folder, SECONDARY, TEXT),
        ExplorerNodeKind::Package => (Icon::Package, WARNING, TEXT),
        ExplorerNodeKind::File => {
            let (icon, icon_color) = file_icon_for_name(&node.name);
            let text_color = if selected { ACCENT } else { SECONDARY };
            (icon, icon_color, text_color)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_explorer_node(
    ui: &mut egui::Ui,
    node: &ExplorerNode,
    depth: usize,
    ancestors_have_next: &[bool],
    is_last: bool,
    documents: &[Document],
    active: u64,
    selected_key: Option<&str>,
    expanded_nodes: &mut HashSet<String>,
    sample_open: &mut Option<&'static str>,
    path_open: &mut Option<PathBuf>,
    clicked_selection: &mut Option<ExplorerSelection>,
    right_clicked: &mut Option<(egui::Pos2, ExplorerSelection)>,
) {
    let is_dir = node.kind != ExplorerNodeKind::File;
    let is_expanded = is_dir && expanded_nodes.contains(&node.key);
    let selected = selected_key.is_some_and(|k| k == node.key)
        || is_explorer_node_selected(node.action.as_ref(), documents, active);

    let row_h = 24.0;
    let row_w = ui.available_width().max(100.0);
    let (row_rect, mut response) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());

    if selected {
        ui.painter().rect_filled(
            row_rect.shrink2(Vec2::new(2., 1.)),
            4.0,
            Color32::from_rgb(33, 73, 87),
        );
    } else if response.hovered() {
        ui.painter().rect_filled(
            row_rect.shrink2(Vec2::new(2., 1.)),
            4.0,
            RAISED.gamma_multiply(0.75),
        );
    }

    let indent_w = 16.0_f32;
    let left_pad = 6.0_f32;
    let guide_stroke = Stroke::new(1.0, Color32::from_rgb(56, 77, 96));
    let cy = row_rect.center().y.floor() + 0.5;

    if depth > 0 {
        for (lvl, &has_next) in ancestors_have_next.iter().enumerate() {
            if has_next {
                let x = (row_rect.left() + left_pad + lvl as f32 * indent_w + 6.0).floor() + 0.5;
                ui.painter().line_segment(
                    [
                        egui::pos2(x, row_rect.top()),
                        egui::pos2(x, row_rect.bottom()),
                    ],
                    guide_stroke,
                );
            }
        }
        let trunk_x =
            (row_rect.left() + left_pad + (depth - 1) as f32 * indent_w + 6.0).floor() + 0.5;
        let vert_bottom = if is_last { cy } else { row_rect.bottom() };
        ui.painter().line_segment(
            [
                egui::pos2(trunk_x, row_rect.top()),
                egui::pos2(trunk_x, vert_bottom),
            ],
            guide_stroke,
        );
        let content_x = row_rect.left() + left_pad + depth as f32 * indent_w;
        let branch_end_x = if is_dir {
            content_x + 1.0
        } else {
            content_x + 3.0
        };
        ui.painter().line_segment(
            [egui::pos2(trunk_x, cy), egui::pos2(branch_end_x, cy)],
            guide_stroke,
        );
    }

    let content_x = row_rect.left() + left_pad + depth as f32 * indent_w;
    let (icon, icon_color, text_color) = explorer_node_icon_and_color(node, selected);
    let text_x = if is_dir {
        let chev_cx = content_x + 6.0;
        let chev_cy = row_rect.center().y;
        let chev_pts = if is_expanded {
            vec![
                egui::pos2(chev_cx - 3.0, chev_cy - 1.5),
                egui::pos2(chev_cx, chev_cy + 2.0),
                egui::pos2(chev_cx + 3.0, chev_cy - 1.5),
            ]
        } else {
            vec![
                egui::pos2(chev_cx - 1.5, chev_cy - 3.0),
                egui::pos2(chev_cx + 2.0, chev_cy),
                egui::pos2(chev_cx - 1.5, chev_cy + 3.0),
            ]
        };
        ui.painter()
            .add(egui::Shape::line(chev_pts, Stroke::new(1.3, SECONDARY)));
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(content_x + 21.0, row_rect.center().y),
            Vec2::splat(15.0),
        );
        icons::draw(ui.painter(), icon_rect, icon, icon_color);
        content_x + 33.0
    } else {
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(content_x + 12.0, row_rect.center().y),
            Vec2::splat(14.5),
        );
        icons::draw(ui.painter(), icon_rect, icon, icon_color);
        content_x + 24.0
    };

    let max_text_w = (row_rect.right() - text_x - 6.0).max(20.0);
    let mut job = egui::text::LayoutJob::single_section(
        node.name.clone(),
        egui::TextFormat {
            font_id: FontId::proportional(13.0),
            color: text_color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let text_pos = egui::pos2(text_x, row_rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(text_pos, galley, text_color);

    if let Some(hover) = &node.hover {
        response = response.on_hover_text(hover);
    }
    response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let make_selection = || ExplorerSelection {
        key: node.key.clone(),
        name: node.name.clone(),
        kind: node.kind,
        disk_path: node.disk_path.clone(),
        sample_file: match &node.action {
            Some(ExplorerAction::Sample(name)) => Some(*name),
            _ => None,
        },
    };
    if response.secondary_clicked() {
        let pos = response
            .interact_pointer_pos()
            .unwrap_or(response.rect.left_bottom());
        *right_clicked = Some((pos, make_selection()));
    } else if response.clicked() {
        *clicked_selection = Some(make_selection());
        if is_dir {
            if !expanded_nodes.remove(&node.key) {
                expanded_nodes.insert(node.key.clone());
            }
        } else {
            match &node.action {
                Some(ExplorerAction::Sample(name)) => *sample_open = Some(name),
                Some(ExplorerAction::Path(path)) => *path_open = Some(path.clone()),
                None => (),
            }
        }
    }

    if is_expanded {
        let mut child_ancestors = ancestors_have_next.to_vec();
        if depth > 0 {
            child_ancestors.push(!is_last);
        }
        let child_count = node.children.len();
        for (idx, child) in node.children.iter().enumerate() {
            render_explorer_node(
                ui,
                child,
                depth + 1,
                &child_ancestors,
                idx + 1 == child_count && !node.truncated,
                documents,
                active,
                selected_key,
                expanded_nodes,
                sample_open,
                path_open,
                clicked_selection,
                right_clicked,
            );
        }
        if node.truncated {
            ui.horizontal(|ui| {
                ui.add_space(left_pad + (depth + 1) as f32 * indent_w + 6.0);
                label(ui, "Árvore limitada nesta pasta", WARNING, 11.);
            });
        }
    }
}

fn collect_paths(node: &FileNode, files: &mut Vec<PathBuf>) {
    if node.is_dir {
        for child in &node.children {
            collect_paths(child, files);
        }
    } else {
        files.push(node.path.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    static NEXT_APP_TEST: AtomicU64 = AtomicU64::new(1);

    fn new_headless_app() -> BlackHoleApp {
        let runtime = ExecutionCoordinator::new(Arc::new(|| {}));
        BlackHoleApp {
            documents: vec![
                Document::sample(1, "Main.java", MAIN),
                Document::sample(2, "pom.xml", POM),
                Document::sample(3, "Greeter.java", GREETER),
            ],
            tabs: vec![1, 2],
            active: 1,
            next_id: 4,
            projects: Vec::new(),
            expanded_nodes: default_expanded_nodes(),
            selected_explorer: None,
            explorer_focused: false,
            explorer_clipboard: None,
            context_menu: None,
            pending_delete: None,
            export_toast: None,
            explorer: true,
            console: true,
            problems: false,
            settings: false,
            palette: false,
            palette_focus: false,
            query: String::new(),
            font_size: 15.,
            auto_save_run: false,
            line: 1,
            column: 1,
            notification: None,
            error: None,
            pending_close: None,
            allow_close: false,
            screenshot: None,
            frames: 0,
            ready_frames: 0,
            runtime,
            instances: Vec::new(),
            execution_history: Vec::new(),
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

    fn temp_project_dir(label: &str) -> PathBuf {
        let id = NEXT_APP_TEST.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::current_dir()
            .unwrap()
            .join("target/app-tests")
            .join(format!("{label}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait_app_until<F>(app: &mut BlackHoleApp, timeout: Duration, mut cond: F) -> bool
    where
        F: FnMut(&mut BlackHoleApp) -> bool,
    {
        let start = Instant::now();
        while start.elapsed() < timeout {
            app.process_runtime_events();
            if cond(app) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        app.process_runtime_events();
        cond(app)
    }

    #[test]
    fn inv04_matrix_all_eight_cases_and_ui_flows() {
        let mut app = new_headless_app();
        let proj_dir = temp_project_dir("inv04");
        let main_file = proj_dir.join("Main.java");
        fs::write(
            &main_file,
            r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_V1");
    }
}"#,
        )
        .unwrap();

        let root_node = read_project_tree(&proj_dir).unwrap();
        app.projects.push(root_node);
        app.open_path(main_file.clone());
        let doc_id = app.active;

        // Case 6 (CEN-UI-08): auto_save_run = false, dirty file, NO prior valid build
        app.documents
            .iter_mut()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_UNSAVED");
    }
}"#
        .to_owned();
        app.trigger_run();
        let plan_case6 = app
            .pre_run_modal
            .as_ref()
            .expect("modal must open in Case 6");
        assert!(
            plan_case6.last_valid_snapshot.is_none(),
            "no valid snapshot should exist yet"
        );
        assert_eq!(app.instances.len(), 0);

        // Case 8 (CEN-UI-10): user cancels modal -> stays dirty, nothing launched
        app.pre_run_modal = None;
        assert!(
            app.documents
                .iter()
                .find(|d| d.id == doc_id)
                .unwrap()
                .is_dirty()
        );
        assert_eq!(app.instances.len(), 0);

        // Revert buffer to clean V1 and test Case 4 (CEN-UI-06): auto_save_run = false, clean project
        app.documents
            .iter_mut()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text = fs::read_to_string(&main_file).unwrap();
        app.trigger_run();
        assert!(app.pre_run_modal.is_none());
        assert_eq!(app.instances.len(), 1);
        let inst1 = app.instances[0].id;
        assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
            matches!(a.instances[0].state, RunState::Exited { code: 0 })
        }));
        assert!(
            app.runtime
                .instance_output(inst1)
                .unwrap()
                .combined_text()
                .contains("OUT_V1")
        );

        // Case 5 (CEN-UI-07): auto_save_run = false, dirty file, valid build V1 exists -> run V1 snapshot
        app.documents
            .iter_mut()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_V2_DIRTY");
    }
}"#
        .to_owned();
        app.trigger_run();
        let snap_v1 = app
            .pre_run_modal
            .take()
            .expect("modal must open in Case 5")
            .last_valid_snapshot
            .expect("V1 snapshot must be offered");
        app.begin_snapshot_run(snap_v1);
        assert!(
            app.documents
                .iter()
                .find(|d| d.id == doc_id)
                .unwrap()
                .is_dirty(),
            "dirty buffer must remain unsaved when running previous valid snapshot"
        );
        let inst2 = app.active_instance.unwrap();
        assert!(wait_app_until(&mut app, Duration::from_secs(10), |a| {
            a.instances
                .iter()
                .any(|s| s.id == inst2 && matches!(s.state, RunState::Exited { code: 0 }))
        }));
        assert!(
            app.runtime
                .instance_output(inst2)
                .unwrap()
                .combined_text()
                .contains("OUT_V1")
        );

        // Case 7 (CEN-UI-09): auto_save_run = false, user chooses Save & Run on broken syntax -> fails build, does NOT run V1
        app.documents
            .iter_mut()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text =
            "public class Main { public static void main(String[] a) { ERRO_SINTAXE } }".to_owned();
        app.trigger_run();
        let plan_case7 = app.pre_run_modal.take().expect("modal must open in Case 7");
        assert!(app.commit_dirty_documents_for_run(&plan_case7.dirty_doc_ids));
        let refreshed_doc = app.run_target_document().cloned().unwrap();
        let fresh_plan7 = app
            .runtime
            .plan_run(&refreshed_doc, &app.documents, &app.projects)
            .unwrap();
        app.begin_build_and_run(fresh_plan7);
        let inst3 = app.active_instance.unwrap();
        assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
            a.instances
                .iter()
                .any(|s| s.id == inst3 && matches!(s.state, RunState::Failed { .. }))
        }));
        assert!(!app.diagnostics.is_empty());
        assert!(
            !app.runtime
                .instance_output(inst3)
                .unwrap()
                .combined_text()
                .contains("OUT_V1")
        );

        // Case 2 & Case 1 (CEN-UI-04 & CEN-UI-03): auto_save_run = true, dirty -> saves automatically and runs V2
        app.auto_save_run = true;
        app.documents
            .iter_mut()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text = r#"public class Main {
    public static void main(String[] args) {
        System.out.println("OUT_AUTOSAVE_V2");
    }
}"#
        .to_owned();
        app.trigger_run();
        assert!(app.pre_run_modal.is_none());
        assert!(
            !app.documents
                .iter()
                .find(|d| d.id == doc_id)
                .unwrap()
                .is_dirty()
        );
        let inst4 = app.active_instance.unwrap();
        assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
            a.instances
                .iter()
                .any(|s| s.id == inst4 && matches!(s.state, RunState::Exited { code: 0 }))
        }));
        assert!(
            app.runtime
                .instance_output(inst4)
                .unwrap()
                .combined_text()
                .contains("OUT_AUTOSAVE_V2")
        );

        // Case 3 (CEN-UI-05): auto_save_run = true, external conflict causes save failure -> aborts run, keeps dirty
        let instance_count_before = app.instances.len();
        fs::write(&main_file, "// mudanca externa conflitante\n").unwrap();
        app.documents
            .iter_mut()
            .find(|d| d.id == doc_id)
            .unwrap()
            .text = "// edicao local conflitante\n".to_owned();
        app.trigger_run();
        assert!(app.error.is_some(), "conflict error must be surfaced");
        assert!(
            app.documents
                .iter()
                .find(|d| d.id == doc_id)
                .unwrap()
                .is_dirty(),
            "buffer must remain dirty on save failure"
        );
        assert_eq!(
            app.instances.len(),
            instance_count_before,
            "no new instance may start when auto-save fails"
        );
    }

    #[test]
    fn window_close_d3_terminates_active_java_processes() {
        let mut app = new_headless_app();
        let proj_dir = temp_project_dir("close-d3");
        let main_file = proj_dir.join("Main.java");
        fs::write(
            &main_file,
            r#"public class Main {
    public static void main(String[] args) throws Exception {
        System.out.println("SLEEPING_START");
        Thread.sleep(60000);
    }
}"#,
        )
        .unwrap();

        let root_node = read_project_tree(&proj_dir).unwrap();
        app.projects.push(root_node);
        app.open_path(main_file);
        app.trigger_run();
        let inst_id = app.active_instance.unwrap();

        assert!(wait_app_until(&mut app, Duration::from_secs(15), |a| {
            a.runtime
                .instance_output(inst_id)
                .is_some_and(|o| o.combined_text().contains("SLEEPING_START"))
        }));
        let pid = app.instances[0]
            .pid
            .expect("running instance must have PID");
        assert!(pid > 0);

        // Simulate window close D3 policy
        app.runtime.shutdown_all();

        let stopped = wait_app_until(&mut app, Duration::from_secs(5), |a| {
            !matches!(
                a.runtime.instance_state(inst_id),
                Some(RunState::Running { .. } | RunState::Preparing)
            )
        });
        assert!(
            stopped,
            "active Java process must terminate on shutdown_all"
        );
    }

    #[test]
    fn package_classification_and_explorer_tree_model() {
        let sample = build_sample_tree();
        assert_eq!(sample.kind, ExplorerNodeKind::Project);
        assert_eq!(sample.children[0].kind, ExplorerNodeKind::Folder);
        assert_eq!(
            sample.children[0].children[0].kind,
            ExplorerNodeKind::Package
        );
        assert_eq!(
            sample.children[0].children[0].children[0].kind,
            ExplorerNodeKind::File
        );
        assert!(sample.children[0].children[0].children[0].is_java_file);
        assert_eq!(sample.children[1].kind, ExplorerNodeKind::File);
        assert!(!sample.children[1].is_java_file);

        let expanded_defaults = default_expanded_nodes();
        assert!(expanded_defaults.contains(&sample.key));
        assert!(expanded_defaults.contains(&sample.children[0].key));
        assert!(expanded_defaults.contains(&sample.children[0].children[0].key));

        let proj_dir = temp_project_dir("explorer-tree");
        fs::write(proj_dir.join("pom.xml"), "<project/>").unwrap();
        fs::create_dir_all(proj_dir.join("src/main/java/local/blackhole")).unwrap();
        fs::create_dir_all(proj_dir.join("src/main/resources")).unwrap();
        fs::create_dir_all(proj_dir.join("src/test/java/local/blackhole")).unwrap();
        fs::create_dir_all(proj_dir.join("custompkg")).unwrap();
        fs::create_dir_all(proj_dir.join("docs")).unwrap();
        fs::write(
            proj_dir.join("src/main/java/local/blackhole/Eco.java"),
            "package local.blackhole; public class Eco {}",
        )
        .unwrap();
        fs::write(proj_dir.join("src/main/resources/app.txt"), "cfg").unwrap();
        fs::write(
            proj_dir.join("src/test/java/local/blackhole/EcoTest.java"),
            "package local.blackhole; public class EcoTest {}",
        )
        .unwrap();
        fs::write(proj_dir.join("custompkg/Helper.java"), "class Helper {}").unwrap();
        fs::write(proj_dir.join("docs/notes.md"), "# Notes").unwrap();

        let root_node = read_project_tree(&proj_dir).unwrap();
        let disk_tree = build_disk_tree(&root_node, 0, false);
        assert_eq!(disk_tree.kind, ExplorerNodeKind::Project);

        fn find_child<'a>(parent: &'a ExplorerNode, name: &str) -> &'a ExplorerNode {
            parent
                .children
                .iter()
                .find(|c| c.name == name)
                .unwrap_or_else(|| panic!("missing child {name}"))
        }

        let docs_node = find_child(&disk_tree, "docs");
        assert_eq!(docs_node.kind, ExplorerNodeKind::Folder);

        let custom_pkg = find_child(&disk_tree, "custompkg");
        assert_eq!(custom_pkg.kind, ExplorerNodeKind::Package);

        let src_node = find_child(&disk_tree, "src");
        assert_eq!(src_node.kind, ExplorerNodeKind::Folder);
        let main_node = find_child(src_node, "main");
        assert_eq!(main_node.kind, ExplorerNodeKind::Folder);
        let resources_node = find_child(main_node, "resources");
        assert_eq!(resources_node.kind, ExplorerNodeKind::Folder);
        let java_node = find_child(main_node, "java");
        assert_eq!(java_node.kind, ExplorerNodeKind::Folder);
        let local_node = find_child(java_node, "local");
        assert_eq!(local_node.kind, ExplorerNodeKind::Package);
        let blackhole_node = find_child(local_node, "blackhole");
        assert_eq!(blackhole_node.kind, ExplorerNodeKind::Package);
        let eco_file = find_child(blackhole_node, "Eco.java");
        assert_eq!(eco_file.kind, ExplorerNodeKind::File);
        assert!(eco_file.is_java_file);

        let test_node = find_child(src_node, "test");
        let test_java = find_child(test_node, "java");
        let test_local = find_child(test_java, "local");
        assert_eq!(test_java.kind, ExplorerNodeKind::Folder);
        assert_eq!(test_local.kind, ExplorerNodeKind::Package);

        let mut expanded = HashSet::new();
        expand_project_defaults(&root_node, &mut expanded);
        assert!(expanded.contains(&disk_tree.key));
        assert!(expanded.contains(&src_node.key));
        assert!(expanded.contains(&main_node.key));
        assert!(expanded.contains(&java_node.key));
        assert!(expanded.contains(&local_node.key));
        assert!(expanded.contains(&blackhole_node.key));
        assert!(!expanded.contains(&docs_node.key));
    }

    #[test]
    fn terminal_tab_status_classification() {
        let prep = classify_terminal_tab(&RunState::Preparing);
        assert_eq!(prep.kind, TerminalTabStatusKind::Active);
        assert!(!prep.is_error);

        let running = classify_terminal_tab(&RunState::Running { pid: 42 });
        assert_eq!(running.kind, TerminalTabStatusKind::Active);
        assert!(!running.is_error);

        let ok = classify_terminal_tab(&RunState::Exited { code: 0 });
        assert_eq!(ok.kind, TerminalTabStatusKind::Stopped);
        assert!(!ok.is_error);

        let stopped = classify_terminal_tab(&RunState::StoppedByUser);
        assert_eq!(stopped.kind, TerminalTabStatusKind::Stopped);
        assert!(!stopped.is_error);

        let exit_err = classify_terminal_tab(&RunState::Exited { code: 1 });
        assert_eq!(exit_err.kind, TerminalTabStatusKind::Error);
        assert!(exit_err.is_error);
        assert_eq!(exit_err.status_color, ERROR);

        let failed = classify_terminal_tab(&RunState::Failed {
            reason: "Erro de compilação".into(),
        });
        assert_eq!(failed.kind, TerminalTabStatusKind::Error);
        assert!(failed.is_error);
        assert_eq!(failed.status_color, ERROR);
    }

    #[test]
    fn explorer_copy_paste_file_folder_project_and_new_mocks() {
        let mut app = new_headless_app();
        let proj_dir = temp_project_dir("explorer-copy-paste");
        let src_dir = proj_dir.join("src");
        fs::create_dir_all(&src_dir).unwrap();
        let main_java = src_dir.join("Main.java");
        fs::write(&main_java, "public class Main {}").unwrap();

        app.add_project_path(&proj_dir);
        assert_eq!(app.projects.len(), 1);
        let proj_canon = app.projects[0].path.clone();
        let main_canon = fs::canonicalize(&main_java).unwrap();

        // 1. Copiar e colar arquivo no mesmo diretório
        let file_sel = ExplorerSelection {
            key: disk_node_key(&main_canon),
            name: "Main.java".to_owned(),
            kind: ExplorerNodeKind::File,
            disk_path: Some(main_canon.clone()),
            sample_file: None,
        };
        app.copy_explorer_target(Some(file_sel.clone()));
        assert!(app.explorer_clipboard.is_some());
        app.paste_into_explorer_target(Some(file_sel));
        assert!(src_dir.join("Main-copia.java").is_file());
        let refreshed_src = app.projects[0]
            .children
            .iter()
            .find(|c| c.name == "src")
            .unwrap();
        assert!(refreshed_src.children.iter().any(|c| c.name == "Main-copia.java"));

        // 2. Copiar e colar projeto inteiro (cria irmão e adiciona ao workspace)
        let proj_sel = ExplorerSelection {
            key: disk_node_key(&proj_canon),
            name: app.projects[0].name.clone(),
            kind: ExplorerNodeKind::Project,
            disk_path: Some(proj_canon.clone()),
            sample_file: None,
        };
        app.copy_explorer_target(Some(proj_sel.clone()));
        app.paste_into_explorer_target(Some(proj_sel));
        assert_eq!(app.projects.len(), 2);
        assert!(app.projects[1].name.ends_with("-copia"));

        // 3. Ação mock de "Novo" exibe notificação clara
        app.trigger_new_item_mock(NewItemMockKind::Class, None);
        let (note, is_err) = app.notification.as_ref().unwrap();
        assert!(!is_err);
        assert!(note.contains("Mock"));
        assert!(note.contains("Nova Classe Java"));
    }

    #[test]
    fn explorer_delete_workspace_vs_disk_and_file_icons() {
        assert_eq!(file_icon_for_name("Main.java").0, Icon::FileJava);
        assert_eq!(file_icon_for_name("pom.xml").0, Icon::FileXml);
        assert_eq!(file_icon_for_name("config.json").0, Icon::FileJson);
        assert_eq!(file_icon_for_name("README.md").0, Icon::FileMarkdown);
        assert_eq!(file_icon_for_name("Cargo.toml").0, Icon::FileConfig);
        assert_eq!(file_icon_for_name("app.jar").0, Icon::Archive);
        assert_eq!(file_icon_for_name("notes.txt").0, Icon::File);

        let mut app = new_headless_app();
        let proj_a = temp_project_dir("delete-proj-a");
        let file_a = proj_a.join("App.java");
        fs::write(&file_a, "public class App {}").unwrap();
        app.add_project_path(&proj_a);
        assert_eq!(app.projects.len(), 1);
        let proj_a_canon = app.projects[0].path.clone();

        // 1. Remover do workspace mantém os arquivos intactos no disco
        app.remove_from_workspace(Some(ExplorerSelection {
            key: disk_node_key(&proj_a_canon),
            name: app.projects[0].name.clone(),
            kind: ExplorerNodeKind::Project,
            disk_path: Some(proj_a_canon.clone()),
            sample_file: None,
        }));
        assert!(app.projects.is_empty());
        assert!(file_a.is_file());

        // 2. Reimporta, abre arquivo e apaga arquivo do disco (fecha aba + remove do disco)
        app.add_project_path(&proj_a);
        app.open_path(file_a.clone());
        let file_a_canon = fs::canonicalize(&file_a).unwrap();
        assert!(
            app.documents
                .iter()
                .any(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, &file_a_canon)))
        );
        app.request_delete_from_disk(Some(ExplorerSelection {
            key: disk_node_key(&file_a_canon),
            name: "App.java".to_owned(),
            kind: ExplorerNodeKind::File,
            disk_path: Some(file_a_canon.clone()),
            sample_file: None,
        }));
        assert!(app.pending_delete.is_some());
        app.confirm_delete_from_disk();
        assert!(!file_a.exists());
        assert!(
            !app.documents
                .iter()
                .any(|d| d.path.as_ref().is_some_and(|p| same_file_path(p, &file_a_canon)))
        );

        // 3. Apagar projeto inteiro do disco remove do workspace e do disco
        app.request_delete_from_disk(Some(ExplorerSelection {
            key: disk_node_key(&proj_a_canon),
            name: app.projects[0].name.clone(),
            kind: ExplorerNodeKind::Project,
            disk_path: Some(proj_a_canon),
            sample_file: None,
        }));
        app.confirm_delete_from_disk();
        assert!(app.projects.is_empty());
        assert!(!proj_a.exists());
    }

    #[test]
    fn explorer_context_menu_java_selection_detection() {
        let java_sel = ExplorerSelection {
            key: "sample://orbit-demo/Main.java".to_owned(),
            name: "Main.java".to_owned(),
            kind: ExplorerNodeKind::File,
            disk_path: None,
            sample_file: Some("Main.java"),
        };
        let xml_sel = ExplorerSelection {
            key: "sample://orbit-demo/pom.xml".to_owned(),
            name: "pom.xml".to_owned(),
            kind: ExplorerNodeKind::File,
            disk_path: None,
            sample_file: Some("pom.xml"),
        };
        let folder_sel = ExplorerSelection {
            key: "sample://orbit-demo/src".to_owned(),
            name: "src.java".to_owned(),
            kind: ExplorerNodeKind::Folder,
            disk_path: None,
            sample_file: None,
        };
        assert!(is_java_explorer_selection(&java_sel));
        assert!(!is_java_explorer_selection(&xml_sel));
        assert!(!is_java_explorer_selection(&folder_sel));
    }
}

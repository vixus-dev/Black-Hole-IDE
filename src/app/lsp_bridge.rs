//! Ponte não bloqueante entre `BlackHoleApp`, `ToolManager` e `LspCoordinator` (`src/lsp/`).

use super::code_assist::CodeAssistState;
use super::diagnostics::DiagnosticsStore;
use crate::documents::Document;
#[cfg(test)]
use crate::lsp::LspSpawner;
use crate::lsp::{
    CompletionContext, CompletionItem, CompletionTriggerKind, LspCoordinator, LspEvent,
    LspOpenDocument, LspServerStatus, LspWorkspaceConfig, ProjectLspInput,
    TextDocumentContentChangeEvent, path_to_file_uri, utf8_byte_to_lsp_position,
};
use crate::runtime::{JdkInfo, WakeCallback};
use crate::tools::{
    JdtlsDetectionHandle, JdtlsDetectionOutcome, JdtlsInstallSource, JdtlsInstallation,
    JdtlsJdkSelection, JdtlsJdkSelectionHandle, JdtlsSearchConfig, ToolId, ToolInstallEvent,
    ToolInstallHandle, ToolInstallStage, ToolManager, default_tools_root, detect_jdtls_async,
    select_jdtls_jdk_async, validate_jdtls_home,
};
use crate::workspace::WorkspaceProjectRef;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingWorkspaceTarget {
    workspace_id: String,
    projects: Vec<ProjectLspInput>,
    workspace_jdk_home: Option<PathBuf>,
    workspace_libs: Vec<PathBuf>,
}

/// Estado estruturado de instalação em background do Eclipse JDT LS para exibição na HUD.
#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)]
pub(in crate::app) enum ToolInstallFeedback {
    Idle,
    InProgress { stage: ToolInstallStage, progress: Option<f32>, message: String },
    Cancelled,
    Failed { reason: String },
    Installed,
}

/// Coordena ciclo de vida de documentos abertos, provisionamento automático do JDT LS e requisições LSP.
pub(in crate::app) struct LspBridge {
    coordinator: LspCoordinator,
    notify: WakeCallback,
    status: LspServerStatus,
    doc_versions: HashMap<u64, (String, i32, u64)>,
    auto_probe_enabled: bool,
    probe_started: bool,
    jdtls_probe: Option<JdtlsDetectionHandle>,
    jdk_probe: Option<JdtlsJdkSelectionHandle>,
    jdtls_install: Option<JdtlsInstallation>,
    server_jdk: Option<JdkInfo>,
    available_jdks: Vec<JdkInfo>,
    pending_workspace: Option<PendingWorkspaceTarget>,
    last_started_target: Option<PendingWorkspaceTarget>,
    data_root_override: Option<PathBuf>,
    tool_manager: Option<ToolManager>,
    active_tool_install: Option<ToolInstallHandle>,
    tool_install_feedback: ToolInstallFeedback,
    missing_jdk21: Option<String>,
    clear_diagnostics_pending: bool,
    #[cfg(test)]
    search_config_override: Option<JdtlsSearchConfig>,
    #[cfg(test)]
    test_jdk_selection_override: Option<JdtlsJdkSelection>,
}

impl LspBridge {
    pub(in crate::app) fn new(notify: WakeCallback, auto_probe_enabled: bool) -> Self {
        let coordinator = LspCoordinator::new(Some(Arc::clone(&notify)));
        let status = coordinator.status();
        Self {
            coordinator, notify, status, doc_versions: HashMap::new(), auto_probe_enabled,
            probe_started: false, jdtls_probe: None, jdk_probe: None, jdtls_install: None,
            server_jdk: None, available_jdks: Vec::new(), pending_workspace: None,
            last_started_target: None, data_root_override: None, tool_manager: None,
            active_tool_install: None, tool_install_feedback: ToolInstallFeedback::Idle,
            missing_jdk21: None, clear_diagnostics_pending: false,
            #[cfg(test)] search_config_override: None,
            #[cfg(test)] test_jdk_selection_override: None,
        }
    }

    #[cfg(test)]
    fn replace_test_spawner(&mut self, spawner: Arc<dyn LspSpawner>) {
        self.coordinator.stop();
        self.coordinator = LspCoordinator::with_spawner(spawner, Some(Arc::clone(&self.notify)));
        self.status = self.coordinator.status();
        self.doc_versions.clear();
    }

    #[cfg(test)]
    pub(in crate::app) fn install_test_spawner(
        &mut self, spawner: Arc<dyn LspSpawner>, jdtls: JdtlsInstallation,
        server_jdk: JdkInfo, available_jdks: Vec<JdkInfo>, data_root: Option<PathBuf>,
    ) {
        self.replace_test_spawner(spawner);
        self.jdtls_install = Some(jdtls);
        self.server_jdk = Some(server_jdk);
        self.available_jdks = available_jdks;
        self.data_root_override = data_root;
        self.missing_jdk21 = None;
        self.last_started_target = None;
        self.try_start_workspace_if_ready();
    }

    #[cfg(test)]
    pub(in crate::app) fn install_test_tool_harness(
        &mut self, spawner: Option<Arc<dyn LspSpawner>>, tool_manager: ToolManager,
        search_config: JdtlsSearchConfig, jdk_selection: JdtlsJdkSelection, data_root: Option<PathBuf>,
    ) {
        if let Some(s) = spawner { self.replace_test_spawner(s); }
        self.tool_manager = Some(tool_manager);
        self.search_config_override = Some(search_config);
        self.test_jdk_selection_override = Some(jdk_selection);
        self.data_root_override = data_root;
        (self.auto_probe_enabled, self.probe_started) = (true, false);
        (self.jdtls_install, self.server_jdk, self.missing_jdk21) = (None, None, None);
        (self.last_started_target, self.active_tool_install) = (None, None);
        self.tool_install_feedback = ToolInstallFeedback::Idle;
    }

    #[cfg(test)]
    pub(in crate::app) fn set_test_jdk_selection(&mut self, selection: JdtlsJdkSelection) {
        self.test_jdk_selection_override = Some(selection);
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(in crate::app) fn set_test_hud_state(
        &mut self,
        status: Option<LspServerStatus>,
        feedback: Option<ToolInstallFeedback>,
        missing_jdk21: Option<Option<String>>,
    ) {
        if let Some(s) = status { self.status = s; }
        if let Some(f) = feedback { self.tool_install_feedback = f; }
        if let Some(m) = missing_jdk21 { self.missing_jdk21 = m; }
    }

    #[allow(dead_code)]
    pub(in crate::app) fn status(&self) -> &LspServerStatus { &self.status }

    #[allow(dead_code)]
    pub(in crate::app) fn tool_install_feedback(&self) -> &ToolInstallFeedback { &self.tool_install_feedback }

    #[allow(dead_code)]
    pub(in crate::app) fn missing_jdk21_message(&self) -> Option<&str> { self.missing_jdk21.as_deref() }

    #[allow(dead_code)]
    pub(in crate::app) fn cancel_tool_install(&mut self) {
        self.cancel_tool_install_with_reason("Instalação do Eclipse JDT LS cancelada pelo usuário.");
    }

    #[allow(dead_code)]
    pub(in crate::app) fn retry_tool_install(&mut self) {
        if self.active_tool_install.is_some() { return; }
        self.jdtls_probe = None;
        if self.server_jdk.is_none() && self.jdk_probe.is_none() && self.auto_probe_enabled {
            self.start_jdk_probe();
        }
        self.start_jdtls_install();
    }

    #[allow(dead_code)]
    pub(in crate::app) fn restart_server(&mut self) {
        if self.active_tool_install.is_some() { return; }
        self.clear_diagnostics_pending = true;
        if self.pending_workspace.is_none() {
            self.coordinator.stop_async();
            return;
        }
        if self.jdtls_install.is_some() && self.server_jdk.is_some() {
            self.status = LspServerStatus::Initializing;
            if self.last_started_target == self.pending_workspace {
                self.coordinator.restart_async();
            } else {
                self.last_started_target = None;
                self.try_start_workspace_if_ready();
            }
            return;
        }
        self.probe_started = true;
        self.start_missing_probes();
    }

    pub(in crate::app) fn is_completion_available(&self) -> bool {
        !matches!(self.status, LspServerStatus::Unavailable { .. } | LspServerStatus::Installing { .. })
    }

    pub(in crate::app) fn configure_workspace(
        &mut self,
        workspace_id: String,
        project_refs: &[WorkspaceProjectRef],
        workspace_jdk_home: Option<PathBuf>,
        workspace_libs: Vec<PathBuf>,
    ) {
        let projects: Vec<ProjectLspInput> = project_refs
            .iter()
            .filter(|r| r.path.is_dir())
            .map(|r| ProjectLspInput { name: r.display_name(), root: r.path.clone(), jdk_home: r.jdk_home.clone() })
            .collect();
        let target = PendingWorkspaceTarget { workspace_id, projects, workspace_jdk_home, workspace_libs };
        if target.projects.is_empty() {
            self.pending_workspace = None;
            self.last_started_target = None;
            self.clear_diagnostics_pending = true;
            let reason = "Nenhum projeto Java/Maven em disco no workspace ativo.";
            self.cancel_tool_install_with_reason(reason);
            self.coordinator.stop_async();
            self.status = LspServerStatus::Unavailable { reason: reason.to_owned() };
            return;
        }
        if self.pending_workspace.as_ref().is_some_and(|p| p.workspace_id != target.workspace_id) {
            self.clear_diagnostics_pending = true;
        }
        self.pending_workspace = Some(target);
        if self.auto_probe_enabled && !self.probe_started {
            self.probe_started = true;
            self.start_missing_probes();
        }
        self.try_start_workspace_if_ready();
    }

    fn start_missing_probes(&mut self) {
        if self.jdtls_install.is_none() && self.jdtls_probe.is_none() {
            self.jdtls_probe = Some(detect_jdtls_async(
                self.effective_search_config(),
                Some(Arc::clone(&self.notify)),
            ));
        }
        if self.server_jdk.is_none() && self.jdk_probe.is_none() {
            self.start_jdk_probe();
        }
    }

    pub(in crate::app) fn poll(&mut self, code_assist: &mut CodeAssistState, diagnostics: &mut DiagnosticsStore) {
        if self.clear_diagnostics_pending {
            self.clear_diagnostics_pending = false;
            diagnostics.clear_all();
        }
        self.poll_probes();
        for event in self.coordinator.poll_events() {
            match event {
                LspEvent::StatusChanged { status, .. } => {
                    if self.active_tool_install.is_none() || matches!(status, LspServerStatus::Installing { .. }) {
                        self.status = status;
                    }
                }
                LspEvent::CompletionResult { request_id, uri, result } => {
                    code_assist.on_lsp_completion_result(request_id, uri, result);
                }
                LspEvent::CompletionItemResolved { request_id, result } => {
                    code_assist.on_lsp_item_resolved(request_id, result);
                }
                LspEvent::DiagnosticsPublished { uri, path, version, diagnostics: items } => {
                    diagnostics.apply_published(uri, path, version, items);
                }
                LspEvent::ServerLog { .. } => {}
            }
        }
        self.poll_tool_manager_events();
    }

    fn poll_probes(&mut self) {
        if let Some(handle) = self.jdtls_probe.as_mut() && let Some(outcome) = handle.try_take() {
            self.jdtls_probe = None;
            match outcome {
                JdtlsDetectionOutcome::Found(install) => {
                    self.jdtls_install = Some(install);
                    self.try_start_workspace_if_ready();
                }
                JdtlsDetectionOutcome::Missing { .. } => {
                    if self.auto_probe_enabled && self.pending_workspace.is_some() {
                        self.start_jdtls_install();
                    } else {
                        self.set_unavailable("Eclipse JDT LS não encontrado na máquina.");
                    }
                }
                JdtlsDetectionOutcome::InvalidManualPath { path, reason } => {
                    self.set_unavailable(format!("Caminho manual do JDT LS inválido ({}): {reason}", path.display()));
                }
            }
        }
        if let Some(handle) = self.jdk_probe.as_mut() && let Some(selection) = handle.try_take() {
            self.jdk_probe = None;
            self.apply_jdk_selection(selection);
        }
    }

    fn effective_search_config(&self) -> JdtlsSearchConfig {
        #[cfg(test)]
        if let Some(cfg) = &self.search_config_override { return cfg.clone(); }
        JdtlsSearchConfig::from_env(None)
    }

    fn start_jdk_probe(&mut self) {
        #[cfg(test)]
        if let Some(selection) = self.test_jdk_selection_override.take() {
            self.apply_jdk_selection(selection);
            return;
        }
        self.jdk_probe = Some(select_jdtls_jdk_async(None, Some(Arc::clone(&self.notify))));
    }

    fn set_unavailable(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.status = LspServerStatus::Unavailable { reason: reason.clone() };
        self.coordinator.set_unavailable(reason);
    }

    fn set_installing(&mut self, stage: ToolInstallStage, progress: Option<f32>, message: String) {
        self.tool_install_feedback = ToolInstallFeedback::InProgress { stage, progress, message: message.clone() };
        self.status = LspServerStatus::Installing { message: Some(message.clone()), fraction: progress };
        self.coordinator.set_installing_status(Some(message), progress);
    }

    fn fail_install(&mut self, reason: String) {
        self.tool_install_feedback = ToolInstallFeedback::Failed { reason: reason.clone() };
        self.set_unavailable(reason);
    }

    fn set_missing_jdk21(&mut self, reason: String) {
        self.server_jdk = None;
        self.missing_jdk21 = Some(reason.clone());
        if self.active_tool_install.is_none() { self.set_unavailable(reason); }
    }

    fn apply_jdk_selection(&mut self, selection: JdtlsJdkSelection) {
        match selection {
            JdtlsJdkSelection::Selected { jdk, .. } => {
                if !self.available_jdks.iter().any(|e| e.home == jdk.home) {
                    self.available_jdks.push(jdk.clone());
                }
                self.server_jdk = Some(jdk);
                self.missing_jdk21 = None;
                self.try_start_workspace_if_ready();
            }
            JdtlsJdkSelection::MissingJdk21 { detected_jdks, reason } => {
                self.available_jdks = detected_jdks;
                self.set_missing_jdk21(reason);
            }
            JdtlsJdkSelection::InvalidManual { reason, .. } => self.set_missing_jdk21(reason),
        }
    }

    fn start_jdtls_install(&mut self) {
        if self.active_tool_install.is_some() { return; }
        let mgr = self.tool_manager.get_or_insert_with(|| {
            ToolManager::new(default_tools_root(), Some(Arc::clone(&self.notify)))
        });
        match mgr.retry_install(&ToolId::JDTLS) {
            Ok(handle) => {
                self.active_tool_install = Some(handle);
                self.last_started_target = None;
                self.set_installing(ToolInstallStage::Queued, None, "Instalando dependências: Eclipse JDT LS...".to_owned());
            }
            Err(reason) => self.fail_install(reason),
        }
    }

    fn cancel_tool_install_with_reason(&mut self, reason: &str) {
        if let Some(handle) = self.active_tool_install.take() {
            handle.cancel();
            if let Some(mgr) = &self.tool_manager { mgr.cancel_tool(&ToolId::JDTLS); }
            self.tool_install_feedback = ToolInstallFeedback::Cancelled;
            self.set_unavailable(reason);
        } else if let Some(mgr) = &self.tool_manager {
            mgr.cancel_tool(&ToolId::JDTLS);
        }
    }

    fn poll_tool_manager_events(&mut self) {
        let Some(events) = self.tool_manager.as_ref().map(ToolManager::poll_events) else { return; };
        for event in events {
            if self.active_tool_install.as_ref().map(|h| h.job_id) != Some(event.job_id()) { continue; }
            match event {
                ToolInstallEvent::Started { display_name, version, .. } => {
                    self.set_installing(ToolInstallStage::Queued, None, format!("Instalando {display_name} ({version})..."));
                }
                ToolInstallEvent::Progress { stage, .. } => {
                    let (progress, message) = format_tool_install_stage(&stage);
                    self.set_installing(stage, progress, message);
                }
                ToolInstallEvent::Completed { install_dir, .. } => {
                    self.active_tool_install = None;
                    match validate_jdtls_home(&install_dir) {
                        Ok(mut install) => {
                            install.source = JdtlsInstallSource::Managed;
                            self.jdtls_install = Some(install);
                            self.tool_install_feedback = ToolInstallFeedback::Installed;
                            if self.server_jdk.is_some() {
                                self.try_start_workspace_if_ready();
                            } else if let Some(reason) = self.missing_jdk21.clone() {
                                self.set_unavailable(reason);
                            } else {
                                self.status = LspServerStatus::Initializing;
                            }
                        }
                        Err(reason) => self.fail_install(reason),
                    }
                }
                ToolInstallEvent::Cancelled { .. } => {
                    self.active_tool_install = None;
                    self.tool_install_feedback = ToolInstallFeedback::Cancelled;
                    self.set_unavailable("Instalação do Eclipse JDT LS cancelada.");
                }
                ToolInstallEvent::Failed { error, .. } => {
                    self.active_tool_install = None;
                    self.fail_install(error);
                }
            }
        }
    }

    fn try_start_workspace_if_ready(&mut self) {
        let Some(target) = self.pending_workspace.clone() else { return; };
        if self.last_started_target.as_ref() == Some(&target) { return; }
        let (Some(jdtls), Some(server_jdk)) = (self.jdtls_install.clone(), self.server_jdk.clone()) else { return; };
        let available_jdks = if self.available_jdks.is_empty() { vec![server_jdk.clone()] } else { self.available_jdks.clone() };
        let config = LspWorkspaceConfig {
            workspace_id: target.workspace_id.clone(),
            jdtls,
            server_jdk,
            available_jdks,
            workspace_jdk_home: target.workspace_jdk_home.clone(),
            workspace_libs: target.workspace_libs.clone(),
            include_workspace_libs_fallback: true,
            projects: target.projects.clone(),
            data_root: self.data_root_override.clone(),
            max_heap_mb: crate::lsp::DEFAULT_JDTLS_MAX_HEAP_MB,
        };
        self.last_started_target = Some(target);
        self.status = LspServerStatus::Initializing;
        self.coordinator.start_or_update_workspace_async(config);
    }

    /// Sincroniza documentos Java em disco abertos (`didOpen`, `didChange`, `didClose`).
    pub(in crate::app) fn sync_open_documents(&mut self, docs: &[Document]) {
        let mut active_java_ids = HashSet::new();
        for doc in docs {
            if !doc.is_text() || doc.language() != "java" { continue; }
            let Some(path) = doc.path.as_deref() else { continue; };
            let Ok(uri) = path_to_file_uri(path) else { continue; };
            active_java_ids.insert(doc.id);
            match self.doc_versions.get_mut(&doc.id) {
                None => {
                    self.doc_versions.insert(doc.id, (uri.clone(), 1, doc.revision));
                    let _ = self.coordinator.did_open(LspOpenDocument { uri, language_id: "java".to_owned(), version: 1, text: doc.text.clone() });
                }
                Some((tracked, ver, rev)) if *tracked != uri => {
                    let old = std::mem::replace(tracked, uri.clone());
                    let _ = self.coordinator.did_close(&old);
                    (*ver, *rev) = (1, doc.revision);
                    let _ = self.coordinator.did_open(LspOpenDocument { uri, language_id: "java".to_owned(), version: 1, text: doc.text.clone() });
                }
                Some((tracked, ver, rev)) if *rev != doc.revision => {
                    *ver += 1;
                    *rev = doc.revision;
                    let change = TextDocumentContentChangeEvent { range: None, text: doc.text.clone() };
                    let _ = self.coordinator.did_change(tracked, *ver, doc.text.clone(), vec![change]);
                }
                Some(_) => {}
            }
        }
        let stale: Vec<u64> = self.doc_versions.keys().copied().filter(|id| !active_java_ids.contains(id)).collect();
        for id in stale {
            if let Some((uri, _, _)) = self.doc_versions.remove(&id) { let _ = self.coordinator.did_close(&uri); }
        }
    }

    pub(in crate::app) fn notify_saved(&self, doc: &Document) {
        if let Some((uri, _, _)) = self.doc_versions.get(&doc.id) {
            let _ = self.coordinator.did_save(uri, Some(doc.text.clone()));
        }
    }

    pub(in crate::app) fn request_completion(
        &self,
        doc: &Document,
        byte_offset: usize,
        trigger_kind: CompletionTriggerKind,
        trigger_character: Option<String>,
    ) -> Result<(u64, String), String> {
        let uri = self.resolve_doc_uri(doc)?;
        let position = utf8_byte_to_lsp_position(&doc.text, byte_offset);
        let context = Some(CompletionContext::from_kind(trigger_kind, trigger_character));
        let req_id = self.coordinator.request_completion(uri.clone(), position, context)?;
        Ok((req_id, uri))
    }

    pub(in crate::app) fn resolve_completion_item(&self, item: CompletionItem) -> Result<u64, String> {
        self.coordinator.resolve_completion_item(item)
    }

    pub(in crate::app) fn cancel_request(&self, request_id: u64) {
        let _ = self.coordinator.cancel_request(request_id);
    }

    pub(in crate::app) fn shutdown(&mut self) {
        self.cancel_tool_install_with_reason("Servidor Eclipse JDT LS encerrado.");
        self.pending_workspace = None;
        self.last_started_target = None;
        self.clear_diagnostics_pending = true;
        self.coordinator.stop();
        self.tool_manager.take();
    }

    fn resolve_doc_uri(&self, doc: &Document) -> Result<String, String> {
        if let Some((uri, _, _)) = self.doc_versions.get(&doc.id) { return Ok(uri.clone()); }
        let path: &Path = doc.path.as_deref().ok_or_else(|| "Documento em memória sem URI em disco.".to_owned())?;
        path_to_file_uri(path)
    }
}

fn format_tool_install_stage(stage: &ToolInstallStage) -> (Option<f32>, String) {
    match stage {
        ToolInstallStage::Queued => (None, "Na fila para instalar Eclipse JDT LS...".to_owned()),
        ToolInstallStage::Downloading { downloaded_bytes, total_bytes, fraction } => {
            let progress = fraction.or_else(|| {
                total_bytes.filter(|&t| t > 0).map(|t| (*downloaded_bytes as f64 / t as f64).clamp(0.0, 1.0) as f32)
            });
            let msg = match progress.map(|f| (f * 100.0).round() as u32) {
                Some(pct) => format!("Instalando dependências: Eclipse JDT LS ({pct}%)..."),
                None => format!("Instalando dependências: Eclipse JDT LS ({} KB)...", downloaded_bytes / 1024),
            };
            (progress, msg)
        }
        ToolInstallStage::VerifyingSha256 => (None, "Verificando integridade SHA-256 do Eclipse JDT LS...".to_owned()),
        ToolInstallStage::Extracting { total_entries } => (
            None,
            total_entries.map_or_else(|| "Extraindo Eclipse JDT LS...".to_owned(), |n| format!("Extraindo Eclipse JDT LS ({n} arquivos)...")),
        ),
        ToolInstallStage::Promoting => (None, "Finalizando instalação do Eclipse JDT LS...".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::{Diagnostic, JdtlsLaunchSpec, LspPosition, LspProcessHandle, LspRange, SpawnedLspProcess, encode_lsp_frame, read_lsp_frame};
    use crate::tools::{DownloadProgress, ExtractProgress, JDTLS_PINNED_VERSION, ToolArchiveFormat, ToolCancelHandle, ToolDownloader, ToolError, ToolExtractor, ToolProvider, ToolRegistry, ToolSpec, sha256_hex};
    use serde_json::{Value, json};
    use std::collections::VecDeque;
    use std::fs;
    use std::io::{self, BufReader, Read, Write};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Mutex, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    struct ChanWriter(mpsc::Sender<Vec<u8>>);
    impl Write for ChanWriter {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.send(data.to_vec()).map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }
    struct ChanReader(mpsc::Receiver<Vec<u8>>, VecDeque<u8>);
    impl Read for ChanReader {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.1.is_empty() {
                let Ok(chunk) = self.0.recv() else { return Ok(0) };
                self.1.extend(chunk);
            }
            let n = out.len().min(self.1.len());
            for slot in &mut out[..n] { *slot = self.1.pop_front().unwrap(); }
            Ok(n)
        }
    }
    struct FakeHandle(Arc<AtomicBool>);
    impl LspProcessHandle for FakeHandle {
        fn terminate(&self) { self.0.store(false, Ordering::SeqCst); }
    }
    struct MockSpawner { spawns: Arc<AtomicU64>, diags: Option<(String, Vec<Diagnostic>)> }
    impl LspSpawner for MockSpawner {
        fn spawn(&self, _: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
            self.spawns.fetch_add(1, Ordering::SeqCst);
            let ((in_w, in_r), (out_w, out_r)) = (mpsc::channel(), mpsc::channel());
            let alive = Arc::new(AtomicBool::new(true));
            let (alive_bg, diags) = (Arc::clone(&alive), self.diags.clone());
            thread::spawn(move || {
                let (mut r, mut w) = (BufReader::new(ChanReader(in_r, VecDeque::new())), ChanWriter(out_w));
                while alive_bg.load(Ordering::SeqCst) {
                    let Ok(Some(frame)) = read_lsp_frame(&mut r) else { break };
                    let Ok(msg) = serde_json::from_slice::<Value>(&frame) else { continue };
                    let id = msg.get("id").cloned();
                    match msg.get("method").and_then(Value::as_str).unwrap_or("") {
                        "initialize" => {
                            let _ = w.write_all(&encode_lsp_frame(json!({"jsonrpc":"2.0","id":id,"result":{"capabilities":{}}}).to_string().as_bytes()));
                            let _ = w.write_all(&encode_lsp_frame(json!({"jsonrpc":"2.0","method":"language/status","params":{"type":"ServiceReady","message":"ServiceReady"}}).to_string().as_bytes()));
                            if let Some((u, d)) = &diags {
                                let _ = w.write_all(&encode_lsp_frame(json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":u,"version":1,"diagnostics":d}}).to_string().as_bytes()));
                            }
                        }
                        "shutdown" => { let _ = w.write_all(&encode_lsp_frame(json!({"jsonrpc":"2.0","id":id,"result":null}).to_string().as_bytes())); }
                        "exit" => break,
                        _ => {}
                    }
                }
                alive_bg.store(false, Ordering::SeqCst);
            });
            Ok(SpawnedLspProcess { stdin: Box::new(ChanWriter(in_w)), stdout: Box::new(ChanReader(out_r, VecDeque::new())), stderr: None, handle: Box::new(FakeHandle(alive)) })
        }
    }

    struct TestDl(Mutex<Result<(Vec<u8>, Duration), String>>);
    impl ToolDownloader for TestDl {
        fn download(&self, _: &str, dest: &Path, cancel: &ToolCancelHandle, on_prog: &mut dyn FnMut(DownloadProgress)) -> Result<(), ToolError> {
            let (payload, delay) = self.0.lock().unwrap().clone().map_err(ToolError::DownloadFailed)?;
            for chunk in payload.chunks((payload.len() / 2).max(1)) {
                if cancel.is_cancelled() { return Err(ToolError::Cancelled); }
                if !delay.is_zero() { thread::sleep(delay); }
                if cancel.is_cancelled() { return Err(ToolError::Cancelled); }
                fs::OpenOptions::new().create(true).append(true).open(dest).and_then(|mut f| f.write_all(chunk)).map_err(|e| ToolError::Io(e.to_string()))?;
                on_prog(DownloadProgress { downloaded_bytes: payload.len() as u64, total_bytes: Some(payload.len() as u64) });
            }
            Ok(())
        }
    }
    struct TestExt;
    impl ToolExtractor for TestExt {
        fn extract(&self, _: &Path, dest: &Path, _: &ToolCancelHandle, on_prog: &mut dyn FnMut(ExtractProgress)) -> Result<(), ToolError> {
            let cfg = if cfg!(target_os = "windows") { "config_win" } else { "config_linux" };
            fs::create_dir_all(dest.join("plugins")).unwrap();
            fs::create_dir_all(dest.join(cfg)).unwrap();
            fs::write(dest.join("plugins/org.eclipse.equinox.launcher_1.0.0.jar"), b"jar").unwrap();
            fs::write(dest.join(cfg).join("config.ini"), b"ok=1\n").unwrap();
            on_prog(ExtractProgress { total_entries: Some(2) });
            Ok(())
        }
    }
    struct TestProv(ToolSpec);
    impl ToolProvider for TestProv {
        fn id(&self) -> &ToolId { &self.0.id }
        fn spec(&self) -> &ToolSpec { &self.0 }
        fn validate_install_dir(&self, dir: &Path) -> Result<(), String> { validate_jdtls_home(dir).map(|_| ()) }
    }

    fn temp_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::current_dir().unwrap().join("target/app-tests/lsp-bridge").join(format!("{label}-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn make_jdk(root: &Path) -> JdkInfo {
        let home = root.join("jdk21");
        fs::create_dir_all(home.join("bin")).unwrap();
        let (java, javac) = (home.join("bin/java.exe"), home.join("bin/javac.exe"));
        fs::write(&java, b"fake").unwrap();
        fs::write(&javac, b"fake").unwrap();
        JdkInfo { home, version: "21.0.2".into(), major_version: 21, vendor: None, java_bin: java, javac_bin: javac }
    }
    fn setup_harness(label: &str, dl: Arc<TestDl>, sha: &str, jdk_sel: JdtlsJdkSelection, spawner: Option<Arc<dyn LspSpawner>>) -> (PathBuf, LspBridge, WorkspaceProjectRef) {
        let dir = temp_dir(label);
        let proj_dir = dir.join("demo-java");
        fs::create_dir_all(proj_dir.join("src")).unwrap();
        let proj = WorkspaceProjectRef { id: "demo".into(), path: proj_dir, label: Some("demo".into()), jdk_home: None };
        let mut reg = ToolRegistry::new();
        reg.register(Arc::new(TestProv(ToolSpec {
            id: ToolId::JDTLS, display_name: "Eclipse JDT LS".into(), version: JDTLS_PINNED_VERSION.into(),
            download_url: "https://example.invalid/jdtls.tar.gz".into(), sha256: sha.into(),
            archive_format: ToolArchiveFormat::TarGz, relative_install_dir: "jdtls".into(),
        })));
        let mut bridge = LspBridge::new(Arc::new(|| {}), false);
        bridge.install_test_tool_harness(
            spawner,
            ToolManager::with_backends(dir.join("tools"), reg, dl, Arc::new(TestExt), None),
            JdtlsSearchConfig { manual_home: None, managed_tools_root: dir.join("tools"), portable_dir: None, jdtls_home_env: None, path_dirs: Vec::new(), standalone_dirs: Vec::new() },
            jdk_sel,
            Some(dir.join("data")),
        );
        (dir, bridge, proj)
    }
    fn wait_until(b: &mut LspBridge, a: &mut CodeAssistState, d: &mut DiagnosticsStore, mut pred: impl FnMut(&LspBridge, &DiagnosticsStore) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            b.poll(a, d);
            if pred(b, d) { return true; }
            thread::sleep(Duration::from_millis(15));
        }
        b.poll(a, d);
        pred(b, d)
    }

    #[test]
    fn auto_install_on_missing_completes_and_starts_workspace() {
        let payload = b"jdtls-archive".to_vec();
        let dl = Arc::new(TestDl(Mutex::new(Ok((payload.clone(), Duration::ZERO)))));
        let spawns = Arc::new(AtomicU64::new(0));
        let spawner = Arc::new(MockSpawner { spawns: Arc::clone(&spawns), diags: None });
        let jdk = make_jdk(&temp_dir("auto-jdk"));
        let (_r, mut b, proj) = setup_harness("auto", dl, &sha256_hex(&payload), JdtlsJdkSelection::Selected { jdk, is_manual: false }, Some(spawner));
        b.configure_workspace("ws-1".into(), &[proj], None, Vec::new());
        let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
        assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(b.tool_install_feedback(), ToolInstallFeedback::Installed) && matches!(b.status(), LspServerStatus::Ready)));
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
        b.shutdown();
    }

    #[test]
    fn cancel_and_retry_tool_install_flow() {
        let payload = b"jdtls-slow-payload".to_vec();
        let dl = Arc::new(TestDl(Mutex::new(Ok((payload.clone(), Duration::from_millis(80))))));
        let jdk = make_jdk(&temp_dir("cancel-jdk"));
        let spawner = Arc::new(MockSpawner { spawns: Arc::new(AtomicU64::new(0)), diags: None });
        let (_r, mut b, proj) = setup_harness("cancel", dl.clone(), &sha256_hex(&payload), JdtlsJdkSelection::Selected { jdk, is_manual: false }, Some(spawner));
        b.configure_workspace("ws-c".into(), &[proj], None, Vec::new());
        let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
        assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(b.status(), LspServerStatus::Installing { .. })));
        b.cancel_tool_install();
        assert!(matches!(b.tool_install_feedback(), ToolInstallFeedback::Cancelled));
        assert!(matches!(b.status(), LspServerStatus::Unavailable { .. }));
        *dl.0.lock().unwrap() = Ok((payload, Duration::ZERO));
        b.retry_tool_install();
        assert!(matches!(b.tool_install_feedback(), ToolInstallFeedback::InProgress { .. }));
        assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(b.tool_install_feedback(), ToolInstallFeedback::Installed) && matches!(b.status(), LspServerStatus::Ready)));
        b.shutdown();
    }

    #[test]
    fn tool_install_failure_updates_feedback_without_blocking() {
        let dl = Arc::new(TestDl(Mutex::new(Err("rede indisponível".into()))));
        let jdk = make_jdk(&temp_dir("fail-jdk"));
        let (_r, mut b, proj) = setup_harness("fail", dl, &sha256_hex(b"unused"), JdtlsJdkSelection::Selected { jdk, is_manual: false }, None);
        b.configure_workspace("ws-f".into(), &[proj], None, Vec::new());
        let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
        assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(b.tool_install_feedback(), ToolInstallFeedback::Failed { .. })));
        assert!(matches!(b.status(), LspServerStatus::Unavailable { .. }));
        b.shutdown();
    }

    #[test]
    fn missing_jdk21_sets_hud_message_and_clears_when_jdk_selected() {
        let payload = b"jdtls-ok".to_vec();
        let dl = Arc::new(TestDl(Mutex::new(Ok((payload.clone(), Duration::ZERO)))));
        let spawner = Arc::new(MockSpawner { spawns: Arc::new(AtomicU64::new(0)), diags: None });
        let (root, mut b, proj) = setup_harness("no-jdk", dl, &sha256_hex(&payload), JdtlsJdkSelection::MissingJdk21 { detected_jdks: Vec::new(), reason: "JDK 21+ ausente.".into() }, Some(spawner));
        b.configure_workspace("ws-j".into(), &[proj], None, Vec::new());
        let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
        assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(b.tool_install_feedback(), ToolInstallFeedback::Installed) && matches!(b.status(), LspServerStatus::Unavailable { .. })));
        assert_eq!(b.missing_jdk21_message(), Some("JDK 21+ ausente."));
        b.set_test_jdk_selection(JdtlsJdkSelection::Selected { jdk: make_jdk(&root), is_manual: false });
        b.restart_server();
        assert!(wait_until(&mut b, &mut a, &mut d, |b, _| matches!(b.status(), LspServerStatus::Ready)));
        assert_eq!(b.missing_jdk21_message(), None);
        b.shutdown();
    }

    #[test]
    fn diagnostics_forwarded_to_store_and_restart_server_clears_and_respawns() {
        let dir = temp_dir("diag-restart");
        let proj_dir = dir.join("demo-java");
        fs::create_dir_all(proj_dir.join("src")).unwrap();
        let java_file = proj_dir.join("src/Main.java");
        fs::write(&java_file, "class Main {}").unwrap();
        let proj = WorkspaceProjectRef { id: "demo".into(), path: proj_dir, label: Some("demo".into()), jdk_home: None };
        let cfg_dir = if cfg!(target_os = "windows") { "config_win" } else { "config_linux" };
        let jdtls_dir = dir.join("jdtls");
        fs::create_dir_all(jdtls_dir.join("plugins")).unwrap();
        fs::create_dir_all(jdtls_dir.join(cfg_dir)).unwrap();
        let (launcher, cfg_ini) = (jdtls_dir.join("plugins/org.eclipse.equinox.launcher_1.0.0.jar"), jdtls_dir.join(cfg_dir).join("config.ini"));
        fs::write(&launcher, b"jar").unwrap();
        fs::write(&cfg_ini, b"ok=1\n").unwrap();
        let jdtls = JdtlsInstallation { home: jdtls_dir.clone(), launcher_jar: launcher, config_dir: jdtls_dir.join(cfg_dir), config_ini: cfg_ini, source: JdtlsInstallSource::Managed, manifest: None, update_available: false };
        let jdk = make_jdk(&dir);
        let spawns = Arc::new(AtomicU64::new(0));
        let diag = Diagnostic { range: LspRange { start: LspPosition { line: 0, character: 6 }, end: LspPosition { line: 0, character: 10 } }, severity: Some(1), code: None, code_description: None, source: Some("Java".into()), message: "erro de teste".into(), tags: None, related_information: None, data: None };
        let spawner = Arc::new(MockSpawner { spawns: Arc::clone(&spawns), diags: Some((path_to_file_uri(&java_file).unwrap(), vec![diag])) });
        let mut b = LspBridge::new(Arc::new(|| {}), false);
        b.install_test_spawner(spawner, jdtls, jdk.clone(), vec![jdk], Some(dir.join("data")));
        b.configure_workspace("ws-d".into(), &[proj], None, Vec::new());
        let (mut a, mut d) = (CodeAssistState::default(), DiagnosticsStore::new());
        assert!(wait_until(&mut b, &mut a, &mut d, |b, d| matches!(b.status(), LspServerStatus::Ready) && d.counts() == (1, 0, 0)));
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
        b.restart_server();
        b.poll(&mut a, &mut d);
        assert!(d.is_empty());
        assert!(wait_until(&mut b, &mut a, &mut d, |b, d| spawns.load(Ordering::SeqCst) == 2 && matches!(b.status(), LspServerStatus::Ready) && d.counts() == (1, 0, 0)));
        b.configure_workspace("ws-empty".into(), &[], None, Vec::new());
        b.poll(&mut a, &mut d);
        assert!(d.is_empty());
        b.shutdown();
    }
}

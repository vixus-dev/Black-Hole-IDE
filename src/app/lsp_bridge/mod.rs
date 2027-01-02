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
    JdtlsDetectionHandle, JdtlsInstallation, JdtlsJdkSelectionHandle, ToolInstallHandle,
    ToolInstallStage, ToolManager,
};
#[cfg(test)]
use crate::tools::{JdtlsJdkSelection, JdtlsSearchConfig};
use crate::workspace::WorkspaceProjectRef;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(test)]
mod tests;
mod tooling;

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
    InProgress {
        stage: ToolInstallStage,
        progress: Option<f32>,
        message: String,
    },
    Cancelled,
    Failed {
        reason: String,
    },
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
    install_if_missing: bool,
    manual_jdtls_path: Option<PathBuf>,
    manual_jdk_home: Option<PathBuf>,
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
            coordinator,
            notify,
            status,
            doc_versions: HashMap::new(),
            auto_probe_enabled,
            probe_started: false,
            install_if_missing: false,
            manual_jdtls_path: None,
            manual_jdk_home: None,
            jdtls_probe: None,
            jdk_probe: None,
            jdtls_install: None,
            server_jdk: None,
            available_jdks: Vec::new(),
            pending_workspace: None,
            last_started_target: None,
            data_root_override: None,
            tool_manager: None,
            active_tool_install: None,
            tool_install_feedback: ToolInstallFeedback::Idle,
            missing_jdk21: None,
            clear_diagnostics_pending: false,
            #[cfg(test)]
            search_config_override: None,
            #[cfg(test)]
            test_jdk_selection_override: None,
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
        &mut self,
        spawner: Arc<dyn LspSpawner>,
        jdtls: JdtlsInstallation,
        server_jdk: JdkInfo,
        available_jdks: Vec<JdkInfo>,
        data_root: Option<PathBuf>,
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
        &mut self,
        spawner: Option<Arc<dyn LspSpawner>>,
        tool_manager: ToolManager,
        search_config: JdtlsSearchConfig,
        jdk_selection: JdtlsJdkSelection,
        data_root: Option<PathBuf>,
    ) {
        if let Some(s) = spawner {
            self.replace_test_spawner(s);
        }
        self.tool_manager = Some(tool_manager);
        self.manual_jdtls_path = search_config.manual_home.clone();
        self.search_config_override = Some(search_config);
        self.test_jdk_selection_override = Some(jdk_selection);
        self.data_root_override = data_root;
        (self.auto_probe_enabled, self.probe_started) = (true, false);
        self.install_if_missing = false;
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
        if let Some(s) = status {
            self.status = s;
        }
        if let Some(f) = feedback {
            self.tool_install_feedback = f;
        }
        if let Some(m) = missing_jdk21 {
            self.missing_jdk21 = m;
        }
    }

    #[allow(dead_code)]
    pub(in crate::app) fn status(&self) -> &LspServerStatus {
        &self.status
    }

    #[allow(dead_code)]
    pub(in crate::app) fn tool_install_feedback(&self) -> &ToolInstallFeedback {
        &self.tool_install_feedback
    }

    #[allow(dead_code)]
    pub(in crate::app) fn missing_jdk21_message(&self) -> Option<&str> {
        self.missing_jdk21.as_deref()
    }

    #[allow(dead_code)]
    pub(in crate::app) fn jdtls_install(&self) -> Option<&JdtlsInstallation> {
        self.jdtls_install.as_ref()
    }

    #[allow(dead_code)]
    pub(in crate::app) fn server_jdk(&self) -> Option<&JdkInfo> {
        self.server_jdk.as_ref()
    }

    #[allow(dead_code)]
    pub(in crate::app) fn available_jdks(&self) -> &[JdkInfo] {
        &self.available_jdks
    }

    #[allow(dead_code)]
    pub(in crate::app) fn manual_jdtls_path(&self) -> Option<&Path> {
        self.manual_jdtls_path.as_deref()
    }

    #[allow(dead_code)]
    pub(in crate::app) fn manual_jdk_home(&self) -> Option<&Path> {
        self.manual_jdk_home.as_deref()
    }

    pub(in crate::app) fn is_completion_available(&self) -> bool {
        !matches!(
            self.status,
            LspServerStatus::Unavailable { .. } | LspServerStatus::Installing { .. }
        )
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
            .map(|r| ProjectLspInput {
                name: r.display_name(),
                root: r.path.clone(),
                jdk_home: r.jdk_home.clone(),
            })
            .collect();
        let target = PendingWorkspaceTarget {
            workspace_id,
            projects,
            workspace_jdk_home,
            workspace_libs,
        };
        if target.projects.is_empty() {
            self.pending_workspace = None;
            self.last_started_target = None;
            self.clear_diagnostics_pending = true;
            let reason = "Nenhum projeto Java/Maven em disco no workspace ativo.";
            self.cancel_tool_install_with_reason(reason);
            self.coordinator.stop_async();
            self.status = LspServerStatus::Unavailable {
                reason: reason.to_owned(),
            };
            return;
        }
        if self
            .pending_workspace
            .as_ref()
            .is_some_and(|p| p.workspace_id != target.workspace_id)
        {
            self.clear_diagnostics_pending = true;
        }
        self.pending_workspace = Some(target);
        if self.auto_probe_enabled && !self.probe_started {
            self.probe_started = true;
            self.start_missing_probes();
        }
        self.try_start_workspace_if_ready();
    }

    pub(in crate::app) fn poll(
        &mut self,
        code_assist: &mut CodeAssistState,
        diagnostics: &mut DiagnosticsStore,
    ) {
        if self.clear_diagnostics_pending {
            self.clear_diagnostics_pending = false;
            diagnostics.clear_all();
        }
        self.poll_probes();
        for event in self.coordinator.poll_events() {
            match event {
                LspEvent::StatusChanged { status, .. } => {
                    if self.active_tool_install.is_none()
                        || matches!(status, LspServerStatus::Installing { .. })
                    {
                        self.status = status;
                    }
                }
                LspEvent::CompletionResult {
                    request_id,
                    uri,
                    result,
                } => {
                    code_assist.on_lsp_completion_result(request_id, uri, result);
                }
                LspEvent::CompletionItemResolved { request_id, result } => {
                    code_assist.on_lsp_item_resolved(request_id, result);
                }
                LspEvent::DiagnosticsPublished {
                    uri,
                    path,
                    version,
                    diagnostics: items,
                } => {
                    diagnostics.apply_published(uri, path, version, items);
                }
                LspEvent::ServerLog { .. } => {}
            }
        }
        self.poll_tool_manager_events();
    }

    pub(super) fn try_start_workspace_if_ready(&mut self) {
        let Some(target) = self.pending_workspace.clone() else {
            return;
        };
        if self.last_started_target.as_ref() == Some(&target) {
            return;
        }
        let (Some(jdtls), Some(server_jdk)) = (self.jdtls_install.clone(), self.server_jdk.clone())
        else {
            return;
        };
        let available_jdks = if self.available_jdks.is_empty() {
            vec![server_jdk.clone()]
        } else {
            self.available_jdks.clone()
        };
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
            if !doc.is_text() || doc.language() != "java" {
                continue;
            }
            let Some(path) = doc.path.as_deref() else {
                continue;
            };
            let Ok(uri) = path_to_file_uri(path) else {
                continue;
            };
            active_java_ids.insert(doc.id);
            match self.doc_versions.get_mut(&doc.id) {
                None => {
                    self.doc_versions
                        .insert(doc.id, (uri.clone(), 1, doc.revision));
                    let _ = self.coordinator.did_open(LspOpenDocument {
                        uri,
                        language_id: "java".to_owned(),
                        version: 1,
                        text: doc.text.clone(),
                    });
                }
                Some((tracked, ver, rev)) if *tracked != uri => {
                    let old = std::mem::replace(tracked, uri.clone());
                    let _ = self.coordinator.did_close(&old);
                    (*ver, *rev) = (1, doc.revision);
                    let _ = self.coordinator.did_open(LspOpenDocument {
                        uri,
                        language_id: "java".to_owned(),
                        version: 1,
                        text: doc.text.clone(),
                    });
                }
                Some((tracked, ver, rev)) if *rev != doc.revision => {
                    *ver += 1;
                    *rev = doc.revision;
                    let change = TextDocumentContentChangeEvent {
                        range: None,
                        text: doc.text.clone(),
                    };
                    let _ =
                        self.coordinator
                            .did_change(tracked, *ver, doc.text.clone(), vec![change]);
                }
                Some(_) => {}
            }
        }
        let stale: Vec<u64> = self
            .doc_versions
            .keys()
            .copied()
            .filter(|id| !active_java_ids.contains(id))
            .collect();
        for id in stale {
            if let Some((uri, _, _)) = self.doc_versions.remove(&id) {
                let _ = self.coordinator.did_close(&uri);
            }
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
        let context = Some(CompletionContext::from_kind(
            trigger_kind,
            trigger_character,
        ));
        let req_id = self
            .coordinator
            .request_completion(uri.clone(), position, context)?;
        Ok((req_id, uri))
    }

    pub(in crate::app) fn resolve_completion_item(
        &self,
        item: CompletionItem,
    ) -> Result<u64, String> {
        self.coordinator.resolve_completion_item(item)
    }

    pub(in crate::app) fn cancel_request(&self, request_id: u64) {
        let _ = self.coordinator.cancel_request(request_id);
    }

    pub(in crate::app) fn shutdown(&mut self) {
        self.install_if_missing = false;
        self.cancel_tool_install_with_reason("Servidor Eclipse JDT LS encerrado.");
        self.pending_workspace = None;
        self.last_started_target = None;
        self.clear_diagnostics_pending = true;
        self.coordinator.stop();
        self.tool_manager.take();
    }

    fn resolve_doc_uri(&self, doc: &Document) -> Result<String, String> {
        if let Some((uri, _, _)) = self.doc_versions.get(&doc.id) {
            return Ok(uri.clone());
        }
        let path: &Path = doc
            .path
            .as_deref()
            .ok_or_else(|| "Documento em memória sem URI em disco.".to_owned())?;
        path_to_file_uri(path)
    }
}

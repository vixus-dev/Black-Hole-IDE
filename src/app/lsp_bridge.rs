//! Ponte não bloqueante entre `BlackHoleApp` e `LspCoordinator` (`src/lsp/`).

use super::code_assist::CodeAssistState;
use crate::documents::Document;
#[cfg(test)]
use crate::lsp::LspSpawner;
use crate::lsp::{
    CompletionContext, CompletionItem, CompletionTriggerKind, LspCoordinator, LspEvent,
    LspOpenDocument, LspServerStatus, ProjectLspInput, TextDocumentContentChangeEvent,
    path_to_file_uri, utf8_byte_to_lsp_position,
};
use crate::runtime::{JdkInfo, WakeCallback};
use crate::tools::{
    JdtlsDetectionHandle, JdtlsDetectionOutcome, JdtlsInstallation, JdtlsJdkSelection,
    JdtlsJdkSelectionHandle, JdtlsSearchConfig, detect_jdtls_async, select_jdtls_jdk_async,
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

/// Coordena ciclo de vida de documentos abertos e requisições LSP de autocompletar.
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
            jdtls_probe: None,
            jdk_probe: None,
            jdtls_install: None,
            server_jdk: None,
            available_jdks: Vec::new(),
            pending_workspace: None,
            last_started_target: None,
            data_root_override: None,
        }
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
        self.coordinator.stop();
        self.coordinator = LspCoordinator::with_spawner(spawner, Some(Arc::clone(&self.notify)));
        self.status = self.coordinator.status();
        self.doc_versions.clear();
        self.jdtls_install = Some(jdtls);
        self.server_jdk = Some(server_jdk);
        self.available_jdks = available_jdks;
        self.data_root_override = data_root;
        self.last_started_target = None;
        self.try_start_workspace_if_ready();
    }

    #[allow(dead_code)]
    pub(in crate::app) fn status(&self) -> &LspServerStatus {
        &self.status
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
            self.coordinator.stop_async();
            return;
        }
        self.pending_workspace = Some(target);
        if self.auto_probe_enabled && !self.probe_started {
            self.probe_started = true;
            self.jdtls_probe = Some(detect_jdtls_async(
                JdtlsSearchConfig::from_env(None),
                Some(Arc::clone(&self.notify)),
            ));
            self.jdk_probe = Some(select_jdtls_jdk_async(None, Some(Arc::clone(&self.notify))));
        }
        self.try_start_workspace_if_ready();
    }

    pub(in crate::app) fn poll(&mut self, code_assist: &mut CodeAssistState) {
        if let Some(handle) = self.jdtls_probe.as_mut()
            && let Some(outcome) = handle.try_take()
        {
            self.jdtls_probe = None;
            if let JdtlsDetectionOutcome::Found(install) = outcome {
                self.jdtls_install = Some(install);
                self.try_start_workspace_if_ready();
            }
        }
        if let Some(handle) = self.jdk_probe.as_mut()
            && let Some(selection) = handle.try_take()
        {
            self.jdk_probe = None;
            match selection {
                JdtlsJdkSelection::Selected { jdk, .. } => {
                    if !self
                        .available_jdks
                        .iter()
                        .any(|existing| existing.home == jdk.home)
                    {
                        self.available_jdks.push(jdk.clone());
                    }
                    self.server_jdk = Some(jdk);
                    self.try_start_workspace_if_ready();
                }
                JdtlsJdkSelection::MissingJdk21 { detected_jdks, .. } => {
                    self.available_jdks = detected_jdks;
                }
                JdtlsJdkSelection::InvalidManual { .. } => {}
            }
        }

        for event in self.coordinator.poll_events() {
            match event {
                LspEvent::StatusChanged { status, .. } => {
                    self.status = status;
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
                LspEvent::DiagnosticsPublished { .. } | LspEvent::ServerLog { .. } => {}
            }
        }
    }

    fn try_start_workspace_if_ready(&mut self) {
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
        let config = crate::lsp::LspWorkspaceConfig {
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
                Some((tracked_uri, version, last_rev)) => {
                    if *tracked_uri != uri {
                        let old_uri = std::mem::replace(tracked_uri, uri.clone());
                        let _ = self.coordinator.did_close(&old_uri);
                        *version = 1;
                        *last_rev = doc.revision;
                        let _ = self.coordinator.did_open(LspOpenDocument {
                            uri,
                            language_id: "java".to_owned(),
                            version: 1,
                            text: doc.text.clone(),
                        });
                    } else if *last_rev != doc.revision {
                        *version += 1;
                        *last_rev = doc.revision;
                        let _ = self.coordinator.did_change(
                            tracked_uri,
                            *version,
                            doc.text.clone(),
                            vec![TextDocumentContentChangeEvent {
                                range: None,
                                text: doc.text.clone(),
                            }],
                        );
                    }
                }
            }
        }

        let stale_ids: Vec<u64> = self
            .doc_versions
            .keys()
            .copied()
            .filter(|id| !active_java_ids.contains(id))
            .collect();
        for id in stale_ids {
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

    pub(in crate::app) fn shutdown(&self) {
        self.coordinator.stop();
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

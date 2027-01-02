use super::{LspBridge, ToolInstallFeedback, ToolInstallStage};
use crate::lsp::LspServerStatus;
use crate::tools::{
    JdtlsDetectionOutcome, JdtlsInstallSource, JdtlsJdkSelection, JdtlsSearchConfig, ToolId,
    ToolInstallEvent, ToolManager, default_tools_root, detect_jdtls_async, select_jdtls_jdk_async,
    validate_jdtls_home,
};
use std::path::PathBuf;
use std::sync::Arc;

impl LspBridge {
    /// Atualiza caminhos manuais do Eclipse JDT LS e do JDK 21+, limpando caches afetados
    /// e re-executando probes/restart quando aplicável.
    pub(in crate::app) fn apply_tool_preferences(
        &mut self,
        manual_jdtls: Option<PathBuf>,
        manual_jdk21: Option<PathBuf>,
    ) {
        let next_jdtls = normalize_optional_path(manual_jdtls);
        let next_jdk = normalize_optional_path(manual_jdk21);
        let jdtls_changed = self.manual_jdtls_path != next_jdtls;
        let jdk_changed = self.manual_jdk_home != next_jdk;
        if !jdtls_changed && !jdk_changed {
            return;
        }

        if jdtls_changed {
            self.manual_jdtls_path = next_jdtls;
            if let Some(handle) = self.active_tool_install.take() {
                handle.cancel();
                if let Some(mgr) = &self.tool_manager {
                    mgr.cancel_tool(&ToolId::JDTLS);
                }
                self.tool_install_feedback = ToolInstallFeedback::Idle;
            }
            self.jdtls_probe = None;
            self.jdtls_install = None;
            self.install_if_missing = false;
        }

        if jdk_changed {
            self.manual_jdk_home = next_jdk;
            self.jdk_probe = None;
            self.server_jdk = None;
            self.missing_jdk21 = None;
        }

        self.last_started_target = None;
        self.clear_diagnostics_pending = true;

        let should_reprobe =
            self.probe_started || (self.pending_workspace.is_some() && self.auto_probe_enabled);
        if should_reprobe {
            self.probe_started = true;
            if self.active_tool_install.is_none() {
                self.status = LspServerStatus::Initializing;
            }
            self.start_missing_probes();
        }
    }

    #[allow(dead_code)]
    pub(in crate::app) fn install_or_verify_jdtls(&mut self) {
        if self.active_tool_install.is_some() {
            return;
        }
        self.probe_started = true;
        self.jdtls_install = None;
        self.jdtls_probe = None;
        self.last_started_target = None;
        self.clear_diagnostics_pending = true;
        self.install_if_missing = self.manual_jdtls_path.is_none();
        self.status = LspServerStatus::Initializing;
        if self.server_jdk.is_none() && self.jdk_probe.is_none() {
            self.start_jdk_probe();
        }
        self.jdtls_probe = Some(detect_jdtls_async(
            self.effective_search_config(),
            Some(Arc::clone(&self.notify)),
        ));
    }

    #[allow(dead_code)]
    pub(in crate::app) fn cancel_tool_install(&mut self) {
        self.install_if_missing = false;
        self.cancel_tool_install_with_reason(
            "Instalação do Eclipse JDT LS cancelada pelo usuário.",
        );
    }

    #[allow(dead_code)]
    pub(in crate::app) fn retry_tool_install(&mut self) {
        if self.active_tool_install.is_some() {
            return;
        }
        self.jdtls_probe = None;
        self.install_if_missing = false;
        if self.server_jdk.is_none() && self.jdk_probe.is_none() && self.auto_probe_enabled {
            self.start_jdk_probe();
        }
        self.start_jdtls_install();
    }

    #[allow(dead_code)]
    pub(in crate::app) fn restart_server(&mut self) {
        if self.active_tool_install.is_some() {
            return;
        }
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

    pub(super) fn start_missing_probes(&mut self) {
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

    pub(super) fn poll_probes(&mut self) {
        if let Some(handle) = self.jdtls_probe.as_mut()
            && let Some(outcome) = handle.try_take()
        {
            self.jdtls_probe = None;
            match outcome {
                JdtlsDetectionOutcome::Found(install) => {
                    self.install_if_missing = false;
                    self.jdtls_install = Some(install);
                    self.try_start_workspace_if_ready();
                    if self.pending_workspace.is_none() {
                        if let Some(reason) = self.missing_jdk21.clone() {
                            self.set_unavailable(reason);
                        } else {
                            self.set_unavailable(
                                "Nenhum projeto Java/Maven em disco no workspace ativo.",
                            );
                        }
                    }
                }
                JdtlsDetectionOutcome::Missing { .. } => {
                    let should_install = self.install_if_missing
                        || (self.auto_probe_enabled && self.pending_workspace.is_some());
                    self.install_if_missing = false;
                    if should_install {
                        self.start_jdtls_install();
                    } else {
                        self.set_unavailable("Eclipse JDT LS não encontrado na máquina.");
                    }
                }
                JdtlsDetectionOutcome::InvalidManualPath { path, reason } => {
                    self.install_if_missing = false;
                    self.set_unavailable(format!(
                        "Caminho manual do JDT LS inválido ({}): {reason}",
                        path.display()
                    ));
                }
            }
        }
        if let Some(handle) = self.jdk_probe.as_mut()
            && let Some(selection) = handle.try_take()
        {
            self.jdk_probe = None;
            self.apply_jdk_selection(selection);
        }
    }

    fn effective_search_config(&self) -> JdtlsSearchConfig {
        #[cfg(test)]
        if let Some(cfg) = &self.search_config_override {
            let mut cfg = cfg.clone();
            cfg.manual_home = self.manual_jdtls_path.clone();
            return cfg;
        }
        JdtlsSearchConfig::from_env(self.manual_jdtls_path.clone())
    }

    fn start_jdk_probe(&mut self) {
        #[cfg(test)]
        if let Some(selection) = self.test_jdk_selection_override.take() {
            self.apply_jdk_selection(selection);
            return;
        }
        self.jdk_probe = Some(select_jdtls_jdk_async(
            self.manual_jdk_home.clone(),
            Some(Arc::clone(&self.notify)),
        ));
    }

    fn set_unavailable(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.status = LspServerStatus::Unavailable {
            reason: reason.clone(),
        };
        self.coordinator.set_unavailable(reason);
    }

    fn set_installing(&mut self, stage: ToolInstallStage, progress: Option<f32>, message: String) {
        self.tool_install_feedback = ToolInstallFeedback::InProgress {
            stage,
            progress,
            message: message.clone(),
        };
        self.status = LspServerStatus::Installing {
            message: Some(message.clone()),
            fraction: progress,
        };
        self.coordinator
            .set_installing_status(Some(message), progress);
    }

    fn fail_install(&mut self, reason: String) {
        self.tool_install_feedback = ToolInstallFeedback::Failed {
            reason: reason.clone(),
        };
        self.set_unavailable(reason);
    }

    fn set_missing_jdk21(&mut self, reason: String) {
        self.server_jdk = None;
        self.missing_jdk21 = Some(reason.clone());
        if self.active_tool_install.is_none() {
            self.set_unavailable(reason);
        }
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
            JdtlsJdkSelection::MissingJdk21 {
                detected_jdks,
                reason,
            } => {
                self.available_jdks = detected_jdks;
                self.set_missing_jdk21(reason);
            }
            JdtlsJdkSelection::InvalidManual { reason, .. } => self.set_missing_jdk21(reason),
        }
    }

    fn start_jdtls_install(&mut self) {
        if self.active_tool_install.is_some() {
            return;
        }
        let mgr = self.tool_manager.get_or_insert_with(|| {
            ToolManager::new(default_tools_root(), Some(Arc::clone(&self.notify)))
        });
        match mgr.retry_install(&ToolId::JDTLS) {
            Ok(handle) => {
                self.active_tool_install = Some(handle);
                self.last_started_target = None;
                self.set_installing(
                    ToolInstallStage::Queued,
                    None,
                    "Instalando dependências: Eclipse JDT LS...".to_owned(),
                );
            }
            Err(reason) => self.fail_install(reason),
        }
    }

    pub(super) fn cancel_tool_install_with_reason(&mut self, reason: &str) {
        if let Some(handle) = self.active_tool_install.take() {
            handle.cancel();
            if let Some(mgr) = &self.tool_manager {
                mgr.cancel_tool(&ToolId::JDTLS);
            }
            self.tool_install_feedback = ToolInstallFeedback::Cancelled;
            self.set_unavailable(reason);
        } else if let Some(mgr) = &self.tool_manager {
            mgr.cancel_tool(&ToolId::JDTLS);
        }
    }

    pub(super) fn poll_tool_manager_events(&mut self) {
        let Some(events) = self.tool_manager.as_ref().map(ToolManager::poll_events) else {
            return;
        };
        for event in events {
            if self.active_tool_install.as_ref().map(|h| h.job_id) != Some(event.job_id()) {
                continue;
            }
            match event {
                ToolInstallEvent::Started {
                    display_name,
                    version,
                    ..
                } => {
                    self.set_installing(
                        ToolInstallStage::Queued,
                        None,
                        format!("Instalando {display_name} ({version})..."),
                    );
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
}

fn normalize_optional_path(path: Option<PathBuf>) -> Option<PathBuf> {
    path.and_then(|p| {
        let text = p.to_string_lossy();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else if trimmed.len() == text.len() {
            Some(p)
        } else {
            Some(PathBuf::from(trimmed))
        }
    })
}

fn format_tool_install_stage(stage: &ToolInstallStage) -> (Option<f32>, String) {
    match stage {
        ToolInstallStage::Queued => (None, "Na fila para instalar Eclipse JDT LS...".to_owned()),
        ToolInstallStage::Downloading {
            downloaded_bytes,
            total_bytes,
            fraction,
        } => {
            let progress = fraction.or_else(|| {
                total_bytes
                    .filter(|&t| t > 0)
                    .map(|t| (*downloaded_bytes as f64 / t as f64).clamp(0.0, 1.0) as f32)
            });
            let msg = match progress.map(|f| (f * 100.0).round() as u32) {
                Some(pct) => format!("Instalando dependências: Eclipse JDT LS ({pct}%)..."),
                None => format!(
                    "Instalando dependências: Eclipse JDT LS ({} KB)...",
                    downloaded_bytes / 1024
                ),
            };
            (progress, msg)
        }
        ToolInstallStage::VerifyingSha256 => (
            None,
            "Verificando integridade SHA-256 do Eclipse JDT LS...".to_owned(),
        ),
        ToolInstallStage::Extracting { total_entries } => (
            None,
            total_entries.map_or_else(
                || "Extraindo Eclipse JDT LS...".to_owned(),
                |n| format!("Extraindo Eclipse JDT LS ({n} arquivos)..."),
            ),
        ),
        ToolInstallStage::Promoting => (
            None,
            "Finalizando instalação do Eclipse JDT LS...".to_owned(),
        ),
    }
}

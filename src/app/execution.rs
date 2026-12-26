use super::BlackHoleApp;
use super::state::{ExecutionHistoryEntry, TerminalSession};
use crate::{
    documents::Document,
    runtime::{
        InstanceOutputBuffer, InstanceTimingSnapshot, RunInstanceId, RunPreflight, RunState,
        RuntimeEvent, SnapshotSummary,
    },
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl BlackHoleApp {
    pub(super) fn commit_dirty_documents_for_run(&mut self, ids: &[u64]) -> bool {
        for &id in ids {
            let is_in_memory = self
                .editor
                .documents
                .iter()
                .find(|d| d.id == id)
                .is_some_and(|d| d.path.is_none());
            if is_in_memory {
                if let Some(doc) = self.editor.documents.iter_mut().find(|d| d.id == id) {
                    *doc = Document::sample(doc.id, doc.name.clone(), doc.text.clone());
                }
            } else if !self.save_document(id, false) {
                return false;
            }
        }
        true
    }

    pub(super) fn register_instance_session(
        &mut self,
        id: RunInstanceId,
        project_name: String,
        main_class: String,
        build_number: Option<u64>,
    ) {
        if !self.exec.instances.iter().any(|s| s.id == id) {
            let tab_label = TerminalSession::format_tab_label(id, &main_class);
            let meta_left =
                TerminalSession::format_meta_left(&project_name, &main_class, build_number, None);
            self.exec.instances.push(TerminalSession {
                id,
                project_name: project_name.clone(),
                main_class: main_class.clone(),
                build_number,
                pid: None,
                state: RunState::Preparing,
                stdin_input: String::new(),
                focus_stdin: false,
                auto_stdin_sent: false,
                tab_label,
                meta_left,
                cached_output: Arc::new(InstanceOutputBuffer::default()),
                cached_output_rev: None,
                row_galleys: Default::default(),
            });
        }
        if !self.exec.history.iter().any(|h| h.instance_id == id) {
            self.exec.history.push(ExecutionHistoryEntry {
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
        self.exec.active_instance = Some(id);
        self.ui.console_open = true;
        self.ui.problems_open = false;
    }

    pub(super) fn begin_build_and_run(&mut self, preflight: RunPreflight) {
        let initial_main = preflight
            .main_source_hint
            .as_deref()
            .and_then(|s| Path::new(s).file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("Main")
            .to_owned();
        let display_name = preflight.display_name.clone();
        let instance_id = self.exec.runtime.start_background_build_and_run(preflight);
        self.register_instance_session(instance_id, display_name, initial_main, None);
    }

    pub(super) fn begin_snapshot_run(&mut self, snapshot: SnapshotSummary) {
        match self.exec.runtime.start_snapshot_run(snapshot.id) {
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

    pub(super) fn trigger_run(&mut self) {
        let Some(active_doc) = self.editor.target_document().cloned() else {
            self.failure("Abra ou selecione um arquivo Java antes de executar.".into());
            return;
        };
        if active_doc.path.is_none()
            && !self
                .exec
                .runtime
                .has_project_jdk_override(&active_doc, &self.explorer.projects)
            && let Some(Err(error)) = self.exec.runtime.cached_jdk_status()
        {
            self.failure(error);
            return;
        }
        if self.ui.auto_save_run {
            let dirty_ids = self.exec.runtime.dirty_project_doc_ids(
                &active_doc,
                &self.editor.documents,
                &self.explorer.projects,
            );
            if !dirty_ids.is_empty() && !self.commit_dirty_documents_for_run(&dirty_ids) {
                return;
            }
            let Some(refreshed_active) = self.editor.target_document().cloned() else {
                return;
            };
            let preflight = self.exec.runtime.prepare_run_preflight(
                &refreshed_active,
                &self.editor.documents,
                &self.explorer.projects,
            );
            self.begin_build_and_run(preflight);
            return;
        }

        let preflight = self.exec.runtime.prepare_run_preflight(
            &active_doc,
            &self.editor.documents,
            &self.explorer.projects,
        );
        if !preflight.dirty_doc_ids.is_empty() {
            if preflight.last_valid_snapshot.is_none() {
                self.exec.runtime.request_snapshot_discovery(&preflight);
            }
            self.exec.pre_run_modal = Some(preflight);
            return;
        }

        self.begin_build_and_run(preflight);
    }

    pub(super) fn prewarm_active_project_snapshot(&self) {
        if let Some(active_doc) = self.editor.target_document() {
            let preflight = self.exec.runtime.prepare_run_preflight(
                active_doc,
                &self.editor.documents,
                &self.explorer.projects,
            );
            self.exec.runtime.request_snapshot_discovery(&preflight);
        } else if let Some(first_project) = self.explorer.projects.first() {
            self.exec.runtime.prewarm_project_snapshot(
                first_project.path.clone(),
                None,
                None,
                Vec::new(),
            );
        }
    }

    pub(super) fn process_runtime_events(&mut self) {
        for event in self.exec.runtime.poll_events() {
            match event {
                RuntimeEvent::JdkStatusUpdated { status, is_custom } => {
                    if self.exec.pending_jdk_apply {
                        self.exec.pending_jdk_apply = false;
                        match status {
                            Ok(info) => {
                                self.persist_active_workspace();
                                self.ui.notification = Some((
                                    format!(
                                        "JDK {} ativo em {}",
                                        info.version,
                                        info.home.display()
                                    ),
                                    false,
                                ));
                            }
                            Err(error) => self.failure(error),
                        }
                    } else if is_custom && let Err(error) = status {
                        self.ui.notification = Some((
                            format!("JDK configurado no workspace indisponível: {error}"),
                            true,
                        ));
                    }
                }
                RuntimeEvent::SnapshotDiscovered {
                    project_key,
                    snapshot,
                } => {
                    if let Some(modal) = self.exec.pre_run_modal.as_mut()
                        && modal.project_key == project_key
                        && modal.last_valid_snapshot.is_none()
                    {
                        modal.last_valid_snapshot = Some(snapshot);
                    }
                }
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
                    if let Some(session) =
                        self.exec.instances.iter_mut().find(|s| s.id == instance_id)
                    {
                        session.project_name = fallback_name.clone();
                        session.refresh_labels();
                    }
                    if let Some(entry) = self
                        .exec
                        .history
                        .iter_mut()
                        .find(|h| h.instance_id == instance_id)
                    {
                        entry.project_name = fallback_name;
                    }
                    self.ui.console_open = true;
                }
                RuntimeEvent::BuildSucceeded {
                    instance_id,
                    snapshot,
                } => {
                    self.exec.diagnostics.clear();
                    self.exec.last_build_checked = Some(snapshot.build_number);
                    if let Some(session) =
                        self.exec.instances.iter_mut().find(|s| s.id == instance_id)
                    {
                        session.project_name = snapshot.project_name.clone();
                        session.main_class = snapshot.main_class.clone();
                        session.build_number = Some(snapshot.build_number);
                        session.refresh_labels();
                    }
                    if let Some(entry) = self
                        .exec
                        .history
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
                    self.exec.diagnostics = diagnostics.clone();
                    self.ui.console_open = true;
                    let fail_state = RunState::Failed {
                        reason: if raw_stderr.is_empty() {
                            "Erro de compilação".into()
                        } else {
                            "Erro de compilação (javac)".into()
                        },
                    };
                    let project_display = project_key.display_name();
                    if let Some(session) =
                        self.exec.instances.iter_mut().find(|s| s.id == instance_id)
                    {
                        session.project_name = project_display.clone();
                        if let Some(snap) = &preserved_snapshot {
                            session.build_number = Some(snap.build_number);
                        }
                        session.state = fail_state.clone();
                        session.refresh_labels();
                    }
                    if let Some(entry) = self
                        .exec
                        .history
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
                    self.ui.notification = Some(("Falha na compilação Java (javac)".into(), true));
                }
                RuntimeEvent::InstanceStarted {
                    instance_id,
                    snapshot,
                    pid,
                } => {
                    if let Some(session) =
                        self.exec.instances.iter_mut().find(|s| s.id == instance_id)
                    {
                        session.project_name = snapshot.project_name.clone();
                        session.main_class = snapshot.main_class.clone();
                        session.build_number = Some(snapshot.build_number);
                        session.pid = Some(pid);
                        session.state = RunState::Running { pid };
                        session.refresh_labels();
                    }
                    if let Some(entry) = self
                        .exec
                        .history
                        .iter_mut()
                        .find(|h| h.instance_id == instance_id)
                    {
                        entry.project_name = snapshot.project_name;
                        entry.main_class = snapshot.main_class;
                        entry.build_number = Some(snapshot.build_number);
                        entry.pid = Some(pid);
                        entry.state = RunState::Running { pid };
                    }
                    self.ui.notification = Some((
                        format!("Execução #{instance_id} iniciada (PID {pid})"),
                        false,
                    ));
                }
                RuntimeEvent::OutputUpdated { instance_id } => {
                    if let Some(auto_line) = self.exec.auto_stdin_line.clone()
                        && let Some(session) =
                            self.exec.instances.iter_mut().find(|s| s.id == instance_id)
                        && !session.auto_stdin_sent
                        && self.exec.runtime.instance_has_stdout(instance_id)
                        && self
                            .exec
                            .runtime
                            .send_stdin_line(instance_id, auto_line)
                            .is_ok()
                    {
                        session.auto_stdin_sent = true;
                    }
                }
                RuntimeEvent::InputWaitChanged {
                    instance_id,
                    waiting,
                } => {
                    if waiting
                        && let Some(session) =
                            self.exec.instances.iter_mut().find(|s| s.id == instance_id)
                    {
                        session.focus_stdin = true;
                    }
                }
                RuntimeEvent::StateChanged { instance_id, state } => {
                    if let Some(session) =
                        self.exec.instances.iter_mut().find(|s| s.id == instance_id)
                    {
                        if let RunState::Running { pid } = state {
                            session.pid = Some(pid);
                            session.refresh_labels();
                        }
                        session.state = state.clone();
                    }
                    if let Some(entry) = self
                        .exec
                        .history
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
        for session in &mut self.exec.instances {
            if let Some(latest) = self.exec.runtime.instance_state(session.id) {
                session.state = latest;
            }
        }
        for entry in &mut self.exec.history {
            if let Some(latest) = self.exec.runtime.instance_state(entry.instance_id) {
                entry.state = latest;
            }
            if let Some(timing) = self.exec.runtime.instance_timing(entry.instance_id) {
                entry.timing = timing;
            }
        }
    }

    pub(super) fn apply_jdk_path(&mut self, custom: Option<PathBuf>) {
        if self.exec.runtime.custom_jdk_home() == custom
            && let Some(cached) = self.exec.runtime.cached_jdk_status()
        {
            self.exec.pending_jdk_apply = false;
            match cached {
                Ok(info) => {
                    self.persist_active_workspace();
                    self.ui.notification = Some((
                        format!("JDK {} ativo em {}", info.version, info.home.display()),
                        false,
                    ));
                }
                Err(error) => self.failure(error),
            }
            return;
        }
        self.exec.pending_jdk_apply = true;
        self.exec.runtime.set_custom_jdk_home_async(custom);
    }
}

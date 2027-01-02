mod chrome_ui;
mod code_assist;
mod code_editor;
mod console;
mod diagnostics;
mod editor;
mod execution;
mod explorer;
mod hud_tools_ui;
mod java_project_widgets;
mod lsp_bridge;
mod markdown;
mod media;
mod overlays_ui;
mod palette;
mod project_props_ui;
mod project_wizard;
mod samples;
mod settings_ui;
mod split;
mod state;
mod workspace_ui;

#[cfg(test)]
mod tests;

use crate::{
    runtime::{ExecutionCoordinator, RunState, StreamKind},
    settings::ShortcutAction,
    theme::{self, CANVAS, EDITOR},
    workspace::WorkspaceStore,
};
use eframe::egui::{self, Key};
use split::SplitAxis;
use state::{
    CaptureState, EditorState, ExecutionState, ExplorerState, PendingClose, UiState, WorkspaceState,
};
use std::path::PathBuf;
use std::sync::Arc;

pub struct BlackHoleApp {
    editor: EditorState,
    explorer: ExplorerState,
    exec: ExecutionState,
    ui: UiState,
    workspace: WorkspaceState,
    capture: CaptureState,
    lsp: lsp_bridge::LspBridge,
    code_assist: code_assist::CodeAssistState,
    pub(super) diagnostics: diagnostics::DiagnosticsStore,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl BlackHoleApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::setup(&cc.egui_ctx);
        let repaint_ctx = cc.egui_ctx.clone();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            repaint_ctx.request_repaint();
        });
        let runtime = ExecutionCoordinator::new(Arc::clone(&notify));
        let mut app = Self::new_with_runtime_and_store_and_notify(
            runtime,
            WorkspaceStore::default_local(),
            notify,
        );
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--screenshot" => app.capture.screenshot = args.next().map(PathBuf::from),
                "--open" => {
                    if let Some(path) = args.next() {
                        app.open_cli_path(path.into());
                    }
                }
                "--run-on-start" => app.exec.run_on_start = true,
                "--stdin-line" => app.exec.auto_stdin_line = args.next(),
                _ => (),
            }
        }
        app
    }

    #[cfg(test)]
    pub(super) fn new_with_runtime_and_store(
        runtime: ExecutionCoordinator,
        store: WorkspaceStore,
    ) -> Self {
        Self::new_with_runtime_and_store_and_notify(runtime, store, Arc::new(|| {}))
    }

    pub(super) fn new_with_runtime_and_store_and_notify(
        runtime: ExecutionCoordinator,
        store: WorkspaceStore,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let lsp = lsp_bridge::LspBridge::new(Arc::clone(&notify), cfg!(not(test)));
        let mut app = Self {
            editor: EditorState::new_with_samples(Arc::clone(&notify)),
            explorer: ExplorerState::new(Arc::clone(&notify)),
            exec: ExecutionState::new(runtime),
            ui: UiState::default(),
            workspace: WorkspaceState::new(store, Arc::clone(&notify)),
            capture: CaptureState::default(),
            lsp,
            code_assist: code_assist::CodeAssistState::default(),
            diagnostics: diagnostics::DiagnosticsStore::new(),
            notify,
        };
        let catalog = app
            .template_store()
            .load_catalog()
            .unwrap_or_else(|_| crate::templates::TemplateCatalog::from_defaults());
        app.editor.code_editor.set_template_catalog(catalog);
        app.restore_last_workspace_on_startup();
        app
    }

    pub(super) fn template_store(&self) -> crate::templates::TemplateStore {
        #[cfg(not(test))]
        {
            crate::templates::TemplateStore::default_global()
        }
        #[cfg(test)]
        {
            crate::templates::TemplateStore::new(self.workspace.store.root())
        }
    }

    #[cfg(test)]
    pub(super) fn new_with_runtime(runtime: ExecutionCoordinator) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_ISOLATED_STORE: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_ISOLATED_STORE.fetch_add(1, Ordering::Relaxed);
        let store_dir = std::env::current_dir()
            .unwrap_or_else(|_| std::env::temp_dir())
            .join("target/app-tests/isolated-stores")
            .join(format!("store-{}-{id}", std::process::id()));
        Self::new_with_runtime_and_store(runtime, WorkspaceStore::new(store_dir))
    }

    pub(super) fn failure(&mut self, message: String) {
        let sanitized = crate::documents::sanitize_message_paths(&message, &self.explorer.projects);
        self.ui.notification = Some(("A operação não foi concluída".into(), true));
        self.ui.error = Some(sanitized);
    }

    pub(super) fn focused_editor_has_linked_edit(&self) -> bool {
        let pane_id = self.editor.layout.focused_editor;
        let Some(doc_id) = self.editor.layout.editor_pane(pane_id).map(|p| p.active) else {
            return false;
        };
        doc_id != 0
            && self
                .editor
                .code_editor
                .has_linked_edit(code_editor::cursor::EditorViewKey::new(pane_id, doc_id))
    }

    pub(super) fn focused_editor_has_code_assist(&self) -> bool {
        let pane_id = self.editor.layout.focused_editor;
        let Some(doc_id) = self.editor.layout.editor_pane(pane_id).map(|p| p.active) else {
            return false;
        };
        doc_id != 0
            && self
                .code_assist
                .has_open_popup(code_editor::cursor::EditorViewKey::new(pane_id, doc_id))
    }

    fn focused_java_doc_active(&self) -> bool {
        let pane_id = self.editor.layout.focused_editor;
        let Some(doc_id) = self.editor.layout.editor_pane(pane_id).map(|p| p.active) else {
            return false;
        };
        self.editor
            .documents
            .iter()
            .find(|d| d.id == doc_id)
            .is_some_and(|d| d.is_text() && d.language() == "java")
    }

    pub(super) fn trigger_code_assist_manual(&mut self) -> bool {
        let pane_id = self.editor.layout.focused_editor;
        let Some(doc_id) = self.editor.layout.editor_pane(pane_id).map(|p| p.active) else {
            return false;
        };
        let Some(doc) = self.editor.documents.iter().find(|d| d.id == doc_id) else {
            return false;
        };
        let key = code_editor::cursor::EditorViewKey::new(pane_id, doc_id);
        self.code_assist.open_manual(
            key,
            doc,
            &mut self.editor.code_editor,
            &self.lsp,
            &self.ui.preferences,
        )
    }

    pub(super) fn sync_lsp_and_code_assist(&mut self) {
        self.lsp.sync_open_documents(&self.editor.documents);
        self.lsp.poll(&mut self.code_assist, &mut self.diagnostics);
        self.code_assist
            .sync_popup_after_lsp_events(&self.lsp, &self.ui.preferences);
    }

    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        let shortcuts = self.ui.preferences.shortcuts.clone();
        if self.focused_java_doc_active()
            && !self.ui.palette_open
            && !self.ui.settings_open
            && shortcuts.get(ShortcutAction::CodeAssist).consume(ctx)
        {
            self.trigger_code_assist_manual();
        }
        if shortcuts.get(ShortcutAction::Run).consume(ctx) {
            self.trigger_run();
        }
        if shortcuts.get(ShortcutAction::OpenFile).consume(ctx) {
            self.open_dialog();
        }
        if shortcuts.get(ShortcutAction::SaveAs).consume(ctx) && self.editor.active != 0 {
            self.save_document(self.editor.active, true);
        } else if shortcuts.get(ShortcutAction::Save).consume(ctx) && self.editor.active != 0 {
            self.save_document(self.editor.active, false);
        }
        if shortcuts.get(ShortcutAction::OpenPalette).consume(ctx) {
            self.open_palette();
        }
        if shortcuts.get(ShortcutAction::ToggleExplorer).consume(ctx) {
            self.ui.explorer_open = !self.ui.explorer_open;
            self.persist_active_workspace();
        }
        if shortcuts.get(ShortcutAction::ToggleConsole).consume(ctx) {
            self.ui.console_open = !self.ui.console_open;
            self.editor.layout.ensure_console(self.ui.console_open);
            self.persist_active_workspace();
        }
        if shortcuts.get(ShortcutAction::SplitVertical).consume(ctx) {
            self.split_focused_pane(SplitAxis::Vertical);
        } else if shortcuts.get(ShortcutAction::SplitHorizontal).consume(ctx) {
            self.split_focused_pane(SplitAxis::Horizontal);
        }
        if shortcuts.get(ShortcutAction::OpenSettings).consume(ctx) {
            if self.ui.settings_open {
                self.close_settings();
            } else {
                self.open_settings();
            }
        }
        if shortcuts.get(ShortcutAction::CloseTab).consume(ctx) {
            self.request_focused_close();
        }
        if self.ui.explorer_open && self.explorer.focused && !ctx.egui_wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::C)) {
                self.copy_explorer_target(None);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::V)) {
                self.paste_into_explorer_target(None);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Delete)) {
                self.request_delete_from_disk(None);
            }
        }
        let linked_edit_owns_escape = (self.focused_editor_has_linked_edit()
            || self.focused_editor_has_code_assist())
            && !self.ui.palette_open
            && !self.ui.settings_open
            && self.explorer.context_menu.is_none()
            && self.explorer.pending_delete.is_none()
            && !self.workspace.dropdown_open
            && !self.workspace.manager_open;
        if !linked_edit_owns_escape
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.ui.palette_open = false;
            self.close_settings();
            self.editor.layout.clear_drag();
            self.close_workspace_dropdown();
            self.close_workspace_manager();
            self.explorer.context_menu = None;
            self.explorer.pending_delete = None;
        }
    }

    fn handle_screenshot_capture(&mut self, ctx: &egui::Context) {
        self.capture.frames += 1;
        let ready_for_screenshot = if self.exec.has_auto_run {
            let instance_ready = self.exec.active_instance.is_some_and(|id| {
                let has_out =
                    self.exec.runtime.instance_output(id).is_some_and(|o| {
                        o.entries().iter().any(|e| e.stream == StreamKind::Stdout)
                    });
                if self.exec.auto_stdin_line.is_some() {
                    matches!(
                        self.exec.runtime.instance_state(id),
                        Some(RunState::Exited { .. } | RunState::Failed { .. })
                    )
                } else {
                    has_out
                }
            });
            if instance_ready {
                self.capture.ready_frames += 1;
            }
            self.capture.ready_frames >= 4 || self.capture.frames >= 80
        } else {
            self.capture.frames >= 8
        };
        if ready_for_screenshot {
            if let Some(path) = self.capture.screenshot.take() {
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
        } else if self.capture.screenshot.is_some() {
            ctx.request_repaint();
        }
    }
}

impl eframe::App for BlackHoleApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_runtime_events();
        self.sync_lsp_and_code_assist();
        self.poll_background_workspace_tasks();
        self.poll_project_wizard_tasks();
        self.poll_project_props_tasks();
        self.editor
            .media
            .poll_and_sync(&ctx, &mut self.editor.documents);
        self.editor.highlight_cache.poll();
        if self.exec.run_on_start {
            self.exec.run_on_start = false;
            self.exec.has_auto_run = true;
            self.trigger_run();
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.ui.allow_close && self.editor.documents.iter().any(|d| d.is_dirty()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.ui.pending_close = Some(PendingClose::Window);
            } else {
                self.persist_active_workspace_and_flush();
                self.lsp.shutdown();
                self.diagnostics.clear_all();
                self.exec.runtime.shutdown_all();
            }
        }
        if self.ui.pending_close.is_none()
            && self.exec.pre_run_modal.is_none()
            && self.explorer.pending_delete.is_none()
            && self.ui.error.is_none()
        {
            if self.workspace.cluster_dialog.open {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    self.workspace.cluster_dialog.open = false;
                }
            } else if self.workspace.edit_modal.open {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    if self.workspace.edit_modal.cluster_draft_open {
                        self.workspace.edit_modal.cluster_draft_open = false;
                    } else {
                        self.workspace.edit_modal.open = false;
                    }
                }
            } else if self.ui.project_props.open {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    self.close_project_properties_dialog();
                }
            } else if self.ui.project_wizard.open {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    self.close_project_wizard();
                }
            } else if self.workspace.wizard.open {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    self.workspace.wizard.open = false;
                }
            } else if self.workspace.manager_open {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    self.close_workspace_manager();
                }
            } else if self.workspace.pending_switch.is_some() {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    self.workspace.pending_switch = None;
                }
            } else if self.workspace.dropdown_open {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                    self.close_workspace_dropdown();
                }
            } else if self.ui.changelog_open {
                // Esc do changelog é tratado dentro de changelog_modal_ui
            } else if self.ui.settings_open {
                if self.ui.recording_shortcut.is_none()
                    && !ctx.egui_wants_keyboard_input()
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
                {
                    self.close_settings();
                }
            } else {
                self.shortcuts(&ctx);
            }
        }
        egui::Panel::top("toolbar")
            .exact_size(56.)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status")
            .exact_size(28.)
            .frame(egui::Frame::new().fill(CANVAS))
            .show(ui, |ui| self.status_ui(ui));
        egui::Panel::left("rail")
            .exact_size(48.)
            .frame(egui::Frame::new().fill(CANVAS))
            .show(ui, |ui| self.rail(ui));
        if self.ui.explorer_open {
            egui::Panel::left("explorer")
                .default_size(255.)
                .min_size(190.)
                .max_size(400.)
                .resizable(true)
                .frame(theme::glass_frame())
                .show(ui, |ui| self.explorer_ui(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(EDITOR).inner_margin(0))
            .show(ui, |ui| self.workspace_area_ui(ui));
        self.explorer_context_menu_ui(&ctx);
        self.export_toast_ui(&ctx);
        self.palette_ui(&ctx);
        self.settings_ui(&ctx);
        self.changelog_modal_ui(&ctx);
        self.workspace_dropdown_ui(&ctx);
        self.workspace_manager_ui(&ctx);
        self.pending_workspace_switch_modal_ui(&ctx);
        self.new_workspace_wizard_ui(&ctx);
        self.project_wizard_ui(&ctx);
        self.project_props_ui(&ctx);
        self.edit_workspace_ui(&ctx);
        self.cluster_dialog_ui(&ctx);
        self.pre_run_modal_ui(&ctx);
        self.delete_confirm_modal_ui(&ctx);
        self.close_modal(&ctx);
        self.error_modal_ui(&ctx);
        self.handle_screenshot_capture(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.persist_active_workspace_and_flush();
        self.lsp.shutdown();
        self.diagnostics.clear_all();
        self.exec.runtime.shutdown_all();
    }
}

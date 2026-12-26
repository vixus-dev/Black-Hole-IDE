mod changelog;
mod chrome;
mod general_appearance;
mod modal;
mod shortcuts;

use super::BlackHoleApp;
use super::state::{SettingsDraft, ShortcutRecorder};
use crate::{changelog::APP_VERSION, documents::ProjectTreeFilter};
use std::path::PathBuf;
use std::time::Instant;

impl SettingsDraft {
    pub(super) fn from_app(app: &BlackHoleApp) -> Self {
        Self {
            font_size: app.ui.font_size,
            explorer_open: app.ui.explorer_open,
            console_open: app.ui.console_open,
            search_scope_mode: app.ui.search_scope_mode,
            auto_save_run: app.ui.auto_save_run,
            jdk_path_input: app.exec.jdk_path_input.clone(),
            preferences: app.ui.preferences.clone(),
        }
    }
}

impl BlackHoleApp {
    pub(super) fn project_tree_filter(&self) -> ProjectTreeFilter {
        ProjectTreeFilter {
            hide_class_files: self.ui.preferences.hide_class_files,
            hide_black_hole_dir: self.ui.preferences.hide_black_hole_dir,
            hide_build_and_ide_dirs: self.ui.preferences.hide_build_and_ide_dirs,
        }
    }

    pub(super) fn open_settings(&mut self) {
        self.ui.settings_open = true;
        self.ui.settings_draft = Some(SettingsDraft::from_app(self));
        self.ui.recording_shortcut = None;
        self.ui.shortcut_recorder = ShortcutRecorder::default();
        self.ui.settings_snap_top_preview = false;
        self.ui.settings_saved_feedback = None;
    }

    pub(super) fn close_settings(&mut self) {
        self.ui.settings_open = false;
        self.ui.settings_draft = None;
        self.ui.recording_shortcut = None;
        self.ui.shortcut_recorder = ShortcutRecorder::default();
        self.ui.settings_snap_top_preview = false;
        self.ui.settings_saved_feedback = None;
    }

    pub(super) fn has_unseen_changelog(&self) -> bool {
        self.ui.preferences.auto_check_updates
            && self.ui.preferences.last_seen_changelog_version.as_deref() != Some(APP_VERSION)
    }

    pub(super) fn mark_changelog_seen(&mut self) {
        if self.ui.preferences.last_seen_changelog_version.as_deref() != Some(APP_VERSION) {
            self.ui.preferences.last_seen_changelog_version = Some(APP_VERSION.to_owned());
            if let Some(draft) = self.ui.settings_draft.as_mut() {
                draft.preferences.last_seen_changelog_version = Some(APP_VERSION.to_owned());
            }
            self.persist_preferences();
        }
    }

    pub(super) fn dismiss_changelog_banner(&mut self) {
        self.mark_changelog_seen();
    }

    pub(super) fn open_changelog_modal(&mut self) {
        self.ui.changelog_open = true;
        self.mark_changelog_seen();
    }

    pub(super) fn apply_settings_draft(&mut self, draft: SettingsDraft, close_after: bool) {
        let clamped_font = draft.font_size.clamp(12.0, 22.0);
        let console_changed = self.ui.console_open != draft.console_open;
        let jdk_changed = self.exec.jdk_path_input.trim() != draft.jdk_path_input.trim();
        let tree_filter_changed = self.ui.preferences.hide_class_files
            != draft.preferences.hide_class_files
            || self.ui.preferences.hide_black_hole_dir != draft.preferences.hide_black_hole_dir
            || self.ui.preferences.hide_build_and_ide_dirs
                != draft.preferences.hide_build_and_ide_dirs;

        self.ui.font_size = clamped_font;
        self.ui.explorer_open = draft.explorer_open;
        self.ui.console_open = draft.console_open;
        if console_changed {
            self.editor.layout.ensure_console(self.ui.console_open);
        }
        self.ui.search_scope_mode = draft.search_scope_mode;
        self.ui.auto_save_run = draft.auto_save_run;
        self.ui.preferences = draft.preferences;

        if tree_filter_changed {
            self.refresh_projects();
            self.ui.palette.invalidate();
        }

        if jdk_changed {
            self.exec.jdk_path_input = draft.jdk_path_input.trim().to_owned();
            if self.exec.jdk_path_input.is_empty() {
                self.apply_jdk_path(None);
            } else {
                self.apply_jdk_path(Some(PathBuf::from(self.exec.jdk_path_input.clone())));
            }
        }

        self.persist_preferences();
        self.persist_active_workspace_and_flush();

        if close_after {
            self.close_settings();
        } else {
            self.ui.settings_draft = Some(SettingsDraft::from_app(self));
            self.ui.settings_saved_feedback = Some(Instant::now());
        }
    }
}

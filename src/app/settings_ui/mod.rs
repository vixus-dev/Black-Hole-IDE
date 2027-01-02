mod assistant;
mod changelog;
mod chrome;
mod general_appearance;
mod modal;
mod shortcuts;
mod templates;

use super::BlackHoleApp;
use super::palette::SearchScopeMode;
use crate::{
    changelog::APP_VERSION, documents::ProjectTreeFilter, settings::IdePreferences,
    templates::TemplateCatalog,
};
use eframe::egui;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub(in crate::app) enum SettingsTab {
    #[default]
    General,
    Editor,
    Assistant,
    Templates,
    Themes,
    Shortcuts,
}

impl SettingsTab {
    pub(in crate::app) const ALL: [Self; 6] = [
        Self::General,
        Self::Editor,
        Self::Assistant,
        Self::Templates,
        Self::Themes,
        Self::Shortcuts,
    ];

    pub(in crate::app) fn label(self) -> &'static str {
        match self {
            Self::General => "Geral",
            Self::Editor => "Editor",
            Self::Assistant => "Assistente",
            Self::Templates => "Templates",
            Self::Themes => "Temas",
            Self::Shortcuts => "Atalhos",
        }
    }
}

/// Rascunho editável das configurações antes de confirmar via "Salvar" ou "Salvar e aplicar".
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct SettingsDraft {
    pub(in crate::app) font_size: f32,
    pub(in crate::app) explorer_open: bool,
    pub(in crate::app) console_open: bool,
    pub(in crate::app) search_scope_mode: SearchScopeMode,
    pub(in crate::app) auto_save_run: bool,
    pub(in crate::app) jdk_path_input: String,
    pub(in crate::app) default_projects_dir_input: String,
    pub(in crate::app) jdtls_manual_path_input: String,
    pub(in crate::app) jdtls_server_jdk_input: String,
    pub(in crate::app) preferences: IdePreferences,
    pub(in crate::app) template_catalog: TemplateCatalog,
    pub(in crate::app) templates_editor: templates::TemplatesTabDraft,
}

/// Estado de gravação de atalho multi-tecla nas Configurações.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::app) struct ShortcutRecorder {
    pub(in crate::app) ctrl: bool,
    pub(in crate::app) shift: bool,
    pub(in crate::app) alt: bool,
    pub(in crate::app) keys: Vec<egui::Key>,
}

impl SettingsDraft {
    pub(super) fn from_app(app: &BlackHoleApp) -> Self {
        Self {
            font_size: app.ui.font_size,
            explorer_open: app.ui.explorer_open,
            console_open: app.ui.console_open,
            search_scope_mode: app.ui.search_scope_mode,
            auto_save_run: app.ui.auto_save_run,
            jdk_path_input: app.exec.jdk_path_input.clone(),
            default_projects_dir_input: app
                .ui
                .preferences
                .default_projects_dir
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            jdtls_manual_path_input: app
                .ui
                .preferences
                .jdtls_manual_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            jdtls_server_jdk_input: app
                .ui
                .preferences
                .jdtls_server_jdk_home
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            preferences: app.ui.preferences.clone(),
            template_catalog: app.editor.code_editor.template_catalog().clone(),
            templates_editor: templates::TemplatesTabDraft::default(),
        }
    }

    pub(in crate::app) fn has_unsaved_changes(&self, live: &Self) -> bool {
        self.font_size != live.font_size
            || self.explorer_open != live.explorer_open
            || self.console_open != live.console_open
            || self.search_scope_mode != live.search_scope_mode
            || self.auto_save_run != live.auto_save_run
            || self.jdk_path_input != live.jdk_path_input
            || self.default_projects_dir_input != live.default_projects_dir_input
            || self.jdtls_manual_path_input != live.jdtls_manual_path_input
            || self.jdtls_server_jdk_input != live.jdtls_server_jdk_input
            || self.preferences != live.preferences
            || self.template_catalog != live.template_catalog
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
        self.lsp.apply_tool_preferences(
            self.ui.preferences.jdtls_manual_path.clone(),
            self.ui.preferences.jdtls_server_jdk_home.clone(),
        );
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
        let trimmed_projects_dir = draft.default_projects_dir_input.trim();
        let trimmed_jdtls_path = draft.jdtls_manual_path_input.trim();
        let next_jdtls_manual_path =
            (!trimmed_jdtls_path.is_empty()).then(|| PathBuf::from(trimmed_jdtls_path));
        let trimmed_jdtls_jdk = draft.jdtls_server_jdk_input.trim();
        let next_jdtls_server_jdk =
            (!trimmed_jdtls_jdk.is_empty()).then(|| PathBuf::from(trimmed_jdtls_jdk));
        let lsp_tool_prefs_changed = self.ui.preferences.jdtls_manual_path
            != next_jdtls_manual_path
            || self.ui.preferences.jdtls_server_jdk_home != next_jdtls_server_jdk
            || self.lsp.manual_jdtls_path() != next_jdtls_manual_path.as_deref()
            || self.lsp.manual_jdk_home() != next_jdtls_server_jdk.as_deref();

        self.ui.preferences = draft.preferences;
        self.ui.preferences.default_projects_dir = if trimmed_projects_dir.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed_projects_dir))
        };
        self.ui.preferences.jdtls_manual_path = next_jdtls_manual_path.clone();
        self.ui.preferences.jdtls_server_jdk_home = next_jdtls_server_jdk.clone();

        if lsp_tool_prefs_changed {
            self.lsp
                .apply_tool_preferences(next_jdtls_manual_path, next_jdtls_server_jdk);
        }

        if draft.template_catalog != *self.editor.code_editor.template_catalog() {
            if let Err(error) = self.template_store().save_catalog(&draft.template_catalog) {
                self.ui.notification = Some((
                    format!("Não foi possível salvar catálogo de templates: {error}"),
                    true,
                ));
            }
            self.editor
                .code_editor
                .set_template_catalog(draft.template_catalog);
        }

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
            let mut refreshed = SettingsDraft::from_app(self);
            refreshed.templates_editor = draft.templates_editor;
            self.ui.settings_draft = Some(refreshed);
            self.ui.settings_saved_feedback = Some(Instant::now());
        }
    }
}

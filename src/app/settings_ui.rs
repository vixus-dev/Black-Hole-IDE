use super::BlackHoleApp;
use super::palette::SearchScopeMode;
use super::state::{SettingsDraft, SettingsTab};
use crate::{
    changelog::{APP_VERSION, CHANGELOG_RELEASES, latest_release},
    icons::{self, Icon},
    settings::{ShortcutAction, ShortcutBinding, THEME_CATALOG, ThemeCardSpec, UiDensity},
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING,
        label,
    },
};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Key, Layout, Pos2, Rect, RichText, Sense, Stroke,
    TextEdit, Vec2,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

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
    pub(super) fn open_settings(&mut self) {
        self.ui.settings_open = true;
        self.ui.settings_draft = Some(SettingsDraft::from_app(self));
        self.ui.recording_shortcut = None;
        self.ui.settings_saved_feedback = None;
    }

    pub(super) fn close_settings(&mut self) {
        self.ui.settings_open = false;
        self.ui.settings_draft = None;
        self.ui.recording_shortcut = None;
        self.ui.settings_saved_feedback = None;
    }

    pub(super) fn has_unseen_changelog(&self) -> bool {
        self.ui.preferences.auto_check_updates
            && self.ui.preferences.last_seen_changelog_version.as_deref() != Some(APP_VERSION)
    }

    pub(super) fn open_changelog_modal(&mut self) {
        self.ui.changelog_open = true;
        if self.ui.preferences.last_seen_changelog_version.as_deref() != Some(APP_VERSION) {
            self.ui.preferences.last_seen_changelog_version = Some(APP_VERSION.to_owned());
            if let Some(draft) = self.ui.settings_draft.as_mut() {
                draft.preferences.last_seen_changelog_version = Some(APP_VERSION.to_owned());
            }
            self.persist_preferences();
        }
    }

    pub(super) fn apply_settings_draft(&mut self, draft: SettingsDraft, close_after: bool) {
        let clamped_font = draft.font_size.clamp(12.0, 22.0);
        let console_changed = self.ui.console_open != draft.console_open;
        let jdk_changed = self.exec.jdk_path_input.trim() != draft.jdk_path_input.trim();

        self.ui.font_size = clamped_font;
        self.ui.explorer_open = draft.explorer_open;
        self.ui.console_open = draft.console_open;
        if console_changed {
            self.editor.layout.ensure_console(self.ui.console_open);
        }
        self.ui.search_scope_mode = draft.search_scope_mode;
        self.ui.auto_save_run = draft.auto_save_run;
        self.ui.preferences = draft.preferences;

        if jdk_changed {
            self.exec.jdk_path_input = draft.jdk_path_input.trim().to_owned();
            if self.exec.jdk_path_input.is_empty() {
                self.apply_jdk_path(None);
            } else {
                self.apply_jdk_path(Some(PathBuf::from(self.exec.jdk_path_input.clone())));
            }
        }

        self.persist_preferences();
        self.persist_active_workspace();

        if close_after {
            self.close_settings();
        } else {
            self.ui.settings_draft = Some(SettingsDraft::from_app(self));
            self.ui.settings_saved_feedback = Some(Instant::now());
        }
    }

    pub(super) fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.settings_open {
            if self.ui.settings_draft.is_some() {
                self.ui.settings_draft = None;
                self.ui.recording_shortcut = None;
            }
            return;
        }
        if self.ui.settings_draft.is_none() {
            self.ui.settings_draft = Some(SettingsDraft::from_app(self));
        }

        let live_snapshot = SettingsDraft::from_app(self);
        let mut draft = self
            .ui
            .settings_draft
            .take()
            .unwrap_or_else(|| live_snapshot.clone());

        if let Some(recording_action) = self.ui.recording_shortcut {
            self.capture_shortcut_input(ctx, &mut draft, recording_action);
        }

        let screen_rect = ctx.content_rect();
        let win_w = 790.0_f32.min((screen_rect.width() - 36.0).max(520.0));
        let win_h = 560.0_f32.min((screen_rect.height() - 36.0).max(400.0));

        let mut open = self.ui.settings_open;
        let mut open_changelog = false;
        let mut action_save = false;
        let mut action_save_and_apply = false;
        let mut action_cancel = false;
        let mut pick_jdk_folder = false;

        let unseen_changelog = self.has_unseen_changelog();
        let is_dirty = draft != live_snapshot;
        let saved_recently = self
            .ui
            .settings_saved_feedback
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3));

        egui::Window::new("Configurações")
            .id(egui::Id::unique("settings-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                let footer_height = 46.0;
                let body_height = (ui.available_height() - footer_height).max(220.0);

                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), body_height),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        // Coluna esquerda: navegação em abas (caixa laranja do conceito)
                        let sidebar_w = 172.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(sidebar_w, body_height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                label(ui, "CATEGORIAS", MUTED, 10.5);
                                ui.add_space(6.0);
                                for tab in SettingsTab::ALL {
                                    let selected = self.ui.settings_tab == tab;
                                    let (tab_rect, tab_resp) = ui.allocate_exact_size(
                                        Vec2::new(sidebar_w - 6.0, 34.0),
                                        Sense::click(),
                                    );
                                    let tab_resp =
                                        tab_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let fill = if selected {
                                        Color32::from_rgb(28, 54, 68)
                                    } else if tab_resp.hovered() {
                                        RAISED
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    let stroke = if selected {
                                        Stroke::new(1.0, ACCENT.gamma_multiply(0.7))
                                    } else {
                                        Stroke::NONE
                                    };
                                    ui.painter().rect(
                                        tab_rect,
                                        CornerRadius::same(7),
                                        fill,
                                        stroke,
                                        egui::StrokeKind::Inside,
                                    );
                                    if selected {
                                        let bar = Rect::from_min_size(
                                            Pos2::new(tab_rect.left() + 3.0, tab_rect.top() + 7.0),
                                            Vec2::new(3.0, tab_rect.height() - 14.0),
                                        );
                                        ui.painter().rect_filled(
                                            bar,
                                            CornerRadius::same(2),
                                            ACCENT,
                                        );
                                    }
                                    let icon = match tab {
                                        SettingsTab::General => Icon::Settings,
                                        SettingsTab::Editor => Icon::Code,
                                        SettingsTab::Themes => Icon::LayoutGrid,
                                        SettingsTab::Shortcuts => Icon::SymbolMethod,
                                    };
                                    let icon_rect = Rect::from_center_size(
                                        Pos2::new(tab_rect.left() + 20.0, tab_rect.center().y),
                                        Vec2::splat(14.0),
                                    );
                                    let fg = if selected { TEXT } else { SECONDARY };
                                    icons::draw(
                                        ui.painter(),
                                        icon_rect,
                                        icon,
                                        if selected { ACCENT } else { SECONDARY },
                                    );
                                    ui.painter().text(
                                        Pos2::new(tab_rect.left() + 36.0, tab_rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        tab.label(),
                                        FontId::proportional(13.0),
                                        fg,
                                    );
                                    if tab_resp.clicked() {
                                        self.ui.settings_tab = tab;
                                        self.ui.recording_shortcut = None;
                                    }
                                    ui.add_space(3.0);
                                }

                                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                                    ui.add_space(4.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(format!(
                                                    "Black Hole IDE v{APP_VERSION}"
                                                ))
                                                .size(11.0)
                                                .color(SECONDARY),
                                            )
                                            .fill(Color32::from_rgb(20, 30, 40))
                                            .stroke(Stroke::new(1.0, BORDER))
                                            .corner_radius(6.0)
                                            .min_size(Vec2::new(sidebar_w - 6.0, 26.0)),
                                        )
                                        .on_hover_text("Abrir histórico de versões (Changelog)")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        open_changelog = true;
                                    }
                                });
                            },
                        );

                        ui.add_space(6.0);
                        let sep_x = ui.cursor().left();
                        let sep_rect = ui.available_rect_before_wrap();
                        ui.painter().vline(
                            sep_x,
                            sep_rect.top()..=(sep_rect.top() + body_height),
                            Stroke::new(1.0, BORDER),
                        );
                        ui.add_space(10.0);

                        // Coluna direita: caixa verde (aviso de nova versão) + caixa vermelha (conteúdo da aba)
                        let right_w = ui.available_width();
                        ui.allocate_ui_with_layout(
                            Vec2::new(right_w, body_height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                if draw_changelog_banner(ui, right_w, unseen_changelog) {
                                    open_changelog = true;
                                }
                                ui.add_space(10.0);

                                let content_h = ui.available_height();
                                egui::Frame::new()
                                    .fill(Color32::from_rgb(17, 25, 34))
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(egui::Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.set_width((right_w - 30.0).max(200.0));
                                        ui.set_min_height((content_h - 30.0).max(160.0));
                                        egui::ScrollArea::vertical()
                                            .id_salt(("settings-tab-scroll", self.ui.settings_tab))
                                            .max_height((content_h - 30.0).max(160.0))
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| match self.ui.settings_tab {
                                                SettingsTab::General => {
                                                    self.settings_tab_general(
                                                        ui,
                                                        &mut draft,
                                                        &mut pick_jdk_folder,
                                                    );
                                                }
                                                SettingsTab::Editor => {
                                                    settings_tab_editor(ui, &mut draft);
                                                }
                                                SettingsTab::Themes => {
                                                    settings_tab_themes(ui, &mut draft);
                                                }
                                                SettingsTab::Shortcuts => {
                                                    self.settings_tab_shortcuts(ui, &mut draft);
                                                }
                                            });
                                    });
                            },
                        );
                    },
                );

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                // Rodapé com status e botões "Salvar" e "Salvar e aplicar"
                ui.horizontal(|ui| {
                    if is_dirty {
                        label(ui, "● Alterações não salvas", WARNING, 12.0);
                    } else if saved_recently {
                        label(ui, "✓ Configurações salvas", SUCCESS, 12.0);
                    } else {
                        label(ui, format!("Versão {APP_VERSION}"), MUTED, 11.5);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let apply_btn = egui::Button::new(
                            RichText::new("Salvar e aplicar")
                                .size(12.5)
                                .strong()
                                .color(CANVAS),
                        )
                        .fill(ACCENT)
                        .stroke(Stroke::new(1.0, ACCENT))
                        .corner_radius(6.0)
                        .min_size(Vec2::new(124.0, 30.0));
                        if ui
                            .add(apply_btn)
                            .on_hover_text("Salva as alterações e fecha as Configurações")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action_save_and_apply = true;
                        }

                        let save_btn = egui::Button::new(
                            RichText::new("Salvar").size(12.5).strong().color(TEXT),
                        )
                        .fill(RAISED)
                        .stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.65)))
                        .corner_radius(6.0)
                        .min_size(Vec2::new(82.0, 30.0));
                        if ui
                            .add(save_btn)
                            .on_hover_text("Salva as alterações e mantém esta janela aberta")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action_save = true;
                        }

                        let cancel_btn = egui::Button::new(
                            RichText::new("Cancelar").size(12.0).color(SECONDARY),
                        )
                        .fill(SURFACE)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(6.0)
                        .min_size(Vec2::new(82.0, 30.0));
                        if ui
                            .add(cancel_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action_cancel = true;
                        }
                    });
                });
            });

        if pick_jdk_folder
            && let Some(folder) = rfd::FileDialog::new()
                .set_title("Selecionar pasta raiz do JDK 21")
                .pick_folder()
        {
            draft.jdk_path_input = folder.display().to_string();
        }

        if open_changelog {
            self.open_changelog_modal();
        }

        if action_save_and_apply {
            self.apply_settings_draft(draft, true);
        } else if action_save {
            self.apply_settings_draft(draft, false);
        } else if action_cancel || !open {
            self.close_settings();
        } else {
            self.ui.settings_draft = Some(draft);
        }
    }

    fn capture_shortcut_input(
        &mut self,
        ctx: &egui::Context,
        draft: &mut SettingsDraft,
        recording_action: ShortcutAction,
    ) {
        let events = ctx.input(|i| i.events.clone());
        let mut captured: Option<ShortcutBinding> = None;
        let mut cancel_recording = false;

        for event in events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = event
            {
                let ctrl = modifiers.ctrl || modifiers.command;
                if key == Key::Escape && !ctrl && !modifiers.shift && !modifiers.alt {
                    cancel_recording = true;
                    break;
                }
                captured = Some(ShortcutBinding::new(
                    ctrl,
                    modifiers.shift,
                    modifiers.alt,
                    key,
                ));
                break;
            }
        }

        if cancel_recording {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            self.ui.recording_shortcut = None;
        } else if let Some(binding) = captured {
            ctx.input_mut(|i| i.consume_key(binding.modifiers(), binding.key));
            draft.preferences.shortcuts.set(recording_action, binding);
            self.ui.recording_shortcut = None;
        }
    }

    fn settings_tab_general(
        &self,
        ui: &mut egui::Ui,
        draft: &mut SettingsDraft,
        pick_jdk_folder: &mut bool,
    ) {
        label(ui, "EXECUÇÃO JAVA (JDK 21)", MUTED, 11.0);
        ui.add_space(6.0);
        ui.checkbox(
            &mut draft.auto_save_run,
            "Salvar arquivos do projeto antes de executar",
        );
        ui.label(
            RichText::new(
                "Quando desligado (padrão), a IDE pergunta se você deseja salvar ou executar a última compilação válida.",
            )
            .size(12.0)
            .color(SECONDARY),
        );
        ui.add_space(10.0);

        label(ui, "Caminho do JDK 21 (JAVA_HOME)", TEXT, 13.0);
        match self.exec.runtime.jdk_status() {
            Ok(info) => {
                let mode = if self.exec.runtime.custom_jdk_home().is_some() {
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
                ui.label(
                    RichText::new(format!("● {error}"))
                        .size(11.5)
                        .color(WARNING),
                );
            }
        }
        ui.add_space(4.0);
        ui.add(
            TextEdit::singleline(&mut draft.jdk_path_input)
                .hint_text("Detecção automática (C:\\Program Files\\Java\\jdk-21.0.10 / JAVA_HOME)")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Selecionar pasta…").clicked() {
                *pick_jdk_folder = true;
            }
            if ui.button("Usar automático").clicked() {
                draft.jdk_path_input.clear();
            }
        });
        ui.add_space(4.0);
        label(
            ui,
            "Artefatos .class e o diretório oculto .black-hole permanecem isolados fora do Explorador e da busca rápida.",
            SECONDARY,
            11.0,
        );

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(10.0);
        label(ui, "PAINÉIS E BUSCA RÁPIDA", MUTED, 11.0);
        ui.add_space(6.0);
        ui.checkbox(&mut draft.explorer_open, "Mostrar painel do Explorador");
        ui.checkbox(&mut draft.console_open, "Mostrar painel de Console");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Escopo padrão da busca:");
            for mode in SearchScopeMode::ALL {
                let selected = draft.search_scope_mode == mode;
                let btn = egui::Button::new(
                    RichText::new(mode.label())
                        .size(12.0)
                        .strong()
                        .color(if selected { ACCENT } else { SECONDARY }),
                )
                .fill(if selected {
                    Color32::from_rgb(31, 61, 76)
                } else {
                    RAISED
                })
                .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
                .corner_radius(5.0);
                if ui
                    .add(btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    draft.search_scope_mode = mode;
                }
            }
        });

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(10.0);
        section_header_with_tag(ui, "COMPORTAMENTO DA IDE", "Preferências extras");
        ui.add_space(6.0);
        ui.checkbox(
            &mut draft.preferences.restore_last_workspace,
            "Restaurar último workspace automaticamente ao iniciar",
        );
        ui.checkbox(
            &mut draft.preferences.confirm_before_exit,
            "Confirmar antes de sair com alterações não salvas",
        );
        ui.checkbox(
            &mut draft.preferences.auto_save_on_focus_loss,
            "Salvar arquivos automaticamente ao alternar para outra janela",
        );
        ui.checkbox(
            &mut draft.preferences.show_execution_notifications,
            "Exibir notificações ao finalizar compilação e execução",
        );
        ui.checkbox(
            &mut draft.preferences.auto_check_updates,
            "Destacar aviso de novas versões e changelog nas Configurações",
        );
    }

    fn settings_tab_shortcuts(&mut self, ui: &mut egui::Ui, draft: &mut SettingsDraft) {
        ui.horizontal(|ui| {
            label(ui, "ATALHOS DO EDITOR E DA IDE", MUTED, 11.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Restaurar padrões").size(11.5).color(TEXT),
                        )
                        .fill(RAISED)
                        .stroke(Stroke::new(1.0, BORDER))
                        .corner_radius(5.0),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    draft.preferences.shortcuts.reset_all();
                    self.ui.recording_shortcut = None;
                }
            });
        });
        ui.add_space(6.0);
        ui.add(
            TextEdit::singleline(&mut self.ui.shortcut_filter)
                .hint_text("Filtrar ação ou atalho (ex: salvar, executar, F11, Ctrl+S)…")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);

        if let Some(recording_action) = self.ui.recording_shortcut {
            egui::Frame::new()
                .fill(Color32::from_rgb(24, 52, 66))
                .stroke(Stroke::new(1.0, ACCENT))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        label(
                            ui,
                            format!(
                                "Gravando atalho para '{}': pressione a combinação desejada (ex: F11 ou Ctrl+S). Esc cancela.",
                                recording_action.title()
                            ),
                            ACCENT,
                            12.0,
                        );
                    });
                });
            ui.add_space(8.0);
        }

        let needle = self.ui.shortcut_filter.trim().to_ascii_lowercase();
        for action in ShortcutAction::ALL {
            let binding = draft.preferences.shortcuts.get(action);
            let label_text = binding.format_label();
            if !needle.is_empty()
                && !action.title().to_ascii_lowercase().contains(&needle)
                && !action.description().to_ascii_lowercase().contains(&needle)
                && !label_text.to_ascii_lowercase().contains(&needle)
            {
                continue;
            }

            let is_recording = self.ui.recording_shortcut == Some(action);
            let is_default = draft.preferences.shortcuts.is_default(action);
            let conflict = draft.preferences.shortcuts.conflict_for(action);

            egui::Frame::new()
                .fill(if is_recording {
                    Color32::from_rgb(24, 48, 60)
                } else {
                    SURFACE
                })
                .stroke(Stroke::new(
                    1.0,
                    if is_recording {
                        ACCENT
                    } else if conflict.is_some() {
                        WARNING.gamma_multiply(0.7)
                    } else {
                        BORDER
                    },
                ))
                .corner_radius(7)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width(330.0);
                            ui.label(
                                RichText::new(action.title())
                                    .size(13.0)
                                    .strong()
                                    .color(TEXT),
                            );
                            ui.label(
                                RichText::new(action.description())
                                    .size(11.0)
                                    .color(SECONDARY),
                            );
                            if let Some(other) = conflict {
                                ui.label(
                                    RichText::new(format!("⚠ Conflito com '{}'", other.title()))
                                        .size(11.0)
                                        .color(WARNING),
                                );
                            }
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let pill_text = if is_recording {
                                "Pressione teclas…".to_owned()
                            } else {
                                label_text.clone()
                            };
                            let key_btn = egui::Button::new(
                                RichText::new(pill_text)
                                    .monospace()
                                    .size(12.0)
                                    .strong()
                                    .color(if is_recording { CANVAS } else { ACCENT }),
                            )
                            .fill(if is_recording {
                                ACCENT
                            } else {
                                Color32::from_rgb(20, 34, 46)
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if is_recording {
                                    ACCENT
                                } else {
                                    ACCENT.gamma_multiply(0.55)
                                },
                            ))
                            .corner_radius(6.0)
                            .min_size(Vec2::new(112.0, 26.0));
                            if ui
                                .add(key_btn)
                                .on_hover_text("Clique para alterar este atalho")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.ui.recording_shortcut =
                                    if is_recording { None } else { Some(action) };
                            }

                            if !is_default
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Restaurar").size(11.0).color(SECONDARY),
                                        )
                                        .fill(RAISED)
                                        .stroke(Stroke::new(1.0, BORDER))
                                        .corner_radius(5.0)
                                        .min_size(Vec2::new(66.0, 26.0)),
                                    )
                                    .on_hover_text(format!(
                                        "Voltar para {}",
                                        action.default_binding().format_label()
                                    ))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                            {
                                draft.preferences.shortcuts.reset_one(action);
                                if is_recording {
                                    self.ui.recording_shortcut = None;
                                }
                            }
                        });
                    });
                });
            ui.add_space(5.0);
        }
    }

    pub(super) fn changelog_modal_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.changelog_open {
            return;
        }
        let mut close_modal = false;
        egui::Modal::new(egui::Id::unique("changelog-modal")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.heading("Changelog — Black Hole IDE");
                    label(
                        ui,
                        "Histórico de recursos, melhorias e correções por versão.",
                        SECONDARY,
                        12.0,
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(24, 58, 52))
                        .stroke(Stroke::new(1.0, SUCCESS.gamma_multiply(0.7)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            label(ui, format!("v{APP_VERSION}"), SUCCESS, 11.5);
                        });
                });
            });
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            egui::ScrollArea::vertical()
                .id_salt("changelog-scroll")
                .max_height(360.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (idx, release) in CHANGELOG_RELEASES.iter().enumerate() {
                        let is_current = release.version == APP_VERSION;
                        egui::Frame::new()
                            .fill(if is_current {
                                Color32::from_rgb(20, 32, 44)
                            } else {
                                Color32::from_rgb(17, 25, 34)
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if is_current {
                                    ACCENT.gamma_multiply(0.65)
                                } else {
                                    BORDER
                                },
                            ))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    egui::Frame::new()
                                        .fill(if is_current {
                                            ACCENT.gamma_multiply(0.2)
                                        } else {
                                            RAISED
                                        })
                                        .stroke(Stroke::new(
                                            1.0,
                                            if is_current { ACCENT } else { BORDER },
                                        ))
                                        .corner_radius(5)
                                        .inner_margin(egui::Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            label(
                                                ui,
                                                format!("v{}", release.version),
                                                if is_current { ACCENT } else { TEXT },
                                                11.5,
                                            );
                                        });
                                    if is_current {
                                        egui::Frame::new()
                                            .fill(Color32::from_rgb(24, 58, 52))
                                            .corner_radius(5)
                                            .inner_margin(egui::Margin::symmetric(6, 2))
                                            .show(ui, |ui| {
                                                label(ui, "ATUAL", SUCCESS, 10.0);
                                            });
                                    }
                                    ui.label(
                                        RichText::new(release.title)
                                            .size(13.5)
                                            .strong()
                                            .color(TEXT),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        label(ui, release.date, MUTED, 11.0);
                                    });
                                });
                                ui.add_space(4.0);
                                label(ui, release.summary, SECONDARY, 12.0);
                                for section in release.sections {
                                    ui.add_space(8.0);
                                    label(ui, section.title.to_uppercase(), ACCENT, 10.5);
                                    ui.add_space(3.0);
                                    for item in section.items {
                                        ui.horizontal_top(|ui| {
                                            label(ui, "•", ACCENT, 12.0);
                                            ui.label(RichText::new(*item).size(12.0).color(TEXT));
                                        });
                                    }
                                }
                            });
                        if idx + 1 < CHANGELOG_RELEASES.len() {
                            ui.add_space(8.0);
                        }
                    }
                });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Fechar").size(12.5).strong().color(CANVAS),
                            )
                            .fill(ACCENT)
                            .corner_radius(6.0)
                            .min_size(Vec2::new(96.0, 28.0)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        close_modal = true;
                    }
                });
            });
        });

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            close_modal = true;
        }
        if close_modal {
            self.ui.changelog_open = false;
        }
    }
}

fn draw_changelog_banner(ui: &mut egui::Ui, width: f32, unseen: bool) -> bool {
    let latest = latest_release();
    let banner_h = 68.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, banner_h), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Clique para abrir o Changelog completo desta versão");

    let fill = if resp.hovered() {
        Color32::from_rgb(24, 62, 54)
    } else if unseen {
        Color32::from_rgb(18, 50, 44)
    } else {
        Color32::from_rgb(18, 42, 39)
    };
    let stroke_color = if resp.hovered() {
        SUCCESS
    } else if unseen {
        SUCCESS.gamma_multiply(0.75)
    } else {
        SUCCESS.gamma_multiply(0.42)
    };

    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0, stroke_color),
        egui::StrokeKind::Inside,
    );

    let badge_text = if unseen {
        format!("NOVA VERSÃO · v{}", latest.version)
    } else {
        format!("VERSÃO ATUAL · v{}", latest.version)
    };
    let badge_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 14.0, rect.top() + 11.0),
        Vec2::new(142.0, 18.0),
    );
    ui.painter().rect(
        badge_rect,
        CornerRadius::same(4),
        SUCCESS.gamma_multiply(0.18),
        Stroke::new(1.0, SUCCESS.gamma_multiply(0.65)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        badge_text,
        FontId::proportional(10.0),
        SUCCESS,
    );

    ui.painter().text(
        Pos2::new(badge_rect.right() + 10.0, badge_rect.center().y),
        egui::Align2::LEFT_CENTER,
        latest.title,
        FontId::proportional(13.0),
        TEXT,
    );

    ui.painter().text(
        Pos2::new(rect.left() + 14.0, rect.bottom() - 18.0),
        egui::Align2::LEFT_CENTER,
        latest.banner_teaser,
        FontId::proportional(11.5),
        SECONDARY,
    );

    let cta_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 134.0, rect.bottom() - 32.0),
        Vec2::new(120.0, 22.0),
    );
    ui.painter().rect(
        cta_rect,
        CornerRadius::same(5),
        Color32::from_rgb(24, 70, 62),
        Stroke::new(1.0, SUCCESS.gamma_multiply(0.75)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        cta_rect.center(),
        egui::Align2::CENTER_CENTER,
        "Ver changelog →",
        FontId::proportional(11.0),
        SUCCESS,
    );

    resp.clicked()
}

fn settings_tab_editor(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    label(ui, "TIPOGRAFIA E LEITURA", MUTED, 11.0);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Tamanho do código:");
        ui.add(egui::Slider::new(&mut draft.font_size, 12.0..=22.0).suffix(" px"));
    });
    ui.add_space(6.0);

    // Prévia ao vivo do tamanho da fonte
    egui::Frame::new()
        .fill(EDITOR)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("public static void main(String[] args) { System.out.println(\"Black Hole\"); }")
                    .font(FontId::monospace(draft.font_size.clamp(12.0, 22.0)))
                    .color(ACCENT),
            );
        });

    ui.add_space(14.0);
    ui.separator();
    ui.add_space(10.0);
    section_header_with_tag(
        ui,
        "FORMATAÇÃO E COMPORTAMENTO DO EDITOR",
        "Preferências extras",
    );
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.label("Tamanho da tabulação:");
        for size in [2_u8, 4, 8] {
            let selected = draft.preferences.tab_size == size;
            let btn = egui::Button::new(
                RichText::new(format!("{size} espaços"))
                    .size(11.5)
                    .color(if selected { ACCENT } else { SECONDARY }),
            )
            .fill(if selected {
                Color32::from_rgb(31, 61, 76)
            } else {
                RAISED
            })
            .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
            .corner_radius(5.0);
            if ui
                .add(btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                draft.preferences.tab_size = size;
            }
        }
    });
    ui.add_space(4.0);
    ui.checkbox(
        &mut draft.preferences.insert_spaces,
        "Inserir espaços em vez de caractere Tab",
    );
    ui.checkbox(
        &mut draft.preferences.word_wrap,
        "Quebra automática de linha (Word Wrap)",
    );
    ui.checkbox(
        &mut draft.preferences.show_line_numbers,
        "Exibir números de linha na margem do editor",
    );
    ui.checkbox(
        &mut draft.preferences.highlight_current_line,
        "Destacar a linha atual do cursor",
    );
    ui.checkbox(
        &mut draft.preferences.auto_close_brackets,
        "Fechar automaticamente parênteses, chaves e aspas",
    );
    ui.checkbox(
        &mut draft.preferences.trim_trailing_whitespace,
        "Remover espaços extras no fim das linhas ao salvar",
    );
    ui.checkbox(
        &mut draft.preferences.format_on_save,
        "Formatar código Java automaticamente ao salvar",
    );
}

fn settings_tab_themes(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    label(ui, "SELEÇÃO DE TEMA", MUTED, 11.0);
    ui.add_space(4.0);
    label(
        ui,
        "Atualmente a IDE conta com o tema Obsidian / Glacier. Novos temas serão liberados em futuras atualizações.",
        SECONDARY,
        12.0,
    );
    ui.add_space(10.0);

    for spec in THEME_CATALOG {
        let is_selected = spec.id == Some(draft.preferences.theme_id);
        if draw_theme_preview_card(ui, spec, is_selected)
            && let Some(id) = spec.id
        {
            draft.preferences.theme_id = id;
        }
        ui.add_space(8.0);
    }

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(10.0);
    section_header_with_tag(ui, "AJUSTES VISUAIS DA INTERFACE", "Preferências extras");
    ui.add_space(6.0);
    ui.checkbox(
        &mut draft.preferences.glass_popups,
        "Efeito translúcido (glassmorphism) em menus e pop-ups",
    );
    ui.checkbox(
        &mut draft.preferences.accent_glow,
        "Realce ciano nos botões e bordas em foco",
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Densidade da interface:");
        for density in UiDensity::ALL {
            let selected = draft.preferences.ui_density == density;
            let btn = egui::Button::new(
                RichText::new(density.label())
                    .size(11.5)
                    .color(if selected { ACCENT } else { SECONDARY }),
            )
            .fill(if selected {
                Color32::from_rgb(31, 61, 76)
            } else {
                RAISED
            })
            .stroke(Stroke::new(1.0, if selected { ACCENT } else { BORDER }))
            .corner_radius(5.0);
            if ui
                .add(btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                draft.preferences.ui_density = density;
            }
        }
    });
}

fn draw_theme_preview_card(ui: &mut egui::Ui, spec: &ThemeCardSpec, selected: bool) -> bool {
    let mut clicked = false;
    let card_frame = egui::Frame::new()
        .fill(if selected {
            Color32::from_rgb(22, 36, 48)
        } else {
            SURFACE
        })
        .stroke(Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected { ACCENT } else { BORDER },
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(10));

    let resp = card_frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Miniatura visual do tema
                let preview_size = Vec2::new(166.0, 92.0);
                let (preview_rect, _) = ui.allocate_exact_size(preview_size, Sense::hover());
                paint_theme_mini_preview(ui.painter(), preview_rect, spec);

                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(spec.name)
                                .size(14.0)
                                .strong()
                                .color(if spec.available { TEXT } else { SECONDARY }),
                        );
                        if selected {
                            egui::Frame::new()
                                .fill(spec.accent.gamma_multiply(0.18))
                                .stroke(Stroke::new(1.0, spec.accent))
                                .corner_radius(4)
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    label(ui, "ATIVO", spec.accent, 10.0);
                                });
                        } else if !spec.available {
                            egui::Frame::new()
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(4)
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    label(ui, "EM BREVE", MUTED, 10.0);
                                });
                        }
                    });
                    ui.add_space(2.0);
                    label(ui, spec.subtitle, SECONDARY, 11.5);
                    ui.add_space(8.0);
                    // Paleta de cores do tema
                    ui.horizontal(|ui| {
                        label(ui, "Paleta:", MUTED, 11.0);
                        for color in [
                            spec.canvas,
                            spec.editor,
                            spec.surface,
                            spec.accent,
                            spec.success,
                            spec.warning,
                            spec.error,
                        ] {
                            let (sw_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                            ui.painter().rect(
                                sw_rect,
                                CornerRadius::same(4),
                                color,
                                Stroke::new(1.0, spec.border),
                                egui::StrokeKind::Inside,
                            );
                        }
                    });
                });
            });
        })
        .response;

    if spec.available {
        let click_resp = ui
            .interact(
                resp.rect,
                ui.scope_id().with(("theme-card", spec.name)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        clicked = click_resp.clicked();
    }
    clicked
}

fn paint_theme_mini_preview(painter: &egui::Painter, rect: Rect, spec: &ThemeCardSpec) {
    painter.rect(
        rect,
        CornerRadius::same(6),
        spec.canvas,
        Stroke::new(1.0, spec.border),
        egui::StrokeKind::Inside,
    );

    // Barra superior mini
    let top_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + 14.0));
    painter.rect_filled(
        top_rect,
        CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        },
        spec.surface,
    );
    for (idx, dot_color) in [spec.error, spec.warning, spec.success]
        .into_iter()
        .enumerate()
    {
        painter.circle_filled(
            Pos2::new(
                top_rect.left() + 10.0 + idx as f32 * 8.0,
                top_rect.center().y,
            ),
            2.3,
            dot_color,
        );
    }
    // Pill executar na barra
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(top_rect.right() - 28.0, top_rect.top() + 3.0),
            Vec2::new(22.0, 8.0),
        ),
        CornerRadius::same(2),
        spec.accent,
    );

    // Sidebar esquerda mini
    let side_rect = Rect::from_min_max(
        Pos2::new(rect.left(), top_rect.bottom()),
        Pos2::new(rect.left() + 38.0, rect.bottom() - 10.0),
    );
    painter.rect_filled(
        side_rect,
        CornerRadius::ZERO,
        spec.surface.gamma_multiply(0.85),
    );
    for row in 0..4 {
        let y = side_rect.top() + 9.0 + row as f32 * 11.0;
        let w = if row == 1 { 22.0 } else { 16.0 };
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(side_rect.left() + 7.0, y), Vec2::new(w, 4.0)),
            CornerRadius::same(2),
            if row == 1 {
                spec.accent
            } else {
                spec.secondary.gamma_multiply(0.45)
            },
        );
    }

    // Editor mini
    let ed_rect = Rect::from_min_max(
        Pos2::new(side_rect.right() + 1.0, top_rect.bottom()),
        Pos2::new(rect.right(), rect.bottom() - 10.0),
    );
    painter.rect_filled(ed_rect, CornerRadius::ZERO, spec.editor);

    // Linhas simuladas de código Java
    let code_lines: [(f32, &[(f32, Color32)]); 5] = [
        (10.0, &[(24.0, spec.accent), (34.0, spec.text)]),
        (
            22.0,
            &[
                (18.0, spec.secondary),
                (26.0, spec.warning),
                (28.0, spec.text),
            ],
        ),
        (34.0, &[(36.0, spec.success), (24.0, spec.text)]),
        (46.0, &[(22.0, spec.accent), (32.0, spec.secondary)]),
        (58.0, &[(14.0, spec.text)]),
    ];
    for (dy, segments) in code_lines {
        let mut x = ed_rect.left() + 10.0;
        for (w, color) in segments {
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, ed_rect.top() + dy), Vec2::new(*w, 4.5)),
                CornerRadius::same(2),
                *color,
            );
            x += *w + 5.0;
        }
    }

    // Barra de status mini
    let status_rect = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 10.0), rect.max);
    painter.rect_filled(
        status_rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 6,
            se: 6,
        },
        spec.raised,
    );
}

fn section_header_with_tag(ui: &mut egui::Ui, title: &str, tag: &str) {
    ui.horizontal(|ui| {
        label(ui, title, MUTED, 11.0);
        egui::Frame::new()
            .fill(RAISED)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(4)
            .inner_margin(egui::Margin::symmetric(6, 1))
            .show(ui, |ui| {
                label(ui, tag, SECONDARY, 10.0);
            });
    });
}

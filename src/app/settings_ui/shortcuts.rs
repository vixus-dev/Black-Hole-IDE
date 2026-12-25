use super::super::BlackHoleApp;
use super::super::state::{SettingsDraft, ShortcutRecorder};
use crate::{
    settings::{ShortcutAction, ShortcutBinding},
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SURFACE, TEXT, WARNING, label,
    },
};
use eframe::egui::{self, Align, Key, Layout, RichText, Stroke, TextEdit, Vec2};

impl BlackHoleApp {
    pub(super) fn capture_shortcut_input(
        &mut self,
        ctx: &egui::Context,
        draft: &mut SettingsDraft,
        recording_action: ShortcutAction,
    ) {
        // Evita que Enter ou Espaço acionem botões em foco durante a gravação do atalho.
        ctx.memory_mut(|m| {
            if let Some(focused) = m.focused() {
                m.surrender_focus(focused);
            }
        });

        let events = ctx.input(|i| i.events.clone());
        let live_mods = ctx.input(|i| i.modifiers);
        if self.ui.shortcut_recorder.keys.is_empty() {
            self.ui.shortcut_recorder.ctrl = live_mods.ctrl || live_mods.command;
            self.ui.shortcut_recorder.shift = live_mods.shift;
            self.ui.shortcut_recorder.alt = live_mods.alt;
        }

        let mut cancel_recording = false;
        let mut any_recorded_released = false;

        for event in events {
            match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => {
                    let ctrl = modifiers.ctrl || modifiers.command;
                    if key == Key::Escape
                        && !ctrl
                        && !modifiers.shift
                        && !modifiers.alt
                        && self.ui.shortcut_recorder.keys.is_empty()
                    {
                        cancel_recording = true;
                        break;
                    }
                    if is_modifier_key(key) {
                        self.ui.shortcut_recorder.ctrl |=
                            ctrl || matches!(key, Key::ControlLeft | Key::ControlRight);
                        self.ui.shortcut_recorder.shift |=
                            modifiers.shift || matches!(key, Key::ShiftLeft | Key::ShiftRight);
                        self.ui.shortcut_recorder.alt |=
                            modifiers.alt || matches!(key, Key::AltLeft | Key::AltRight);
                        continue;
                    }
                    self.ui.shortcut_recorder.ctrl |= ctrl;
                    self.ui.shortcut_recorder.shift |= modifiers.shift;
                    self.ui.shortcut_recorder.alt |= modifiers.alt;
                    if !self.ui.shortcut_recorder.keys.contains(&key)
                        && self.ui.shortcut_recorder.keys.len() < 3
                    {
                        self.ui.shortcut_recorder.keys.push(key);
                    }
                }
                egui::Event::Key {
                    key,
                    pressed: false,
                    ..
                } => {
                    if self.ui.shortcut_recorder.keys.contains(&key) {
                        any_recorded_released = true;
                    }
                }
                egui::Event::Cut => {
                    self.ui.shortcut_recorder.ctrl = true;
                    if !self.ui.shortcut_recorder.keys.contains(&Key::X)
                        && self.ui.shortcut_recorder.keys.len() < 3
                    {
                        self.ui.shortcut_recorder.keys.push(Key::X);
                    }
                }
                egui::Event::Copy => {
                    self.ui.shortcut_recorder.ctrl = true;
                    if !self.ui.shortcut_recorder.keys.contains(&Key::C)
                        && self.ui.shortcut_recorder.keys.len() < 3
                    {
                        self.ui.shortcut_recorder.keys.push(Key::C);
                    }
                }
                egui::Event::Paste(_) => {
                    self.ui.shortcut_recorder.ctrl = true;
                    if !self.ui.shortcut_recorder.keys.contains(&Key::V)
                        && self.ui.shortcut_recorder.keys.len() < 3
                    {
                        self.ui.shortcut_recorder.keys.push(Key::V);
                    }
                }
                _ => {}
            }
        }

        if cancel_recording {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            self.ui.recording_shortcut = None;
            self.ui.shortcut_recorder = ShortcutRecorder::default();
            return;
        }

        if !self.ui.shortcut_recorder.keys.is_empty() {
            let rec = &self.ui.shortcut_recorder;
            let all_released = !ctx.input(|i| rec.keys.iter().any(|k| i.key_down(*k)));
            if any_recorded_released || all_released {
                if let Some(binding) =
                    ShortcutBinding::from_keys(rec.ctrl, rec.shift, rec.alt, &rec.keys)
                {
                    let mods = binding.modifiers();
                    ctx.input_mut(|i| {
                        for k in binding.keys() {
                            i.consume_key(mods, k);
                        }
                    });
                    draft.preferences.shortcuts.set(recording_action, binding);
                }
                self.ui.recording_shortcut = None;
                self.ui.shortcut_recorder = ShortcutRecorder::default();
            } else {
                let mods = egui::Modifiers {
                    alt: rec.alt,
                    ctrl: rec.ctrl,
                    shift: rec.shift,
                    mac_cmd: false,
                    command: rec.ctrl,
                };
                ctx.input_mut(|i| {
                    for &k in &rec.keys {
                        i.consume_key(mods, k);
                    }
                });
            }
        }
    }

    pub(super) fn settings_tab_shortcuts(&mut self, ui: &mut egui::Ui, draft: &mut SettingsDraft) {
        ui.horizontal(|ui| {
            label(ui, "Atalhos do editor e da IDE", MUTED, 12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Restaurar padrões").size(12.0).color(TEXT),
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
        ui.add_space(4.0);
        ui.add(
            TextEdit::singleline(&mut self.ui.shortcut_filter)
                .hint_text("Filtrar ação ou atalho")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);

        if let Some(recording_action) = self.ui.recording_shortcut {
            egui::Frame::new()
                .fill(ACCENT.gamma_multiply(0.16))
                .stroke(Stroke::new(1.0, ACCENT))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        label(
                            ui,
                            format!(
                                "Gravando atalho para '{}': pressione uma ou mais teclas (ex: F11, Ctrl+Enter, Ctrl+K+S) e solte. Esc cancela",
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
                    ACCENT.gamma_multiply(0.14)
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
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    let row_w = ui.available_width();
                    let reserve_w = if is_default { 116.0 } else { 192.0 };
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width((row_w - reserve_w).max(120.0));
                            ui.label(
                                RichText::new(action.title())
                                    .size(13.0)
                                    .strong()
                                    .color(TEXT),
                            );
                            ui.label(
                                RichText::new(action.description())
                                    .size(12.0)
                                    .color(SECONDARY),
                            );
                            if let Some(other) = conflict {
                                ui.label(
                                    RichText::new(format!("⚠ Conflito com '{}'", other.title()))
                                        .size(12.0)
                                        .color(WARNING),
                                );
                            }
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let pill_text = if is_recording {
                                format_live_recording_label(&self.ui.shortcut_recorder)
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
                            .fill(if is_recording { ACCENT } else { EDITOR })
                            .stroke(Stroke::new(
                                1.0,
                                if is_recording {
                                    ACCENT
                                } else {
                                    ACCENT.gamma_multiply(0.55)
                                },
                            ))
                            .corner_radius(5.0)
                            .min_size(Vec2::new(98.0, 24.0));
                            if ui
                                .add(key_btn)
                                .on_hover_text("Clique para alterar este atalho")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.ui.recording_shortcut =
                                    if is_recording { None } else { Some(action) };
                                self.ui.shortcut_recorder = ShortcutRecorder::default();
                            }

                            if !is_default
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Restaurar").size(12.0).color(SECONDARY),
                                        )
                                        .fill(RAISED)
                                        .stroke(Stroke::new(1.0, BORDER))
                                        .corner_radius(5.0)
                                        .min_size(Vec2::new(68.0, 24.0)),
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
            ui.add_space(4.0);
        }
    }
}

fn is_modifier_key(key: Key) -> bool {
    matches!(
        key,
        Key::ControlLeft
            | Key::ControlRight
            | Key::ShiftLeft
            | Key::ShiftRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

fn format_live_recording_label(rec: &ShortcutRecorder) -> String {
    if !rec.ctrl && !rec.shift && !rec.alt && rec.keys.is_empty() {
        return "Pressione teclas".to_owned();
    }
    if let Some(binding) = ShortcutBinding::from_keys(rec.ctrl, rec.shift, rec.alt, &rec.keys) {
        return format!("{}…", binding.format_label());
    }
    let mut parts = Vec::new();
    if rec.ctrl {
        parts.push("Ctrl");
    }
    if rec.shift {
        parts.push("Shift");
    }
    if rec.alt {
        parts.push("Alt");
    }
    format!("{}+…", parts.join("+"))
}

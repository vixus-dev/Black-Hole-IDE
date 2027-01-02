//! Processamento de entrada de teclado, IME/dead-keys, clipboard e ponteiro para o editor virtualizado.

use super::{
    CodeEditorEngine,
    buffer::{LineCol, next_char_boundary, prev_char_boundary},
    cursor::{CursorSelection, EditorViewKey, NavMove, word_range_at},
    highlight::CodeEditorHighlightCache,
    linked_edit::LinkedKeyAction,
};
use crate::app::{code_assist::CodeAssistState, lsp_bridge::LspBridge};
use crate::documents::Document;
use crate::settings::IdePreferences;
use eframe::egui::{self, Event, EventFilter, ImeEvent, Key, PointerButton, Pos2, Rect, Vec2};
use std::ops::Range;
use std::time::Instant;

const DOUBLE_CLICK_MAX_SECS: f64 = 0.45;
const DOUBLE_CLICK_MAX_DIST: f32 = 6.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ImePreeditState {
    pub(super) text: String,
    pub(super) active_range_chars: Option<Range<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GranularKind {
    Word,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GranularDragState {
    pub(super) kind: GranularKind,
    pub(super) anchor: CursorSelection,
    pub(super) dragged: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct CodeEditorWidgetState {
    pub(super) ime_preedit: Option<ImePreeditState>,
    pub(super) last_interaction_time: f64,
    pub(super) granular_drag: Option<GranularDragState>,
    pub(super) last_press_time: f64,
    pub(super) last_press_pos: Pos2,
    pub(super) press_streak: u8,
    pub(super) max_width_revision: u64,
    pub(super) max_width_font_bits: u32,
    pub(super) max_observed_width: f32,
    pub(super) scroll_seeded: bool,
    pub(super) linked_edit_popup_rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct EditorInputOutcome {
    pub(super) text_changed: bool,
    pub(super) cursor_moved: bool,
    pub(super) interacted: bool,
}

pub(in crate::app) fn editor_event_filter(linked_edit_active: bool) -> EventFilter {
    EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: linked_edit_active,
    }
}

pub(super) struct PointerHitGeometry {
    pub(super) canvas_top: f32,
    pub(super) top_pad: f32,
    pub(super) row_height: f32,
    pub(super) text_origin_x: f32,
    pub(super) code_viewport_rect: Rect,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_pointer(
    ui: &egui::Ui,
    response: &egui::Response,
    widget_id: egui::Id,
    view_key: EditorViewKey,
    doc: &Document,
    engine: &mut CodeEditorEngine,
    highlight_cache: &mut CodeEditorHighlightCache,
    widget_state: &mut CodeEditorWidgetState,
    code_assist: &mut CodeAssistState,
    lsp: &LspBridge,
    font_size: f32,
    geom: PointerHitGeometry,
) -> EditorInputOutcome {
    let mut outcome = EditorInputOutcome::default();
    let now_secs = ui.input(|i| i.time);
    let shift = ui.input(|i| i.modifiers.shift);
    let popup_hit = ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| {
        (engine.linked_edit_has_open_dropdown(view_key)
            && widget_state
                .linked_edit_popup_rect
                .is_some_and(|rect| rect.contains(pos)))
            || code_assist.popup.as_ref().is_some_and(|p| {
                p.view_key == view_key
                    && (p.popup_rect.is_some_and(|r| r.contains(pos))
                        || p.docs_rect.is_some_and(|r| r.contains(pos)))
            })
    });
    let primary_pressed =
        !popup_hit && response.hovered() && ui.input(|i| i.pointer.primary_pressed());
    let is_dragging = !popup_hit
        && (ui.is_being_dragged(widget_id) || response.dragged_by(PointerButton::Primary));

    if primary_pressed && let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
        code_assist.on_cursor_navigated(view_key, lsp);
        response.request_focus();
        widget_state.ime_preedit = None;
        outcome.interacted = true;
        outcome.cursor_moved = true;

        let within_streak = (now_secs - widget_state.last_press_time) <= DOUBLE_CLICK_MAX_SECS
            && pos.distance(widget_state.last_press_pos) <= DOUBLE_CLICK_MAX_DIST;
        widget_state.press_streak = if within_streak {
            (widget_state.press_streak % 3) + 1
        } else {
            1
        };
        widget_state.last_press_time = now_secs;
        widget_state.last_press_pos = pos;

        let byte_offset =
            pointer_pos_to_byte(ui, doc, engine, highlight_cache, font_size, &geom, pos);
        if shift {
            widget_state.granular_drag = None;
            let anchor = engine.view_mut(view_key, doc).selection.anchor;
            engine.set_cursor(view_key, doc, CursorSelection::new(anchor, byte_offset));
        } else {
            match widget_state.press_streak {
                2 => {
                    engine.select_word_at(view_key, doc, byte_offset);
                    let sel = engine.view_mut(view_key, doc).selection;
                    widget_state.granular_drag = Some(GranularDragState {
                        kind: GranularKind::Word,
                        anchor: sel,
                        dragged: false,
                    });
                }
                3 => {
                    engine.select_line_at(view_key, doc, byte_offset);
                    let sel = engine.view_mut(view_key, doc).selection;
                    widget_state.granular_drag = Some(GranularDragState {
                        kind: GranularKind::Line,
                        anchor: sel,
                        dragged: false,
                    });
                }
                _ => {
                    widget_state.granular_drag = None;
                    engine.set_cursor(view_key, doc, CursorSelection::collapsed(byte_offset));
                }
            }
        }
    } else if is_dragging && let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
        widget_state.ime_preedit = None;
        outcome.interacted = true;
        outcome.cursor_moved = true;

        let drag_byte =
            pointer_pos_to_byte(ui, doc, engine, highlight_cache, font_size, &geom, pos);
        if let Some(mut granular) = widget_state.granular_drag {
            granular.dragged = true;
            widget_state.granular_drag = Some(granular);
            let unit_range = match granular.kind {
                GranularKind::Word => word_range_at(&doc.text, drag_byte),
                GranularKind::Line => {
                    let index = engine.ensure_doc_index(doc);
                    let line = index.line_at_byte(drag_byte);
                    index.line_full_range(&doc.text, line).unwrap_or(0..0)
                }
            };
            let new_sel = extend_granular_selection(granular.anchor, unit_range);
            engine.set_cursor(view_key, doc, new_sel);
        } else {
            let anchor = engine.view_mut(view_key, doc).selection.anchor;
            engine.set_cursor(view_key, doc, CursorSelection::new(anchor, drag_byte));
        }

        let delta = auto_scroll_delta(geom.code_viewport_rect, pos);
        if delta != Vec2::ZERO {
            ui.scroll_with_delta(delta);
            ui.ctx().request_repaint();
        }
    } else if !shift
        && widget_state
            .granular_drag
            .is_none_or(|granular| !granular.dragged)
        && (response.triple_clicked() || response.double_clicked())
        && let Some(pos) = response.interact_pointer_pos()
    {
        response.request_focus();
        widget_state.ime_preedit = None;
        outcome.interacted = true;
        outcome.cursor_moved = true;
        let byte_offset =
            pointer_pos_to_byte(ui, doc, engine, highlight_cache, font_size, &geom, pos);
        if response.triple_clicked() {
            engine.select_line_at(view_key, doc, byte_offset);
        } else {
            engine.select_word_at(view_key, doc, byte_offset);
        }
    }

    if !is_dragging && !ui.input(|i| i.pointer.primary_down()) {
        widget_state.granular_drag = None;
    }

    outcome
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_keyboard_and_ime(
    ui: &egui::Ui,
    widget_id: egui::Id,
    view_key: EditorViewKey,
    doc: &mut Document,
    engine: &mut CodeEditorEngine,
    highlight_cache: &mut CodeEditorHighlightCache,
    widget_state: &mut CodeEditorWidgetState,
    code_assist: &mut CodeAssistState,
    lsp: &LspBridge,
    preferences: &IdePreferences,
    font_size: f32,
    viewport_lines: usize,
) -> EditorInputOutcome {
    let mut outcome = EditorInputOutcome::default();
    if !ui.memory(|mem| mem.has_focus(widget_id)) {
        widget_state.ime_preedit = None;
        return outcome;
    }

    let filter = editor_event_filter(
        engine.has_linked_edit(view_key) || code_assist.has_open_popup(view_key),
    );
    ui.memory_mut(|mem| mem.set_focus_lock_filter(widget_id, filter));

    let owns_ime = ui.memory(|mem| mem.owns_ime_events(widget_id));
    if !owns_ime {
        widget_state.ime_preedit = None;
    }

    let events = ui.input(|i| i.filtered_events(&filter));
    let now_secs = ui.input(|i| i.time);
    let now = Instant::now();

    for event in &events {
        match event {
            Event::Copy => {
                if let Some(selected) = engine.selected_text(view_key, doc) {
                    ui.copy_text(selected.to_owned());
                    outcome.interacted = true;
                }
            }
            Event::Cut => {
                widget_state.ime_preedit = None;
                code_assist.close(lsp);
                if let Some(selected) = engine.selected_text(view_key, doc) {
                    ui.copy_text(selected.to_owned());
                    if engine.replace_selection(view_key, doc, "", false, now) {
                        outcome.text_changed = true;
                        outcome.cursor_moved = true;
                        outcome.interacted = true;
                    }
                }
            }
            Event::Paste(text) => {
                widget_state.ime_preedit = None;
                code_assist.close(lsp);
                if !text.is_empty() && engine.replace_selection(view_key, doc, text, false, now) {
                    outcome.text_changed = true;
                    outcome.cursor_moved = true;
                    outcome.interacted = true;
                }
            }
            Event::Text(text) => {
                if !text.is_empty()
                    && text != "\n"
                    && text != "\r"
                    && !text.chars().all(char::is_control)
                {
                    widget_state.ime_preedit = None;
                    if engine.insert_text(view_key, doc, text, now) {
                        code_assist.on_text_inserted(
                            view_key,
                            doc,
                            engine,
                            lsp,
                            preferences,
                            text,
                            now_secs,
                        );
                        outcome.text_changed = true;
                        outcome.cursor_moved = true;
                        outcome.interacted = true;
                    }
                }
            }
            Event::Ime(ime_event) if owns_ime => {
                let before_text_changed = outcome.text_changed;
                apply_ime_event(
                    ime_event,
                    view_key,
                    doc,
                    engine,
                    widget_state,
                    now,
                    &mut outcome,
                );
                if !before_text_changed
                    && outcome.text_changed
                    && let ImeEvent::Commit(committed) = ime_event
                {
                    code_assist.on_text_inserted(
                        view_key,
                        doc,
                        engine,
                        lsp,
                        preferences,
                        committed,
                        now_secs,
                    );
                }
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                apply_key_press(
                    *key,
                    *modifiers,
                    view_key,
                    doc,
                    engine,
                    widget_state,
                    code_assist,
                    lsp,
                    preferences,
                    viewport_lines,
                    now,
                    &mut outcome,
                );
            }
            _ => {}
        }
    }

    let updated_filter = editor_event_filter(
        engine.has_linked_edit(view_key) || code_assist.has_open_popup(view_key),
    );
    ui.memory_mut(|mem| mem.set_focus_lock_filter(widget_id, updated_filter));

    if outcome.text_changed
        && let Some(edited_line) = engine.take_last_edit_line(doc)
    {
        let ppp = ui.ctx().pixels_per_point();
        let line_index = engine.ensure_doc_index(doc);
        highlight_cache.invalidate_from_line(doc, line_index, edited_line, font_size, ppp);
        ui.ctx().request_repaint();
    }

    outcome
}

fn apply_ime_event(
    ime_event: &ImeEvent,
    view_key: EditorViewKey,
    doc: &mut Document,
    engine: &mut CodeEditorEngine,
    widget_state: &mut CodeEditorWidgetState,
    now: Instant,
    outcome: &mut EditorInputOutcome,
) {
    match ime_event {
        #[expect(deprecated)]
        ImeEvent::Enabled | ImeEvent::Disabled => {}
        ImeEvent::Preedit {
            text,
            active_range_chars,
        } => {
            if text.is_empty() {
                if widget_state.ime_preedit.take().is_some() {
                    outcome.interacted = true;
                }
            } else if text != "\n" && text != "\r" {
                widget_state.ime_preedit = Some(ImePreeditState {
                    text: text.clone(),
                    active_range_chars: active_range_chars.clone(),
                });
                outcome.interacted = true;
                outcome.cursor_moved = true;
            }
        }
        ImeEvent::Commit(text) => {
            let was_composing = widget_state.ime_preedit.take().is_some();
            if text.is_empty() {
                if was_composing {
                    outcome.interacted = true;
                }
            } else if text != "\n" && text != "\r" && engine.insert_text(view_key, doc, text, now) {
                outcome.text_changed = true;
                outcome.cursor_moved = true;
                outcome.interacted = true;
            }
        }
        ImeEvent::DeleteSurrounding {
            before_chars,
            after_chars,
        } => {
            widget_state.ime_preedit = None;
            if delete_surrounding(view_key, doc, engine, *before_chars, *after_chars, now) {
                outcome.text_changed = true;
                outcome.cursor_moved = true;
                outcome.interacted = true;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_key_press(
    key: Key,
    modifiers: egui::Modifiers,
    view_key: EditorViewKey,
    doc: &mut Document,
    engine: &mut CodeEditorEngine,
    widget_state: &mut CodeEditorWidgetState,
    code_assist: &mut CodeAssistState,
    lsp: &LspBridge,
    preferences: &IdePreferences,
    viewport_lines: usize,
    now: Instant,
    outcome: &mut EditorInputOutcome,
) {
    let cmd = modifiers.command || modifiers.ctrl;
    let shift = modifiers.shift;
    let alt = modifiers.alt;

    if cmd
        && !alt
        && !shift
        && matches!(key, Key::Tab | Key::Enter)
        && code_assist.has_open_popup(view_key)
    {
        let assist_res = code_assist.handle_key_press(
            key,
            shift,
            true,
            view_key,
            doc,
            engine,
            lsp,
            preferences,
            now,
        );
        if assist_res.handled {
            widget_state.ime_preedit = None;
            outcome.text_changed |= assist_res.text_changed;
            outcome.cursor_moved |= assist_res.cursor_moved;
            outcome.interacted = true;
            return;
        }
    }

    if cmd && !alt {
        let mut navigated = false;
        let edited = match key {
            Key::A if !shift => {
                engine.select_all(view_key, doc);
                navigated = true;
                false
            }
            Key::Z if !shift => engine.undo(view_key, doc),
            Key::Y if !shift => engine.redo(view_key, doc),
            Key::Z if shift => engine.redo(view_key, doc),
            Key::ArrowLeft => {
                engine.navigate(view_key, doc, NavMove::WordLeft { extend: shift });
                navigated = true;
                false
            }
            Key::ArrowRight => {
                engine.navigate(view_key, doc, NavMove::WordRight { extend: shift });
                navigated = true;
                false
            }
            Key::Home => {
                engine.navigate(view_key, doc, NavMove::DocStart { extend: shift });
                navigated = true;
                false
            }
            Key::End => {
                engine.navigate(view_key, doc, NavMove::DocEnd { extend: shift });
                navigated = true;
                false
            }
            Key::Backspace => engine.delete_word_backward(view_key, doc, now),
            Key::Delete => engine.delete_word_forward(view_key, doc, now),
            _ => false,
        };
        if navigated || edited {
            code_assist.close(lsp);
            widget_state.ime_preedit = None;
            outcome.text_changed |= edited;
            outcome.cursor_moved = true;
            outcome.interacted = true;
        }
        return;
    }

    if cmd || alt {
        return;
    }

    let assist_res = code_assist.handle_key_press(
        key,
        shift,
        cmd,
        view_key,
        doc,
        engine,
        lsp,
        preferences,
        now,
    );
    if assist_res.handled {
        widget_state.ime_preedit = None;
        outcome.text_changed |= assist_res.text_changed;
        outcome.cursor_moved |= assist_res.cursor_moved;
        outcome.interacted = true;
        return;
    }

    let linked_action = match (key, shift) {
        (Key::ArrowUp, false) => Some(LinkedKeyAction::DropdownUp),
        (Key::ArrowDown, false) => Some(LinkedKeyAction::DropdownDown),
        (Key::Escape, false) => Some(LinkedKeyAction::Escape),
        (Key::Enter, false) => Some(LinkedKeyAction::Enter),
        (Key::Tab, false) => Some(LinkedKeyAction::Tab),
        (Key::Tab, true) => Some(LinkedKeyAction::ShiftTab),
        _ => None,
    };
    if let Some(action) = linked_action {
        let res = engine.handle_linked_key_action(view_key, doc, action, now);
        if res.handled {
            widget_state.ime_preedit = None;
            outcome.text_changed |= res.text_changed;
            outcome.cursor_moved |= res.cursor_moved;
            outcome.interacted = true;
            return;
        }
    }

    let mov = match key {
        Key::ArrowLeft => Some(NavMove::Left { extend: shift }),
        Key::ArrowRight => Some(NavMove::Right { extend: shift }),
        Key::ArrowUp => Some(NavMove::Up { extend: shift }),
        Key::ArrowDown => Some(NavMove::Down { extend: shift }),
        Key::Home => Some(NavMove::Home {
            extend: shift,
            smart: true,
        }),
        Key::End => Some(NavMove::End { extend: shift }),
        Key::PageUp => Some(NavMove::PageUp {
            extend: shift,
            viewport_lines,
        }),
        Key::PageDown => Some(NavMove::PageDown {
            extend: shift,
            viewport_lines,
        }),
        _ => None,
    };
    if let Some(mov) = mov {
        code_assist.on_cursor_navigated(view_key, lsp);
        widget_state.ime_preedit = None;
        engine.navigate(view_key, doc, mov);
        outcome.cursor_moved = true;
        outcome.interacted = true;
        return;
    }

    let edited = match key {
        Key::Backspace => {
            widget_state.ime_preedit = None;
            let changed = engine.backspace(view_key, doc, now);
            if changed {
                code_assist.on_backspace_or_delete(view_key, doc, engine, lsp, preferences);
            }
            changed
        }
        Key::Delete => {
            widget_state.ime_preedit = None;
            let changed = engine.delete(view_key, doc, now);
            if changed {
                code_assist.on_backspace_or_delete(view_key, doc, engine, lsp, preferences);
            }
            changed
        }
        Key::Enter => {
            widget_state.ime_preedit = None;
            engine.insert_newline(view_key, doc, now)
        }
        Key::Tab => {
            widget_state.ime_preedit = None;
            if shift {
                engine.unindent(view_key, doc, now)
            } else if engine.try_expand_prefix_with_tab(
                view_key,
                doc,
                preferences.expand_prefix_with_tab,
                now,
            ) {
                true
            } else {
                engine.indent(view_key, doc, now)
            }
        }
        _ => false,
    };
    if edited {
        outcome.text_changed = true;
        outcome.cursor_moved = true;
        outcome.interacted = true;
    }
}

fn delete_surrounding(
    view_key: EditorViewKey,
    doc: &mut Document,
    engine: &mut CodeEditorEngine,
    before_chars: usize,
    after_chars: usize,
    now: Instant,
) -> bool {
    let sel = engine.view_mut(view_key, doc).selection;
    let mut start = sel.start();
    for _ in 0..before_chars {
        let prev = prev_char_boundary(&doc.text, start);
        if prev == start {
            break;
        }
        start = prev;
    }
    let mut end = sel.end();
    for _ in 0..after_chars {
        let next = next_char_boundary(&doc.text, end);
        if next == end {
            break;
        }
        end = next;
    }
    if start >= end {
        return false;
    }
    engine.set_cursor(view_key, doc, CursorSelection::new(start, end));
    engine.replace_selection(view_key, doc, "", false, now)
}

fn pointer_pos_to_byte(
    ui: &egui::Ui,
    doc: &Document,
    engine: &mut CodeEditorEngine,
    highlight_cache: &mut CodeEditorHighlightCache,
    font_size: f32,
    geom: &PointerHitGeometry,
    pos: Pos2,
) -> usize {
    let line_count = engine.ensure_doc_index(doc).line_count().max(1);
    let raw_line = ((pos.y - geom.canvas_top - geom.top_pad) / geom.row_height).floor();
    let line_idx = if raw_line <= 0.0 {
        0
    } else {
        (raw_line as usize).min(line_count - 1)
    };
    let col = if pos.x < geom.code_viewport_rect.left() {
        0
    } else {
        let local_x = (pos.x - geom.text_origin_x).max(0.0);
        let line_index = engine.ensure_doc_index(doc);
        let galley = highlight_cache.line_galley(ui, doc, line_index, line_idx, font_size);
        galley
            .cursor_from_pos(Vec2::new(local_x, geom.row_height * 0.5))
            .index
            .0
    };
    engine
        .ensure_doc_index(doc)
        .line_col_to_byte(&doc.text, LineCol::new(line_idx, col))
}

fn extend_granular_selection(anchor: CursorSelection, unit_range: Range<usize>) -> CursorSelection {
    let anchor_start = anchor.start();
    let anchor_end = anchor.end();
    if unit_range.start < anchor_start {
        CursorSelection::new(anchor_end, unit_range.start)
    } else {
        CursorSelection::new(anchor_start, unit_range.end.max(anchor_end))
    }
}

fn auto_scroll_delta(viewport: Rect, pointer_pos: Pos2) -> Vec2 {
    let dx = if pointer_pos.x < viewport.left() {
        (viewport.left() - pointer_pos.x).clamp(4.0, 48.0)
    } else if pointer_pos.x > viewport.right() {
        -((pointer_pos.x - viewport.right()).clamp(4.0, 48.0))
    } else {
        0.0
    };
    let dy = if pointer_pos.y < viewport.top() {
        (viewport.top() - pointer_pos.y).clamp(4.0, 48.0)
    } else if pointer_pos.y > viewport.bottom() {
        -((pointer_pos.y - viewport.bottom()).clamp(4.0, 48.0))
    } else {
        0.0
    };
    Vec2::new(dx, dy)
}

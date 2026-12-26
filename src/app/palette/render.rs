use super::super::BlackHoleApp;
use super::preview::push_preview_cache;
use super::search::{build_highlighted_job, build_palette_results, truncate_left_for_width};
use super::types::{PaletteResultItem, PaletteSection, SearchScope, SearchScopeMode};
use crate::{
    icons,
    theme::{ACCENT, BORDER, MUTED, RAISED, SECONDARY, SURFACE, TEXT, label},
};
use eframe::egui::{self, Color32, FontId, Key, Sense, Stroke, TextEdit, Vec2};

impl BlackHoleApp {
    pub(in crate::app) fn open_palette(&mut self) {
        self.ui.palette_open = true;
        self.ui.palette_focus = true;
        self.ui.palette.reset_on_open();
    }

    pub(in crate::app) fn palette_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.palette_open {
            if self.ui.palette.index.is_some()
                || self.ui.palette.symbol_rx.is_some()
                || self.ui.palette.preview_rx.is_some()
            {
                self.ui.palette.invalidate();
            }
            return;
        }

        let next_scope = ctx.input_mut(|i| {
            i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::CTRL,
                Key::Plus,
            )) || i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::CTRL,
                Key::Equals,
            )) || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Plus)
                || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Equals)
        });
        let prev_scope = ctx.input_mut(|i| {
            i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::CTRL,
                Key::Minus,
            )) || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Key::Minus)
        });
        if next_scope {
            self.ui.search_scope_mode = self.ui.search_scope_mode.next();
            self.ui.palette_focus = true;
        } else if prev_scope {
            self.ui.search_scope_mode = self.ui.search_scope_mode.prev();
            self.ui.palette_focus = true;
        }

        if self.ui.palette.last_scope_mode != self.ui.search_scope_mode {
            self.ui.palette.last_scope_mode = self.ui.search_scope_mode;
            self.ui.palette.invalidate();
            self.ui.palette.selected_idx = 0;
            self.ui.palette.scroll_to_selected = true;
        }
        if self.ui.palette.index.is_none() {
            self.start_palette_index(ctx);
        }

        // Drena resultados assíncronos de símbolos e prévia sem travar a UI
        let current_gen = self.ui.palette.generation;
        if let Some(rx) = self.ui.palette.symbol_rx.as_ref() {
            let mut updated = false;
            while let Ok(batch) = rx.try_recv() {
                if batch.generation != current_gen {
                    continue;
                }
                if let Some(index) = self.ui.palette.index.as_mut() {
                    for (file_idx, line) in batch.primary_class_lines {
                        if let Some(file) = index.files.get_mut(file_idx)
                            && file.primary_class_line.is_none()
                        {
                            file.primary_class_line = Some(line);
                        }
                    }
                    index.symbols.extend(batch.symbols);
                    updated = true;
                }
            }
            if updated {
                self.ui.palette.index_rev = self.ui.palette.index_rev.wrapping_add(1);
            }
        }
        if let Some(rx) = self.ui.palette.preview_rx.as_ref() {
            while let Ok((gen_id, file_idx, content)) = rx.try_recv() {
                if gen_id != current_gen {
                    continue;
                }
                if self.ui.palette.inflight_preview == Some((gen_id, file_idx)) {
                    self.ui.palette.inflight_preview = None;
                }
                push_preview_cache(&mut self.ui.palette.preview_cache, file_idx, content);
            }
        }

        if self.ui.palette.last_query != self.ui.query {
            self.ui.palette.last_query = self.ui.query.clone();
            self.ui.palette.selected_idx = 0;
            self.ui.palette.scroll_to_selected = true;
        }

        if (self.ui.palette.cached_rev != self.ui.palette.index_rev
            || self.ui.palette.cached_query != self.ui.query)
            && let Some(index) = self.ui.palette.index.as_ref()
        {
            self.ui.palette.cached_results = build_palette_results(index, &self.ui.query);
            self.ui.palette.cached_query = self.ui.query.clone();
            self.ui.palette.cached_rev = self.ui.palette.index_rev;
        }
        let results = self.ui.palette.cached_results.clone();

        if results.is_empty() {
            self.ui.palette.selected_idx = 0;
        } else if self.ui.palette.selected_idx >= results.len() {
            self.ui.palette.selected_idx = results.len() - 1;
        }

        let move_down = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown));
        let move_up = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp));
        let enter_pressed = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));

        if !results.is_empty() {
            if move_down {
                self.ui.palette.selected_idx = (self.ui.palette.selected_idx + 1) % results.len();
                self.ui.palette.scroll_to_selected = true;
                self.ui.palette_focus = true;
            } else if move_up {
                self.ui.palette.selected_idx = if self.ui.palette.selected_idx == 0 {
                    results.len() - 1
                } else {
                    self.ui.palette.selected_idx - 1
                };
                self.ui.palette.scroll_to_selected = true;
                self.ui.palette_focus = true;
            }
        }

        let current_pointer = ctx.input(|i| i.pointer.hover_pos());
        let pointer_moved = match (self.ui.palette.last_pointer_pos, current_pointer) {
            (Some(prev), Some(curr)) => prev.distance(curr) > 0.5,
            (None, Some(_)) => true,
            _ => false,
        };
        if let Some(pos) = current_pointer {
            self.ui.palette.last_pointer_pos = Some(pos);
        }

        let scope_label = self
            .ui
            .palette
            .index
            .as_ref()
            .map(|idx| idx.scope.label())
            .unwrap_or_default();
        let no_cluster_message = self
            .ui
            .palette
            .index
            .as_ref()
            .and_then(|idx| match idx.scope {
                SearchScope::NoCluster { message } => Some(message),
                _ => None,
            });

        let viewport_w = ctx.input(|i| i.content_rect().width());
        let window_w = (viewport_w - 48.).clamp(520., 900.);
        let list_h = 352.;

        let mut open = self.ui.palette_open;
        let mut chosen_result: Option<PaletteResultItem> = if enter_pressed && !results.is_empty() {
            Some(results[self.ui.palette.selected_idx].clone())
        } else {
            None
        };
        let mut hovered_idx: Option<usize> = None;
        let mut clicked_scope_mode: Option<SearchScopeMode> = None;

        egui::Window::new("Ir para arquivo")
            .id(egui::Id::unique("palette"))
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(window_w, 460.))
            .anchor(egui::Align2::CENTER_TOP, [0., 76.])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let badge_est_w =
                        (scope_label.chars().count() as f32 * 6.5 + 24.).clamp(120., 230.);
                    let response = ui.add(
                        TextEdit::singleline(&mut self.ui.query)
                            .hint_text("Buscar arquivo, classe, método ou variável…")
                            .desired_width((ui.available_width() - badge_est_w - 10.).max(180.)),
                    );
                    if self.ui.palette_focus {
                        response.request_focus();
                        self.ui.palette_focus = false;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::Frame::new()
                            .fill(RAISED)
                            .stroke(Stroke::new(1., BORDER))
                            .corner_radius(4)
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(truncate_left_for_width(&scope_label, 30))
                                        .font(FontId::monospace(11.0))
                                        .color(SECONDARY),
                                );
                            });
                    });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);

                let total_w = ui.available_width();
                let left_w = (total_w * 0.45).clamp(220., 400.);
                let right_w = (total_w - left_w - 8.).max(220.);
                let selected_idx = self.ui.palette.selected_idx;
                let scroll_to_selected = self.ui.palette.scroll_to_selected;

                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, list_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("palette-results-scroll")
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.;
                                    if results.is_empty() {
                                        ui.add_space(12.0);
                                        if let Some(msg) = no_cluster_message {
                                            label(ui, msg, SECONDARY, 12.0);
                                            ui.add_space(4.0);
                                            label(
                                                ui,
                                                "Use Ctrl+ / Ctrl- ou o seletor abaixo para alternar o escopo",
                                                MUTED,
                                                11.0,
                                            );
                                        } else {
                                            label(
                                                ui,
                                                "Nenhum arquivo ou símbolo encontrado neste escopo",
                                                MUTED,
                                                12.0,
                                            );
                                        }
                                        return;
                                    }

                                    let mut current_section: Option<PaletteSection> = None;
                                    for (idx, item) in results.iter().enumerate() {
                                        if current_section != Some(item.section) {
                                            if current_section.is_some() {
                                                ui.add_space(8.0);
                                            }
                                            current_section = Some(item.section);
                                            label(ui, item.section.header(), MUTED, 12.0);
                                            ui.add_space(4.0);
                                        }

                                        let is_selected = idx == selected_idx;
                                        let row_h = if item.subtitle.is_empty() { 26. } else { 38. };
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), row_h),
                                            Sense::click(),
                                        );
                                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                                        if pointer_moved && resp.hovered() {
                                            hovered_idx = Some(idx);
                                        }
                                        if scroll_to_selected && is_selected {
                                            resp.scroll_to_me(Some(egui::Align::Center));
                                        }

                                        let fill = if is_selected {
                                            ACCENT.gamma_multiply(0.18)
                                        } else if resp.hovered() {
                                            RAISED.gamma_multiply(0.75)
                                        } else {
                                            Color32::TRANSPARENT
                                        };
                                        let stroke = if is_selected {
                                            Stroke::new(1., ACCENT.gamma_multiply(0.75))
                                        } else {
                                            Stroke::NONE
                                        };
                                        ui.painter().rect(
                                            rect,
                                            5.0,
                                            fill,
                                            stroke,
                                            egui::StrokeKind::Inside,
                                        );

                                        let icon_rect = egui::Rect::from_center_size(
                                            egui::pos2(rect.left() + 14., rect.center().y),
                                            Vec2::splat(15.),
                                        );
                                        icons::draw(
                                            ui.painter(),
                                            icon_rect,
                                            item.icon,
                                            item.icon_color,
                                        );

                                        let text_left = icon_rect.right() + 8.;
                                        let badge_w = item
                                            .badge
                                            .as_ref()
                                            .map(|b| (b.chars().count() as f32 * 6.8 + 16.).min(120.))
                                            .unwrap_or(0.);
                                        let text_max_w =
                                            (rect.right() - text_left - badge_w - 8.).max(60.);

                                        let title_job = build_highlighted_job(
                                            &item.title,
                                            &item.match_positions,
                                            FontId::proportional(13.),
                                            if is_selected { TEXT } else { SECONDARY },
                                            ACCENT,
                                        );
                                        let title_galley = ui.fonts_mut(|f| f.layout_job(title_job));
                                        let title_y = if item.subtitle.is_empty() {
                                            rect.center().y - title_galley.size().y * 0.5
                                        } else {
                                            rect.top() + 4.
                                        };
                                        ui.painter()
                                            .with_clip_rect(egui::Rect::from_min_max(
                                                egui::pos2(text_left, rect.top()),
                                                egui::pos2(text_left + text_max_w, rect.bottom()),
                                            ))
                                            .galley(egui::pos2(text_left, title_y), title_galley, TEXT);

                                        if !item.subtitle.is_empty() {
                                            let sub_text = truncate_left_for_width(
                                                &item.subtitle,
                                                (text_max_w / 6.2).floor().max(12.) as usize,
                                            );
                                            let sub_galley = ui.fonts_mut(|f| {
                                                f.layout_no_wrap(
                                                    sub_text,
                                                    FontId::proportional(11.),
                                                    if is_selected { SECONDARY } else { MUTED },
                                                )
                                            });
                                            ui.painter()
                                                .with_clip_rect(egui::Rect::from_min_max(
                                                    egui::pos2(text_left, rect.top()),
                                                    egui::pos2(text_left + text_max_w, rect.bottom()),
                                                ))
                                                .galley(
                                                    egui::pos2(
                                                        text_left,
                                                        rect.bottom() - sub_galley.size().y - 4.,
                                                    ),
                                                    sub_galley,
                                                    MUTED,
                                                );
                                        }

                                        if let Some(badge) = &item.badge {
                                            let badge_galley = ui.fonts_mut(|f| {
                                                f.layout_no_wrap(
                                                    badge.clone(),
                                                    FontId::proportional(10.5),
                                                    SECONDARY,
                                                )
                                            });
                                            ui.painter().galley(
                                                egui::pos2(
                                                    rect.right() - badge_galley.size().x - 8.,
                                                    rect.top() + 6.,
                                                ),
                                                badge_galley,
                                                SECONDARY,
                                            );
                                        }

                                        if resp.clicked() {
                                            chosen_result = Some(item.clone());
                                        }
                                    }
                                });
                        },
                    );

                    ui.add_space(8.);

                    let preview_idx = hovered_idx.unwrap_or(selected_idx);
                    let preview_item = results.get(preview_idx).cloned();
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, list_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            self.render_preview_pane(ui, right_w, list_h, preview_item.as_ref());
                        },
                    );
                });

                ui.add_space(4.0);
                ui.separator();
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(SURFACE)
                        .stroke(Stroke::new(1., BORDER))
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(4, 2))
                        .show(ui, |ui| {
                            ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                            ui.spacing_mut().interact_size.y = 18.0;
                            ui.spacing_mut().item_spacing.x = 4.0;
                            label(ui, "<", MUTED, 11.);
                            for (idx, mode) in SearchScopeMode::ALL.iter().copied().enumerate() {
                                if idx > 0 {
                                    label(ui, "/", MUTED, 11.);
                                }
                                let selected = self.ui.search_scope_mode == mode;
                                let btn = egui::Button::new(
                                    egui::RichText::new(mode.label())
                                        .size(11.0)
                                        .color(if selected { ACCENT } else { SECONDARY }),
                                )
                                .fill(if selected {
                                    RAISED
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(if selected {
                                    Stroke::new(1., ACCENT.gamma_multiply(0.6))
                                } else {
                                    Stroke::NONE
                                })
                                .corner_radius(4.0)
                                .min_size(Vec2::new(0., 18.));
                                let resp = ui
                                    .add(btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "Buscar em: {}\nClique para selecionar ou use Ctrl+ / Ctrl-",
                                        mode.description()
                                    ));
                                if resp.clicked() {
                                    clicked_scope_mode = Some(mode);
                                }
                            }
                            label(ui, ">", MUTED, 11.);
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        label(
                            ui,
                            "Ctrl+/- escopo · ↑↓ navegar · Enter abrir · Esc fechar",
                            MUTED,
                            11.,
                        );
                    });
                });
            });

        self.ui.palette.scroll_to_selected = false;
        if let Some(idx) = hovered_idx {
            self.ui.palette.selected_idx = idx;
        }
        if let Some(mode) = clicked_scope_mode
            && mode != self.ui.search_scope_mode
        {
            self.ui.search_scope_mode = mode;
            self.ui.palette_focus = true;
            ctx.request_repaint();
        }
        self.ui.palette_open = open;

        if let Some(item) = chosen_result {
            self.activate_palette_item(&item);
            self.ui.palette_open = false;
        }
    }
}

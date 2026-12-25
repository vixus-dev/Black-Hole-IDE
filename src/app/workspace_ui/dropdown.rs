use super::super::BlackHoleApp;
use crate::icons::{self, Icon};
use crate::theme::{
    self, ACCENT, CANVAS, GLASS_POPUP_HIGHLIGHT, GLASS_POPUP_HOVER, GLASS_POPUP_SEPARATOR, MUTED,
    SECONDARY, SUCCESS, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, FontId, Layout, RichText, Sense, Stroke, Vec2};

impl BlackHoleApp {
    pub(in crate::app) fn open_workspace_dropdown(&mut self, anchor: egui::Rect) {
        self.refresh_workspace_summaries();
        self.explorer.context_menu = None;
        self.workspace.dropdown_anchor = Some(anchor);
        self.workspace.dropdown_just_opened = true;
        self.workspace.dropdown_confirm_id = None;
        #[cfg(test)]
        {
            self.workspace.dropdown_confirm_rect = None;
        }
        self.workspace.dropdown_open = true;
    }

    pub(in crate::app) fn close_workspace_dropdown(&mut self) {
        self.workspace.dropdown_open = false;
        self.workspace.dropdown_just_opened = false;
        self.workspace.dropdown_confirm_id = None;
        #[cfg(test)]
        {
            self.workspace.dropdown_confirm_rect = None;
        }
    }

    pub(in crate::app) fn confirm_pending_workspace_switch(
        &mut self,
        target_id: &str,
        save_dirty: bool,
    ) {
        if save_dirty {
            let dirty_ids: Vec<u64> = self
                .editor
                .documents
                .iter()
                .filter(|d| d.is_dirty())
                .map(|d| d.id)
                .collect();
            for doc_id in dirty_ids {
                if !self.save_document(doc_id, false) {
                    return;
                }
            }
        }
        self.workspace.pending_switch = None;
        if let Err(error) = self.switch_workspace(target_id) {
            self.failure(error);
        }
    }

    pub(in crate::app) fn workspace_dropdown_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.dropdown_open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let dropdown_w = 248.0_f32.min((viewport.width() - 16.0).max(180.0));
        let anchor = self.workspace.dropdown_anchor.unwrap_or_else(|| {
            egui::Rect::from_min_size(egui::pos2(68.0, 17.0), Vec2::new(150.0, 30.0))
        });
        let max_list_h = (viewport.height() - anchor.bottom() - 88.0).clamp(110.0, 260.0);
        let pos_x = anchor.left().clamp(
            viewport.left() + 8.0,
            (viewport.right() - dropdown_w - 8.0).max(8.0),
        );
        let pos_y = (anchor.bottom() + 4.0)
            .clamp(viewport.top() + 8.0, (viewport.bottom() - 120.0).max(8.0));

        let summaries = self.workspace.summaries.clone();
        let active_id = self.workspace.active.as_ref().map(|m| m.id.clone());
        let pending_confirm_id = self.workspace.dropdown_confirm_id.clone();

        enum DropdownAction {
            SelectForConfirm(String),
            ConfirmSwitch { id: String, name: String },
            KeepActive,
            Manage,
        }
        let mut chosen: Option<DropdownAction> = None;
        #[cfg(test)]
        let mut recorded_confirm_rect: Option<egui::Rect> = None;

        let area = egui::Area::new(egui::Id::unique("workspace-dropdown"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(pos_x, pos_y))
            .interactable(true)
            .show(ctx, |ui| {
                theme::context_menu_frame().show(ui, |ui| {
                    ui.set_width(dropdown_w);
                    ui.spacing_mut().item_spacing.y = 2.0;

                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 18.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add_space(8.0);
                            label(ui, "Workspaces", MUTED, 12.0);
                        },
                    );
                    ui.add_space(2.0);

                    if summaries.is_empty() {
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Nenhum workspace salvo")
                                    .size(12.0)
                                    .color(MUTED),
                            );
                        });
                        ui.add_space(4.0);
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("workspace-dropdown-scroll")
                            .max_height(max_list_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for summary in &summaries {
                                    let is_active =
                                        active_id.as_deref() == Some(summary.id.as_str());
                                    let is_pending_confirm = !is_active
                                        && pending_confirm_id.as_deref()
                                            == Some(summary.id.as_str());
                                    let row_h = 30.0;
                                    let row_w = ui.available_width().max(120.0);
                                    let (row_rect, _) = ui.allocate_exact_size(
                                        Vec2::new(row_w, row_h),
                                        Sense::hover(),
                                    );

                                    let confirm_rect = egui::Rect::from_center_size(
                                        egui::pos2(row_rect.left() + 16.0, row_rect.center().y),
                                        Vec2::new(22.0, 22.0),
                                    );
                                    #[cfg(test)]
                                    if is_pending_confirm {
                                        recorded_confirm_rect = Some(confirm_rect);
                                    }
                                    let (confirm_resp, row_resp) = if is_pending_confirm {
                                        let confirm_resp = ui
                                            .interact(
                                                confirm_rect,
                                                ui.scope_id().with((
                                                    "ws-dropdown-confirm",
                                                    summary.id.as_str(),
                                                )),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(format!(
                                                "Confirmar troca para '{}'",
                                                summary.name
                                            ));
                                        let rest_rect = egui::Rect::from_min_max(
                                            egui::pos2(confirm_rect.right() + 2.0, row_rect.top()),
                                            row_rect.right_bottom(),
                                        );
                                        let rest_resp = ui
                                            .interact(
                                                rest_rect,
                                                ui.scope_id()
                                                    .with(("ws-dropdown-row", summary.id.as_str())),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        (Some(confirm_resp), rest_resp)
                                    } else {
                                        let full_resp = ui
                                            .interact(
                                                row_rect,
                                                ui.scope_id()
                                                    .with(("ws-dropdown-row", summary.id.as_str())),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        (None, full_resp)
                                    };
                                    let confirm_hovered =
                                        confirm_resp.as_ref().is_some_and(|r| r.hovered());

                                    if is_pending_confirm {
                                        ui.painter().rect_filled(
                                            row_rect,
                                            6.0,
                                            ACCENT.gamma_multiply(0.18),
                                        );
                                        ui.painter().rect_stroke(
                                            row_rect,
                                            6.0,
                                            Stroke::new(1.0, ACCENT.gamma_multiply(0.55)),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else if row_resp.hovered() {
                                        ui.painter().rect_filled(row_rect, 6.0, GLASS_POPUP_HOVER);
                                        ui.painter().rect_stroke(
                                            row_rect,
                                            6.0,
                                            Stroke::new(1.0, ACCENT.gamma_multiply(0.32)),
                                            egui::StrokeKind::Inside,
                                        );
                                    } else if is_active {
                                        ui.painter().rect_filled(
                                            row_rect,
                                            6.0,
                                            ACCENT.gamma_multiply(0.14),
                                        );
                                    }

                                    if is_pending_confirm {
                                        ui.painter().rect(
                                            confirm_rect,
                                            5.0,
                                            if confirm_hovered {
                                                SUCCESS.gamma_multiply(0.28)
                                            } else {
                                                SUCCESS.gamma_multiply(0.16)
                                            },
                                            Stroke::new(
                                                1.0,
                                                if confirm_hovered {
                                                    SUCCESS
                                                } else {
                                                    SUCCESS.gamma_multiply(0.7)
                                                },
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                        icons::draw(
                                            ui.painter(),
                                            confirm_rect.shrink(4.0),
                                            Icon::Check,
                                            SUCCESS,
                                        );
                                    } else {
                                        let icon_rect = egui::Rect::from_center_size(
                                            egui::pos2(row_rect.left() + 16.0, row_rect.center().y),
                                            Vec2::splat(14.0),
                                        );
                                        icons::draw(
                                            ui.painter(),
                                            icon_rect,
                                            Icon::Workspace,
                                            if is_active { ACCENT } else { SECONDARY },
                                        );
                                    }

                                    let right_reserve = if is_active { 24.0 } else { 10.0 };
                                    let text_x = confirm_rect.right() + 7.0;
                                    let max_text_w =
                                        (row_rect.right() - text_x - right_reserve).max(40.0);
                                    let mut name_job = egui::text::LayoutJob::single_section(
                                        summary.name.clone(),
                                        egui::TextFormat {
                                            font_id: FontId::proportional(13.0),
                                            color: if is_active
                                                || is_pending_confirm
                                                || row_resp.hovered()
                                            {
                                                TEXT
                                            } else {
                                                SECONDARY
                                            },
                                            ..Default::default()
                                        },
                                    );
                                    name_job.wrap = egui::text::TextWrapping {
                                        max_width: max_text_w,
                                        max_rows: 1,
                                        break_anywhere: true,
                                        overflow_character: Some('…'),
                                    };
                                    let name_galley = ui.fonts_mut(|f| f.layout_job(name_job));
                                    ui.painter().galley(
                                        egui::pos2(
                                            text_x,
                                            row_rect.center().y - name_galley.size().y * 0.5,
                                        ),
                                        name_galley,
                                        TEXT,
                                    );

                                    if is_active {
                                        let check_rect = egui::Rect::from_center_size(
                                            egui::pos2(
                                                row_rect.right() - 13.0,
                                                row_rect.center().y,
                                            ),
                                            Vec2::splat(13.0),
                                        );
                                        icons::draw(ui.painter(), check_rect, Icon::Check, ACCENT);
                                    }

                                    if confirm_resp.is_some_and(|r| r.clicked()) {
                                        chosen = Some(DropdownAction::ConfirmSwitch {
                                            id: summary.id.clone(),
                                            name: summary.name.clone(),
                                        });
                                    } else if row_resp.clicked() {
                                        chosen = Some(if is_active {
                                            DropdownAction::KeepActive
                                        } else {
                                            DropdownAction::SelectForConfirm(summary.id.clone())
                                        });
                                    }
                                }
                            });
                    }

                    let sep_w = ui.available_width();
                    let (sep_rect, _) =
                        ui.allocate_exact_size(Vec2::new(sep_w, 7.0), Sense::hover());
                    ui.painter().hline(
                        (sep_rect.left() + 6.0)..=(sep_rect.right() - 6.0),
                        sep_rect.center().y,
                        Stroke::new(1.0, GLASS_POPUP_SEPARATOR),
                    );

                    let manage_w = ui.available_width().max(120.0);
                    let (manage_rect, manage_resp) =
                        ui.allocate_exact_size(Vec2::new(manage_w, 29.0), Sense::click());
                    let manage_resp = manage_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if manage_resp.hovered() {
                        ui.painter()
                            .rect_filled(manage_rect, 6.0, GLASS_POPUP_HOVER);
                        ui.painter().rect_stroke(
                            manage_rect,
                            6.0,
                            Stroke::new(1.0, ACCENT.gamma_multiply(0.32)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let gear_rect = egui::Rect::from_center_size(
                        egui::pos2(manage_rect.left() + 16.0, manage_rect.center().y),
                        Vec2::splat(14.5),
                    );
                    icons::draw(ui.painter(), gear_rect, Icon::Settings, ACCENT);
                    let manage_galley = ui.fonts_mut(|f| {
                        f.layout_no_wrap(
                            "Gerenciar".to_owned(),
                            FontId::proportional(13.0),
                            if manage_resp.hovered() { TEXT } else { ACCENT },
                        )
                    });
                    ui.painter().galley(
                        egui::pos2(
                            gear_rect.right() + 8.0,
                            manage_rect.center().y - manage_galley.size().y * 0.5,
                        ),
                        manage_galley,
                        TEXT,
                    );
                    if manage_resp.clicked() {
                        chosen = Some(DropdownAction::Manage);
                    }
                });
            });

        let area_rect = area.response.rect;
        #[cfg(test)]
        {
            self.workspace.dropdown_confirm_rect = recorded_confirm_rect;
        }
        ctx.layer_painter(area.response.layer_id).hline(
            (area_rect.left() + 9.0)..=(area_rect.right() - 9.0),
            area_rect.top() + 1.0,
            Stroke::new(1.0, GLASS_POPUP_HIGHLIGHT),
        );

        if let Some(action) = chosen {
            match action {
                DropdownAction::SelectForConfirm(id) => {
                    self.workspace.dropdown_confirm_id = Some(id);
                    self.workspace.dropdown_just_opened = false;
                    ctx.request_repaint();
                }
                DropdownAction::ConfirmSwitch { id, name } => {
                    self.close_workspace_dropdown();
                    self.request_switch_workspace(&id, name);
                }
                DropdownAction::KeepActive => {
                    self.close_workspace_dropdown();
                }
                DropdownAction::Manage => {
                    self.close_workspace_dropdown();
                    self.open_workspace_manager();
                }
            }
            return;
        }

        let clicked_outside = !self.workspace.dropdown_just_opened
            && ctx.input(|i| i.pointer.any_pressed())
            && ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|pos| !area_rect.contains(pos) && !anchor.contains(pos));

        if clicked_outside {
            self.close_workspace_dropdown();
        } else {
            self.workspace.dropdown_just_opened = false;
        }
    }

    pub(in crate::app) fn pending_workspace_switch_modal_ui(&mut self, ctx: &egui::Context) {
        if self.workspace.manager_open {
            return;
        }
        let Some(pending) = self.workspace.pending_switch.clone() else {
            return;
        };

        let mut decision: Option<Option<bool>> = None;
        egui::Modal::new(egui::Id::unique("pending-workspace-switch-modal")).show(ctx, |ui| {
            ui.set_width(450.);
            ui.horizontal(|ui| {
                icons::draw_inline(ui, Icon::StatusError, 18., WARNING);
                ui.add_space(8.);
                ui.heading("Alterações não salvas");
            });
            ui.add_space(8.);
            ui.label(
                RichText::new(format!(
                    "Existem alterações não salvas antes de abrir '{}'",
                    pending.target_name
                ))
                .size(13.)
                .color(TEXT),
            );
            ui.add_space(16.);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Salvar e trocar").strong().color(CANVAS))
                            .fill(ACCENT),
                    )
                    .clicked()
                {
                    decision = Some(Some(true));
                }
                if ui.button("Descartar e trocar").clicked() {
                    decision = Some(Some(false));
                }
                if ui.button("Cancelar").clicked() {
                    decision = Some(None);
                }
            });
        });

        match decision {
            Some(Some(save_dirty)) => {
                self.confirm_pending_workspace_switch(&pending.target_id, save_dirty);
            }
            Some(None) => {
                self.workspace.pending_switch = None;
            }
            None => {}
        }
    }
}

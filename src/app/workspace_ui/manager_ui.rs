use super::super::BlackHoleApp;
use super::helpers::{ide_danger_button, ide_primary_button};
use crate::icons::{self, Icon};
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SURFACE, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Sense, Stroke, Vec2};

impl BlackHoleApp {
    pub(in crate::app) fn open_workspace_manager(&mut self) {
        self.close_workspace_dropdown();
        self.workspace.refresh_clusters();
        self.refresh_workspace_summaries();
        self.sync_workspace_libs();
        self.workspace.confirm_delete_id = None;
        self.workspace.pending_switch = None;

        let current_valid = self
            .workspace
            .selected_workspace_id
            .as_ref()
            .is_some_and(|sel| self.workspace.summaries.iter().any(|s| &s.id == sel));
        if !current_valid {
            self.workspace.selected_workspace_id = self
                .workspace
                .active
                .as_ref()
                .map(|m| m.id.clone())
                .filter(|id| self.workspace.summaries.iter().any(|s| &s.id == id))
                .or_else(|| self.workspace.summaries.first().map(|s| s.id.clone()));
        }
        self.workspace.manager_open = true;
    }

    pub(in crate::app) fn close_workspace_manager(&mut self) {
        self.workspace.manager_open = false;
        self.workspace.confirm_delete_id = None;
        self.workspace.pending_switch = None;
    }

    pub(in crate::app) fn workspace_manager_ui(&mut self, ctx: &egui::Context) {
        if !self.workspace.manager_open {
            return;
        }

        let viewport = ctx.input(|i| i.content_rect());
        let modal_w = (viewport.width() - 64.).clamp(400., 500.);
        let modal_h = (viewport.height() - 88.).clamp(380., 540.);

        enum ManagerAction {
            Select(String),
            Switch { id: String, name: String },
            SaveAndSwitch(String),
            DiscardAndSwitch(String),
            CancelSwitch,
            OpenNewWizard,
            OpenEdit(String),
            AskDelete(String),
            ConfirmDelete(String),
            CancelDelete,
        }

        let mut actions: Vec<ManagerAction> = Vec::new();
        let mut open = self.workspace.manager_open;
        let summaries = self.workspace.summaries.clone();
        let active_id = self.workspace.active.as_ref().map(|m| m.id.clone());
        let selected_id = self
            .workspace
            .selected_workspace_id
            .clone()
            .filter(|id| summaries.iter().any(|s| &s.id == id));
        let pending_switch = self.workspace.pending_switch.clone();
        let confirm_delete_id = self.workspace.confirm_delete_id.clone();

        egui::Window::new("Gerenciar Workspaces")
            .id(egui::Id::unique("workspace-manager-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(modal_w, modal_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                // Banner de confirmação caso existam arquivos com alterações não salvas ao trocar workspace
                if let Some(pending) = &pending_switch {
                    egui::Frame::new()
                        .fill(WARNING.gamma_multiply(0.12))
                        .stroke(Stroke::new(1., WARNING.gamma_multiply(0.75)))
                        .corner_radius(7)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                icons::draw_inline(ui, Icon::StatusError, 15., WARNING);
                                ui.label(
                                    RichText::new(format!(
                                        "Existem alterações não salvas antes de abrir '{}'",
                                        pending.target_name
                                    ))
                                    .size(12.5)
                                    .color(TEXT),
                                );
                            });
                            ui.add_space(8.);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Salvar e trocar").strong().color(CANVAS),
                                        )
                                        .fill(ACCENT),
                                    )
                                    .clicked()
                                {
                                    actions.push(ManagerAction::SaveAndSwitch(
                                        pending.target_id.clone(),
                                    ));
                                }
                                if ui.button("Descartar e trocar").clicked() {
                                    actions.push(ManagerAction::DiscardAndSwitch(
                                        pending.target_id.clone(),
                                    ));
                                }
                                if ui.button("Cancelar").clicked() {
                                    actions.push(ManagerAction::CancelSwitch);
                                }
                            });
                        });
                    ui.add_space(8.);
                }

                // Banner de confirmação de exclusão acionado pelo botão inferior "Excluir"
                if let Some(del_id) = &confirm_delete_id
                    && let Some(target_summary) = summaries.iter().find(|s| &s.id == del_id)
                {
                    egui::Frame::new()
                        .fill(ERROR.gamma_multiply(0.14))
                        .stroke(Stroke::new(1., ERROR.gamma_multiply(0.75)))
                        .corner_radius(7)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Excluir workspace '{}'?",
                                    target_summary.name
                                ))
                                .size(12.5)
                                .strong()
                                .color(TEXT),
                            );
                            ui.label(
                                RichText::new(
                                    "Remove apenas metadados; pastas de projetos em disco não serão apagadas",
                                )
                                .size(12.)
                                .color(WARNING),
                            );
                            ui.add_space(8.);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Confirmar exclusão")
                                                .size(12.0)
                                                .strong()
                                                .color(CANVAS),
                                        )
                                        .fill(ERROR)
                                        .stroke(Stroke::new(1., ERROR)),
                                    )
                                    .clicked()
                                {
                                    actions.push(ManagerAction::ConfirmDelete(del_id.clone()));
                                }
                                if ui.button(RichText::new("Cancelar").size(12.0)).clicked() {
                                    actions.push(ManagerAction::CancelDelete);
                                }
                            });
                        });
                    ui.add_space(8.);
                }

                let footer_h = 44.;
                let list_h = (ui.available_height() - footer_h - 12.).max(140.);

                egui::Frame::new()
                    .fill(EDITOR)
                    .stroke(Stroke::new(1., BORDER))
                    .corner_radius(7)
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("workspace-list-scroll")
                            .max_height(list_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if summaries.is_empty() {
                                    ui.add_space(16.);
                                    ui.label(
                                        RichText::new(
                                            "Nenhum workspace salvo ainda.\nClique em \"Novo workspace\" abaixo para começar.",
                                        )
                                        .size(12.5)
                                        .color(MUTED),
                                    );
                                    return;
                                }

                                for summary in &summaries {
                                    let is_active = active_id.as_deref() == Some(summary.id.as_str());
                                    let is_selected =
                                        selected_id.as_deref() == Some(summary.id.as_str());

                                    let card_id =
                                        ui.make_persistent_id(("ws-card", summary.id.as_str()));
                                    let prev_hovered = ui.ctx().memory(|m| {
                                        m.data
                                            .get_temp::<bool>(card_id.with("hov"))
                                            .unwrap_or(false)
                                    });

                                    let card_fill = if is_selected {
                                        ACCENT.gamma_multiply(0.18)
                                    } else if prev_hovered {
                                        RAISED
                                    } else {
                                        SURFACE
                                    };
                                    let card_stroke = if is_selected {
                                        Stroke::new(1.25, ACCENT.gamma_multiply(0.85))
                                    } else if prev_hovered {
                                        Stroke::new(1., ACCENT.gamma_multiply(0.35))
                                    } else {
                                        Stroke::new(1., BORDER)
                                    };

                                    let frame_resp = egui::Frame::new()
                                        .fill(card_fill)
                                        .stroke(card_stroke)
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::symmetric(10, 9))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                icons::draw_inline(
                                                    ui,
                                                    Icon::Workspace,
                                                    16.,
                                                    if is_selected || is_active {
                                                        ACCENT
                                                    } else {
                                                        SECONDARY
                                                    },
                                                );
                                                ui.label(
                                                    RichText::new(&summary.name)
                                                        .size(13.5)
                                                        .strong()
                                                        .color(TEXT),
                                                );
                                                if is_active {
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            label(ui, "Ativo", ACCENT, 12.0);
                                                        },
                                                    );
                                                }
                                            });
                                            ui.add_space(4.);
                                            let proj_word = if summary.project_count == 1 {
                                                "projeto"
                                            } else {
                                                "projetos"
                                            };
                                            let subtitle = if summary.cluster_count > 0 {
                                                let cluster_word = if summary.cluster_count == 1 {
                                                    "cluster"
                                                } else {
                                                    "clusters"
                                                };
                                                format!(
                                                    "{} {proj_word} · {} {cluster_word}",
                                                    summary.project_count, summary.cluster_count
                                                )
                                            } else {
                                                format!("{} {proj_word}", summary.project_count)
                                            };
                                            ui.label(
                                                RichText::new(subtitle).size(12.0).color(MUTED),
                                            );
                                        });

                                    let card_resp = ui
                                        .interact(frame_resp.response.rect, card_id, Sense::click())
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(
                                            "Clique para selecionar · Duplo clique para abrir",
                                        );
                                    ui.ctx().memory_mut(|m| {
                                        m.data.insert_temp(card_id.with("hov"), card_resp.hovered());
                                    });

                                    if card_resp.double_clicked() {
                                        actions.push(ManagerAction::Select(summary.id.clone()));
                                        actions.push(ManagerAction::Switch {
                                            id: summary.id.clone(),
                                            name: summary.name.clone(),
                                        });
                                    } else if card_resp.clicked() {
                                        actions.push(ManagerAction::Select(summary.id.clone()));
                                    }

                                    ui.add_space(8.);
                                }
                            });
                    });

                ui.add_space(12.);

                // Barra inferior de ações: Novo workspace | Editar | Excluir
                ui.horizontal(|ui| {
                    let new_btn = ide_primary_button(
                        ui,
                        "Novo workspace",
                        true,
                        Vec2::new(128., 32.),
                    );
                    if new_btn.clicked() {
                        actions.push(ManagerAction::OpenNewWizard);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let has_selection = selected_id.is_some();
                        let delete_btn =
                            ide_danger_button(ui, "Excluir", has_selection, Vec2::new(78., 32.))
                                .on_hover_text(
                                    "Remove o workspace selecionado sem apagar pastas de projetos no disco",
                                )
                                .on_disabled_hover_text("Selecione um workspace na lista acima");
                        if delete_btn.clicked()
                            && let Some(sel) = &selected_id
                        {
                            actions.push(ManagerAction::AskDelete(sel.clone()));
                        }

                        let edit_btn = ui
                            .add_enabled(
                                has_selection,
                                egui::Button::new(
                                    RichText::new("Editar").size(12.).color(if has_selection {
                                        TEXT
                                    } else {
                                        MUTED
                                    }),
                                )
                                .fill(RAISED)
                                .stroke(Stroke::new(1.0, BORDER))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(78., 32.)),
                            )
                            .on_hover_text(
                                "Editar nome, ID, projetos e clusters do workspace selecionado",
                            )
                            .on_disabled_hover_text("Selecione um workspace na lista acima");
                        if edit_btn.clicked()
                            && let Some(sel) = &selected_id
                        {
                            actions.push(ManagerAction::OpenEdit(sel.clone()));
                        }
                    });
                });
            });

        if !open {
            self.close_workspace_manager();
        }

        for action in actions {
            match action {
                ManagerAction::Select(id) => {
                    if self.workspace.confirm_delete_id.as_deref() != Some(id.as_str()) {
                        self.workspace.confirm_delete_id = None;
                    }
                    self.workspace.selected_workspace_id = Some(id);
                }
                ManagerAction::Switch { id, name } => {
                    self.request_switch_workspace(&id, name);
                }
                ManagerAction::SaveAndSwitch(target_id) => {
                    self.confirm_pending_workspace_switch(&target_id, true);
                }
                ManagerAction::DiscardAndSwitch(target_id) => {
                    self.confirm_pending_workspace_switch(&target_id, false);
                }
                ManagerAction::CancelSwitch => {
                    self.workspace.pending_switch = None;
                }
                ManagerAction::OpenNewWizard => {
                    self.open_new_workspace_wizard();
                }
                ManagerAction::OpenEdit(id) => {
                    if let Err(error) = self.open_edit_workspace(&id) {
                        self.failure(error);
                    }
                }
                ManagerAction::AskDelete(id) => {
                    self.workspace.confirm_delete_id = Some(id);
                }
                ManagerAction::ConfirmDelete(id) => {
                    if let Err(error) = self.delete_workspace_by_id(&id) {
                        self.failure(error);
                    }
                }
                ManagerAction::CancelDelete => {
                    self.workspace.confirm_delete_id = None;
                }
            }
        }
    }
}

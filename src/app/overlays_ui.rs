use super::BlackHoleApp;
use super::explorer::tree::collect_paths;
use super::state::PendingClose;
use crate::{
    runtime::ProjectKey,
    theme::{ACCENT, BORDER, CANVAS, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, TEXT, WARNING, label},
};
use eframe::egui::{self, Key, RichText, Stroke, TextEdit, Vec2};
use std::path::PathBuf;

impl BlackHoleApp {
    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.palette_open {
            return;
        }
        let mut open = self.ui.palette_open;
        let mut select_id = None;
        let mut select_path = None;
        egui::Window::new("Ir para arquivo")
            .id(egui::Id::unique("palette"))
            .collapsible(false)
            .resizable(false)
            .default_width(560.)
            .anchor(egui::Align2::CENTER_TOP, [0., 100.])
            .open(&mut open)
            .show(ctx, |ui| {
                let response = ui.add(
                    TextEdit::singleline(&mut self.ui.query)
                        .hint_text("Digite o nome de um arquivo…")
                        .desired_width(f32::INFINITY),
                );
                if self.ui.palette_focus {
                    response.request_focus();
                    self.ui.palette_focus = false;
                }
                ui.add_space(6.);
                let query = self.ui.query.to_lowercase();
                let mut count = 0;
                for doc in &self.editor.documents {
                    if doc.name.to_lowercase().contains(&query) {
                        if ui
                            .selectable_label(
                                false,
                                format!(
                                    "{}     {}",
                                    doc.name,
                                    if doc.path.is_none() {
                                        "exemplo"
                                    } else {
                                        "aberto"
                                    }
                                ),
                            )
                            .clicked()
                        {
                            select_id = Some(doc.id);
                        }
                        count += 1;
                    }
                }
                let mut files = Vec::new();
                for root in &self.explorer.projects {
                    collect_paths(root, &mut files);
                }
                for path in files
                    .iter()
                    .filter(|p| {
                        p.file_name()
                            .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&query))
                    })
                    .take(30)
                {
                    if ui
                        .selectable_label(false, path.display().to_string())
                        .clicked()
                    {
                        select_path = Some(path.clone());
                    }
                    count += 1;
                }
                if count == 0 {
                    label(ui, "Nenhum arquivo encontrado nesta sessão.", MUTED, 12.);
                }
                ui.separator();
                label(
                    ui,
                    "Esc para fechar · Ctrl+O para abrir do disco",
                    MUTED,
                    11.,
                );
            });
        self.ui.palette_open = open;
        if let Some(id) = select_id {
            self.editor.activate(id);
            self.ui.palette_open = false;
        }
        if let Some(path) = select_path {
            self.open_path(path);
            self.ui.palette_open = false;
        }
    }

    pub(super) fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.settings_open {
            return;
        }
        let mut open = self.ui.settings_open;
        egui::Window::new("Seu espaço, seu ritmo")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                label(ui, "APARÊNCIA", MUTED, 11.);
                ui.add_space(8.);
                label(ui, "Obsidian / Glacier", TEXT, 15.);
                ui.label(
                    RichText::new("Vidro frio, relevo sutil e leitura sem distrações.")
                        .color(SECONDARY)
                        .size(12.),
                );
                ui.add_space(14.);
                ui.horizontal(|ui| {
                    ui.label("Tamanho do código");
                    ui.add(
                        egui::Slider::new(&mut self.ui.font_size, 12.0..=22.0).suffix(" px"),
                    );
                });
                ui.add_space(8.);
                ui.checkbox(&mut self.ui.explorer_open, "Mostrar explorador");
                ui.checkbox(&mut self.ui.console_open, "Mostrar painel de console");
                ui.add_space(15.);
                ui.separator();
                ui.add_space(12.);
                label(ui, "EXECUÇÃO JAVA (JDK 21)", MUTED, 11.);
                ui.add_space(6.);
                ui.checkbox(
                    &mut self.ui.auto_save_run,
                    "Salvar arquivos do projeto antes de executar",
                );
                ui.label(
                    RichText::new(
                        "Quando desligado (padrão), a IDE pergunta se você deseja salvar ou executar a última compilação válida.",
                    )
                    .size(12.)
                    .color(SECONDARY),
                );
                ui.add_space(10.);
                label(ui, "Caminho do JDK 21 (JAVA_HOME)", TEXT, 13.);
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
                        ui.label(RichText::new(format!("● {error}")).size(11.5).color(WARNING));
                    }
                }
                ui.add_space(4.);
                ui.add(
                    TextEdit::singleline(&mut self.exec.jdk_path_input)
                        .hint_text(
                            "Detecção automática (C:\\Program Files\\Java\\jdk-21.0.10 / JAVA_HOME)",
                        )
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    if ui.button("Aplicar caminho").clicked() {
                        let trimmed = self.exec.jdk_path_input.trim().to_owned();
                        if trimmed.is_empty() {
                            self.apply_jdk_path(None);
                        } else {
                            self.apply_jdk_path(Some(PathBuf::from(trimmed)));
                        }
                    }
                    if ui.button("Selecionar pasta…").clicked()
                        && let Some(folder) = rfd::FileDialog::new()
                            .set_title("Selecionar pasta raiz do JDK 21")
                            .pick_folder()
                    {
                        self.exec.jdk_path_input = folder.display().to_string();
                        self.apply_jdk_path(Some(folder));
                    }
                    if ui.button("Automático").clicked() {
                        self.exec.jdk_path_input.clear();
                        self.apply_jdk_path(None);
                    }
                });
                ui.add_space(6.);
                label(
                    ui,
                    "Artefatos .class e o diretório oculto .black-hole permanecem isolados fora do Explorador e do Ctrl+P.",
                    SECONDARY,
                    11.,
                );
                ui.add_space(12.);
                ui.separator();
                ui.add_space(8.);
                label(
                    ui,
                    "F5 executar  ·  Ctrl+O abrir  ·  Ctrl+S salvar  ·  Ctrl+P buscar",
                    SECONDARY,
                    12.,
                );
                label(
                    ui,
                    "Ctrl+B explorador  ·  Ctrl+J console  ·  Ctrl+W fechar aba",
                    SECONDARY,
                    12.,
                );
            });
        self.ui.settings_open = open;
    }

    pub(super) fn pre_run_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(plan) = self.exec.pre_run_modal.clone() else {
            return;
        };
        let mut action = 0;
        egui::Modal::new(egui::Id::unique("pre-run-inv04-modal")).show(ctx, |ui| {
            ui.set_width(470.);
            ui.heading("Alterações não salvas no projeto");
            ui.add_space(8.);
            ui.label(
                RichText::new(plan.dirty_doc_names.join(", "))
                    .color(ACCENT)
                    .strong(),
            );
            ui.add_space(6.);
            ui.label(
                "Existem alterações não salvas antes da execução. Escolha como deseja prosseguir:",
            );
            ui.add_space(16.);
            ui.horizontal_wrapped(|ui| {
                let save_label = if plan.project_key == ProjectKey::InMemorySample {
                    "Salvar no exemplo e executar"
                } else {
                    "Salvar e executar"
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(save_label).strong().color(CANVAS))
                            .fill(ACCENT),
                    )
                    .clicked()
                {
                    action = 1;
                }
                if let Some(snapshot) = &plan.last_valid_snapshot {
                    let snap_label = format!(
                        "Executar última compilação válida (Build #{})",
                        snapshot.build_number
                    );
                    if ui
                        .add(
                            egui::Button::new(RichText::new(snap_label).color(TEXT))
                                .fill(RAISED)
                                .stroke(Stroke::new(1., BORDER)),
                        )
                        .clicked()
                    {
                        action = 2;
                    }
                }
                if ui.button("Cancelar").clicked() {
                    action = 3;
                }
            });
            ui.add_space(10.);
            label(
                ui,
                "Dica: você pode ativar 'Salvar arquivos do projeto antes de executar' em Configurações (Ctrl+,).",
                SECONDARY,
                11.,
            );
        });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            action = 3;
        }
        match action {
            1 => {
                self.exec.pre_run_modal = None;
                if self.commit_dirty_documents_for_run(&plan.dirty_doc_ids)
                    && let Some(active_doc) = self.editor.target_document().cloned()
                {
                    match self.exec.runtime.plan_run(
                        &active_doc,
                        &self.editor.documents,
                        &self.explorer.projects,
                    ) {
                        Ok(fresh_plan) => self.begin_build_and_run(fresh_plan),
                        Err(error) => self.failure(error),
                    }
                }
            }
            2 => {
                self.exec.pre_run_modal = None;
                if let Some(snapshot) = plan.last_valid_snapshot {
                    self.begin_snapshot_run(snapshot);
                }
            }
            3 => {
                self.exec.pre_run_modal = None;
            }
            _ => (),
        }
    }

    pub(super) fn close_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.ui.pending_close else {
            return;
        };
        let ids: Vec<u64> = match pending {
            PendingClose::Tab(id) => vec![id],
            PendingClose::Window => self
                .editor
                .documents
                .iter()
                .filter(|d| d.is_dirty())
                .map(|d| d.id)
                .collect(),
        };
        let names = ids
            .iter()
            .filter_map(|id| {
                self.editor
                    .documents
                    .iter()
                    .find(|d| d.id == *id)
                    .map(|d| d.name.clone())
            })
            .collect::<Vec<_>>()
            .join(", ");
        let mut action = 0;
        egui::Modal::new(egui::Id::unique("unsaved-modal")).show(ctx, |ui| {
            ui.set_width(430.);
            ui.heading("Salvar suas alterações?");
            ui.add_space(8.);
            ui.label(RichText::new(names).color(ACCENT));
            ui.add_space(5.);
            ui.label("Você tem alterações não salvas. Escolha como continuar.");
            ui.add_space(18.);
            ui.horizontal(|ui| {
                if ui.button("Cancelar").clicked() {
                    action = 1;
                }
                if ui.button("Descartar").clicked() {
                    action = 2;
                }
                if ui
                    .add(egui::Button::new(RichText::new("Salvar").color(CANVAS)).fill(ACCENT))
                    .clicked()
                {
                    action = 3;
                }
            });
        });
        match action {
            1 => self.ui.pending_close = None,
            2 => {
                self.ui.pending_close = None;
                match pending {
                    PendingClose::Tab(id) => self.discard_tab(id),
                    PendingClose::Window => {
                        self.ui.allow_close = true;
                        self.exec.runtime.shutdown_all();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            3 => {
                let mut saved = true;
                for id in ids {
                    if !self.save_document(id, false) {
                        saved = false;
                        break;
                    }
                }
                if saved {
                    self.ui.pending_close = None;
                    match pending {
                        PendingClose::Tab(id) => self.editor.close_tab(id),
                        PendingClose::Window => {
                            self.ui.allow_close = true;
                            self.exec.runtime.shutdown_all();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
            }
            _ => (),
        }
    }

    pub(super) fn error_modal_ui(&mut self, ctx: &egui::Context) {
        if let Some(message) = self.ui.error.clone() {
            egui::Modal::new(egui::Id::unique("error-modal")).show(ctx, |ui| {
                ui.set_width(470.);
                ui.heading("Não foi possível concluir");
                ui.add_space(8.);
                ui.label(RichText::new(message).color(ERROR));
                ui.add_space(8.);
                ui.label("Seu texto continua preservado no editor.");
                ui.add_space(12.);
                if ui.button("Entendi").clicked() {
                    self.ui.error = None;
                }
            });
        }
    }
}

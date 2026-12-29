mod state;

use super::BlackHoleApp;
use super::java_project_widgets::{
    ClasspathEditorAction, ClasspathItem, ManualJdkWidgetAction, add_classpath_dir_item,
    add_classpath_jar_item, render_classpath_editor, render_java_version_combo,
    render_manual_jdk_input, set_classpath_item_kind, toggle_workspace_lib_item,
};
use super::workspace_ui::helpers::{ide_primary_button, ide_secondary_button};
use crate::documents::same_file_path;
use crate::icons::{self, Icon};
use crate::projects::{
    MAX_DESCRIPTION_LEN, ProjectKind, ProjectPropertiesUpdate, apply_project_properties_update,
    load_project_properties,
};
use crate::runtime::JdkInfo;
use crate::theme::{
    ACCENT, BORDER, EDITOR, ERROR, MUTED, SECONDARY, SURFACE, TEXT, WARNING, label,
};
use crate::workspace;
use eframe::egui::{
    self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, TextEdit, Vec2,
};
use std::path::Path;
use std::sync::Arc;

pub(in crate::app) use state::{ProjectJdkSelectionMode, ProjectPropsState};

impl BlackHoleApp {
    pub(in crate::app) fn open_project_properties_dialog(&mut self, project_root: &Path) {
        let loaded = match load_project_properties(project_root) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.failure(error);
                return;
            }
        };
        let workspace_project_jdk = self.workspace.active.as_ref().and_then(|manifest| {
            manifest
                .projects
                .iter()
                .find(|p| same_file_path(&p.path, project_root))
                .and_then(|p| p.jdk_home.clone())
        });
        let notify = Arc::clone(&self.notify);
        self.ui.project_props.open_loaded(
            project_root.to_path_buf(),
            loaded,
            workspace_project_jdk,
            notify,
        );
    }

    pub(in crate::app) fn close_project_properties_dialog(&mut self) {
        self.ui.project_props.close();
    }

    pub(in crate::app) fn poll_project_props_tasks(&mut self) {
        if self.ui.project_props.open {
            self.ui.project_props.poll_background();
        }
    }

    pub(in crate::app) fn save_project_properties(&mut self) -> Result<(), String> {
        let description = self.ui.project_props.description.clone();
        if description.len() > MAX_DESCRIPTION_LEN {
            let err =
                format!("A descrição do projeto excede o limite de {MAX_DESCRIPTION_LEN} bytes.");
            self.ui.project_props.error = Some(err.clone());
            return Err(err);
        }

        let resolved_jdk_home = match self.ui.project_props.resolve_jdk_home_for_save() {
            Ok(path) => path,
            Err(err) => {
                self.ui.project_props.error = Some(err.clone());
                return Err(err);
            }
        };

        let project_root = self.ui.project_props.project_root.clone();
        let project_name = self.ui.project_props.project_name.clone();
        let update = ProjectPropertiesUpdate {
            kind: self.ui.project_props.kind,
            java_version: self.ui.project_props.java_version,
            jdk_home: resolved_jdk_home.clone(),
            description: Some(description),
            classpath: self
                .ui
                .project_props
                .classpath
                .iter()
                .map(ClasspathItem::to_classpath_entry)
                .collect(),
        };

        if let Err(err) = apply_project_properties_update(&project_root, &update) {
            self.ui.project_props.error = Some(err.clone());
            return Err(err);
        }

        if let Some(manifest) = self.workspace.active.as_mut() {
            let _ = workspace::set_project_jdk_home(manifest, &project_root, resolved_jdk_home);
        }

        self.persist_active_workspace();
        self.sync_project_jdk_homes();
        self.exec.runtime.invalidate_project_snapshot(&project_root);
        self.refresh_projects();
        self.prewarm_active_project_snapshot();

        self.ui.project_props.close();
        self.ui.notification = Some((format!("Propriedades de '{project_name}' salvas"), false));
        Ok(())
    }

    pub(in crate::app) fn project_props_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.project_props.open {
            return;
        }
        self.ui.project_props.sync_manual_jdk_validation();

        let viewport = ctx.input(|i| i.content_rect());
        let max_w = (viewport.width() - 16.0).max(360.0);
        let max_h = (viewport.height() - 16.0).max(320.0);
        let win_w = (viewport.width() - 48.0).clamp(520.0, 680.0).min(max_w);
        let win_h = (viewport.height() - 56.0).clamp(420.0, 600.0).min(max_h);

        let workspace_libs = self.workspace.libs.clone();
        let workspace_jdk_info = self
            .exec
            .runtime
            .cached_jdk_status()
            .and_then(|res| res.ok());
        let workspace_jdk_configured = self.exec.runtime.custom_jdk_home();

        let mut open = self.ui.project_props.open;
        let mut submit_requested = false;
        let mut cancel_requested = false;
        let mut manual_action: Option<ManualJdkWidgetAction> = None;
        let mut cp_actions: Vec<ClasspathEditorAction> = Vec::new();

        let window_frame = egui::Frame::window(&ctx.global_style())
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(12));

        egui::Window::new("Propriedades do Projeto")
            .id(egui::Id::unique("project-properties-modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fade_in(false)
            .fade_out(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .max_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(window_frame)
            .show(ctx, |ui| {
                let avail = ui.available_size();
                let (root_rect, _) = ui.allocate_exact_size(avail, Sense::hover());

                let header_h = 28.0;
                let footer_h = 40.0;
                let error_msg = self.ui.project_props.error.clone();
                let error_h = if error_msg.is_some() { 38.0 } else { 0.0 };

                let header_rect =
                    Rect::from_min_size(root_rect.min, Vec2::new(root_rect.width(), header_h));
                let mut body_top = header_rect.bottom() + 8.0;

                if let Some(error) = &error_msg {
                    let err_rect = Rect::from_min_size(
                        Pos2::new(root_rect.left(), body_top),
                        Vec2::new(root_rect.width(), error_h),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(err_rect), |ui| {
                        egui::Frame::new()
                            .fill(ERROR.gamma_multiply(0.14))
                            .stroke(Stroke::new(1.0, ERROR.gamma_multiply(0.8)))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_max_width((err_rect.width() - 20.0).max(120.0));
                                ui.add(
                                    egui::Label::new(RichText::new(error).size(12.0).color(ERROR))
                                        .truncate(),
                                )
                                .on_hover_text(error);
                            });
                    });
                    body_top = err_rect.bottom() + 6.0;
                }

                let footer_rect = Rect::from_min_size(
                    Pos2::new(root_rect.left(), root_rect.bottom() - footer_h),
                    Vec2::new(root_rect.width(), footer_h),
                );
                let body_h = (footer_rect.top() - 8.0 - body_top).max(140.0);
                let body_rect = Rect::from_min_size(
                    Pos2::new(root_rect.left(), body_top),
                    Vec2::new(root_rect.width(), body_h),
                );

                ui.scope_builder(egui::UiBuilder::new().max_rect(header_rect), |ui| {
                    ui.horizontal_centered(|ui| {
                        icons::draw_inline(ui, Icon::Project, 18.0, ACCENT);
                        ui.label(
                            RichText::new(format!(
                                "Propriedades · {}",
                                self.ui.project_props.project_name
                            ))
                            .size(14.5)
                            .strong()
                            .color(TEXT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let kind_badge = format!(
                                "Projeto {}",
                                self.ui.project_props.kind.display_name()
                            );
                            egui::Frame::new()
                                .fill(ACCENT.gamma_multiply(0.16))
                                .stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.6)))
                                .corner_radius(4)
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(kind_badge).size(11.0).strong().color(ACCENT),
                                    );
                                });
                        });
                    });
                });

                ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("project-props-scroll")
                        .auto_shrink([false, false])
                        .max_height(body_rect.height())
                        .show(ui, |ui| {
                            let content_w = (body_rect.width() - 14.0).max(220.0);
                            ui.set_max_width(content_w);
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);

                            render_readonly_identity(ui, &self.ui.project_props, content_w);

                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(4.0);

                            label(ui, "Descrição", MUTED, 12.0);
                            ui.add(
                                TextEdit::singleline(&mut self.ui.project_props.description)
                                    .hint_text("Descrição opcional salva em .black-hole/project.dat")
                                    .desired_width(content_w),
                            );
                            if self.ui.project_props.kind == ProjectKind::Maven {
                                ui.label(
                                    RichText::new(
                                        "Salva nos metadados da IDE (.black-hole/project.dat); o pom.xml não é alterado.",
                                    )
                                    .size(11.0)
                                    .color(MUTED),
                                );
                            }

                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(4.0);

                            render_project_jdk_section(
                                ui,
                                &mut self.ui.project_props,
                                workspace_jdk_info.as_ref(),
                                workspace_jdk_configured.as_deref(),
                                content_w,
                                &mut manual_action,
                            );

                            ui.add_space(4.0);
                            ui.separator();
                            ui.add_space(4.0);

                            if self.ui.project_props.kind == ProjectKind::Java {
                                cp_actions = render_classpath_editor(
                                    ui,
                                    &self.ui.project_props.classpath,
                                    &workspace_libs,
                                    content_w,
                                );
                            } else {
                                label(ui, "Dependências Maven", MUTED, 12.0);
                                ui.label(
                                    RichText::new(
                                        "Projetos Maven resolvem dependências diretamente pelo pom.xml.",
                                    )
                                    .size(11.5)
                                    .color(SECONDARY),
                                );
                            }
                        });
                });

                ui.scope_builder(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Persiste em .black-hole/project.dat e no workspace")
                                .size(11.5)
                                .color(MUTED),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ide_primary_button(ui, "Salvar", true, Vec2::new(96.0, 28.0))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                submit_requested = true;
                            }
                            if ide_secondary_button(ui, "Cancelar", Vec2::new(88.0, 28.0))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                cancel_requested = true;
                            }
                        });
                    });
                });
            });

        if !open || cancel_requested {
            self.close_project_properties_dialog();
            return;
        }

        if let Some(action) = manual_action {
            self.handle_project_props_manual_jdk(action);
        }
        for cp_action in cp_actions {
            self.handle_project_props_classpath_action(cp_action);
        }
        if submit_requested {
            let _ = self.save_project_properties();
        }
    }

    fn handle_project_props_manual_jdk(&mut self, action: ManualJdkWidgetAction) {
        match action {
            ManualJdkWidgetAction::Browse => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Selecionar pasta raiz do JDK (contendo bin/javac)")
                    .pick_folder()
                {
                    self.ui.project_props.jdk_mode = ProjectJdkSelectionMode::Manual;
                    self.ui.project_props.manual_jdk_input = folder.display().to_string();
                    self.ui.project_props.sync_manual_jdk_validation();
                    self.ui.project_props.error = None;
                }
            }
            ManualJdkWidgetAction::Reset => {
                self.ui.project_props.manual_jdk_input.clear();
                self.ui.project_props.jdk_mode = ProjectJdkSelectionMode::WorkspaceDefault;
                self.ui.project_props.sync_manual_jdk_validation();
                self.ui.project_props.error = None;
            }
        }
    }

    fn handle_project_props_classpath_action(&mut self, action: ClasspathEditorAction) {
        match action {
            ClasspathEditorAction::AddJars => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Selecionar bibliotecas .jar")
                    .add_filter("Bibliotecas Java (JAR)", &["jar"])
                    .pick_files()
                {
                    for file in files {
                        add_classpath_jar_item(&mut self.ui.project_props.classpath, file);
                    }
                }
            }
            ClasspathEditorAction::AddDir => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Selecionar pasta de classes ou JARs")
                    .pick_folder()
                {
                    add_classpath_dir_item(&mut self.ui.project_props.classpath, folder);
                }
            }
            ClasspathEditorAction::ToggleWorkspaceLib(path) => {
                toggle_workspace_lib_item(&mut self.ui.project_props.classpath, path);
            }
            ClasspathEditorAction::Remove(idx) => {
                if idx < self.ui.project_props.classpath.len() {
                    self.ui.project_props.classpath.remove(idx);
                }
            }
            ClasspathEditorAction::SetKind(idx, kind) => {
                set_classpath_item_kind(&mut self.ui.project_props.classpath, idx, kind);
            }
        }
    }
}

fn render_readonly_identity(ui: &mut egui::Ui, state: &ProjectPropsState, content_w: f32) {
    label(ui, "Identificação (somente leitura)", MUTED, 12.0);
    egui::Frame::new()
        .fill(EDITOR)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_max_width((content_w - 20.0).max(180.0));
            ui.horizontal(|ui| {
                label(ui, "Nome:", SECONDARY, 11.5);
                ui.add(
                    egui::Label::new(
                        RichText::new(&state.project_name)
                            .size(12.0)
                            .strong()
                            .color(TEXT),
                    )
                    .truncate(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("Tipo: {}", state.kind.display_name()))
                            .size(11.5)
                            .color(ACCENT),
                    );
                });
            });
            let path_display = state.project_root.display().to_string();
            ui.horizontal(|ui| {
                label(ui, "Pasta:", SECONDARY, 11.5);
                ui.add(
                    egui::Label::new(RichText::new(&path_display).size(11.5).color(MUTED))
                        .truncate(),
                )
                .on_hover_text(path_display);
            });
        });
}

fn render_project_jdk_section(
    ui: &mut egui::Ui,
    state: &mut ProjectPropsState,
    workspace_jdk_info: Option<&JdkInfo>,
    workspace_jdk_configured: Option<&Path>,
    content_w: f32,
    manual_action: &mut Option<ManualJdkWidgetAction>,
) {
    label(ui, "Versão do Java e JDK do projeto", MUTED, 12.0);
    if let Some(choice) = render_java_version_combo(
        ui,
        "project-props-java-version",
        state.java_version,
        state.selected_detected_jdk_home.as_deref(),
        &state.detected_jdks,
        state.jdk_discovery_in_progress,
        content_w,
    ) {
        state.java_version = choice.version;
        state.selected_detected_jdk_home = choice.jdk_home;
        state.error = None;
    }

    ui.add_space(2.0);
    label(
        ui,
        "Origem do JDK para compilação e execução",
        SECONDARY,
        11.5,
    );
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(
                state.jdk_mode == ProjectJdkSelectionMode::WorkspaceDefault,
                "Usar padrão do Workspace",
            )
            .clicked()
        {
            state.jdk_mode = ProjectJdkSelectionMode::WorkspaceDefault;
            state.error = None;
        }
        let detected_for_ver = state.selected_detected_jdk();
        let detected_btn_label = detected_for_ver
            .map(JdkInfo::runtime_short_label)
            .unwrap_or_else(|| format!("JDK {}", state.java_version.display_code()));
        ui.add_enabled_ui(detected_for_ver.is_some(), |ui| {
            if ui
                .selectable_label(
                    state.jdk_mode == ProjectJdkSelectionMode::DetectedForVersion,
                    detected_btn_label,
                )
                .clicked()
            {
                state.jdk_mode = ProjectJdkSelectionMode::DetectedForVersion;
                state.error = None;
            }
        });
        if ui
            .selectable_label(
                state.jdk_mode == ProjectJdkSelectionMode::Manual,
                "Pasta JDK manual",
            )
            .clicked()
        {
            state.jdk_mode = ProjectJdkSelectionMode::Manual;
            state.error = None;
        }
    });

    match state.jdk_mode {
        ProjectJdkSelectionMode::WorkspaceDefault => {
            let summary = if let Some(info) = workspace_jdk_info {
                format!(
                    "Padrão do Workspace: {} ({})",
                    info.runtime_short_label(),
                    info.home.display()
                )
            } else if let Some(path) = workspace_jdk_configured {
                format!("Padrão do Workspace configurado: {}", path.display())
            } else {
                "Padrão do Workspace: JDK automático do sistema".to_owned()
            };
            ui.add(
                egui::Label::new(RichText::new(&summary).size(11.5).color(SECONDARY)).truncate(),
            )
            .on_hover_text(summary);
            if let Some(info) = workspace_jdk_info
                && info.major_version < state.java_version.major
            {
                ui.label(
                    RichText::new(format!(
                        "O JDK padrão atual ({}) é anterior à versão alvo {}.",
                        info.version,
                        state.java_version.display_label()
                    ))
                    .size(11.5)
                    .color(WARNING),
                );
            }
        }
        ProjectJdkSelectionMode::DetectedForVersion => {
            if state.jdk_discovery_in_progress {
                ui.label(
                    RichText::new("Buscando JDKs instalados…")
                        .size(11.5)
                        .color(SECONDARY),
                );
            } else if let Some(jdk) = state.selected_detected_jdk() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    icons::draw_inline(ui, Icon::Check, 12.0, crate::theme::SUCCESS);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{} ({})",
                                jdk.runtime_short_label(),
                                jdk.home.display()
                            ))
                            .size(11.5)
                            .color(crate::theme::SUCCESS),
                        )
                        .truncate(),
                    )
                    .on_hover_text(jdk.home.display().to_string());
                });
            } else {
                ui.label(
                    RichText::new(format!(
                        "Nenhum JDK {} detectado automaticamente.",
                        state.java_version.display_code()
                    ))
                    .size(11.5)
                    .color(WARNING),
                );
            }
        }
        ProjectJdkSelectionMode::Manual => {
            let warning = state.manual_jdk_warning();
            *manual_action = render_manual_jdk_input(
                ui,
                &mut state.manual_jdk_input,
                state.manual_jdk_status.as_ref(),
                warning.as_deref(),
                "Caminho raiz do JDK (contendo bin/javac)",
                "Padrão WS",
                content_w,
            );
        }
    }
}

use super::workspace_ui::helpers::ide_secondary_button;
use crate::documents::same_file_path;
use crate::icons::{self, Icon};
use crate::projects::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, SUPPORTED_JAVA_VERSIONS,
};
use crate::runtime::JdkInfo;
use crate::theme::{
    ACCENT, BORDER, CANVAS, EDITOR, ERROR, MUTED, RAISED, SECONDARY, SUCCESS, TEXT, WARNING, label,
};
use eframe::egui::{self, Align, Layout, RichText, Stroke, TextEdit, Vec2};
use std::path::{Path, PathBuf};

/// Entrada editável de classpath compartilhada entre o Wizard de Projetos e Propriedades do Projeto.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::app) struct ClasspathItem {
    pub(in crate::app) kind: ClasspathEntryKind,
    pub(in crate::app) path: PathBuf,
    pub(in crate::app) is_dir: bool,
    pub(in crate::app) already_in_lib: bool,
}

impl ClasspathItem {
    pub(in crate::app) fn file_label(&self) -> String {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| self.path.display().to_string())
    }

    pub(in crate::app) fn to_classpath_entry(&self) -> ClasspathEntry {
        ClasspathEntry::new(self.kind, self.path.clone())
    }
}

pub(in crate::app) fn detected_jdk_for_version(
    detected_jdks: &[JdkInfo],
    version: JavaVersionSpec,
) -> Option<&JdkInfo> {
    detected_jdks
        .iter()
        .find(|jdk| jdk.major_version == version.major)
}

pub(in crate::app) fn add_classpath_jar_item(
    items: &mut Vec<ClasspathItem>,
    path: PathBuf,
) -> bool {
    if items
        .iter()
        .any(|e| !e.is_dir && same_file_path(&e.path, &path))
    {
        return false;
    }
    items.push(ClasspathItem {
        kind: ClasspathEntryKind::CopyToLib,
        path,
        is_dir: false,
        already_in_lib: false,
    });
    true
}

pub(in crate::app) fn add_classpath_dir_item(
    items: &mut Vec<ClasspathItem>,
    path: PathBuf,
) -> bool {
    if items
        .iter()
        .any(|e| e.is_dir && same_file_path(&e.path, &path))
    {
        return false;
    }
    items.push(ClasspathItem {
        kind: ClasspathEntryKind::Reference,
        path,
        is_dir: true,
        already_in_lib: false,
    });
    true
}

pub(in crate::app) fn has_workspace_lib_item(items: &[ClasspathItem], path: &Path) -> bool {
    items
        .iter()
        .any(|e| e.kind == ClasspathEntryKind::WorkspaceLib && same_file_path(&e.path, path))
}

pub(in crate::app) fn toggle_workspace_lib_item(items: &mut Vec<ClasspathItem>, path: PathBuf) {
    if let Some(pos) = items
        .iter()
        .position(|e| e.kind == ClasspathEntryKind::WorkspaceLib && same_file_path(&e.path, &path))
    {
        items.remove(pos);
    } else {
        items.push(ClasspathItem {
            kind: ClasspathEntryKind::WorkspaceLib,
            path,
            is_dir: false,
            already_in_lib: false,
        });
    }
}

pub(in crate::app) fn set_classpath_item_kind(
    items: &mut [ClasspathItem],
    index: usize,
    kind: ClasspathEntryKind,
) -> bool {
    let Some(entry) = items.get_mut(index) else {
        return false;
    };
    if entry.already_in_lib || (entry.is_dir && kind == ClasspathEntryKind::CopyToLib) {
        return false;
    }
    entry.kind = kind;
    true
}

pub(in crate::app) enum ManualJdkWidgetAction {
    Browse,
    Reset,
}

pub(in crate::app) enum ClasspathEditorAction {
    AddJars,
    AddDir,
    ToggleWorkspaceLib(PathBuf),
    Remove(usize),
    SetKind(usize, ClasspathEntryKind),
}

pub(in crate::app) fn format_java_combo_label(spec: JavaVersionSpec, detected: bool) -> String {
    let base = spec.display_label();
    if detected {
        format!("{base} · Detectado")
    } else {
        base
    }
}

/// Seletor de versão Java (`1.8`–`26`) com destaque para JDKs detectados.
/// Retorna `Some(spec)` quando o usuário escolhe uma nova versão no combo.
pub(in crate::app) fn ordered_java_versions_for_combo(
    detected_jdks: &[JdkInfo],
) -> Vec<(JavaVersionSpec, bool)> {
    let mut detected = Vec::new();
    let mut undetected = Vec::new();
    for &spec in SUPPORTED_JAVA_VERSIONS.iter().rev() {
        if detected_jdk_for_version(detected_jdks, spec).is_some() {
            detected.push((spec, true));
        } else {
            undetected.push((spec, false));
        }
    }
    detected.extend(undetected);
    detected
}

pub(in crate::app) fn render_java_version_combo(
    ui: &mut egui::Ui,
    combo_id_salt: &str,
    java_version: JavaVersionSpec,
    detected_jdks: &[JdkInfo],
    jdk_discovery_in_progress: bool,
    show_detected_status: bool,
    content_w: f32,
) -> Option<JavaVersionSpec> {
    let mut selected_next = None;
    let selected_detected = detected_jdk_for_version(detected_jdks, java_version).is_some();
    let selected_label = format_java_combo_label(java_version, selected_detected);

    egui::ComboBox::from_id_salt(combo_id_salt)
        .width(content_w)
        .selected_text(selected_label)
        .show_ui(ui, |ui| {
            let mut prev_was_detected = false;
            for (spec, detected) in ordered_java_versions_for_combo(detected_jdks) {
                if prev_was_detected && !detected {
                    ui.separator();
                }
                prev_was_detected = detected;
                let item_label = format_java_combo_label(spec, detected);
                let is_selected = java_version == spec;
                let text = if detected {
                    RichText::new(item_label).color(if is_selected { ACCENT } else { SUCCESS })
                } else {
                    RichText::new(item_label).color(if is_selected { ACCENT } else { TEXT })
                };
                if ui.selectable_label(is_selected, text).clicked() {
                    selected_next = Some(spec);
                }
            }
        });

    if show_detected_status {
        if jdk_discovery_in_progress {
            ui.label(
                RichText::new("● Buscando JDKs instalados na máquina…")
                    .size(11.5)
                    .color(SECONDARY),
            );
        } else if let Some(jdk) = detected_jdk_for_version(detected_jdks, java_version) {
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "● JDK {} detectado: {}",
                        jdk.version,
                        jdk.home.display()
                    ))
                    .size(11.5)
                    .color(SUCCESS),
                )
                .truncate(),
            )
            .on_hover_text(jdk.home.display().to_string());
        } else {
            ui.label(
                RichText::new(format!(
                    "● Nenhum JDK {} detectado automaticamente (usará o padrão do runtime ou pasta manual)",
                    java_version.display_code()
                ))
                .size(11.5)
                .color(WARNING),
            );
        }
    }

    selected_next
}

/// Linha de entrada de pasta JDK manual com botões `Pasta JDK…` e `Auto`, além do status validado.
pub(in crate::app) fn render_manual_jdk_input(
    ui: &mut egui::Ui,
    manual_jdk_input: &mut String,
    manual_jdk_status: Option<&Result<JdkInfo, String>>,
    compatibility_warning: Option<&str>,
    hint_text: &str,
    reset_label: &str,
    content_w: f32,
) -> Option<ManualJdkWidgetAction> {
    let mut action = None;
    let has_manual = !manual_jdk_input.trim().is_empty();
    let reset_btn_w = if reset_label.len() > 6 { 72.0 } else { 50.0 };
    let jdk_btn_w = if has_manual {
        90.0 + reset_btn_w + 8.0
    } else {
        96.0
    };
    let jdk_input_w = (content_w - jdk_btn_w - 6.0).max(100.0);

    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(manual_jdk_input)
                .hint_text(hint_text)
                .desired_width(jdk_input_w)
                .min_size(Vec2::new(jdk_input_w, 30.0))
                .align(egui::Align2::LEFT_CENTER),
        );
        if ide_secondary_button(ui, "Pasta JDK…", Vec2::new(90.0, 30.0))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            action = Some(ManualJdkWidgetAction::Browse);
        }
        if has_manual
            && ide_secondary_button(ui, reset_label, Vec2::new(reset_btn_w, 30.0))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            action = Some(ManualJdkWidgetAction::Reset);
        }
    });

    if let Some(warning) = compatibility_warning {
        ui.label(RichText::new(warning).size(11.5).color(WARNING));
    } else if has_manual && let Some(Ok(info)) = manual_jdk_status {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "✓ JDK manual válido: {} ({})",
                    info.version,
                    info.home.display()
                ))
                .size(11.5)
                .color(SUCCESS),
            )
            .truncate(),
        )
        .on_hover_text(info.home.display().to_string());
    }

    action
}

/// Editor reutilizável de Classpath para projetos Java (JARs, pastas e bibliotecas do Workspace).
pub(in crate::app) fn render_classpath_editor(
    ui: &mut egui::Ui,
    classpath: &[ClasspathItem],
    workspace_libs: &[PathBuf],
    content_w: f32,
) -> Vec<ClasspathEditorAction> {
    let mut actions = Vec::new();
    label(ui, "Classpath (bibliotecas JAR e pastas)", MUTED, 12.0);
    ui.horizontal(|ui| {
        if ide_secondary_button(ui, "Adicionar JAR…", Vec2::new(118.0, 26.0))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            actions.push(ClasspathEditorAction::AddJars);
        }
        if ide_secondary_button(ui, "Adicionar pasta…", Vec2::new(124.0, 26.0))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            actions.push(ClasspathEditorAction::AddDir);
        }
    });

    if !workspace_libs.is_empty() {
        ui.add_space(2.0);
        label(ui, "Bibliotecas do Workspace", SECONDARY, 11.5);
        for lib_path in workspace_libs {
            let mut checked = has_workspace_lib_item(classpath, lib_path);
            let lib_name = lib_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("lib.jar");
            if ui
                .checkbox(&mut checked, lib_name)
                .on_hover_text(lib_path.display().to_string())
                .changed()
            {
                actions.push(ClasspathEditorAction::ToggleWorkspaceLib(lib_path.clone()));
            }
        }
    }

    let custom_entries: Vec<(usize, &ClasspathItem)> = classpath
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.kind != ClasspathEntryKind::WorkspaceLib)
        .collect();

    if custom_entries.is_empty() && workspace_libs.is_empty() {
        ui.label(
            RichText::new("Nenhuma biblioteca adicionada ao classpath.")
                .size(11.5)
                .color(MUTED),
        );
        return actions;
    }

    for (idx, entry) in custom_entries {
        egui::Frame::new()
            .fill(EDITOR)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(5)
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.set_max_width((content_w - 18.0).max(160.0));
                ui.horizontal(|ui| {
                    icons::draw_inline(
                        ui,
                        if entry.is_dir {
                            Icon::Folder
                        } else {
                            Icon::Archive
                        },
                        13.0,
                        ACCENT,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("×").size(12.0).color(ERROR))
                                    .fill(CANVAS)
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .min_size(Vec2::new(22.0, 20.0)),
                            )
                            .on_hover_text("Remover do classpath")
                            .clicked()
                        {
                            actions.push(ClasspathEditorAction::Remove(idx));
                        }

                        if entry.is_dir {
                            ui.label(
                                RichText::new("Referenciar pasta")
                                    .size(11.0)
                                    .color(MUTED),
                            );
                        } else if entry.already_in_lib {
                            ui.label(RichText::new("Em lib/").size(11.0).color(MUTED));
                        } else {
                            let next_kind = if entry.kind == ClasspathEntryKind::CopyToLib {
                                ClasspathEntryKind::Reference
                            } else {
                                ClasspathEntryKind::CopyToLib
                            };
                            let mode_text = if entry.kind == ClasspathEntryKind::CopyToLib {
                                "Copiar para lib/"
                            } else {
                                "Referenciar"
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(mode_text).size(11.0).color(TEXT),
                                    )
                                    .fill(RAISED)
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .min_size(Vec2::new(98.0, 20.0)),
                                )
                                .on_hover_text(
                                    "Clique para alternar entre copiar para lib/ e referenciar caminho",
                                )
                                .clicked()
                            {
                                actions.push(ClasspathEditorAction::SetKind(idx, next_kind));
                            }
                        }

                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(entry.file_label()).size(12.0).color(TEXT),
                                )
                                .truncate(),
                            )
                            .on_hover_text(entry.path.display().to_string());
                        });
                    });
                });
            });
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_jdk(major: u16) -> JdkInfo {
        JdkInfo {
            home: PathBuf::from(format!(r"C:\jdks\jdk-{major}")),
            version: format!("{major}.0.1"),
            major_version: major,
            java_bin: PathBuf::from(format!(r"C:\jdks\jdk-{major}\bin\java.exe")),
            javac_bin: PathBuf::from(format!(r"C:\jdks\jdk-{major}\bin\javac.exe")),
        }
    }

    #[test]
    fn ordered_java_versions_lists_detected_desc_then_remaining_26_to_8() {
        let detected = vec![fake_jdk(17), fake_jdk(25), fake_jdk(8)];
        let ordered = ordered_java_versions_for_combo(&detected);

        let expected_majors: Vec<(u16, bool)> = vec![
            (25, true),
            (17, true),
            (8, true),
            (26, false),
            (24, false),
            (23, false),
            (22, false),
            (21, false),
            (20, false),
            (19, false),
            (18, false),
            (16, false),
            (15, false),
            (14, false),
            (13, false),
            (12, false),
            (11, false),
            (10, false),
            (9, false),
        ];
        let actual: Vec<(u16, bool)> = ordered
            .into_iter()
            .map(|(spec, is_det)| (spec.major, is_det))
            .collect();
        assert_eq!(actual, expected_majors);
    }
}

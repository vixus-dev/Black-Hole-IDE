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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct JavaJdkChoice {
    pub(in crate::app) version: JavaVersionSpec,
    pub(in crate::app) jdk_home: Option<PathBuf>,
}

pub(in crate::app) fn detected_jdk_for_version(
    detected_jdks: &[JdkInfo],
    version: JavaVersionSpec,
) -> Option<&JdkInfo> {
    detected_jdks
        .iter()
        .find(|jdk| jdk.major_version == version.major)
}

pub(in crate::app) fn find_selected_detected_jdk<'a>(
    detected_jdks: &'a [JdkInfo],
    version: JavaVersionSpec,
    selected_jdk_home: Option<&Path>,
) -> Option<&'a JdkInfo> {
    if let Some(selected_home) = selected_jdk_home
        && let Some(exact) = detected_jdks
            .iter()
            .find(|jdk| same_file_path(&jdk.home, selected_home))
    {
        return Some(exact);
    }
    detected_jdk_for_version(detected_jdks, version)
}

pub(in crate::app) fn format_detected_jdk_combo_label(
    jdk: &JdkInfo,
    all_detected: &[JdkInfo],
) -> String {
    let base = jdk.combo_label();
    let duplicate_label = all_detected
        .iter()
        .filter(|other| {
            other.major_version == jdk.major_version
                && other
                    .vendor_label()
                    .eq_ignore_ascii_case(jdk.vendor_label())
        })
        .count()
        > 1;
    if duplicate_label {
        format!("{base} ({})", jdk.version)
    } else {
        base
    }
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

/// Seletor de versão Java (`1.8`–`26`) listando cada JDK detectado individualmente
/// (`<Fornecedor> · Java <major>`) seguido das versões genéricas sem JDK instalado.
#[cfg(test)]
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

pub(in crate::app) fn undetected_java_versions(detected_jdks: &[JdkInfo]) -> Vec<JavaVersionSpec> {
    SUPPORTED_JAVA_VERSIONS
        .iter()
        .rev()
        .copied()
        .filter(|&spec| detected_jdk_for_version(detected_jdks, spec).is_none())
        .collect()
}

pub(in crate::app) fn render_java_version_combo(
    ui: &mut egui::Ui,
    combo_id_salt: &str,
    java_version: JavaVersionSpec,
    selected_jdk_home: Option<&Path>,
    detected_jdks: &[JdkInfo],
    jdk_discovery_in_progress: bool,
    content_w: f32,
) -> Option<JavaJdkChoice> {
    let mut selected_next = None;
    let active_detected =
        find_selected_detected_jdk(detected_jdks, java_version, selected_jdk_home);
    let selected_label = active_detected
        .map(|jdk| format_detected_jdk_combo_label(jdk, detected_jdks))
        .unwrap_or_else(|| java_version.display_label());
    let hover_tip =
        active_detected.map(|jdk| format!("JDK {} · {}", jdk.version, jdk.home.display()));

    let combo_resp = egui::ComboBox::from_id_salt(combo_id_salt)
        .width(content_w)
        .selected_text(selected_label)
        .show_ui(ui, |ui| {
            let mut listed_detected = false;
            for jdk in detected_jdks {
                let Some(spec) = jdk.version_spec() else {
                    continue;
                };
                listed_detected = true;
                let item_label = format_detected_jdk_combo_label(jdk, detected_jdks);
                let is_selected =
                    active_detected.is_some_and(|sel| same_file_path(&sel.home, &jdk.home));
                let text =
                    RichText::new(item_label).color(if is_selected { ACCENT } else { SUCCESS });
                if ui
                    .selectable_label(is_selected, text)
                    .on_hover_text(format!("JDK {} · {}", jdk.version, jdk.home.display()))
                    .clicked()
                {
                    selected_next = Some(JavaJdkChoice {
                        version: spec,
                        jdk_home: Some(jdk.home.clone()),
                    });
                }
            }

            let undetected = undetected_java_versions(detected_jdks);
            if listed_detected && !undetected.is_empty() {
                ui.separator();
            }
            for spec in undetected {
                let is_selected = active_detected.is_none() && java_version == spec;
                let text = RichText::new(spec.display_label()).color(if is_selected {
                    ACCENT
                } else {
                    TEXT
                });
                if ui.selectable_label(is_selected, text).clicked() {
                    selected_next = Some(JavaJdkChoice {
                        version: spec,
                        jdk_home: None,
                    });
                }
            }
        });

    if let Some(tip) = hover_tip {
        combo_resp.response.on_hover_text(tip);
    }

    if jdk_discovery_in_progress {
        ui.label(
            RichText::new("Buscando JDKs instalados…")
                .size(11.5)
                .color(SECONDARY),
        );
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
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            icons::draw_inline(ui, Icon::Check, 12.0, SUCCESS);
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "JDK manual válido: {} ({})",
                        info.runtime_short_label(),
                        info.home.display()
                    ))
                    .size(11.5)
                    .color(SUCCESS),
                )
                .truncate(),
            )
            .on_hover_text(info.home.display().to_string());
        });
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
                        let (rm_rect, rm_resp) =
                            ui.allocate_exact_size(Vec2::new(22.0, 20.0), egui::Sense::click());
                        let rm_resp = rm_resp
                            .on_hover_text("Remover do classpath")
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        ui.painter().rect(
                            rm_rect,
                            4.0,
                            if rm_resp.hovered() {
                                ERROR.gamma_multiply(0.16)
                            } else {
                                CANVAS
                            },
                            Stroke::new(
                                1.0,
                                if rm_resp.hovered() {
                                    ERROR.gamma_multiply(0.75)
                                } else {
                                    BORDER
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        icons::draw(ui.painter(), rm_rect.shrink(4.5), Icon::Close, ERROR);
                        if rm_resp.clicked() {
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
            vendor: Some("Amazon Corretto".to_owned()),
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

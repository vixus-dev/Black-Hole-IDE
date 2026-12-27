use super::super::BlackHoleApp;
use super::super::palette::SearchScopeMode;
use super::super::state::SettingsDraft;
use crate::{
    projects::default_projects_base_dir,
    settings::{THEME_CATALOG, ThemeCardSpec},
    theme::{
        ACCENT, BORDER, EDITOR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, WARNING, label,
    },
};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, TextEdit, Vec2,
};

impl BlackHoleApp {
    pub(super) fn settings_tab_general(
        &self,
        ui: &mut egui::Ui,
        draft: &mut SettingsDraft,
        pick_jdk_folder: &mut bool,
        pick_projects_dir: &mut bool,
    ) {
        label(ui, "Execução Java (JDK 21)", MUTED, 12.0);
        ui.add_space(8.0);
        ui.checkbox(
            &mut draft.auto_save_run,
            "Salvar arquivos do projeto antes de executar",
        );
        ui.label(
            RichText::new(
                "Quando desligado (padrão), a IDE pergunta se você deseja salvar ou executar a última compilação válida",
            )
            .size(13.0)
            .color(SECONDARY),
        );
        ui.add_space(12.0);

        label(ui, "Caminho do JDK 21 (JAVA_HOME)", TEXT, 13.0);
        match self.exec.runtime.cached_jdk_status() {
            Some(Ok(info)) => {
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
                    .size(12.0)
                    .color(SUCCESS),
                );
            }
            Some(Err(error)) => {
                ui.label(
                    RichText::new(format!("● {error}"))
                        .size(12.0)
                        .color(WARNING),
                );
            }
            None => {
                ui.label(
                    RichText::new("● Verificando JDK em segundo plano…")
                        .size(12.0)
                        .color(SECONDARY),
                );
            }
        }
        ui.add_space(4.0);
        ui.add(
            TextEdit::singleline(&mut draft.jdk_path_input)
                .hint_text("Detecção automática (JAVA_HOME)")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Selecionar pasta").clicked() {
                *pick_jdk_folder = true;
            }
            if ui.button("Usar automático").clicked() {
                draft.jdk_path_input.clear();
            }
        });
        ui.add_space(4.0);
        ui.checkbox(
            &mut draft.preferences.hide_class_files,
            "Esconder arquivos .class no Explorador e na busca rápida",
        );
        ui.checkbox(
            &mut draft.preferences.hide_black_hole_dir,
            "Esconder pasta .black-hole no Explorador e na busca rápida",
        );
        ui.checkbox(
            &mut draft.preferences.hide_build_and_ide_dirs,
            "Esconder pastas de build e IDE (build, out, dist, .gradle, .idea)",
        );

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        label(ui, "Projetos", MUTED, 12.0);
        ui.add_space(4.0);
        label(ui, "Pasta padrão de projetos", TEXT, 13.0);
        let fallback_projects_dir = default_projects_base_dir();
        ui.label(
            RichText::new(format!(
                "Pré-preenchida ao criar novos projetos Java ou Maven (padrão automático: {}).",
                fallback_projects_dir.display()
            ))
            .size(12.0)
            .color(SECONDARY),
        );
        ui.add_space(4.0);
        ui.add(
            TextEdit::singleline(&mut draft.default_projects_dir_input)
                .hint_text(fallback_projects_dir.display().to_string())
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Procurar...").clicked() {
                *pick_projects_dir = true;
            }
            if !draft.default_projects_dir_input.trim().is_empty()
                && ui.button("Usar padrão automático").clicked()
            {
                draft.default_projects_dir_input.clear();
            }
        });

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        label(ui, "Painéis e busca rápida", MUTED, 12.0);
        ui.add_space(4.0);
        ui.checkbox(&mut draft.explorer_open, "Mostrar painel do Explorador");
        ui.checkbox(&mut draft.console_open, "Mostrar painel de Console");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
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
                    ACCENT.gamma_multiply(0.18)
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

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        label(ui, "Changelog e atualizações", MUTED, 12.0);
        ui.add_space(4.0);
        ui.checkbox(
            &mut draft.preferences.auto_check_updates,
            "Destacar aviso de novas versões e changelog nas Configurações",
        );
    }
}

pub(super) fn settings_tab_editor(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    label(ui, "Tipografia e leitura", MUTED, 12.0);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Tamanho do código:");
        ui.add(egui::Slider::new(&mut draft.font_size, 12.0..=22.0).suffix(" px"));
    });
    ui.add_space(4.0);

    // Prévia ao vivo do tamanho da fonte
    egui::Frame::new()
        .fill(EDITOR)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(
                    "public static void main(String[] args) { System.out.println(\"Black Hole\"); }",
                )
                .font(FontId::monospace(draft.font_size.clamp(12.0, 22.0)))
                .color(ACCENT),
            );
        });
}

pub(super) fn settings_tab_themes(ui: &mut egui::Ui, draft: &mut SettingsDraft) {
    label(ui, "Tema", MUTED, 12.0);
    ui.add_space(8.0);

    for spec in THEME_CATALOG.iter().filter(|spec| spec.available) {
        let is_selected = spec.id == Some(draft.preferences.theme_id);
        if draw_theme_preview_card(ui, spec, is_selected)
            && let Some(id) = spec.id
        {
            draft.preferences.theme_id = id;
        }
        ui.add_space(8.0);
    }
}

fn draw_theme_preview_card(ui: &mut egui::Ui, spec: &ThemeCardSpec, selected: bool) -> bool {
    let mut clicked = false;
    let card_frame = egui::Frame::new()
        .fill(if selected { RAISED } else { SURFACE })
        .stroke(Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected { ACCENT } else { BORDER },
        ))
        .corner_radius(7)
        .inner_margin(egui::Margin::same(8));

    let resp = card_frame
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            ui.set_width(avail_w);
            ui.horizontal(|ui| {
                // Miniatura visual responsiva do tema
                let preview_w = (avail_w * 0.33).clamp(108.0, 158.0);
                let preview_h = (preview_w * 0.56).round();
                let (preview_rect, _) =
                    ui.allocate_exact_size(Vec2::new(preview_w, preview_h), Sense::hover());
                paint_theme_mini_preview(ui.painter(), preview_rect, spec);

                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(spec.name).size(13.5).strong().color(TEXT));
                        if selected {
                            egui::Frame::new()
                                .fill(spec.accent.gamma_multiply(0.18))
                                .stroke(Stroke::new(1.0, spec.accent))
                                .corner_radius(4)
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    label(ui, "Ativo", spec.accent, 12.0);
                                });
                        }
                    });
                    ui.add_space(4.0);
                    label(ui, spec.subtitle, SECONDARY, 12.0);
                    ui.add_space(8.0);
                    // Paleta de cores do tema
                    ui.horizontal_wrapped(|ui| {
                        label(ui, "Paleta:", MUTED, 12.0);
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
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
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

    let scale_x = (rect.width() / 166.0).clamp(0.65, 1.0);
    let scale_y = (rect.height() / 92.0).clamp(0.65, 1.0);

    // Barra superior mini
    let top_h = (14.0 * scale_y).round();
    let top_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + top_h));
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
                top_rect.left() + 8.0 * scale_x + idx as f32 * 7.5 * scale_x,
                top_rect.center().y,
            ),
            2.1 * scale_x,
            dot_color,
        );
    }
    // Pill executar na barra
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(top_rect.right() - 25.0 * scale_x, top_rect.top() + 3.0),
            Vec2::new(20.0 * scale_x, (top_h - 6.0).max(5.0)),
        ),
        CornerRadius::same(2),
        spec.accent,
    );

    // Sidebar esquerda mini
    let status_h = (10.0 * scale_y).round();
    let side_w = (38.0 * scale_x).round();
    let side_rect = Rect::from_min_max(
        Pos2::new(rect.left(), top_rect.bottom()),
        Pos2::new(rect.left() + side_w, rect.bottom() - status_h),
    );
    painter.rect_filled(
        side_rect,
        CornerRadius::ZERO,
        spec.surface.gamma_multiply(0.85),
    );
    for row in 0..4 {
        let y = side_rect.top() + (8.0 + row as f32 * 10.5) * scale_y;
        let w = (if row == 1 { 22.0 } else { 16.0 }) * scale_x;
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(side_rect.left() + 6.0 * scale_x, y),
                Vec2::new(w, 3.8),
            ),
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
        Pos2::new(rect.right(), rect.bottom() - status_h),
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
        let mut x = ed_rect.left() + 8.0 * scale_x;
        for (w, color) in segments {
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(x, ed_rect.top() + dy * scale_y),
                    Vec2::new(*w * scale_x, 4.0 * scale_y),
                ),
                CornerRadius::same(2),
                *color,
            );
            x += (*w + 4.5) * scale_x;
        }
    }

    // Barra de status mini
    let status_rect =
        Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - status_h), rect.max);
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

//! Renderização virtualizada $O(\text{linhas visíveis})$ de diagnósticos LSP (squiggles e tooltip).

use super::{buffer::LineIndex, cursor::EditorViewKey, input::ImePreeditState};
use crate::{
    documents::Document,
    lsp::{Diagnostic, DiagnosticCode, DiagnosticSeverity, LspPosition, utf16_col_to_utf8_char},
    theme::{ACCENT, BORDER, ERROR, GLASS_POPUP_FILL, SECONDARY, TEXT, WARNING},
};
use eframe::egui::{
    self, Color32, CornerRadius, Margin, Pos2, Rect, RichText, Shape, Stroke, text::CCursor,
};
use std::ops::RangeInclusive;

const SQUIGGLE_HALF_WAVE: f32 = 3.0;
const SQUIGGLE_AMPLITUDE: f32 = 1.5;
const MAX_TOOLTIP_ITEMS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LineColSpan {
    pub(super) start_col: usize,
    pub(super) end_col: usize,
}

/// Índice temporário apenas das linhas visíveis no viewport ($O(\text{linhas visíveis})$).
pub(super) struct VisibleDiagnostics<'a> {
    first_visible: usize,
    by_line: Vec<Vec<&'a Diagnostic>>,
}

impl<'a> VisibleDiagnostics<'a> {
    pub(super) fn collect(
        diagnostics: &'a [Diagnostic],
        visible_lines: RangeInclusive<usize>,
        line_count: usize,
    ) -> Self {
        if diagnostics.is_empty() || line_count == 0 {
            return Self {
                first_visible: 0,
                by_line: Vec::new(),
            };
        }
        let max_line = line_count - 1;
        let first_visible = (*visible_lines.start()).min(max_line);
        let last_visible = (*visible_lines.end()).min(max_line);
        if first_visible > last_visible {
            return Self {
                first_visible: 0,
                by_line: Vec::new(),
            };
        }

        let mut by_line = vec![Vec::new(); last_visible - first_visible + 1];
        for diag in diagnostics {
            let (start, end) = normalize_lsp_range(diag.range.start, diag.range.end);
            let start_line = (start.line as usize).min(max_line);
            let mut end_line = (end.line as usize).min(max_line).max(start_line);
            if end_line > start_line && (end.line as usize) == end_line && end.character == 0 {
                end_line -= 1;
            }
            if end_line < first_visible || start_line > last_visible {
                continue;
            }
            for line_idx in start_line.max(first_visible)..=end_line.min(last_visible) {
                by_line[line_idx - first_visible].push(diag);
            }
        }
        // Pinta severidades menores primeiro para que erros fiquem visíveis por cima.
        for line_diags in &mut by_line {
            if line_diags.len() > 1 {
                line_diags.sort_by_key(|d| std::cmp::Reverse(severity_style(d.severity_kind()).2));
            }
        }
        Self {
            first_visible,
            by_line,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.by_line.iter().all(Vec::is_empty)
    }

    pub(super) fn line_diagnostics(&self, line_idx: usize) -> &[&'a Diagnostic] {
        let Some(rel) = line_idx.checked_sub(self.first_visible) else {
            return &[];
        };
        self.by_line.get(rel).map_or(&[], Vec::as_slice)
    }
}

pub(super) fn severity_style(severity: DiagnosticSeverity) -> (Color32, &'static str, u8) {
    match severity {
        DiagnosticSeverity::Error => (ERROR, "Erro", 0),
        DiagnosticSeverity::Warning => (WARNING, "Aviso", 1),
        DiagnosticSeverity::Information => (ACCENT, "Info", 2),
        DiagnosticSeverity::Hint => (SECONDARY, "Dica", 3),
    }
}

pub(super) fn severity_color(severity: DiagnosticSeverity) -> Color32 {
    severity_style(severity).0
}

pub(super) fn format_diagnostic_source_code(diag: &Diagnostic) -> Option<String> {
    let source = diag
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let code = diag.code.as_ref().and_then(|c| match c {
        DiagnosticCode::Int(n) => Some(n.to_string()),
        DiagnosticCode::Str(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
    });
    match (source, code) {
        (Some(src), Some(c)) => Some(format!("{src} ({c})")),
        (Some(src), None) => Some(src.to_owned()),
        (None, Some(c)) => Some(c),
        (None, None) => None,
    }
}

fn normalize_lsp_range(start: LspPosition, end: LspPosition) -> (LspPosition, LspPosition) {
    if (start.line, start.character) <= (end.line, end.character) {
        (start, end)
    } else {
        (end, start)
    }
}

/// Converte o intervalo UTF-16 do diagnóstico para colunas `char` UTF-8 na linha `line_idx`.
pub(super) fn line_diagnostic_col_span(
    line_str: &str,
    line_idx: usize,
    line_count: usize,
    diag: &Diagnostic,
) -> Option<LineColSpan> {
    if line_count == 0 {
        return None;
    }
    let max_line = line_count - 1;
    let (start, end) = normalize_lsp_range(diag.range.start, diag.range.end);
    let start_line = (start.line as usize).min(max_line);
    let end_line = (end.line as usize).min(max_line).max(start_line);
    if line_idx < start_line || line_idx > end_line {
        return None;
    }

    let line_chars = line_str.chars().count();
    if start.line as usize > max_line {
        return Some(LineColSpan {
            start_col: line_chars,
            end_col: line_chars,
        });
    }
    let col_at = |pos: LspPosition| -> usize {
        if (pos.line as usize) > max_line {
            line_chars
        } else {
            utf16_col_to_utf8_char(line_str, pos.character).min(line_chars)
        }
    };
    if start_line == end_line {
        let start_col = col_at(start);
        return Some(LineColSpan {
            start_col,
            end_col: col_at(end).max(start_col),
        });
    }
    if line_idx == start_line {
        Some(LineColSpan {
            start_col: col_at(start),
            end_col: line_chars,
        })
    } else if line_idx == end_line {
        if (end.line as usize) == end_line && end.character == 0 {
            return None;
        }
        let end_col = col_at(end);
        (end_col > 0).then_some(LineColSpan {
            start_col: 0,
            end_col,
        })
    } else {
        Some(LineColSpan {
            start_col: 0,
            end_col: line_chars,
        })
    }
}

/// Pinta squiggles na linha visível `line_idx` e coleta diagnósticos sob o ponteiro.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_line_diagnostics<'a>(
    painter: &egui::Painter,
    visible: &VisibleDiagnostics<'a>,
    doc: &Document,
    line_index: &LineIndex,
    line_idx: usize,
    galley: &egui::Galley,
    text_origin_x: f32,
    y: f32,
    row_height: f32,
    mono_char_w: f32,
    code_viewport_rect: Rect,
    cursor_col: usize,
    preedit: Option<&ImePreeditState>,
    hover_pos: Option<Pos2>,
    hovered_out: &mut Vec<&'a Diagnostic>,
) {
    let diags = visible.line_diagnostics(line_idx);
    if diags.is_empty() {
        return;
    }

    let line_str = line_index.line_str(&doc.text, line_idx);
    let line_count = line_index.line_count().max(1);
    let preedit_chars = preedit.map_or(0, |p| p.text.chars().count());
    let check_hover = hover_pos
        .is_some_and(|p| p.y >= y && p.y <= y + row_height && code_viewport_rect.contains(p));
    let min_width = mono_char_w.max(6.0);
    let base_y = y + row_height - 2.0;

    for &diag in diags {
        let Some(span) = line_diagnostic_col_span(line_str, line_idx, line_count, diag) else {
            continue;
        };
        let shift = |col: usize| {
            if preedit_chars > 0 && col >= cursor_col {
                col + preedit_chars
            } else {
                col
            }
        };
        let start_col = shift(span.start_col);
        let end_col = shift(span.end_col);

        let x0 = text_origin_x + galley.pos_from_cursor(CCursor::new(start_col)).min.x;
        let raw_x1 = text_origin_x + galley.pos_from_cursor(CCursor::new(end_col)).min.x;
        let x1 = if end_col <= start_col || (raw_x1 - x0) < min_width {
            x0 + min_width
        } else {
            raw_x1
        };

        paint_squiggle(
            painter,
            x0,
            x1,
            base_y,
            severity_color(diag.severity_kind()),
            code_viewport_rect,
        );

        if check_hover
            && let Some(pos) = hover_pos
            && Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y + row_height)).contains(pos)
        {
            hovered_out.push(diag);
        }
    }
}

fn squiggle_wave_points(
    anchor_x: f32,
    draw_x0: f32,
    draw_x1: f32,
    base_y: f32,
    half_wave: f32,
    amplitude: f32,
) -> Vec<Pos2> {
    if draw_x1 <= draw_x0 {
        return Vec::new();
    }
    let y_at = |x: f32| -> f32 {
        let rel = (x - anchor_x).max(0.0);
        let seg = (rel / half_wave).floor() as usize;
        let t = (rel - seg as f32 * half_wave) / half_wave;
        let y0 = if seg.is_multiple_of(2) {
            amplitude
        } else {
            -amplitude
        };
        base_y + y0 * (1.0 - 2.0 * t)
    };

    let mut points = vec![Pos2::new(draw_x0, y_at(draw_x0))];
    let first_k = ((draw_x0 - anchor_x).max(0.0) / half_wave).floor() as usize + 1;
    let last_k = ((draw_x1 - anchor_x).max(0.0) / half_wave).floor() as usize;
    for k in first_k..=last_k {
        let vx = anchor_x + k as f32 * half_wave;
        if vx > draw_x0 && vx < draw_x1 {
            let y_off = if k.is_multiple_of(2) {
                amplitude
            } else {
                -amplitude
            };
            points.push(Pos2::new(vx, base_y + y_off));
        }
    }
    points.push(Pos2::new(draw_x1, y_at(draw_x1)));
    points
}

fn paint_squiggle(
    painter: &egui::Painter,
    x0: f32,
    x1: f32,
    base_y: f32,
    color: Color32,
    clip_rect: Rect,
) {
    let draw_x0 = x0.max(clip_rect.left() - SQUIGGLE_HALF_WAVE * 2.0);
    let draw_x1 = x1.min(clip_rect.right() + SQUIGGLE_HALF_WAVE * 2.0);
    let points = squiggle_wave_points(
        x0,
        draw_x0,
        draw_x1,
        base_y,
        SQUIGGLE_HALF_WAVE,
        SQUIGGLE_AMPLITUDE,
    );
    if points.len() >= 2 {
        painter.add(Shape::line(points, Stroke::new(1.25, color)));
    }
}

/// Ordena e renderiza o tooltip flutuante com os diagnósticos sob o cursor.
pub(super) fn render_diagnostic_tooltip(
    ui: &egui::Ui,
    view_key: EditorViewKey,
    hover_pos: Option<Pos2>,
    hovered: &mut Vec<&Diagnostic>,
    suppress_tooltip: bool,
) {
    if suppress_tooltip || hovered.is_empty() {
        return;
    }
    let Some(pos) = hover_pos else {
        return;
    };

    hovered.sort_by_key(|d| severity_style(d.severity_kind()).2);
    let shown = hovered.len().min(MAX_TOOLTIP_ITEMS);
    let extra = hovered.len().saturating_sub(shown);
    let screen_rect = ui.ctx().content_rect();
    let max_w = 420.0_f32.min((screen_rect.width() - 16.0).max(160.0));
    let est_h = (shown as f32 * 44.0 + if extra > 0 { 22.0 } else { 0.0 } + 18.0).min(280.0);
    let x = (pos.x + 12.0).clamp(
        screen_rect.left() + 8.0,
        (screen_rect.right() - max_w - 8.0).max(screen_rect.left() + 8.0),
    );
    let y = if pos.y + 18.0 + est_h <= screen_rect.bottom() - 8.0 {
        pos.y + 18.0
    } else {
        (pos.y - est_h - 10.0).max(screen_rect.top() + 8.0)
    };

    let area_id = ui.make_persistent_id(("editor-diag-tooltip", view_key.pane_id, view_key.doc_id));
    egui::Area::new(area_id)
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(Pos2::new(x, y))
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(GLASS_POPUP_FILL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                })
                .show(ui, |ui| {
                    ui.set_max_width(max_w);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for (idx, diag) in hovered.iter().take(shown).enumerate() {
                        if idx > 0 {
                            ui.separator();
                        }
                        let (sev_color, sev_label, _) = severity_style(diag.severity_kind());
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            egui::Frame::new()
                                .fill(sev_color.gamma_multiply(0.16))
                                .stroke(Stroke::new(1.0, sev_color.gamma_multiply(0.55)))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(sev_label).color(sev_color).size(11.0));
                                });
                            if let Some(meta) = format_diagnostic_source_code(diag) {
                                ui.label(RichText::new(meta).color(SECONDARY).size(11.5));
                            }
                        });
                        ui.add(
                            egui::Label::new(RichText::new(&diag.message).color(TEXT).size(12.5))
                                .wrap(),
                        );
                    }
                    if extra > 0 {
                        ui.label(
                            RichText::new(format!("+{extra} diagnóstico(s) adicional(is)"))
                                .color(SECONDARY)
                                .size(11.0),
                        );
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::LspRange;
    use eframe::egui::Vec2;

    fn make_diag(sl: u32, sc: u32, el: u32, ec: u32, sev: Option<u32>, msg: &str) -> Diagnostic {
        Diagnostic {
            range: LspRange {
                start: LspPosition {
                    line: sl,
                    character: sc,
                },
                end: LspPosition {
                    line: el,
                    character: ec,
                },
            },
            severity: sev,
            message: msg.to_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn visible_diagnostics_ignores_offscreen_lines_and_clamps_multiline() {
        let diags = vec![
            make_diag(2, 0, 2, 5, Some(1), "acima do viewport"),
            make_diag(10, 4, 12, 0, Some(2), "multiline terminando em col 0"),
            make_diag(15, 2, 15, 8, Some(1), "visivel"),
            make_diag(5000, 0, 5000, 10, Some(3), "muito abaixo"),
        ];
        let visible = VisibleDiagnostics::collect(&diags, 11..=20, 6000);
        assert!(visible.line_diagnostics(2).is_empty());
        assert!(visible.line_diagnostics(10).is_empty());
        assert_eq!(visible.line_diagnostics(11).len(), 1);
        assert!(visible.line_diagnostics(12).is_empty());
        assert_eq!(visible.line_diagnostics(15).len(), 1);
        assert!(visible.line_diagnostics(5000).is_empty());
    }

    #[test]
    fn severity_colors_and_source_code_formatting_are_distinct() {
        assert_eq!(severity_color(DiagnosticSeverity::Error), ERROR);
        assert_eq!(severity_color(DiagnosticSeverity::Warning), WARNING);
        assert_eq!(severity_color(DiagnosticSeverity::Information), ACCENT);
        assert_eq!(severity_color(DiagnosticSeverity::Hint), SECONDARY);
        assert_ne!(
            severity_color(DiagnosticSeverity::Error),
            severity_color(DiagnosticSeverity::Warning)
        );
        assert_ne!(
            severity_color(DiagnosticSeverity::Warning),
            severity_color(DiagnosticSeverity::Information)
        );

        let mut d = make_diag(0, 0, 0, 1, Some(1), "erro");
        d.source = Some("Java".to_owned());
        d.code = Some(DiagnosticCode::Int(536871));
        assert_eq!(
            format_diagnostic_source_code(&d).as_deref(),
            Some("Java (536871)")
        );
        d.code = Some(DiagnosticCode::Str("UnusedImport".to_owned()));
        assert_eq!(
            format_diagnostic_source_code(&d).as_deref(),
            Some("Java (UnusedImport)")
        );
        d.source = None;
        assert_eq!(
            format_diagnostic_source_code(&d).as_deref(),
            Some("UnusedImport")
        );
    }

    #[test]
    fn utf16_columns_and_zero_width_eof_ranges_map_safely() {
        let line = "    String s = \"🚀\"; int x = 1;";
        let diag = make_diag(0, 19, 0, 22, Some(1), "token apos emoji");
        assert_eq!(
            line_diagnostic_col_span(line, 0, 3, &diag),
            Some(LineColSpan {
                start_col: 18,
                end_col: 21
            })
        );
        let eof_diag = make_diag(10, 0, 10, 0, Some(2), "fim de arquivo");
        assert_eq!(
            line_diagnostic_col_span("}", 2, 3, &eof_diag),
            Some(LineColSpan {
                start_col: 1,
                end_col: 1
            })
        );
    }

    fn any_shape(shapes: &[egui::epaint::ClippedShape], pred: &dyn Fn(&Shape) -> bool) -> bool {
        fn rec(s: &Shape, pred: &dyn Fn(&Shape) -> bool) -> bool {
            pred(s) || matches!(s, Shape::Vec(v) if v.iter().any(|x| rec(x, pred)))
        }
        shapes.iter().any(|cs| rec(&cs.shape, pred))
    }

    fn run_paint_pass(
        diags: &[Diagnostic],
        hover_offset_chars: f32,
        suppress: bool,
    ) -> (usize, bool, bool) {
        let doc = Document::sample(1, "Demo.java", "int a = 1;\nint b = 2;\n".to_owned());
        let line_index = LineIndex::build(&doc.text, doc.revision);
        let visible = VisibleDiagnostics::collect(diags, 0..=1, line_index.line_count());
        let ctx = egui::Context::default();
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 200.0)));
        let viewport = Rect::from_min_size(Pos2::new(50.0, 0.0), Vec2::new(500.0, 180.0));
        let mut hit_count = 0usize;
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: screen,
                    ..Default::default()
                },
                |ui| {
                    let font = egui::FontId::monospace(15.0);
                    let galley = ui.fonts_mut(|f| {
                        f.layout_no_wrap("int a = 1;".to_owned(), font.clone(), TEXT)
                    });
                    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, ' '));
                    let hit_pos = Pos2::new(60.0 + char_w * hover_offset_chars, 16.0);
                    let mut hovered = Vec::new();
                    paint_line_diagnostics(
                        ui.painter(),
                        &visible,
                        &doc,
                        &line_index,
                        0,
                        &galley,
                        60.0,
                        8.0,
                        20.0,
                        char_w,
                        viewport,
                        0,
                        None,
                        Some(hit_pos),
                        &mut hovered,
                    );
                    hit_count = hovered.len();
                    render_diagnostic_tooltip(
                        ui,
                        EditorViewKey::new(1, doc.id),
                        Some(hit_pos),
                        &mut hovered,
                        suppress,
                    );
                },
            );
            out.textures_delta.clear();
        }
        let has_path = any_shape(&out.shapes, &|s| matches!(s, Shape::Path(_)));
        let has_tip = any_shape(
            &out.shapes,
            &|s| matches!(s, Shape::Text(t) if t.galley.text().contains("Variável não usada")),
        );
        (hit_count, has_path, has_tip)
    }

    #[test]
    fn pointer_hit_test_and_tooltip_render_match_squiggled_span() {
        let mut diag = make_diag(0, 4, 0, 5, Some(1), "Variável não usada");
        diag.source = Some("Java".to_owned());
        diag.code = Some(DiagnosticCode::Str("UnusedLocal".to_owned()));
        let diags = vec![diag];
        assert_eq!(run_paint_pass(&diags, 4.2, false), (1, true, true));
        assert_eq!(run_paint_pass(&diags, 30.0, false), (0, true, false));
        assert_eq!(run_paint_pass(&diags, 4.2, true), (1, true, false));
    }
}

use super::{Icon, IconDrawCtx};
use eframe::egui::{CornerRadius, Rect, StrokeKind, Vec2};

pub(super) fn draw(ctx: &IconDrawCtx<'_>, icon: Icon) -> bool {
    match icon {
        Icon::JavaClass => {
            ctx.painter
                .circle_stroke(ctx.c, 6.8 * ctx.scale, ctx.stroke);
            ctx.line(&[
                (2.4, -2.5),
                (-0.8, -2.5),
                (-2.4, -0.8),
                (-2.4, 0.8),
                (-0.8, 2.5),
                (2.4, 2.5),
            ]);
        }
        Icon::JavaAbstractClass => {
            ctx.painter
                .circle_stroke(ctx.c, 6.8 * ctx.scale, ctx.stroke);
            ctx.line(&[(-2.5, 2.8), (0.0, -2.8), (2.5, 2.8)]);
            ctx.line(&[(-1.6, 0.8), (1.6, 0.8)]);
        }
        Icon::JavaInterface => {
            ctx.painter
                .circle_stroke(ctx.c, 6.8 * ctx.scale, ctx.stroke);
            ctx.line(&[(-2.0, -2.8), (2.0, -2.8)]);
            ctx.line(&[(0.0, -2.8), (0.0, 2.8)]);
            ctx.line(&[(-2.0, 2.8), (2.0, 2.8)]);
        }
        Icon::JavaRecord => {
            ctx.painter
                .circle_stroke(ctx.c, 6.8 * ctx.scale, ctx.stroke);
            ctx.line(&[
                (-2.2, 2.8),
                (-2.2, -2.8),
                (1.2, -2.8),
                (2.2, -1.6),
                (1.2, -0.2),
                (-2.2, -0.2),
            ]);
            ctx.line(&[(0.2, -0.2), (2.4, 2.8)]);
        }
        Icon::JavaEnum => {
            ctx.painter
                .circle_stroke(ctx.c, 6.8 * ctx.scale, ctx.stroke);
            ctx.line(&[(2.2, -2.8), (-2.0, -2.8), (-2.0, 2.8), (2.2, 2.8)]);
            ctx.line(&[(-2.0, 0.0), (1.4, 0.0)]);
        }
        Icon::SymbolMethod => {
            ctx.line(&[(-1.8, -5.8), (-4.6, -2.8), (-4.6, 2.8), (-1.8, 5.8)]);
            ctx.line(&[(1.8, -5.8), (4.6, -2.8), (4.6, 2.8), (1.8, 5.8)]);
        }
        Icon::SymbolField => {
            // Diamante / campo de classe
            ctx.line(&[
                (0.0, -5.6),
                (5.6, 0.0),
                (0.0, 5.6),
                (-5.6, 0.0),
                (0.0, -5.6),
            ]);
            ctx.painter
                .circle_filled(ctx.c, (1.4 * ctx.scale).max(0.9), ctx.color);
        }
        Icon::SymbolVariable => {
            ctx.line(&[(-3.8, -3.8), (0.0, 4.6), (3.8, -3.8)]);
            ctx.line(&[(-4.8, -3.8), (-2.8, -3.8)]);
        }
        Icon::SymbolParameter => {
            ctx.line(&[
                (-2.2, 4.2),
                (-2.2, -4.0),
                (1.6, -4.0),
                (2.8, -2.4),
                (1.6, -0.4),
                (-2.2, -0.4),
            ]);
        }
        Icon::SymbolKeyword => {
            ctx.line(&[(-2.0, -5.2), (-2.0, 5.2)]);
            ctx.line(&[(2.0, -5.2), (2.0, 5.2)]);
            ctx.line(&[(-5.2, -1.8), (5.2, -1.8)]);
            ctx.line(&[(-5.2, 1.8), (5.2, 1.8)]);
        }
        Icon::SymbolConstant => {
            let radius = (1.5 * ctx.scale).round().max(1.0) as u8;
            ctx.painter.rect_stroke(
                Rect::from_center_size(ctx.c, Vec2::splat(11.0 * ctx.scale)),
                CornerRadius::same(radius),
                ctx.stroke,
                StrokeKind::Middle,
            );
            ctx.line(&[(-2.4, -2.4), (2.4, -2.4)]);
            ctx.line(&[(0.0, -2.4), (0.0, 2.8)]);
        }
        Icon::TemplatePrefix => {
            let radius = (1.5 * ctx.scale).round().max(1.0) as u8;
            ctx.painter.rect_stroke(
                Rect::from_center_size(ctx.c, Vec2::new(13.0 * ctx.scale, 10.5 * ctx.scale)),
                CornerRadius::same(radius),
                ctx.stroke,
                StrokeKind::Middle,
            );
            ctx.line(&[(-3.6, -2.2), (-0.8, 0.0), (-3.6, 2.2)]);
            ctx.line(&[(0.8, 2.2), (4.0, 2.2)]);
        }
        Icon::TemplatePostfix => {
            ctx.painter
                .circle_filled(ctx.p(-4.6, 2.2), (1.45 * ctx.scale).max(1.0), ctx.color);
            ctx.line(&[(-1.2, 0.0), (5.8, 0.0)]);
            ctx.line(&[(2.6, -3.2), (5.8, 0.0), (2.6, 3.2)]);
        }
        _ => return false,
    }
    true
}

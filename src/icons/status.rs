use super::{Icon, IconDrawCtx};
use eframe::egui::{CornerRadius, Rect, Vec2};

pub(super) fn draw(ctx: &IconDrawCtx<'_>, icon: Icon) -> bool {
    match icon {
        Icon::Play => {
            ctx.line(&[(-3.5, -5.5), (5.5, 0.0), (-3.5, 5.5), (-3.5, -5.5)]);
        }
        Icon::Stop => {
            ctx.line(&[
                (-4.5, -4.5),
                (4.5, -4.5),
                (4.5, 4.5),
                (-4.5, 4.5),
                (-4.5, -4.5),
            ]);
        }
        Icon::StatusActive => {
            ctx.painter
                .circle_stroke(ctx.c, 6.5 * ctx.scale, ctx.stroke);
            ctx.painter.circle_filled(ctx.c, 2.7 * ctx.scale, ctx.color);
        }
        Icon::StatusStopped => {
            ctx.painter
                .circle_stroke(ctx.c, 6.5 * ctx.scale, ctx.stroke);
            ctx.painter.rect_filled(
                Rect::from_center_size(ctx.c, Vec2::splat(4.8 * ctx.scale)),
                CornerRadius::same(1),
                ctx.color,
            );
        }
        Icon::StatusError => {
            ctx.line(&[(0.0, -7.2), (7.5, 6.0), (-7.5, 6.0), (0.0, -7.2)]);
            ctx.line(&[(0.0, -1.8), (0.0, 1.8)]);
            ctx.painter
                .circle_filled(ctx.p(0.0, 3.9), (0.95 * ctx.scale).max(0.8), ctx.color);
        }
        _ => return false,
    }
    true
}

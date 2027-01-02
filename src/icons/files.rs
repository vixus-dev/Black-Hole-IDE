use super::{Icon, IconDrawCtx};
use eframe::egui::{self, CornerRadius, Pos2, Rect, StrokeKind, Vec2};

pub(super) fn draw(ctx: &IconDrawCtx<'_>, icon: Icon) -> bool {
    match icon {
        Icon::Folder => {
            ctx.line(&[
                (-8.0, -6.0),
                (-2.0, -6.0),
                (0.0, -4.0),
                (8.0, -4.0),
                (8.0, 6.0),
                (-8.0, 6.0),
                (-8.0, -6.0),
            ]);
        }
        Icon::Project => {
            ctx.line(&[
                (0.0, -7.5),
                (6.5, -3.75),
                (6.5, 3.75),
                (0.0, 7.5),
                (-6.5, 3.75),
                (-6.5, -3.75),
                (0.0, -7.5),
            ]);
            ctx.line(&[(-6.5, -3.75), (0.0, 0.0), (6.5, -3.75)]);
            ctx.line(&[(0.0, 0.0), (0.0, 7.5)]);
        }
        Icon::Workspace => {
            let tilt: f32 = -0.42;
            let (sin_t, cos_t) = tilt.sin_cos();
            let ring_pts: Vec<Pos2> = (0..=24)
                .map(|step| {
                    let theta = step as f32 * std::f32::consts::TAU / 24.0;
                    let lx = 7.6 * theta.cos();
                    let ly = 2.8 * theta.sin();
                    let rx = lx * cos_t - ly * sin_t;
                    let ry = lx * sin_t + ly * cos_t;
                    ctx.p(rx, ry)
                })
                .collect();
            ctx.painter.add(egui::Shape::line(ring_pts, ctx.stroke));
            ctx.painter
                .circle_stroke(ctx.c, 4.2 * ctx.scale, ctx.stroke);
            ctx.painter
                .circle_filled(ctx.c, (1.8 * ctx.scale).max(1.2), ctx.color);
        }
        Icon::Cluster => {
            let draw_cube = |cx: f32, cy: f32, r: f32| {
                let dx = r * 0.866;
                let dy = r * 0.5;
                let hex = [
                    (cx, cy - r),
                    (cx + dx, cy - dy),
                    (cx + dx, cy + dy),
                    (cx, cy + r),
                    (cx - dx, cy + dy),
                    (cx - dx, cy - dy),
                    (cx, cy - r),
                ];
                ctx.line(&hex);
                ctx.line(&[(cx - dx, cy - dy), (cx, cy), (cx + dx, cy - dy)]);
                ctx.line(&[(cx, cy), (cx, cy + r)]);
            };
            draw_cube(0.0, -3.55, 3.45);
            draw_cube(-3.55, 2.55, 3.45);
            draw_cube(3.55, 2.55, 3.45);
        }
        Icon::Package => {
            let radius = (1.5 * ctx.scale).round().max(1.0) as u8;
            ctx.painter.rect_stroke(
                Rect::from_center_size(ctx.c, Vec2::splat(13.0 * ctx.scale)),
                CornerRadius::same(radius),
                ctx.stroke,
                StrokeKind::Middle,
            );
            ctx.line(&[(-6.5, 0.0), (6.5, 0.0)]);
            ctx.line(&[(0.0, -6.5), (0.0, 6.5)]);
        }
        Icon::File => {
            ctx.line(&[
                (-5.5, -7.5),
                (2.0, -7.5),
                (5.5, -4.0),
                (5.5, 7.5),
                (-5.5, 7.5),
                (-5.5, -7.5),
            ]);
            ctx.line(&[(2.0, -7.5), (2.0, -4.0), (5.5, -4.0)]);
        }
        Icon::Code => {
            ctx.line(&[(-3.0, -5.0), (-8.0, 0.0), (-3.0, 5.0)]);
            ctx.line(&[(3.0, -5.0), (8.0, 0.0), (3.0, 5.0)]);
        }
        Icon::FileJava => {
            ctx.line(&[(-0.8, -1.2), (-2.2, -3.6), (-0.4, -5.6), (-1.0, -7.8)]);
            ctx.line(&[(2.0, -1.4), (0.8, -3.4), (2.6, -5.4)]);
            ctx.line(&[
                (-5.0, 0.8),
                (3.2, 0.8),
                (2.2, 4.8),
                (-4.0, 4.8),
                (-5.0, 0.8),
            ]);
            ctx.line(&[(3.2, 1.3), (5.8, 1.5), (5.5, 3.6), (2.6, 4.0)]);
            ctx.line(&[(-6.6, 7.0), (-2.0, 7.6), (2.8, 7.6), (6.2, 6.8)]);
        }
        Icon::FileXml => {
            ctx.line(&[(-3.6, -3.5), (-7.2, 0.0), (-3.6, 3.5)]);
            ctx.line(&[(1.6, -5.2), (-1.6, 5.2)]);
            ctx.line(&[(3.6, -3.5), (7.2, 0.0), (3.6, 3.5)]);
        }
        Icon::FileJson => {
            ctx.line(&[
                (-2.2, -6.0),
                (-4.5, -4.8),
                (-4.5, -1.2),
                (-6.2, 0.0),
                (-4.5, 1.2),
                (-4.5, 4.8),
                (-2.2, 6.0),
            ]);
            ctx.line(&[
                (2.2, -6.0),
                (4.5, -4.8),
                (4.5, -1.2),
                (6.2, 0.0),
                (4.5, 1.2),
                (4.5, 4.8),
                (2.2, 6.0),
            ]);
        }
        Icon::FileMarkdown => {
            ctx.line(&[
                (-6.8, 4.8),
                (-6.8, -4.8),
                (-3.2, 0.5),
                (0.4, -4.8),
                (0.4, 4.8),
            ]);
            ctx.line(&[(4.8, -4.2), (4.8, 4.5)]);
            ctx.line(&[(2.6, 2.0), (4.8, 4.6), (7.0, 2.0)]);
        }
        Icon::FileConfig => {
            ctx.line(&[(-6.8, -4.0), (6.8, -4.0)]);
            ctx.painter
                .circle_filled(ctx.p(-2.5, -4.0), (1.7 * ctx.scale).max(1.2), ctx.color);
            ctx.line(&[(-6.8, 0.0), (6.8, 0.0)]);
            ctx.painter
                .circle_filled(ctx.p(2.5, 0.0), (1.7 * ctx.scale).max(1.2), ctx.color);
            ctx.line(&[(-6.8, 4.0), (6.8, 4.0)]);
            ctx.painter
                .circle_filled(ctx.p(-1.0, 4.0), (1.7 * ctx.scale).max(1.2), ctx.color);
        }
        Icon::FileImage => {
            ctx.line(&[
                (-7.0, -5.5),
                (7.0, -5.5),
                (7.0, 5.5),
                (-7.0, 5.5),
                (-7.0, -5.5),
            ]);
            ctx.line(&[
                (-6.0, 4.2),
                (-2.0, -0.5),
                (1.2, 2.8),
                (3.6, 0.5),
                (6.2, 4.2),
            ]);
            ctx.painter
                .circle_filled(ctx.p(3.5, -2.5), (1.35 * ctx.scale).max(0.9), ctx.color);
        }
        _ => return false,
    }
    true
}

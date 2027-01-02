use super::{Icon, IconDrawCtx};
use eframe::egui::{self, Pos2};

pub(super) fn draw(ctx: &IconDrawCtx<'_>, icon: Icon) -> bool {
    match icon {
        Icon::Files => {
            ctx.line(&[
                (-3.5, -8.0),
                (4.5, -8.0),
                (7.5, -5.0),
                (7.5, 5.5),
                (-3.5, 5.5),
                (-3.5, -8.0),
            ]);
            ctx.line(&[(-7.5, -4.0), (-7.5, 8.0), (3.5, 8.0)]);
        }
        Icon::Search => {
            ctx.painter
                .circle_stroke(ctx.p(-2.0, -2.0), 5.0 * ctx.scale, ctx.stroke);
            ctx.line(&[(1.5, 1.5), (7.0, 7.0)]);
        }
        Icon::Console => {
            ctx.line(&[
                (-8.0, -6.5),
                (8.0, -6.5),
                (8.0, 6.5),
                (-8.0, 6.5),
                (-8.0, -6.5),
            ]);
            ctx.line(&[(-5.0, -2.5), (-2.0, 0.5), (-5.0, 3.5)]);
            ctx.line(&[(1.0, 3.5), (5.0, 3.5)]);
        }
        Icon::Settings => {
            ctx.painter
                .circle_stroke(ctx.c, 5.0 * ctx.scale, ctx.stroke);
            ctx.painter
                .circle_stroke(ctx.c, 2.0 * ctx.scale, ctx.stroke);
            for a in 0..8 {
                let a = a as f32 * std::f32::consts::TAU / 8.0;
                ctx.line(&[
                    (a.cos() * 6.0, a.sin() * 6.0),
                    (a.cos() * 8.0, a.sin() * 8.0),
                ]);
            }
        }
        Icon::Plus => {
            ctx.line(&[(-5.0, 0.0), (5.0, 0.0)]);
            ctx.line(&[(0.0, -5.0), (0.0, 5.0)]);
        }
        Icon::Close => {
            ctx.line(&[(-4.5, -4.5), (4.5, 4.5)]);
            ctx.line(&[(-4.5, 4.5), (4.5, -4.5)]);
        }
        Icon::Save => {
            ctx.line(&[
                (-7.0, -7.0),
                (5.0, -7.0),
                (7.0, -5.0),
                (7.0, 7.0),
                (-7.0, 7.0),
                (-7.0, -7.0),
            ]);
            ctx.line(&[(-3.0, -7.0), (-3.0, -1.0), (3.0, -1.0), (3.0, -7.0)]);
            ctx.line(&[(-3.0, 7.0), (-3.0, 3.0), (3.0, 3.0), (3.0, 7.0)]);
        }
        Icon::Copy => {
            ctx.line(&[
                (-2.5, -3.5),
                (6.5, -3.5),
                (6.5, 7.0),
                (-2.5, 7.0),
                (-2.5, -3.5),
            ]);
            ctx.line(&[(-6.5, 3.5), (-6.5, -7.0), (2.5, -7.0)]);
        }
        Icon::Paste => {
            ctx.line(&[
                (-3.0, -6.5),
                (3.0, -6.5),
                (3.0, -4.0),
                (-3.0, -4.0),
                (-3.0, -6.5),
            ]);
            ctx.line(&[
                (-3.0, -5.2),
                (-6.5, -5.2),
                (-6.5, 7.0),
                (6.5, 7.0),
                (6.5, -5.2),
                (3.0, -5.2),
            ]);
            ctx.line(&[(-3.0, 0.0), (3.0, 0.0)]);
            ctx.line(&[(-3.0, 3.2), (2.0, 3.2)]);
        }
        Icon::Import => {
            ctx.line(&[(-7.0, 1.5), (-7.0, 6.5), (7.0, 6.5), (7.0, 1.5)]);
            ctx.line(&[(0.0, -7.0), (0.0, 2.5)]);
            ctx.line(&[(-3.5, -0.8), (0.0, 2.7), (3.5, -0.8)]);
        }
        Icon::Refresh => {
            let r = 6.2_f32;
            let start_deg = 25.0_f32;
            let end_deg = 320.0_f32;
            let steps = 18;
            let arc: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let deg = start_deg + (end_deg - start_deg) * (i as f32 / steps as f32);
                    let a = deg.to_radians();
                    ctx.p(a.cos() * r, a.sin() * r)
                })
                .collect();
            ctx.painter.add(egui::Shape::line(arc, ctx.stroke));
            ctx.line(&[(1.8, -4.0), (4.9, -3.7), (4.6, -6.8)]);
        }
        Icon::Export => {
            ctx.line(&[(-7.0, 1.5), (-7.0, 6.5), (7.0, 6.5), (7.0, 1.5)]);
            ctx.line(&[(0.0, 2.5), (0.0, -7.0)]);
            ctx.line(&[(-3.5, -3.5), (0.0, -7.0), (3.5, -3.5)]);
        }
        Icon::Archive => {
            ctx.line(&[
                (-7.0, -6.5),
                (7.0, -6.5),
                (7.0, -3.0),
                (-7.0, -3.0),
                (-7.0, -6.5),
            ]);
            ctx.line(&[(-5.8, -3.0), (-5.8, 6.5), (5.8, 6.5), (5.8, -3.0)]);
            ctx.line(&[(-2.2, 1.0), (2.2, 1.0)]);
        }
        Icon::ChevronRight => ctx.line(&[(-2.0, -4.5), (2.5, 0.0), (-2.0, 4.5)]),
        Icon::ChevronDown => ctx.line(&[(-4.5, -2.0), (0.0, 2.5), (4.5, -2.0)]),
        Icon::ChevronUp => ctx.line(&[(-4.5, 2.0), (0.0, -2.5), (4.5, 2.0)]),
        Icon::Trash => {
            ctx.line(&[(-6.5, -4.5), (6.5, -4.5)]);
            ctx.line(&[(-2.5, -4.5), (-2.0, -7.0), (2.0, -7.0), (2.5, -4.5)]);
            ctx.line(&[(-5.2, -4.5), (-4.4, 6.8), (4.4, 6.8), (5.2, -4.5)]);
            ctx.line(&[(-1.8, -1.8), (-1.5, 4.2)]);
            ctx.line(&[(1.8, -1.8), (1.5, 4.2)]);
        }
        Icon::RemoveFromWorkspace => {
            ctx.line(&[
                (-7.5, -5.5),
                (-2.0, -5.5),
                (0.0, -3.5),
                (7.5, -3.5),
                (7.5, 5.8),
                (-7.5, 5.8),
                (-7.5, -5.5),
            ]);
            ctx.line(&[(-3.2, 1.2), (3.2, 1.2)]);
        }
        Icon::Check => ctx.line(&[(-5.5, 0.5), (-1.5, 4.5), (6.0, -4.2)]),
        Icon::LayoutGrid => {
            ctx.line(&[
                (-7.0, -6.0),
                (7.0, -6.0),
                (7.0, 6.0),
                (-7.0, 6.0),
                (-7.0, -6.0),
            ]);
            ctx.line(&[(0.0, -6.0), (0.0, 6.0)]);
            ctx.line(&[(-7.0, 0.0), (7.0, 0.0)]);
        }
        Icon::Grip => {
            let dot_r = (1.15 * ctx.scale).max(0.8);
            for y in [-4.5_f32, 0.0, 4.5] {
                ctx.painter.circle_filled(ctx.p(-2.5, y), dot_r, ctx.color);
                ctx.painter.circle_filled(ctx.p(2.5, y), dot_r, ctx.color);
            }
        }
        _ => return false,
    }
    true
}

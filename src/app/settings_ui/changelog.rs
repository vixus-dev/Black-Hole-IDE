use super::super::BlackHoleApp;
use super::chrome::draw_header_icon_button;
use crate::{
    changelog::{APP_VERSION, CHANGELOG_RELEASES, latest_release},
    icons::{self, Icon},
    theme::{
        ACCENT, BORDER, CANVAS, EDITOR, MUTED, RAISED, SECONDARY, SUCCESS, SURFACE, TEXT, label,
    },
};
use eframe::egui::{
    self, Align, CornerRadius, FontId, Key, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

impl BlackHoleApp {
    pub(in crate::app) fn changelog_modal_ui(&mut self, ctx: &egui::Context) {
        if !self.ui.changelog_open {
            return;
        }
        let mut close_modal = false;
        let modal_w = (ctx.content_rect().width() - 48.0).clamp(380.0, 620.0);
        egui::Modal::new(egui::Id::unique("changelog-modal")).show(ctx, |ui| {
            ui.set_width(modal_w);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.heading("Changelog — Black Hole IDE");
                    label(
                        ui,
                        "Histórico de recursos, melhorias e correções por versão",
                        SECONDARY,
                        13.0,
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (x_rect, x_resp) =
                        ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
                    let x_resp = x_resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Fechar (Esc)");
                    draw_header_icon_button(ui.painter(), x_rect, &x_resp, true, |p, r, fg| {
                        icons::draw(p, r.shrink(4.0), Icon::Close, fg);
                    });
                    if x_resp.clicked() {
                        close_modal = true;
                    }

                    egui::Frame::new()
                        .fill(SUCCESS.gamma_multiply(0.16))
                        .stroke(Stroke::new(1.0, SUCCESS.gamma_multiply(0.7)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            label(ui, format!("v{APP_VERSION}"), SUCCESS, 12.0);
                        });
                });
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);

            egui::ScrollArea::vertical()
                .id_salt("changelog-scroll")
                .max_width(modal_w)
                .max_height((ctx.content_rect().height() - 160.0).clamp(240.0, 480.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let cards_w = (ui.available_width() - 12.0).max(240.0);
                    let card_inner_w = (cards_w - 22.0).max(200.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(cards_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            for (idx, release) in CHANGELOG_RELEASES.iter().enumerate() {
                                let is_current = release.version == APP_VERSION;
                                egui::Frame::new()
                                    .fill(if is_current { SURFACE } else { EDITOR })
                                    .stroke(Stroke::new(
                                        1.0,
                                        if is_current {
                                            ACCENT.gamma_multiply(0.65)
                                        } else {
                                            BORDER
                                        },
                                    ))
                                    .corner_radius(7)
                                    .inner_margin(egui::Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_width(card_inner_w);
                                        ui.set_max_width(card_inner_w);
                                        ui.scope(|ui| {
                                            ui.set_max_width(card_inner_w);
                                            ui.horizontal_wrapped(|ui| {
                                                egui::Frame::new()
                                                    .fill(if is_current {
                                                        ACCENT.gamma_multiply(0.2)
                                                    } else {
                                                        RAISED
                                                    })
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        if is_current { ACCENT } else { BORDER },
                                                    ))
                                                    .corner_radius(5)
                                                    .inner_margin(egui::Margin::symmetric(7, 2))
                                                    .show(ui, |ui| {
                                                        label(
                                                            ui,
                                                            format!("v{}", release.version),
                                                            if is_current { ACCENT } else { TEXT },
                                                            12.0,
                                                        );
                                                    });
                                                if is_current {
                                                    egui::Frame::new()
                                                        .fill(SUCCESS.gamma_multiply(0.16))
                                                        .corner_radius(5)
                                                        .inner_margin(egui::Margin::symmetric(6, 2))
                                                        .show(ui, |ui| {
                                                            label(ui, "Atual", SUCCESS, 12.0);
                                                        });
                                                }
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(release.title)
                                                            .size(13.0)
                                                            .strong()
                                                            .color(TEXT),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        label(ui, release.date, MUTED, 12.0);
                                                    },
                                                );
                                            });
                                        });
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(release.summary)
                                                    .size(13.0)
                                                    .color(SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                        for section in release.sections {
                                            ui.add_space(8.0);
                                            label(ui, section.title, ACCENT, 12.0);
                                            ui.add_space(4.0);
                                            for item in section.items {
                                                ui.horizontal_top(|ui| {
                                                    label(ui, "•", ACCENT, 12.0);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(*item)
                                                                .size(13.0)
                                                                .color(TEXT),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                            }
                                        }
                                    });
                                if idx + 1 < CHANGELOG_RELEASES.len() {
                                    ui.add_space(8.0);
                                }
                            }
                        },
                    );
                });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Fechar").size(12.0).strong().color(CANVAS),
                            )
                            .fill(ACCENT)
                            .corner_radius(6.0)
                            .min_size(Vec2::new(88.0, 26.0)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        close_modal = true;
                    }
                });
            });
        });

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            close_modal = true;
        }
        if close_modal {
            self.ui.changelog_open = false;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChangelogBannerAction {
    None,
    OpenChangelog,
    Dismiss,
}

pub(super) fn draw_changelog_banner(ui: &mut egui::Ui, width: f32) -> ChangelogBannerAction {
    let latest = latest_release();
    let banner_h = 54.0;
    let (rect, banner_resp) = ui.allocate_exact_size(Vec2::new(width, banner_h), Sense::click());

    let close_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 26.0, rect.top() + 7.0),
        Vec2::new(18.0, 18.0),
    );
    let close_resp = ui
        .interact(
            close_rect,
            ui.scope_id().with("changelog-banner-dismiss"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Dispensar aviso desta versão");

    let banner_hovered = banner_resp.hovered() && !close_resp.hovered();
    let banner_resp = banner_resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Clique para abrir o Changelog completo desta versão");

    let fill = if banner_hovered {
        SUCCESS.gamma_multiply(0.20)
    } else {
        SUCCESS.gamma_multiply(0.13)
    };
    let stroke_color = if banner_hovered {
        SUCCESS
    } else {
        SUCCESS.gamma_multiply(0.75)
    };

    ui.painter().rect(
        rect,
        CornerRadius::same(7),
        fill,
        Stroke::new(1.0, stroke_color),
        egui::StrokeKind::Inside,
    );

    let badge_text = format!("Nova versão · v{}", latest.version);
    let badge_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 10.0, rect.top() + 6.0),
        Vec2::new(148.0, 20.0),
    );
    ui.painter().rect(
        badge_rect,
        CornerRadius::same(4),
        SUCCESS.gamma_multiply(0.18),
        Stroke::new(1.0, SUCCESS.gamma_multiply(0.65)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        badge_text,
        FontId::proportional(12.0),
        SUCCESS,
    );

    let title_x = badge_rect.right() + 8.0;
    let title_max_w = (close_rect.left() - title_x - 8.0).max(40.0);
    let mut title_job = egui::text::LayoutJob::single_section(
        latest.title.to_owned(),
        egui::TextFormat {
            font_id: FontId::proportional(12.5),
            color: TEXT,
            ..Default::default()
        },
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: title_max_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.fonts_mut(|f| f.layout_job(title_job));
    ui.painter().galley(
        Pos2::new(title_x, badge_rect.center().y - title_galley.size().y * 0.5),
        title_galley,
        TEXT,
    );

    // Botão "X" para dispensar o aviso
    ui.painter().rect(
        close_rect,
        CornerRadius::same(4),
        if close_resp.hovered() {
            SUCCESS.gamma_multiply(0.26)
        } else {
            SUCCESS.gamma_multiply(0.16)
        },
        Stroke::new(
            1.0,
            if close_resp.hovered() {
                SUCCESS
            } else {
                SUCCESS.gamma_multiply(0.45)
            },
        ),
        egui::StrokeKind::Inside,
    );
    icons::draw(
        ui.painter(),
        close_rect.shrink(3.5),
        Icon::Close,
        if close_resp.hovered() { TEXT } else { SUCCESS },
    );

    let cta_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 132.0, rect.bottom() - 26.0),
        Vec2::new(122.0, 22.0),
    );
    ui.painter().rect(
        cta_rect,
        CornerRadius::same(5),
        SUCCESS.gamma_multiply(0.18),
        Stroke::new(1.0, SUCCESS.gamma_multiply(0.75)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        cta_rect.center(),
        egui::Align2::CENTER_CENTER,
        "Ver changelog →",
        FontId::proportional(12.0),
        SUCCESS,
    );

    let teaser_x = rect.left() + 10.0;
    let teaser_max_w = (cta_rect.left() - teaser_x - 8.0).max(40.0);
    let mut teaser_job = egui::text::LayoutJob::single_section(
        latest.banner_teaser.to_owned(),
        egui::TextFormat {
            font_id: FontId::proportional(12.0),
            color: SECONDARY,
            ..Default::default()
        },
    );
    teaser_job.wrap = egui::text::TextWrapping {
        max_width: teaser_max_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let teaser_galley = ui.fonts_mut(|f| f.layout_job(teaser_job));
    ui.painter().galley(
        Pos2::new(teaser_x, cta_rect.center().y - teaser_galley.size().y * 0.5),
        teaser_galley,
        SECONDARY,
    );

    if close_resp.clicked() {
        ChangelogBannerAction::Dismiss
    } else if banner_resp.clicked() {
        ChangelogBannerAction::OpenChangelog
    } else {
        ChangelogBannerAction::None
    }
}

//! Stateless cyberpunk HUD widgets (`UiPanel`, `StatRow`, `ModifierRow`, circular `?`, `UiPopover`).

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Vec2,
};
use lib_ui_contract::{UiAction, UiNode, UiPanel, UiTone};

use super::{
    BG_BAR_TRACK, BG_CARD, NEON_AMBER, NEON_CYAN, NEON_DANGER, NEON_GREEN, NEON_MAGENTA,
    TEXT_MUTED, TEXT_PRIMARY,
};

pub(crate) fn draw_panel(
    ui: &mut egui::Ui,
    panel: &UiPanel,
    active_topic: Option<&str>,
    actions: &mut Vec<UiAction>,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&panel.title)
                .color(NEON_CYAN)
                .size(14.0)
                .strong()
                .monospace(),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(&panel.owner_slice)
                    .color(TEXT_MUTED)
                    .size(10.0)
                    .monospace(),
            );
        });
    });
    ui.add_space(4.0);
    draw_neon_divider(ui, NEON_CYAN);
    ui.add_space(6.0);

    for node in &panel.nodes {
        match node {
            UiNode::SectionHeader(header) => {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(header)
                        .color(NEON_AMBER)
                        .size(10.5)
                        .strong()
                        .monospace(),
                );
                ui.add_space(3.0);
            }
            UiNode::StatRow {
                label,
                value,
                min,
                base_max,
                effective_max,
                help_topic_id,
                accent_tag,
                ..
            } => {
                draw_stat_row(
                    ui,
                    label,
                    *value,
                    *min,
                    *base_max,
                    *effective_max,
                    help_topic_id.as_deref(),
                    *accent_tag,
                    active_topic,
                    actions,
                );
                ui.add_space(4.0);
            }
            UiNode::ModifierRow {
                label,
                delta,
                max_delta,
                source_slice,
            } => {
                draw_modifier_row(ui, label, *delta, *max_delta, source_slice);
                ui.add_space(2.0);
            }
            UiNode::KeyValue { key, value } => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(key).color(TEXT_MUTED).size(11.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(value)
                                .color(TEXT_PRIMARY)
                                .size(11.5)
                                .strong()
                                .monospace(),
                        );
                    });
                });
                ui.add_space(2.0);
            }
            UiNode::Badge { text, tone } => {
                ui.horizontal(|ui| {
                    draw_pill_badge(ui, text, tone_color(*tone));
                });
                ui.add_space(3.0);
            }
            UiNode::Button { label, action } => {
                if ui
                    .button(RichText::new(label).color(TEXT_PRIMARY).size(11.5))
                    .clicked()
                {
                    actions.push(action.clone());
                }
                ui.add_space(2.0);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_stat_row(
    ui: &mut egui::Ui,
    label: &str,
    value: f32,
    min: f32,
    base_max: f32,
    effective_max: f32,
    help_topic_id: Option<&str>,
    accent_tag: UiTone,
    active_topic: Option<&str>,
    actions: &mut Vec<UiAction>,
) {
    let accent = tone_color(accent_tag);
    let is_overclocked = effective_max > base_max + f32::EPSILON;
    let is_active_popover = help_topic_id.is_some() && help_topic_id == active_topic;

    let card_stroke = if is_active_popover {
        Stroke::new(1.3_f32, NEON_MAGENTA)
    } else {
        Stroke::new(0.8_f32, Color32::from_rgba_premultiplied(50, 74, 110, 140))
    };

    Frame::new()
        .fill(BG_CARD)
        .stroke(card_stroke)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).color(TEXT_PRIMARY).size(12.0).strong());
                if is_overclocked {
                    draw_pill_badge(ui, "30+", NEON_MAGENTA);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(topic) = help_topic_id
                        && draw_circle_help_button(ui, is_active_popover).clicked()
                    {
                        if is_active_popover {
                            actions.push(UiAction::ClosePopover);
                        } else {
                            actions.push(UiAction::OpenPopover(topic.to_string()));
                        }
                    }

                    let val_text = if (effective_max - effective_max.round()).abs() < 0.05 {
                        format!("{value:.1} / {:.0}", effective_max)
                    } else {
                        format!("{value:.1} / {effective_max:.1}")
                    };
                    ui.label(
                        RichText::new(val_text)
                            .color(if is_overclocked { NEON_MAGENTA } else { accent })
                            .size(11.5)
                            .strong()
                            .monospace(),
                    );
                });
            });

            ui.add_space(3.0);

            let desired = Vec2::new(ui.available_width(), 6.0);
            let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(3), BG_BAR_TRACK);

            let span = (effective_max - min).max(f32::EPSILON);
            let frac = ((value - min) / span).clamp(0.0, 1.0);
            let fill_rect =
                Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, rect.height()));
            painter.rect_filled(fill_rect, CornerRadius::same(3), accent);

            if is_overclocked {
                let base_frac = ((base_max - min) / span).clamp(0.0, 1.0);
                let tick_x = rect.min.x + rect.width() * base_frac;
                painter.line_segment(
                    [
                        Pos2::new(tick_x, rect.min.y - 1.0),
                        Pos2::new(tick_x, rect.max.y + 1.0),
                    ],
                    Stroke::new(1.5_f32, TEXT_PRIMARY),
                );
            }
        });
}

fn draw_modifier_row(
    ui: &mut egui::Ui,
    label: &str,
    delta: f32,
    max_delta: f32,
    source_slice: &str,
) {
    let delta_color = if delta > 0.0 {
        NEON_GREEN
    } else if delta < 0.0 {
        NEON_DANGER
    } else {
        NEON_MAGENTA
    };

    Frame::new()
        .fill(Color32::from_rgba_premultiplied(14, 19, 32, 210))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let badge_text = if max_delta.abs() > f32::EPSILON {
                    format!("{delta:+.0} (MAX {max_delta:+.0})")
                } else {
                    format!("{delta:+.0}")
                };
                ui.label(
                    RichText::new(badge_text)
                        .color(delta_color)
                        .size(10.5)
                        .strong()
                        .monospace(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(source_slice)
                            .color(TEXT_MUTED)
                            .size(9.5)
                            .monospace(),
                    );
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(label).color(TEXT_PRIMARY).size(10.5))
                                .truncate(),
                        );
                    });
                });
            });
        });
}

pub(crate) fn draw_circle_help_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let size = Vec2::splat(17.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let center = rect.center();
    let radius = rect.width() * 0.5;

    let (fill, stroke_color, text_color) = if active {
        (Color32::from_rgb(76, 18, 62), NEON_MAGENTA, Color32::WHITE)
    } else if response.hovered() {
        (Color32::from_rgb(18, 56, 78), NEON_CYAN, Color32::WHITE)
    } else {
        (
            Color32::from_rgb(18, 28, 46),
            Color32::from_rgb(48, 172, 206),
            NEON_CYAN,
        )
    };

    let painter = ui.painter();
    painter.circle_filled(center, radius, fill);
    painter.circle_stroke(center, radius, Stroke::new(1.2_f32, stroke_color));
    painter.text(
        center,
        Align2::CENTER_CENTER,
        "?",
        egui::FontId::monospace(10.5),
        text_color,
    );

    response
}

pub(crate) fn draw_pill_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34);
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, color))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .color(color)
                    .size(9.5)
                    .strong()
                    .monospace(),
            );
        });
}

pub(crate) fn draw_neon_divider(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.5), Sense::hover());
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 150),
        ),
        StrokeKind::Middle,
    );
}

const fn tone_color(tone: UiTone) -> Color32 {
    match tone {
        UiTone::Neutral => TEXT_MUTED,
        UiTone::Cyan => NEON_CYAN,
        UiTone::Magenta => NEON_MAGENTA,
        UiTone::Amber => NEON_AMBER,
        UiTone::Green => NEON_GREEN,
        UiTone::Danger => NEON_DANGER,
    }
}

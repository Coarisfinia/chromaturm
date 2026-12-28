//! Stateless cyberpunk HUD widgets (`UiPanel`, clickable `StatRow` accordion, badges, dividers).

use std::collections::BTreeSet;

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};
use lib_ui_contract::{UiAccordionDetail, UiAction, UiNode, UiPanel, UiTone};

use super::cards::{draw_accordion_detail, draw_source_card};
use super::{
    BG_BAR_TRACK, BG_CARD, NEON_AMBER, NEON_CYAN, NEON_DANGER, NEON_GREEN, NEON_MAGENTA,
    TEXT_MUTED, TEXT_PRIMARY,
};

pub(crate) fn draw_panel(
    ui: &mut egui::Ui,
    panel: &UiPanel,
    expanded_ids: &BTreeSet<String>,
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
    ui.add_space(2.0);
    draw_neon_divider(ui, NEON_CYAN);
    ui.add_space(3.0);

    for node in &panel.nodes {
        match node {
            UiNode::SectionHeader(header) => {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(header)
                        .color(NEON_AMBER)
                        .size(10.0)
                        .strong()
                        .monospace(),
                );
                ui.add_space(2.0);
            }
            UiNode::StatRow {
                item_id,
                label,
                value,
                net_delta,
                min,
                base_max,
                effective_max,
                accent_tag,
                detail,
                ..
            } => {
                let is_expanded = expanded_ids.contains(item_id);
                draw_stat_row(
                    ui,
                    item_id,
                    label,
                    *value,
                    *net_delta,
                    *min,
                    *base_max,
                    *effective_max,
                    *accent_tag,
                    detail.as_ref(),
                    is_expanded,
                    actions,
                );
                ui.add_space(2.5);
            }
            UiNode::SourceCard {
                item_id,
                title,
                source_slice,
                accent_tag,
                kind,
                chips,
                detail,
            } => {
                let is_expanded = expanded_ids.contains(item_id);
                draw_source_card(
                    ui,
                    item_id,
                    title,
                    source_slice,
                    *accent_tag,
                    kind,
                    chips,
                    detail.as_ref(),
                    is_expanded,
                    actions,
                );
                ui.add_space(3.0);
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
    item_id: &str,
    label: &str,
    value: f32,
    net_delta: f32,
    min: f32,
    base_max: f32,
    effective_max: f32,
    accent_tag: UiTone,
    detail: Option<&UiAccordionDetail>,
    is_expanded: bool,
    actions: &mut Vec<UiAction>,
) {
    let accent = tone_color(accent_tag);
    let is_overclocked = effective_max > base_max + f32::EPSILON;
    let can_expand = detail.is_some();

    let card_stroke = if is_expanded {
        Stroke::new(1.3_f32, accent)
    } else {
        Stroke::new(0.8_f32, Color32::from_rgba_premultiplied(50, 74, 110, 140))
    };

    let response = Frame::new()
        .fill(BG_CARD)
        .stroke(card_stroke)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            let header_resp = ui
                .horizontal(|ui| {
                    ui.label(RichText::new(label).color(TEXT_PRIMARY).size(11.5).strong());
                    if is_overclocked {
                        draw_pill_badge(ui, "30+", NEON_MAGENTA);
                    }
                    if net_delta.abs() > f32::EPSILON {
                        let delta_color = if net_delta > 0.0 {
                            if is_overclocked {
                                NEON_CYAN
                            } else {
                                NEON_GREEN
                            }
                        } else {
                            NEON_DANGER
                        };
                        draw_delta_badge(ui, &format_signed_delta(net_delta), delta_color);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if can_expand {
                            let chevron = if is_expanded { "▾" } else { "▸" };
                            ui.label(
                                RichText::new(chevron)
                                    .color(if is_expanded { accent } else { TEXT_MUTED })
                                    .size(12.0)
                                    .monospace(),
                            );
                        }

                        let val_text = format!(
                            "{} / {}",
                            format_compact_num(value),
                            format_compact_num(effective_max)
                        );
                        ui.label(
                            RichText::new(val_text)
                                .color(if is_overclocked { NEON_MAGENTA } else { accent })
                                .size(11.5)
                                .strong()
                                .monospace(),
                        );
                    });
                })
                .response;

            ui.add_space(2.0);

            let desired = Vec2::new(ui.available_width(), 5.0);
            let (rect, bar_resp) = ui.allocate_exact_size(desired, Sense::click());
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

            let clicked_top = header_resp.interact(Sense::click()).clicked() || bar_resp.clicked();

            if is_expanded && let Some(acc) = detail {
                ui.add_space(4.0);
                draw_accordion_detail(ui, acc, accent);
            }

            clicked_top
        });

    if can_expand && response.inner {
        actions.push(UiAction::ToggleExpand(item_id.to_string()));
    }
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

pub(crate) fn draw_delta_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30);
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(4, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .color(color)
                    .size(10.0)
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

pub(crate) fn format_compact_num(val: f32) -> String {
    if (val - val.round()).abs() < 0.05 {
        format!("{:.0}", val.round())
    } else {
        format!("{val:.1}")
    }
}

fn format_signed_delta(val: f32) -> String {
    if (val - val.round()).abs() < 0.05 {
        format!("{:+.0}", val.round())
    } else {
        format!("{val:+.1}")
    }
}

pub(crate) const fn tone_color(tone: UiTone) -> Color32 {
    match tone {
        UiTone::Neutral => TEXT_MUTED,
        UiTone::Cyan => NEON_CYAN,
        UiTone::Magenta => NEON_MAGENTA,
        UiTone::Amber => NEON_AMBER,
        UiTone::Green => NEON_GREEN,
        UiTone::Danger => NEON_DANGER,
    }
}

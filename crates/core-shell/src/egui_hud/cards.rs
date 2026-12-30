//! Unified `CONDITIONS & AUGMENTS` source cards and inline click-to-unfold accordion details.

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Vec2,
};
use lib_ui_contract::{UiAccordionDetail, UiAction, UiChip, UiSourceCardKind, UiTone};

use super::widgets::{draw_neon_divider, draw_pill_badge, format_compact_num, tone_color};
use super::{
    BG_ACCORDION, BG_BAR_TRACK, BG_CARD, BORDER_SUBTLE, NEON_AMBER, NEON_CYAN, NEON_DANGER,
    NEON_GREEN, NEON_MAGENTA, TEXT_MUTED, TEXT_PRIMARY,
};

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_source_card(
    ui: &mut egui::Ui,
    item_id: &str,
    title: &str,
    _source_slice: &str,
    accent_tag: UiTone,
    kind: &UiSourceCardKind,
    chips: &[UiChip],
    detail: Option<&UiAccordionDetail>,
    is_expanded: bool,
    actions: &mut Vec<UiAction>,
) {
    let accent = tone_color(accent_tag);
    let can_expand = detail.is_some();
    let border_alpha = if is_expanded { 235 } else { 155 };
    let border_color =
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), border_alpha);

    let response = Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(
            if is_expanded { 1.4_f32 } else { 1.0_f32 },
            border_color,
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 4))
        .show(ui, |ui| {
            let header_resp = ui
                .horizontal(|ui| {
                    ui.label(RichText::new(title).color(TEXT_PRIMARY).size(11.5).strong());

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

                        match kind {
                            UiSourceCardKind::TimedCondition {
                                remaining_ticks, ..
                            } => {
                                ui.label(
                                    RichText::new(format!("{remaining_ticks}t"))
                                        .color(NEON_AMBER)
                                        .size(10.5)
                                        .strong()
                                        .monospace(),
                                );
                            }
                            UiSourceCardKind::PassiveAugment { badge, damaged_hp } => {
                                draw_pill_badge(ui, badge, accent);
                                if let Some((hp, max_hp)) = damaged_hp {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} / {}",
                                            format_compact_num(*hp),
                                            format_compact_num(*max_hp)
                                        ))
                                        .color(NEON_AMBER)
                                        .size(10.5)
                                        .strong()
                                        .monospace(),
                                    );
                                }
                            }
                        }
                    });
                })
                .response;

            // Timed condition bar OR damaged equipment HP bar (omitted completely at full HP!).
            match kind {
                UiSourceCardKind::TimedCondition {
                    remaining_ticks,
                    max_ticks,
                } => {
                    ui.add_space(4.0);
                    let denom = (*max_ticks).max(1) as f32;
                    let frac = (*remaining_ticks as f32 / denom).clamp(0.0, 1.0);
                    draw_thin_bar(ui, frac, NEON_AMBER);
                }
                UiSourceCardKind::PassiveAugment {
                    damaged_hp: Some((hp, max_hp)),
                    ..
                } => {
                    ui.add_space(4.0);
                    let frac = (*hp / (*max_hp).max(f32::EPSILON)).clamp(0.0, 1.0);
                    draw_thin_bar(ui, frac, NEON_AMBER);
                }
                UiSourceCardKind::PassiveAugment {
                    damaged_hp: None, ..
                } => {}
            }

            if !chips.is_empty() {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                    for chip in chips {
                        draw_tradeoff_chip(ui, chip);
                    }
                });
            }

            let clicked_header = header_resp.interact(Sense::click()).clicked();

            if is_expanded && let Some(acc) = detail {
                ui.add_space(6.0);
                draw_accordion_detail(ui, acc, accent);
            }

            clicked_header
        });

    if can_expand && response.inner {
        actions.push(UiAction::ToggleExpand(item_id.to_string()));
    }
}

pub(crate) fn draw_accordion_detail(
    ui: &mut egui::Ui,
    detail: &UiAccordionDetail,
    accent: Color32,
) {
    draw_neon_divider(ui, accent);
    ui.add_space(3.0);

    Frame::new()
        .fill(BG_ACCORDION)
        .stroke(Stroke::new(0.6_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            if !detail.summary.is_empty() {
                ui.label(
                    RichText::new(&detail.summary)
                        .color(TEXT_PRIMARY)
                        .size(10.0),
                );
                ui.add_space(3.0);
            }

            if !detail.math_line.is_empty() {
                ui.label(
                    RichText::new(&detail.math_line)
                        .color(TEXT_PRIMARY)
                        .size(10.0)
                        .strong()
                        .monospace(),
                );
            }
            if !detail.ceiling_line.is_empty() {
                let ceiling_color = if detail.ceiling_line.contains("30+") {
                    NEON_MAGENTA
                } else {
                    NEON_CYAN
                };
                ui.label(
                    RichText::new(&detail.ceiling_line)
                        .color(ceiling_color)
                        .size(9.5)
                        .monospace(),
                );
            }

            if !detail.modifiers.is_empty() {
                ui.add_space(3.0);
                ui.label(
                    RichText::new("ACTIVE SOURCES")
                        .color(NEON_AMBER)
                        .size(9.0)
                        .strong()
                        .monospace(),
                );
                ui.add_space(1.0);
                for m in &detail.modifiers {
                    ui.horizontal(|ui| {
                        let color = if m.flat_delta > 0.0 {
                            NEON_GREEN
                        } else if m.flat_delta < 0.0 {
                            NEON_DANGER
                        } else {
                            NEON_MAGENTA
                        };
                        let delta_str = if m.max_delta.abs() > f32::EPSILON {
                            format!("{:+.0} (max {:+.0})", m.flat_delta, m.max_delta)
                        } else {
                            format!("{:+.1}", m.flat_delta)
                        };
                        ui.label(
                            RichText::new(delta_str)
                                .color(color)
                                .size(10.0)
                                .strong()
                                .monospace(),
                        );
                        let ttl_note = m
                            .remaining_ticks
                            .map(|t| format!(" [{t}t]"))
                            .unwrap_or_default();
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(&m.source_slice)
                                    .color(TEXT_MUTED)
                                    .size(9.0)
                                    .monospace(),
                            );
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("{}{ttl_note}", m.label))
                                            .color(TEXT_PRIMARY)
                                            .size(10.0),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    });
                }
            }

            if !detail.influences.is_empty() {
                ui.add_space(3.0);
                ui.label(
                    RichText::new("INFLUENCES")
                        .color(NEON_AMBER)
                        .size(9.0)
                        .strong()
                        .monospace(),
                );
                ui.add_space(1.0);
                for line in &detail.influences {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(">")
                                .color(NEON_CYAN)
                                .size(9.5)
                                .strong()
                                .monospace(),
                        );
                        ui.label(RichText::new(line).color(TEXT_MUTED).size(9.5));
                    });
                }
            }
        });
}

fn draw_thin_bar(ui: &mut egui::Ui, frac: f32, color: Color32) {
    let desired = Vec2::new(ui.available_width(), 4.5);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), BG_BAR_TRACK);
    let fill_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, rect.height()));
    painter.rect_filled(fill_rect, CornerRadius::same(2), color);
}

fn draw_tradeoff_chip(ui: &mut egui::Ui, chip: &UiChip) {
    let color = tone_color(chip.tone);
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 26);
    let stroke = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 120);
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(0.8_f32, stroke))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(&chip.text)
                        .color(color)
                        .size(9.5)
                        .strong()
                        .monospace(),
                )
                .extend(),
            );
        });
}

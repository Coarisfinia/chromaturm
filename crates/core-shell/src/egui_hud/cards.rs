//! Unified `CONDITIONS & AUGMENTS` source cards and inline click-to-unfold accordion details.

use egui::{Color32, FontId, Frame, Rect, RichText, Sense, Stroke, TextWrapMode, Vec2};
use lib_ui_contract::{UiAccordionDetail, UiAction, UiChip, UiSourceCardKind, UiTone};

use super::theme::{self, HudRenderOptions};
use super::widgets::{draw_neon_divider, draw_pill_badge, format_compact_num};

// allow-reason: stateless card renderer takes borrowed UiNode::SourceCard fields directly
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
    opts: HudRenderOptions,
    actions: &mut Vec<UiAction>,
) {
    let accent = theme::tone_color(accent_tag);
    let can_expand = detail.is_some();
    let border_alpha = if is_expanded { 235 } else { 155 };
    let border_color = theme::with_alpha(accent, border_alpha);
    let card_width = ui.available_width();

    let response = Frame::new()
        .fill(theme::BG_CARD)
        .stroke(Stroke::new(
            if is_expanded { 1.4_f32 } else { 1.0_f32 },
            border_color,
        ))
        .corner_radius(theme::CORNER_MD)
        .inner_margin(theme::MARGIN_CARD)
        .show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            let inner_w = (card_width
                - f32::from(theme::MARGIN_CARD.left + theme::MARGIN_CARD.right))
            .max(80.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);

            let header_resp = ui
                .horizontal_wrapped(|ui| {
                    ui.set_max_width(inner_w);
                    ui.label(
                        RichText::new(opts.display_text(title).as_ref())
                            .color(theme::TEXT_PRIMARY)
                            .size(theme::FONT_BODY)
                            .strong(),
                    );

                    match kind {
                        UiSourceCardKind::TimedCondition {
                            remaining_ticks, ..
                        } => {
                            let ticks_str = format!("{remaining_ticks}t");
                            ui.label(
                                RichText::new(opts.display_text(&ticks_str).as_ref())
                                    .color(theme::NEON_AMBER)
                                    .size(theme::FONT_BADGE)
                                    .strong()
                                    .monospace(),
                            );
                        }
                        UiSourceCardKind::PassiveAugment { badge, damaged_hp } => {
                            if let Some((hp, max_hp)) = damaged_hp {
                                let hp_str = format!(
                                    "{} / {}",
                                    format_compact_num(*hp),
                                    format_compact_num(*max_hp)
                                );
                                ui.label(
                                    RichText::new(opts.display_text(&hp_str).as_ref())
                                        .color(theme::NEON_AMBER)
                                        .size(theme::FONT_BADGE)
                                        .strong()
                                        .monospace(),
                                );
                            }
                            draw_pill_badge(ui, opts.display_text(badge).as_ref(), accent);
                        }
                    }

                    if can_expand {
                        let chevron = if is_expanded { "▾" } else { "▸" };
                        ui.label(
                            RichText::new(chevron)
                                .color(if is_expanded {
                                    accent
                                } else {
                                    theme::TEXT_MUTED
                                })
                                .size(theme::FONT_CHEVRON)
                                .monospace(),
                        );
                    }
                })
                .response;

            // Timed condition bar OR damaged equipment HP bar (omitted completely at full HP!).
            match kind {
                UiSourceCardKind::TimedCondition {
                    remaining_ticks,
                    max_ticks,
                } => {
                    ui.add_space(theme::SPACE_SECTION);
                    let denom = (*max_ticks).max(1) as f32;
                    let frac = (*remaining_ticks as f32 / denom).clamp(0.0, 1.0);
                    draw_thin_bar(ui, frac, theme::NEON_AMBER);
                }
                UiSourceCardKind::PassiveAugment {
                    damaged_hp: Some((hp, max_hp)),
                    ..
                } => {
                    ui.add_space(theme::SPACE_SECTION);
                    let frac = (*hp / (*max_hp).max(f32::EPSILON)).clamp(0.0, 1.0);
                    draw_thin_bar(ui, frac, theme::NEON_AMBER);
                }
                UiSourceCardKind::PassiveAugment {
                    damaged_hp: None, ..
                } => {}
            }

            if !chips.is_empty() {
                ui.add_space(theme::SPACE_ITEM);
                draw_chips_wrapped(ui, chips, inner_w, opts);
            }

            let clicked_header = header_resp.interact(Sense::click()).clicked();

            if is_expanded && let Some(acc) = detail {
                ui.add_space(6.0);
                draw_accordion_detail(ui, acc, accent, opts);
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
    opts: HudRenderOptions,
) {
    draw_neon_divider(ui, accent);
    ui.add_space(theme::SPACE_ITEM);
    let avail_w = ui.available_width();

    Frame::new()
        .fill(theme::BG_ACCORDION)
        .stroke(Stroke::new(0.6_f32, theme::BORDER_SUBTLE))
        .corner_radius(theme::CORNER_SM)
        .inner_margin(theme::MARGIN_ACCORDION)
        .show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            let inner_w = (avail_w
                - f32::from(theme::MARGIN_ACCORDION.left + theme::MARGIN_ACCORDION.right))
            .max(60.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);

            if !detail.summary.is_empty() {
                ui.label(
                    RichText::new(opts.display_text(&detail.summary).as_ref())
                        .color(theme::TEXT_PRIMARY)
                        .size(theme::FONT_SMALL),
                );
                ui.add_space(theme::SPACE_ITEM);
            }

            if !detail.math_line.is_empty() {
                ui.label(
                    RichText::new(opts.display_text(&detail.math_line).as_ref())
                        .color(theme::TEXT_PRIMARY)
                        .size(theme::FONT_SMALL)
                        .strong()
                        .monospace(),
                );
            }
            if !detail.ceiling_line.is_empty() {
                let ceiling_color = if detail.ceiling_line.contains("30+") {
                    theme::NEON_MAGENTA
                } else {
                    theme::NEON_CYAN
                };
                ui.label(
                    RichText::new(opts.display_text(&detail.ceiling_line).as_ref())
                        .color(ceiling_color)
                        .size(theme::FONT_MICRO)
                        .monospace(),
                );
            }

            if !detail.modifiers.is_empty() {
                ui.add_space(theme::SPACE_ITEM);
                ui.label(
                    RichText::new(opts.display_text("ACTIVE SOURCES").as_ref())
                        .color(theme::NEON_AMBER)
                        .size(theme::FONT_LABEL_TAG)
                        .strong()
                        .monospace(),
                );
                ui.add_space(1.0);
                for m in &detail.modifiers {
                    ui.horizontal_wrapped(|ui| {
                        ui.set_max_width(inner_w);
                        let color = if m.flat_delta > 0.0 {
                            theme::NEON_GREEN
                        } else if m.flat_delta < 0.0 {
                            theme::NEON_DANGER
                        } else {
                            theme::NEON_MAGENTA
                        };
                        let delta_str = if m.max_delta.abs() > f32::EPSILON {
                            format!("{:+.0} (max {:+.0})", m.flat_delta, m.max_delta)
                        } else {
                            format!("{:+.1}", m.flat_delta)
                        };
                        ui.label(
                            RichText::new(delta_str)
                                .color(color)
                                .size(theme::FONT_SMALL)
                                .strong()
                                .monospace(),
                        );
                        let ttl_note = m
                            .remaining_ticks
                            .map(|t| format!(" [{t}t]"))
                            .unwrap_or_default();
                        let label_raw = format!("{}{ttl_note}", m.label);
                        ui.label(
                            RichText::new(opts.display_text(&label_raw).as_ref())
                                .color(theme::TEXT_PRIMARY)
                                .size(theme::FONT_SMALL),
                        );
                        ui.label(
                            RichText::new(&m.source_slice)
                                .color(theme::TEXT_MUTED)
                                .size(theme::FONT_LABEL_TAG)
                                .monospace(),
                        );
                    });
                }
            }

            if !detail.influences.is_empty() {
                ui.add_space(theme::SPACE_ITEM);
                ui.label(
                    RichText::new(opts.display_text("INFLUENCES").as_ref())
                        .color(theme::NEON_AMBER)
                        .size(theme::FONT_LABEL_TAG)
                        .strong()
                        .monospace(),
                );
                ui.add_space(1.0);
                for line in &detail.influences {
                    ui.horizontal_wrapped(|ui| {
                        ui.set_max_width(inner_w);
                        ui.label(
                            RichText::new(">")
                                .color(theme::NEON_CYAN)
                                .size(theme::FONT_MICRO)
                                .strong()
                                .monospace(),
                        );
                        ui.label(
                            RichText::new(opts.display_text(line).as_ref())
                                .color(theme::TEXT_MUTED)
                                .size(theme::FONT_MICRO),
                        );
                    });
                }
            }
        });
}

fn draw_thin_bar(ui: &mut egui::Ui, frac: f32, color: Color32) {
    let desired = Vec2::new(ui.available_width(), 4.5);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, theme::CORNER_BAR, theme::BG_BAR_TRACK);
    let fill_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, rect.height()));
    painter.rect_filled(fill_rect, theme::CORNER_BAR, color);
}

fn draw_chips_wrapped(ui: &mut egui::Ui, chips: &[UiChip], max_w: f32, opts: HudRenderOptions) {
    const CHIP_GAP_X: f32 = 4.0;
    const CHIP_GAP_Y: f32 = 3.0;
    let pad_x = f32::from(theme::MARGIN_CHIP.left + theme::MARGIN_CHIP.right) + 4.0;
    let font = FontId::monospace(theme::FONT_MICRO);

    let measured: Vec<(&UiChip, String, f32)> = chips
        .iter()
        .map(|chip| {
            let text = opts.display_text(&chip.text).into_owned();
            let galley = ui
                .painter()
                .layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
            let w = galley.size().x + pad_x;
            (chip, text, w)
        })
        .collect();

    let mut row_start = 0;
    while row_start < measured.len() {
        let mut row_end = row_start + 1;
        let mut row_w = measured[row_start].2;
        while row_end < measured.len() {
            let next_w = measured[row_end].2;
            if row_w + CHIP_GAP_X + next_w <= max_w {
                row_w += CHIP_GAP_X + next_w;
                row_end += 1;
            } else {
                break;
            }
        }

        if row_start > 0 {
            ui.add_space(CHIP_GAP_Y);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(CHIP_GAP_X, CHIP_GAP_Y);
            for (chip, text, nat_w) in &measured[row_start..row_end] {
                let wrap = *nat_w > max_w;
                draw_tradeoff_chip(ui, chip, text, wrap, max_w);
            }
        });
        row_start = row_end;
    }
}

fn draw_tradeoff_chip(ui: &mut egui::Ui, chip: &UiChip, text: &str, should_wrap: bool, max_w: f32) {
    let color = theme::tone_color(chip.tone);
    let bg = theme::with_alpha(color, 26);
    let stroke = theme::with_alpha(color, 120);
    let mode = if should_wrap {
        TextWrapMode::Wrap
    } else {
        TextWrapMode::Extend
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(0.8_f32, stroke))
        .corner_radius(theme::CORNER_SM)
        .inner_margin(theme::MARGIN_CHIP)
        .show(ui, |ui| {
            if should_wrap {
                ui.set_max_width(
                    (max_w - f32::from(theme::MARGIN_CHIP.left + theme::MARGIN_CHIP.right))
                        .max(40.0),
                );
            }
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .color(color)
                        .size(theme::FONT_MICRO)
                        .strong()
                        .monospace(),
                )
                .wrap_mode(mode),
            );
        });
}

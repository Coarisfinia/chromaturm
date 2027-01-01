//! Stateless cyberpunk HUD widgets (`UiPanel`, clickable `StatRow` accordion, badges, dividers).

use std::collections::BTreeSet;

use egui::{
    Color32, CornerRadius, Frame, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextWrapMode,
    Vec2,
};
use lib_ui_contract::{UiAccordionDetail, UiAction, UiNode, UiPanel, UiTone};

use super::cards::{draw_accordion_detail, draw_source_card};
use super::theme::{self, HudRenderOptions};

pub(crate) fn draw_panel(
    ui: &mut egui::Ui,
    panel: &UiPanel,
    expanded_ids: &BTreeSet<String>,
    opts: HudRenderOptions,
    actions: &mut Vec<UiAction>,
) {
    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
    let panel_w = ui.available_width();

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(panel_w);
        ui.label(
            RichText::new(opts.display_text(&panel.title).as_ref())
                .color(theme::NEON_CYAN)
                .size(theme::FONT_PANEL_TITLE)
                .strong()
                .monospace(),
        );
        ui.label(
            RichText::new(&panel.owner_slice)
                .color(theme::TEXT_MUTED)
                .size(theme::FONT_SMALL)
                .monospace(),
        );
    });
    ui.add_space(theme::SPACE_TIGHT);
    draw_neon_divider(ui, theme::NEON_CYAN);
    ui.add_space(theme::SPACE_ITEM);

    for node in &panel.nodes {
        match node {
            UiNode::SectionHeader(header) => {
                ui.add_space(theme::SPACE_SECTION);
                ui.label(
                    RichText::new(opts.display_text(header).as_ref())
                        .color(theme::NEON_AMBER)
                        .size(theme::FONT_SMALL)
                        .strong()
                        .monospace(),
                );
                ui.add_space(theme::SPACE_TIGHT);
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
                    opts,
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
                    opts,
                    actions,
                );
                ui.add_space(theme::SPACE_ITEM);
            }
            UiNode::KeyValue { key, value } => {
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(panel_w);
                    ui.label(
                        RichText::new(opts.display_text(key).as_ref())
                            .color(theme::TEXT_MUTED)
                            .size(theme::FONT_BODY),
                    );
                    ui.label(
                        RichText::new(opts.display_text(value).as_ref())
                            .color(theme::TEXT_PRIMARY)
                            .size(theme::FONT_BODY)
                            .strong()
                            .monospace(),
                    );
                });
                ui.add_space(theme::SPACE_TIGHT);
            }
            UiNode::Badge { text, tone } => {
                ui.horizontal_wrapped(|ui| {
                    draw_pill_badge(
                        ui,
                        opts.display_text(text).as_ref(),
                        theme::tone_color(*tone),
                    );
                });
                ui.add_space(theme::SPACE_ITEM);
            }
            UiNode::Viewport(_) => continue,
            UiNode::Button { label, action } => {
                if ui
                    .button(
                        RichText::new(opts.display_text(label).as_ref())
                            .color(theme::TEXT_PRIMARY)
                            .size(theme::FONT_BODY),
                    )
                    .clicked()
                {
                    actions.push(action.clone());
                }
                ui.add_space(theme::SPACE_TIGHT);
            }
        }
    }
}

// allow-reason: stateless stat row renderer takes borrowed UiNode::StatRow fields directly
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
    opts: HudRenderOptions,
    actions: &mut Vec<UiAction>,
) {
    let accent = theme::tone_color(accent_tag);
    let is_overclocked = effective_max > base_max + f32::EPSILON;
    let can_expand = detail.is_some();
    let row_width = ui.available_width();

    let card_stroke = if is_expanded {
        Stroke::new(1.3_f32, accent)
    } else {
        Stroke::new(0.8_f32, theme::BORDER_CARD_INACTIVE)
    };

    let response = Frame::new()
        .fill(theme::BG_CARD)
        .stroke(card_stroke)
        .corner_radius(theme::CORNER_SM)
        .inner_margin(theme::MARGIN_STAT_ROW)
        .show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            let inner_w = (row_width
                - f32::from(theme::MARGIN_STAT_ROW.left + theme::MARGIN_STAT_ROW.right))
            .max(80.0);
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);

            let header_resp = ui
                .horizontal_wrapped(|ui| {
                    ui.set_max_width(inner_w);
                    ui.label(
                        RichText::new(opts.display_text(label).as_ref())
                            .color(theme::TEXT_PRIMARY)
                            .size(theme::FONT_BODY)
                            .strong(),
                    );
                    if is_overclocked {
                        draw_pill_badge(ui, "30+", theme::NEON_MAGENTA);
                    }
                    if net_delta.abs() > f32::EPSILON {
                        let delta_color = if net_delta > 0.0 {
                            if is_overclocked {
                                theme::NEON_CYAN
                            } else {
                                theme::NEON_GREEN
                            }
                        } else {
                            theme::NEON_DANGER
                        };
                        draw_delta_badge(ui, &format_signed_delta(net_delta), delta_color);
                    }

                    let val_text = format!(
                        "{} / {}",
                        format_compact_num(value),
                        format_compact_num(effective_max)
                    );
                    ui.label(
                        RichText::new(val_text)
                            .color(if is_overclocked {
                                theme::NEON_MAGENTA
                            } else {
                                accent
                            })
                            .size(theme::FONT_BODY)
                            .strong()
                            .monospace(),
                    );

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

            ui.add_space(theme::SPACE_TIGHT);

            let desired = Vec2::new(ui.available_width(), 5.0);
            let (rect, bar_resp) = ui.allocate_exact_size(desired, Sense::click());
            let painter = ui.painter();
            painter.rect_filled(rect, theme::CORNER_STAT_BAR, theme::BG_BAR_TRACK);

            let span = (effective_max - min).max(f32::EPSILON);
            let frac = ((value - min) / span).clamp(0.0, 1.0);
            let fill_rect =
                Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, rect.height()));
            painter.rect_filled(fill_rect, theme::CORNER_STAT_BAR, accent);

            if is_overclocked {
                let base_frac = ((base_max - min) / span).clamp(0.0, 1.0);
                let tick_x = rect.min.x + rect.width() * base_frac;
                painter.line_segment(
                    [
                        Pos2::new(tick_x, rect.min.y - 1.0),
                        Pos2::new(tick_x, rect.max.y + 1.0),
                    ],
                    Stroke::new(1.5_f32, theme::TEXT_PRIMARY),
                );
            }

            let clicked_top = header_resp.interact(Sense::click()).clicked() || bar_resp.clicked();

            if is_expanded && let Some(acc) = detail {
                ui.add_space(theme::SPACE_SECTION);
                draw_accordion_detail(ui, acc, accent, opts);
            }

            clicked_top
        });

    if can_expand && response.inner {
        actions.push(UiAction::ToggleExpand(item_id.to_string()));
    }
}

pub(crate) fn draw_pill_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = theme::with_alpha(color, 34);
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, color))
        .corner_radius(theme::CORNER_PILL)
        .inner_margin(theme::MARGIN_PILL)
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .color(color)
                        .size(theme::FONT_MICRO)
                        .strong()
                        .monospace(),
                )
                .wrap_mode(TextWrapMode::Wrap),
            );
        });
}

pub(crate) fn draw_delta_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = theme::with_alpha(color, 30);
    Frame::new()
        .fill(bg)
        .corner_radius(theme::CORNER_SM)
        .inner_margin(theme::MARGIN_DELTA)
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .color(color)
                    .size(theme::FONT_SMALL)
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
        Stroke::new(1.0_f32, theme::with_alpha(color, 150)),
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

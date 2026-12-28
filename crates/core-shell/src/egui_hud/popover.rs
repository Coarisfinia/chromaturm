//! Floating live `(?)` docs popover widget for `egui_hud`.

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke};
use lib_ui_contract::{UiAction, UiPopover};

use super::widgets::{draw_circle_help_button, draw_neon_divider};
use super::{
    BG_CARD, BORDER_SUBTLE, NEON_AMBER, NEON_CYAN, NEON_DANGER, NEON_GREEN, NEON_MAGENTA,
    TEXT_MUTED, TEXT_PRIMARY,
};

pub(crate) fn draw_docs_popover(
    ui: &mut egui::Ui,
    popover: &UiPopover,
    actions: &mut Vec<UiAction>,
) {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(10, 15, 28, 236))
        .stroke(Stroke::new(1.5_f32, NEON_CYAN))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(332.0);

            ui.horizontal(|ui| {
                let _ = draw_circle_help_button(ui, true);
                ui.label(
                    RichText::new(format!("{}  —  LIVE DOCS", popover.title.to_uppercase()))
                        .color(NEON_CYAN)
                        .size(13.0)
                        .strong()
                        .monospace(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close_btn = ui.add(
                        egui::Button::new(RichText::new("×").color(TEXT_PRIMARY).size(13.0))
                            .frame(false),
                    );
                    if close_btn.clicked() {
                        actions.push(UiAction::ClosePopover);
                    }
                });
            });

            ui.add_space(4.0);
            draw_neon_divider(ui, NEON_MAGENTA);
            ui.add_space(6.0);

            ui.label(
                RichText::new(&popover.summary)
                    .color(TEXT_PRIMARY)
                    .size(11.5),
            );
            ui.add_space(8.0);

            Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(0.8_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(&popover.value_line)
                            .color(TEXT_PRIMARY)
                            .size(11.5)
                            .strong()
                            .monospace(),
                    );
                    ui.add_space(2.0);
                    let ceiling_color = if popover.ceiling_line.contains("30+") {
                        NEON_MAGENTA
                    } else {
                        NEON_CYAN
                    };
                    ui.label(
                        RichText::new(&popover.ceiling_line)
                            .color(ceiling_color)
                            .size(11.0)
                            .monospace(),
                    );
                });

            ui.add_space(8.0);

            ui.label(
                RichText::new("ACTIVE MODIFIERS")
                    .color(NEON_AMBER)
                    .size(10.5)
                    .strong()
                    .monospace(),
            );
            ui.add_space(3.0);
            if popover.modifiers.is_empty() {
                ui.label(
                    RichText::new("No active modifiers affecting this stat.")
                        .color(TEXT_MUTED)
                        .size(11.0),
                );
            } else {
                for m in &popover.modifiers {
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
                                .size(10.5)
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
                                    .size(9.5)
                                    .monospace(),
                            );
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("{}{ttl_note}", m.label))
                                            .color(TEXT_PRIMARY)
                                            .size(10.5),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    });
                }
            }

            ui.add_space(8.0);

            ui.label(
                RichText::new("CROSS-STAT INFLUENCES")
                    .color(NEON_AMBER)
                    .size(10.5)
                    .strong()
                    .monospace(),
            );
            ui.add_space(3.0);
            for line in &popover.influences {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(">")
                            .color(NEON_CYAN)
                            .size(11.0)
                            .strong()
                            .monospace(),
                    );
                    ui.label(RichText::new(line).color(TEXT_PRIMARY).size(11.0));
                });
            }
        });
}

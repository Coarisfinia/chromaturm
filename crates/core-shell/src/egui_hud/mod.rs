//! Strictly stateless `egui` HUD overlay renderer consuming [`lib_ui_contract::UiTree`].
//!
//! Architectural invariant:
//! - Zero `slice-*` imports.
//! - Zero local UI/sim state mutation: renders the latest immutable [`UiTree`] snapshot
//!   and returns typed [`UiAction`]s translated into Tier 4 [`CoreCommand`]s for the
//!   Central Event Bus.

mod cards;
mod widgets;

use chromaturm_core::CoreCommand;
use egui::{Align, Color32, Frame, Layout, Margin, RichText, Stroke};
use lib_ui_contract::{SelectPawnCmd, ToggleExpandCmd, UiAction, UiDock, UiPanel, UiTree};

pub(crate) const BG_GLASS: Color32 = Color32::from_rgba_premultiplied(8, 12, 22, 228);
pub(crate) const BG_CARD: Color32 = Color32::from_rgba_premultiplied(15, 21, 36, 236);
pub(crate) const BG_ACCORDION: Color32 = Color32::from_rgba_premultiplied(11, 16, 28, 240);
pub(crate) const BG_BAR_TRACK: Color32 = Color32::from_rgb(24, 33, 52);
pub(crate) const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(36, 120, 155, 165);

pub(crate) const NEON_CYAN: Color32 = Color32::from_rgb(24, 230, 255);
pub(crate) const NEON_MAGENTA: Color32 = Color32::from_rgb(255, 52, 168);
pub(crate) const NEON_AMBER: Color32 = Color32::from_rgb(255, 182, 42);
pub(crate) const NEON_GREEN: Color32 = Color32::from_rgb(56, 236, 154);
pub(crate) const NEON_DANGER: Color32 = Color32::from_rgb(255, 86, 104);

pub(crate) const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 243, 255);
pub(crate) const TEXT_MUTED: Color32 = Color32::from_rgb(148, 168, 198);

/// Translates a [`UiAction`] emitted by clicking a widget into a typed Tier 4 [`CoreCommand`]
/// for dispatch onto the Central Event Bus.
pub fn ui_action_to_core_command(action: &UiAction) -> Option<CoreCommand> {
    match action {
        UiAction::ToggleExpand(item_id) => Some(CoreCommand::dispatch_contract(
            &ToggleExpandCmd::new(item_id.clone()),
        )),
        UiAction::SelectPawn(entity) => Some(CoreCommand::dispatch_contract(&SelectPawnCmd {
            pawn: Some(*entity),
        })),
        UiAction::Custom { .. } => None,
    }
}

/// Applies Chromaturm's dark cyberpunk glass visuals to an [`egui::Context`].
pub fn apply_cyberpunk_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_GLASS;
    visuals.panel_fill = BG_GLASS;
    visuals.faint_bg_color = BG_CARD;
    visuals.extreme_bg_color = BG_BAR_TRACK;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(22, 32, 52);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(30, 52, 82);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, NEON_CYAN);
    visuals.widgets.active.bg_fill = Color32::from_rgb(42, 24, 64);
    visuals.widgets.active.fg_stroke = Stroke::new(1.2_f32, NEON_MAGENTA);
    ctx.set_visuals(visuals);
}

/// Statelessly draws `tree` into `ctx` and returns any [`UiAction`]s triggered by user clicks.
pub fn draw_ui_tree(ctx: &egui::Context, tree: &UiTree) -> Vec<UiAction> {
    apply_cyberpunk_theme(ctx);
    let mut actions = Vec::new();

    // 1. Top enclave HUD bar.
    let top_frame = Frame::new()
        .fill(BG_GLASS)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .inner_margin(Margin::symmetric(14, 6));
    egui::TopBottomPanel::top("chromaturm_top_bar")
        .frame(top_frame)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("//")
                        .color(NEON_CYAN)
                        .size(13.0)
                        .strong()
                        .monospace(),
                );
                let title = if tree.top_bar_title.is_empty() {
                    "CHROMATURM // ENCLAVE HUD"
                } else {
                    &tree.top_bar_title
                };
                ui.label(
                    RichText::new(title)
                        .color(TEXT_PRIMARY)
                        .size(13.0)
                        .strong()
                        .monospace(),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(pawn) = tree.selected_pawn {
                        widgets::draw_pill_badge(
                            ui,
                            &format!("FOCUS // PAWN #{}", pawn.index),
                            NEON_CYAN,
                        );
                    }
                });
            });
        });

    // 2. Right docked panels (e.g., `slice-pawn-stats` Pawn Stats Panel).
    let right_panels: Vec<&UiPanel> = tree
        .panels
        .iter()
        .filter(|p| p.dock == UiDock::Right)
        .collect();
    if !right_panels.is_empty() {
        let right_frame = Frame::new()
            .fill(BG_GLASS)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(12, 10));
        egui::SidePanel::right("chromaturm_right_dock")
            .resizable(false)
            .exact_width(332.0)
            .frame(right_frame)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (idx, panel) in right_panels.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(10.0);
                            }
                            widgets::draw_panel(ui, panel, &tree.expanded_ids, &mut actions);
                        }
                    });
            });
    }

    // 3. Left docked panels (if any slice docks Left).
    let left_panels: Vec<&UiPanel> = tree
        .panels
        .iter()
        .filter(|p| p.dock == UiDock::Left)
        .collect();
    if !left_panels.is_empty() {
        let left_frame = Frame::new()
            .fill(BG_GLASS)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(12, 10));
        egui::SidePanel::left("chromaturm_left_dock")
            .resizable(false)
            .exact_width(292.0)
            .frame(left_frame)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (idx, panel) in left_panels.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(10.0);
                            }
                            widgets::draw_panel(ui, panel, &tree.expanded_ids, &mut actions);
                        }
                    });
            });
    }

    // 4. Bottom docked panels (if any slice docks Bottom).
    let bottom_panels: Vec<&UiPanel> = tree
        .panels
        .iter()
        .filter(|p| p.dock == UiDock::Bottom)
        .collect();
    if !bottom_panels.is_empty() {
        let bottom_frame = Frame::new()
            .fill(BG_GLASS)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(12, 6));
        egui::TopBottomPanel::bottom("chromaturm_bottom_dock")
            .frame(bottom_frame)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for panel in &bottom_panels {
                        widgets::draw_panel(ui, panel, &tree.expanded_ids, &mut actions);
                    }
                });
            });
    }

    actions
}

#[cfg(test)]
mod tests;

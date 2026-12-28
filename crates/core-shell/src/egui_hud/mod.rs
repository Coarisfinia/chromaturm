//! Strictly stateless `egui` HUD overlay renderer consuming [`lib_ui_contract::UiTree`].
//!
//! Architectural invariant:
//! - Zero `slice-*` imports.
//! - Zero local UI/sim state mutation: renders the latest immutable [`UiTree`] snapshot
//!   and returns typed [`UiAction`]s translated into Tier 4 [`CoreCommand`]s for the
//!   Central Event Bus.

mod popover;
mod widgets;

use chromaturm_core::CoreCommand;
use egui::{Align, Align2, Color32, Frame, Layout, Margin, Order, RichText, Stroke, Vec2};
use lib_ui_contract::{
    CloseDocsPopoverCmd, OpenDocsPopoverCmd, SelectPawnCmd, UiAction, UiDock, UiPanel, UiTree,
};

pub(crate) const BG_GLASS: Color32 = Color32::from_rgba_premultiplied(8, 12, 22, 228);
pub(crate) const BG_CARD: Color32 = Color32::from_rgba_premultiplied(15, 21, 36, 236);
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
        UiAction::OpenPopover(topic_id) => Some(CoreCommand::dispatch_contract(
            &OpenDocsPopoverCmd::new(topic_id.clone()),
        )),
        UiAction::ClosePopover => Some(CoreCommand::dispatch_contract(&CloseDocsPopoverCmd)),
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
    let active_topic = tree.active_popover.as_ref().map(|p| p.topic_id.as_str());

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
                    if let Some(pop) = &tree.active_popover {
                        widgets::draw_pill_badge(
                            ui,
                            &format!("DOCS // {}", pop.title.to_uppercase()),
                            NEON_MAGENTA,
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
            .exact_width(304.0)
            .frame(right_frame)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (idx, panel) in right_panels.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(10.0);
                            }
                            widgets::draw_panel(ui, panel, active_topic, &mut actions);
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
            .exact_width(260.0)
            .frame(left_frame)
            .show(ctx, |ui| {
                for panel in &left_panels {
                    widgets::draw_panel(ui, panel, active_topic, &mut actions);
                }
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
                        widgets::draw_panel(ui, panel, active_topic, &mut actions);
                    }
                });
            });
    }

    // 5. Floating live `(?)` Docs Popover (tucked cleanly at upper-left so center tower stays clear).
    if let Some(popover) = &tree.active_popover {
        let left_offset = if left_panels.is_empty() { 14.0 } else { 276.0 };
        egui::Area::new(egui::Id::new("chromaturm_docs_popover"))
            .order(Order::Foreground)
            .fade_in(false)
            .anchor(Align2::LEFT_TOP, Vec2::new(left_offset, 42.0))
            .show(ctx, |ui| {
                popover::draw_docs_popover(ui, popover, &mut actions);
            });
    }

    actions
}

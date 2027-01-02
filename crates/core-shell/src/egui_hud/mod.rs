//! Strictly stateless `egui` HUD overlay renderer consuming [`lib_ui_contract::UiTree`].
//!
//! Architectural invariant:
//! - Zero `slice-*` imports.
//! - Zero local UI/sim state mutation: renders the latest immutable [`UiTree`] snapshot
//!   and returns typed [`UiAction`]s translated into Tier 4 [`CoreCommand`]s for the
//!   Central Event Bus.

mod cards;
pub mod theme;
pub(crate) mod viewport;
mod widgets;

use chromaturm_core::CoreCommand;
use egui::{Align, Frame, Layout, RichText, Stroke, TextWrapMode};
use lib_ui_contract::{SelectPawnCmd, ToggleExpandCmd, UiAction, UiDock, UiPanel, UiTree};

pub use theme::{HudRenderOptions, apply_cyberpunk_theme, pseudo_localize};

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
        UiAction::Dispatch(cmd) => Some(CoreCommand::DispatchContract(cmd.clone())),
        UiAction::Focus(_) => None,
        UiAction::Custom { .. } | UiAction::Project(_) => None,
    }
}

/// Runs a headless `egui` layout/paint pass for `tree` at `viewport` and returns the emitted
/// clipped shape count (used by headless unit/E2E tests without coupling callers to `egui`).
pub fn render_ui_tree_headless_shape_count(
    tree: &UiTree,
    viewport: (u32, u32),
    opts: HudRenderOptions,
) -> usize {
    let ctx = egui::Context::default();
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(viewport.0 as f32, viewport.1 as f32),
        )),
        ..egui::RawInput::default()
    };
    let out = ctx.run(raw_input, |c| {
        let _ = draw_ui_tree_with_options(c, tree, opts);
    });
    out.shapes.len()
}

/// Statelessly draws `tree` into `ctx` using default options and returns any [`UiAction`]s.
pub fn draw_ui_tree(ctx: &egui::Context, tree: &UiTree) -> Vec<UiAction> {
    draw_ui_tree_with_options(ctx, tree, HudRenderOptions::default())
}

/// Statelessly draws `tree` into `ctx` with explicit [`HudRenderOptions`] (e.g. `--pseudo-l10n`).
pub fn draw_ui_tree_with_options(
    ctx: &egui::Context,
    tree: &UiTree,
    opts: HudRenderOptions,
) -> Vec<UiAction> {
    apply_cyberpunk_theme(ctx);
    let mut actions = Vec::new();

    // 1. Top enclave HUD bar.
    let top_frame = Frame::new()
        .fill(theme::BG_GLASS)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .inner_margin(theme::MARGIN_TOP_BAR);
    egui::TopBottomPanel::top("chromaturm_top_bar")
        .frame(top_frame)
        .show(ctx, |ui| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("//")
                        .color(theme::NEON_CYAN)
                        .size(theme::FONT_TOP_BAR)
                        .strong()
                        .monospace(),
                );
                ui.label(
                    RichText::new(opts.display_text(&tree.top_bar_title).as_ref())
                        .color(theme::TEXT_PRIMARY)
                        .size(theme::FONT_TOP_BAR)
                        .strong()
                        .monospace(),
                );

                for panel in tree.panels.iter().filter(|p| p.dock == UiDock::TopBar) {
                    ui.label(RichText::new(&panel.title).color(theme::NEON_CYAN));
                    for node in &panel.nodes {
                        if let lib_ui_contract::UiNode::Button { label, action } = node
                            && ui.button(label).clicked()
                        {
                            actions.push(action.clone());
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !tree.focus_label.is_empty() {
                        widgets::draw_pill_badge(
                            ui,
                            opts.display_text(&tree.focus_label).as_ref(),
                            theme::NEON_CYAN,
                        );
                    }
                });
            });
        });

    // 2. Right & Left docked panels share one width-clamped, wrap-enforcing primitive.
    let right_panels: Vec<&UiPanel> = tree
        .panels
        .iter()
        .filter(|p| p.dock == UiDock::Right)
        .collect();
    draw_side_dock(
        ctx,
        "chromaturm_right_dock",
        egui::panel::Side::Right,
        theme::RIGHT_DOCK_WIDTH,
        &right_panels,
        &tree.expanded_ids,
        opts,
        &mut actions,
    );

    let left_panels: Vec<&UiPanel> = tree
        .panels
        .iter()
        .filter(|p| p.dock == UiDock::Left)
        .collect();
    draw_side_dock(
        ctx,
        "chromaturm_left_dock",
        egui::panel::Side::Left,
        theme::LEFT_DOCK_WIDTH,
        &left_panels,
        &tree.expanded_ids,
        opts,
        &mut actions,
    );

    // 3. Bottom docked panels (if any slice docks Bottom).
    let bottom_panels: Vec<&UiPanel> = tree
        .panels
        .iter()
        .filter(|p| p.dock == UiDock::Bottom)
        .collect();
    if !bottom_panels.is_empty() {
        let bottom_frame = Frame::new()
            .fill(theme::BG_GLASS)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .inner_margin(theme::MARGIN_BOTTOM_DOCK);
        egui::TopBottomPanel::bottom("chromaturm_bottom_dock")
            .frame(bottom_frame)
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                let max_w = ui.available_width();
                ui.set_max_width(max_w);
                ui.horizontal_wrapped(|ui| {
                    for panel in &bottom_panels {
                        widgets::draw_panel(ui, panel, &tree.expanded_ids, opts, &mut actions);
                    }
                });
            });
    }

    actions
}

/// Shared width-clamped, vertically scrollable dock primitive used for Left and Right docks.
///
/// Enforces `TextWrapMode::Wrap` and locks the inner column width to the dock's visible
/// viewport so no child card, badge, or chip can widen the scroll area and clip sibling panels.
// allow-reason: shared dock primitive passes explicit layout/state inputs without allocating a wrapper
#[allow(clippy::too_many_arguments)]
fn draw_side_dock(
    ctx: &egui::Context,
    id: &'static str,
    side: egui::panel::Side,
    width: f32,
    panels: &[&UiPanel],
    expanded_ids: &std::collections::BTreeSet<String>,
    opts: HudRenderOptions,
    actions: &mut Vec<UiAction>,
) {
    if panels.is_empty() {
        return;
    }
    let dock_frame = Frame::new()
        .fill(theme::BG_GLASS)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .inner_margin(theme::MARGIN_DOCK);
    egui::SidePanel::new(side, id)
        .resizable(false)
        .exact_width(width)
        .frame(dock_frame)
        .show(ctx, |ui| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            let inner_width = ui.available_width().max(120.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                    ui.set_width(inner_width);
                    ui.set_max_width(inner_width);
                    for (idx, panel) in panels.iter().enumerate() {
                        if idx > 0 {
                            ui.add_space(theme::SPACE_PANEL_GAP);
                        }
                        ui.scope(|ui| {
                            ui.set_width(inner_width);
                            ui.set_max_width(inner_width);
                            widgets::draw_panel(ui, panel, expanded_ids, opts, actions);
                        });
                    }
                });
        });
}

/// Resolve a contextual button through layout and pointer hit testing in a headless HUD.
pub fn click_context_headless(
    tree: &UiTree,
    camera: &crate::renderer::Camera,
    label: &str,
) -> Vec<UiAction> {
    let ctx = egui::Context::default();
    let mut actions = Vec::new();
    let mut frame = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 720.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                actions = draw_ui_tree(ctx, tree);
                viewport::draw(ctx, tree, camera, &mut actions);
            },
        )
    };
    // Floating areas measure once before constraining their final position.
    let _ = frame(vec![]);
    let _ = frame(vec![]);
    let output = frame(vec![]);
    let Some(pos) = output.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
        _ => None,
    }) else {
        return vec![];
    };
    for pressed in [true, false] {
        let _ = frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]);
    }
    actions
}

#[cfg(test)]
mod tests;

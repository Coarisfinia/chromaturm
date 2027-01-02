use std::collections::BTreeSet;

use chromaturm_core::{CoreCommand, EntityId};
use lib_ui_contract::{
    ToggleExpandCmd, UiAccordionDetail, UiAction, UiChip, UiDock, UiNode, UiPanel,
    UiSourceCardKind, UiTone, UiTree,
};

use super::{
    HudRenderOptions, draw_ui_tree, draw_ui_tree_with_options, pseudo_localize,
    ui_action_to_core_command,
};

#[test]
fn toggle_expand_action_translates_to_typed_contract_command() {
    let cmd = ui_action_to_core_command(&UiAction::ToggleExpand(
        "stat:slice_stat_baseline:tempo".into(),
    ))
    .expect("ToggleExpand translates to CoreCommand");
    match cmd {
        CoreCommand::DispatchContract(env) => {
            let decoded = env
                .decode::<ToggleExpandCmd>()
                .expect("decodes as ToggleExpandCmd");
            assert_eq!(decoded.item_id, "stat:slice_stat_baseline:tempo");
        }
        other => panic!("expected DispatchContract, got {other:?}"),
    }
}

#[test]
fn draw_ui_tree_renders_expanded_accordion_and_conditional_equipment_hp() {
    let ctx = egui::Context::default();
    let mut expanded_ids = BTreeSet::new();
    expanded_ids.insert("stat:tempo".into());

    let make_tree = |damaged_hp: Option<(f32, f32)>| UiTree {
        top_bar_title: "CHROMATURM // TEST".into(),
        focus_label: String::new(),
        selected_pawn: Some(EntityId::new(1, 1)),
        expanded_ids: expanded_ids.clone(),
        panels: vec![UiPanel {
            panel_id: "pawn-stats".into(),
            owner_slice: "slice-pawn-stats".into(),
            title: "PAWN STATS".into(),
            dock: UiDock::Right,
            order: 10,
            nodes: vec![
                UiNode::StatRow {
                    item_id: "stat:tempo".into(),
                    stat_id: 1,
                    label: "Tempo".into(),
                    value: 32.0,
                    net_delta: 17.0,
                    min: 0.0,
                    base_max: 30.0,
                    effective_max: 36.0,
                    accent_tag: UiTone::Magenta,
                    detail: Some(UiAccordionDetail {
                        summary: "Physical pace.".into(),
                        math_line: "Base 15.0 + Modifiers +17.0 = 32.0".into(),
                        ceiling_line: "Ceiling 36.0 — 30+ ACTIVE".into(),
                        modifiers: Vec::new(),
                        influences: vec!["Canned Synth-Coffee: +4 Tempo".into()],
                    }),
                },
                UiNode::SourceCard {
                    item_id: "source:nanomesh".into(),
                    title: "Nanomesh Active".into(),
                    source_slice: "slice-nanomesh".into(),
                    accent_tag: UiTone::Cyan,
                    kind: UiSourceCardKind::PassiveAugment {
                        badge: "AUGMENT".into(),
                        damaged_hp,
                    },
                    chips: vec![UiChip::new("+5 Stability", UiTone::Green)],
                    detail: None,
                },
            ],
        }],
    };

    // Full HP (damaged_hp: None) vs Damaged HP (damaged_hp: Some((22.0, 30.0))):
    // Damaged card renders extra shapes (the durability bar + `22 / 30` text).
    let full_out = ctx.run(egui::RawInput::default(), |c| {
        let _ = draw_ui_tree(c, &make_tree(None));
    });
    let damaged_out = ctx.run(egui::RawInput::default(), |c| {
        let _ = draw_ui_tree(c, &make_tree(Some((22.0, 30.0))));
    });
    assert!(
        damaged_out.shapes.len() > full_out.shapes.len(),
        "damaged equipment card must emit additional HP bar & number shapes ({} vs {})",
        damaged_out.shapes.len(),
        full_out.shapes.len()
    );
}

#[test]
fn pseudo_l10n_expands_deterministically_and_renders_cleanly_in_all_docks() {
    let expanded = pseudo_localize("Inventory");
    assert!(expanded.starts_with('[') && expanded.ends_with(']'));
    assert!(expanded.contains("Învéntóry"));
    assert!(
        expanded.chars().count() >= ("Inventory".chars().count() * 140) / 100,
        "expected >=40% expansion, got '{expanded}'"
    );
    assert_eq!(expanded, pseudo_localize("Inventory"));
    assert_eq!(pseudo_localize(""), "");

    let ctx = egui::Context::default();
    let tree = UiTree {
        top_bar_title: "CHROMATURM // SECTOR 09 ENCLAVE".into(),
        focus_label: String::new(),
        selected_pawn: Some(EntityId::new(7, 1)),
        expanded_ids: BTreeSet::new(),
        panels: vec![
            UiPanel {
                panel_id: "inventory".into(),
                owner_slice: "slice-inventory".into(),
                title: "INVENTORY".into(),
                dock: UiDock::Left,
                order: 20,
                nodes: vec![
                    UiNode::KeyValue {
                        key: "Weight (kg)".into(),
                        value: "14.9 / 40".into(),
                    },
                    UiNode::SourceCard {
                        item_id: "item:vest".into(),
                        title: "Ballistic Vest".into(),
                        source_slice: "slice-inventory".into(),
                        accent_tag: UiTone::Cyan,
                        kind: UiSourceCardKind::PassiveAugment {
                            badge: "EQUIPPED".into(),
                            damaged_hp: Some((14.0, 25.0)),
                        },
                        chips: vec![
                            UiChip::new("-0.09 Tempo", UiTone::Danger),
                            UiChip::new("-0.44 Bandwidth", UiTone::Danger),
                            UiChip::new("-0.09 Stability", UiTone::Danger),
                        ],
                        detail: None,
                    },
                ],
            },
            UiPanel {
                panel_id: "pawn-stats".into(),
                owner_slice: "slice-pawn-stats".into(),
                title: "PAWN STATS".into(),
                dock: UiDock::Right,
                order: 10,
                nodes: vec![UiNode::SectionHeader("CORE BASELINE (0-30+)".into())],
            },
        ],
    };

    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 720.0),
        )),
        ..egui::RawInput::default()
    };
    let normal = ctx.run(raw_input.clone(), |c| {
        let _ = draw_ui_tree_with_options(c, &tree, HudRenderOptions { pseudo_l10n: false });
    });
    let pseudo = ctx.run(raw_input, |c| {
        let _ = draw_ui_tree_with_options(c, &tree, HudRenderOptions { pseudo_l10n: true });
    });
    assert!(!normal.shapes.is_empty());
    assert!(!pseudo.shapes.is_empty());
}

#[test]
fn top_bar_button_forwards_exact_projection_envelope_on_click() {
    let ctx = egui::Context::default();
    let action = UiAction::Project(chromaturm_core::ContractCommandEnvelope::new(
        "test:display/choice",
        42,
        vec![1],
    ));
    let tree = UiTree {
        top_bar_title: "Test".into(),
        panels: vec![UiPanel {
            panel_id: "choice".into(),
            owner_slice: "test".into(),
            title: "Choose".into(),
            dock: UiDock::TopBar,
            order: 0,
            nodes: vec![UiNode::Button {
                label: "Größe".into(),
                action: action.clone(),
            }],
        }],
        ..Default::default()
    };
    let mut actions = vec![];
    let mut frame = |events| {
        ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 720.),
                )),
                ..Default::default()
            },
            |ctx| actions = draw_ui_tree(ctx, &tree),
        )
    };
    let _ = frame(vec![]);
    let output = frame(vec![]);
    let pos = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Größe" => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("button text");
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
    assert_eq!(actions, vec![action]);
}

#[test]
fn marquee_projects_world_positions_and_ignores_nonselectable_points() {
    use crate::renderer::{Camera, math::Vec3f};
    use chromaturm_core::{EntityId, Vec3};
    use lib_ui_contract::viewport::*;
    let ctx = egui::Context::default();
    let camera = Camera {
        position: Vec3f::new(0., 0., 12.),
        target: Vec3f::new(0., 0., 0.),
        up: Vec3f::Y,
        fov_y_degrees: 45.,
        near: 0.1,
        far: 100.,
    };
    let points = (0..3)
        .map(|i| PickPoint {
            id: EntityId::new(i, 1),
            position: Vec3::new(i as f32 - 1., 0., 0.),
            selectable: i != 1,
            selected: false,
        })
        .collect();
    let tree = UiTree {
        panels: vec![UiPanel {
            panel_id: "world".into(),
            owner_slice: "test".into(),
            title: "World".into(),
            dock: UiDock::Context,
            order: 0,
            nodes: vec![UiNode::Viewport(Viewport {
                points,
                ..Default::default()
            })],
        }],
        ..Default::default()
    };
    let mut actions = vec![];
    for (pressed, pos) in [
        (true, egui::pos2(200., 120.)),
        (false, egui::pos2(440., 240.)),
    ] {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 360.),
                )),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| super::viewport::draw(ctx, &tree, &camera, &mut actions),
        );
    }
    let UiAction::Dispatch(cmd) = &actions[0] else {
        panic!("missing marquee command")
    };
    assert_eq!(
        cmd.decode::<ViewportCmd>().unwrap(),
        ViewportCmd::Select {
            ids: vec![EntityId::new(0, 1), EntityId::new(2, 1)],
            toggle: false
        }
    );
}

#[test]
fn combined_context_menus_remain_clickable_at_bottom_edge() {
    use crate::renderer::{Camera, math::Vec3f};
    use lib_ui_contract::viewport::Viewport;
    let camera = Camera {
        position: Vec3f::new(0., 0., 12.),
        target: Vec3f::new(0., 0., 0.),
        up: Vec3f::Y,
        fov_y_degrees: 45.,
        near: 0.1,
        far: 100.,
    };
    let tree = UiTree {
        panels: ["One", "Two"]
            .into_iter()
            .map(|label| UiPanel {
                panel_id: label.into(),
                owner_slice: "test".into(),
                title: label.into(),
                dock: UiDock::Context,
                order: 0,
                nodes: vec![
                    UiNode::Viewport(Viewport {
                        context: Some(chromaturm_core::Vec3::new(0., -4.9, 0.)),
                        ..Default::default()
                    }),
                    UiNode::Button {
                        label: label.into(),
                        action: UiAction::ToggleExpand(label.into()),
                    },
                ],
            })
            .collect(),
        ..Default::default()
    };
    for label in ["One", "Two"] {
        assert_eq!(
            super::click_context_headless(&tree, &camera, label),
            vec![UiAction::ToggleExpand(label.into())]
        );
    }
}

//! Headless integration tests for `slice-anatomy` against `chromaturm-core`.

use chromaturm_core::{
    CoreCommand, EntityId, Simulation, SimulationConfig, Slice, SpawnEntityCmd, Transform,
    TypedStore,
};
use lib_stat_contract::tags::{BANDWIDTH, STABILITY, TEMPO};
use lib_stat_contract::{
    BodyPartId, StatEntrySnapshot, StatTableSnapshot, entity_stat_snapshot_key,
};
use lib_ui_contract::{UI_FOCUS_KEY, UiFocusState, UiNode, UiSourceCardKind};
use slice_anatomy::ui::{AnatomyHudEntry, collect_collapsed_entries, project_anatomy_panel};
use slice_anatomy::{AnatomySlice, SLICE_ID, body_part_contribution, subtree_full_contribution};

fn full_anatomy_snapshot() -> StatTableSnapshot {
    let entries = BodyPartId::ALL
        .into_iter()
        .map(|part| StatEntrySnapshot {
            stat_id: part.stat_id(),
            base_value: part.max_hp(),
            effective_value: part.max_hp(),
            normalized: 1.0,
            active_modifier_count: 0,
        })
        .collect();
    StatTableSnapshot { entries }
}

fn set_part_hp(snap: &mut StatTableSnapshot, part: BodyPartId, hp: f32) {
    let id = part.stat_id();
    let max_hp = part.max_hp();
    let clamped = hp.clamp(0.0, max_hp);
    if let Some(entry) = snap.entries.iter_mut().find(|e| e.stat_id == id) {
        entry.base_value = clamped;
        entry.effective_value = clamped;
        entry.normalized = clamped / max_hp;
    }
}

#[test]
fn intact_anatomy_hides_all_42_full_hp_parts_in_hud() {
    let snap = full_anatomy_snapshot();
    assert!(
        collect_collapsed_entries(&snap).is_empty(),
        "full-HP intact parts must not clutter the HUD"
    );

    let cmd = project_anatomy_panel(EntityId::new(1, 1), &snap);
    assert_eq!(cmd.panel.panel_id, "anatomy");
    assert_eq!(cmd.panel.owner_slice, SLICE_ID);
    assert!(matches!(
        cmd.panel.nodes.as_slice(),
        [UiNode::Badge { text, .. }] if text.contains("INTACT")
    ));
}

#[test]
fn missing_finger_vs_missing_hand_vs_missing_arm_collapses_cleanly() {
    // 1. Only LeftIndexFinger missing -> list ONLY "Left Index Finger (Missing)".
    let mut snap_finger = full_anatomy_snapshot();
    set_part_hp(&mut snap_finger, BodyPartId::LeftIndexFinger, 0.0);
    let entries = collect_collapsed_entries(&snap_finger);
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0],
        AnatomyHudEntry::MissingRoot {
            part: BodyPartId::LeftIndexFinger,
            collapsed_descendants: 0,
            lost: body_part_contribution(BodyPartId::LeftIndexFinger),
        }
    );

    // 2. LeftHand missing -> hides all 5 left fingers and lists ONLY "Left Hand (Missing)".
    let mut snap_hand = full_anatomy_snapshot();
    set_part_hp(&mut snap_hand, BodyPartId::LeftHand, 0.0);
    let entries = collect_collapsed_entries(&snap_hand);
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0],
        AnatomyHudEntry::MissingRoot {
            part: BodyPartId::LeftHand,
            collapsed_descendants: 5,
            lost: subtree_full_contribution(BodyPartId::LeftHand),
        }
    );
    let cmd = project_anatomy_panel(EntityId::new(1, 1), &snap_hand);
    assert_eq!(cmd.panel.nodes.len(), 1);
    match &cmd.panel.nodes[0] {
        UiNode::SourceCard { title, kind, .. } => {
            assert_eq!(title, "Left Hand (Missing)");
            assert!(matches!(
                kind,
                UiSourceCardKind::PassiveAugment {
                    badge,
                    damaged_hp: None
                } if badge == "MISSING"
            ));
        }
        other => panic!("expected SourceCard, got {other:?}"),
    }

    // 3. LeftArm missing -> hides LeftHand + all 5 left fingers.
    let mut snap_arm = full_anatomy_snapshot();
    set_part_hp(&mut snap_arm, BodyPartId::LeftArm, 0.0);
    // Even if LeftHand was also damaged/zeroed, only LeftArm appears.
    set_part_hp(&mut snap_arm, BodyPartId::LeftHand, 10.0);
    let entries = collect_collapsed_entries(&snap_arm);
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0],
        AnatomyHudEntry::MissingRoot {
            part: BodyPartId::LeftArm,
            collapsed_descendants: 6,
            lost: subtree_full_contribution(BodyPartId::LeftArm),
        }
    );
}

#[test]
fn missing_foot_leg_and_head_collapse_subtrees_and_damaged_shows_hp_bar() {
    // Missing LeftFoot hides 5 toes.
    let mut snap_foot = full_anatomy_snapshot();
    set_part_hp(&mut snap_foot, BodyPartId::LeftFoot, 0.0);
    let entries = collect_collapsed_entries(&snap_foot);
    assert_eq!(entries.len(), 1);
    assert!(matches!(
        entries[0],
        AnatomyHudEntry::MissingRoot {
            part: BodyPartId::LeftFoot,
            collapsed_descendants: 5,
            ..
        }
    ));

    // Missing LeftLeg hides LeftFoot + 5 toes.
    let mut snap_leg = full_anatomy_snapshot();
    set_part_hp(&mut snap_leg, BodyPartId::LeftLeg, 0.0);
    let entries = collect_collapsed_entries(&snap_leg);
    assert_eq!(entries.len(), 1);
    assert!(matches!(
        entries[0],
        AnatomyHudEntry::MissingRoot {
            part: BodyPartId::LeftLeg,
            collapsed_descendants: 6,
            ..
        }
    ));

    // Missing Head hides HoloFaceplate, ears, nose, mouth, and Brain.
    let mut snap_head = full_anatomy_snapshot();
    set_part_hp(&mut snap_head, BodyPartId::Head, 0.0);
    let entries = collect_collapsed_entries(&snap_head);
    assert_eq!(entries.len(), 1);
    assert!(matches!(
        entries[0],
        AnatomyHudEntry::MissingRoot {
            part: BodyPartId::Head,
            collapsed_descendants: 6,
            ..
        }
    ));

    // Damaged HoloFaceplate (14 / 25 HP) shows HP bar & penalty.
    let mut snap_damaged = full_anatomy_snapshot();
    set_part_hp(&mut snap_damaged, BodyPartId::HoloFaceplate, 14.0);
    let cmd = project_anatomy_panel(EntityId::new(1, 1), &snap_damaged);
    assert_eq!(cmd.panel.nodes.len(), 1);
    match &cmd.panel.nodes[0] {
        UiNode::SourceCard {
            title,
            kind:
                UiSourceCardKind::PassiveAugment {
                    badge,
                    damaged_hp: Some((hp, max_hp)),
                },
            chips,
            ..
        } => {
            assert_eq!(title, "Holo Faceplate");
            assert_eq!(badge, "DAMAGED");
            assert!((*hp - 14.0).abs() < 1e-4);
            assert!((*max_hp - 25.0).abs() < 1e-4);
            assert!(!chips.is_empty());
        }
        other => panic!("expected damaged SourceCard with HP bar, got {other:?}"),
    }
}

#[test]
fn slice_save_load_roundtrip_and_total_intact_contributions() {
    // Verify exact total intact contributions across all 42 parts.
    let total = subtree_full_contribution(BodyPartId::Torso);
    assert!((total.tempo - 7.0).abs() < 1e-4);
    assert!((total.bandwidth - 5.5).abs() < 1e-4);
    assert!((total.stability - 7.5).abs() < 1e-4);

    // Mount AnatomySlice in Simulation, seed a pawn + StatTableSnapshot, and verify save/load.
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(AnatomySlice::new())).unwrap();
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(0.0, 0.0, 0.0),
        mesh: None,
    }));
    let _ = sim.sim_tick();
    let pawn = sim.entity_ids()[0];

    let snap = full_anatomy_snapshot();
    sim.store_mut()
        .set(entity_stat_snapshot_key(pawn), &snap)
        .unwrap();
    sim.store_mut()
        .set(
            UI_FOCUS_KEY,
            &UiFocusState {
                selected_pawn: Some(pawn),
                expanded_ids: Default::default(),
            },
        )
        .unwrap();
    let _ = sim.sim_tick();

    let save_bytes = sim.capture_save_snapshot().encode();
    let decoded = chromaturm_core::SaveGameSnapshot::decode(&save_bytes).unwrap();
    assert_eq!(decoded.slice_snapshots.len(), 1);
    assert!(decoded.slice_snapshots.contains_key(SLICE_ID));

    // Also verify direct Slice::save / Slice::load on AnatomySlice.
    let mut fresh = AnatomySlice::new();
    fresh
        .load(decoded.slice_snapshots[SLICE_ID].clone())
        .unwrap();
    assert_eq!(fresh.id(), SLICE_ID);
    assert!(fresh.applied_bonuses(pawn).is_some());
    let b = fresh.applied_bonuses(pawn).unwrap();
    assert!((b.tempo - 7.0).abs() < 1e-4);
    assert!((b.bandwidth - 5.5).abs() < 1e-4);
    assert!((b.stability - 7.5).abs() < 1e-4);
    // Reference TEMPO/BANDWIDTH/STABILITY keys to confirm zero-sized compile-time typing.
    assert_ne!(TEMPO.id(), BANDWIDTH.id());
    assert_ne!(BANDWIDTH.id(), STABILITY.id());
}

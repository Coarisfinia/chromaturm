use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent,
};

use super::*;
use chromaturm_slice_sdk::ContractError;

define_stat_tag!(struct AlphaMetric = "slice_alpha:metric", const ALPHA_METRIC);

fn sample_def() -> StatDefinition {
    StatDefinition::for_key(
        ALPHA_METRIC,
        "Alpha Metric",
        1.0,
        20.0,
        10.0,
        0.0,
        "slice-alpha",
    )
    .with_thresholds(None, None, Some(18.0))
    .with_tags(["ui:primary", "combat"])
    .with_description("Synthetic metric measuring neural signal clarity.")
    .with_influences(["Boosted by cyberdecks", "Drained by signal jammers"])
}

#[test]
fn stat_key_is_zero_sized_and_compile_time_hashed() {
    assert_eq!(core::mem::size_of::<StatKey<AlphaMetric>>(), 0);
    assert_eq!(core::mem::size_of::<StatId>(), 8);
    assert_eq!(
        ALPHA_METRIC.id(),
        StatId::from_canonical_name("slice_alpha:metric")
    );
    assert_ne!(tags::MOOD.id(), tags::THIRST.id());
    assert_ne!(tags::HEALTH.id(), tags::BANDWIDTH.id());
    assert_ne!(tags::BANDWIDTH.id(), tags::TEMPO.id());
    assert_ne!(tags::TEMPO.id(), tags::STABILITY.id());
    assert_ne!(tags::BANDWIDTH.id(), tags::STABILITY.id());
}

#[test]
fn register_and_unregister_stat_cmd_roundtrip_and_bounds() {
    let cmd = RegisterStatCmd(sample_def());
    let env = cmd.to_envelope();
    assert_eq!(env.decode::<RegisterStatCmd>().unwrap(), cmd);

    // Truncated & trailing bytes rejected.
    let mut bytes = cmd.encode_contract();
    assert_eq!(
        RegisterStatCmd::decode_contract(&bytes[..bytes.len() - 1]),
        Err(CodecError::UnexpectedEof)
    );
    bytes.push(0xAA);
    assert_eq!(
        RegisterStatCmd::decode_contract(&bytes),
        Err(CodecError::TrailingBytes)
    );

    // Invalid min > max rejected.
    let mut bad = sample_def();
    bad.min_value = 30.0;
    let bad_bytes = RegisterStatCmd(bad).encode_contract();
    assert!(matches!(
        RegisterStatCmd::decode_contract(&bad_bytes),
        Err(CodecError::InvalidValue(_))
    ));

    let unreg = UnregisterStatCmd::new(ALPHA_METRIC, "slice-alpha");
    let env = unreg.to_envelope();
    assert_eq!(env.decode::<UnregisterStatCmd>().unwrap(), unreg);
}

#[test]
fn modify_set_and_modifier_commands_roundtrip() {
    let pawn = EntityId::new(7, 2);

    let modify = ModifyStatCmd::new(pawn, tags::MOOD, -12.5);
    assert_eq!(
        modify.to_envelope().decode::<ModifyStatCmd>().unwrap(),
        modify
    );

    let set = SetStatCmd::new(pawn, tags::THIRST, 42.0);
    assert_eq!(set.to_envelope().decode::<SetStatCmd>().unwrap(), set);

    let apply = ApplyStatModifierCmd::new(
        pawn,
        tags::TEMPO,
        "caffeine_tempo_jolt",
        4.0,
        Some(20),
        "slice-coffee",
    )
    .with_max_delta(10.0);
    assert_eq!(
        apply
            .to_envelope()
            .decode::<ApplyStatModifierCmd>()
            .unwrap(),
        apply
    );
    assert_eq!(apply.max_delta, 10.0);

    let remove =
        RemoveStatModifierCmd::new(pawn, tags::TEMPO, "caffeine_tempo_jolt", "slice-coffee");
    assert_eq!(
        remove
            .to_envelope()
            .decode::<RemoveStatModifierCmd>()
            .unwrap(),
        remove
    );

    // Wrong schema hash rejected cleanly.
    let mut bad_env = modify.to_envelope();
    bad_env.schema_hash ^= 0x1;
    assert!(matches!(
        bad_env.decode::<ModifyStatCmd>(),
        Err(ContractError::SchemaMismatch { .. })
    ));
}

#[test]
fn events_and_snapshot_roundtrip_with_typed_keys() {
    let pawn = EntityId::new(3, 1);

    let changed = StatChangedEvent {
        entity: pawn,
        stat_id: tags::MOOD.id(),
        old_value: 75.0,
        new_value: 87.0,
        normalized: 0.87,
    };
    assert!(changed.is(tags::MOOD));
    assert!(!changed.is(tags::THIRST));
    assert_eq!(
        changed.to_envelope().decode::<StatChangedEvent>().unwrap(),
        changed
    );

    let crossed = StatThresholdCrossedEvent {
        entity: pawn,
        stat_id: tags::THIRST.id(),
        threshold: StatThresholdKind::Low,
        value: 29.4,
    };
    assert!(crossed.is(tags::THIRST));
    assert!(!crossed.is(tags::MOOD));
    assert_eq!(
        crossed
            .to_envelope()
            .decode::<StatThresholdCrossedEvent>()
            .unwrap(),
        crossed
    );

    let snap = StatTableSnapshot {
        entries: vec![StatEntrySnapshot {
            stat_id: tags::TEMPO.id(),
            base_value: 15.0,
            effective_value: 19.0,
            normalized: 19.0 / 30.0,
            active_modifier_count: 1,
        }],
    };
    let encoded = snap.encode();
    let decoded = StatTableSnapshot::decode(&encoded).unwrap();
    assert_eq!(decoded, snap);
    assert_eq!(decoded.effective(tags::TEMPO), Some(19.0));
    assert_eq!(decoded.base(tags::TEMPO), Some(15.0));
    assert_eq!(decoded.effective(tags::BANDWIDTH), None);
    assert_eq!(decoded.effective(tags::STABILITY), None);
}

#[test]
fn anatomy_tree_has_42_unique_parts_and_valid_parent_topology() {
    use std::collections::BTreeSet;

    assert_eq!(BodyPartId::ALL.len(), 42);
    let mut seen_ids = BTreeSet::new();
    let mut seen_names = BTreeSet::new();
    for (idx, &part) in BodyPartId::ALL.iter().enumerate() {
        assert_eq!(part.as_u8() as usize, idx);
        assert_eq!(BodyPartId::from_u8(part.as_u8()), Ok(part));
        assert!(seen_ids.insert(part.stat_id()));
        assert!(seen_names.insert(part.canonical_name()));
        assert_eq!(BodyPartId::from_stat_id(part.stat_id()), Some(part));
        assert!(part.max_hp() > 0.0);
        // Zero vanilla human eyes anywhere in the anatomy tree.
        assert!(!part.canonical_name().contains("eye"));
        assert!(!part.display_name().to_ascii_lowercase().contains("eye"));
        // Strict parent-before-child topological ordering.
        if let Some(parent) = part.parent() {
            assert!(
                (parent.as_u8() as usize) < idx,
                "parent {parent:?} must precede child {part:?}"
            );
            assert!(part.is_descendant_of(parent));
            assert!(part.is_descendant_of(BodyPartId::Torso));
        } else {
            assert_eq!(part, BodyPartId::Torso);
        }
    }

    assert_eq!(BodyPartId::HoloFaceplate.parent(), Some(BodyPartId::Head));
    assert_eq!(BodyPartId::Brain.parent(), Some(BodyPartId::Head));
    assert_eq!(BodyPartId::Heart.parent(), Some(BodyPartId::Torso));
    assert_eq!(
        BodyPartId::LeftIndexFinger.parent(),
        Some(BodyPartId::LeftHand)
    );
    assert_eq!(BodyPartId::LeftHand.parent(), Some(BodyPartId::LeftArm));
    assert_eq!(BodyPartId::LeftHand.descendants().len(), 5);
    assert_eq!(BodyPartId::LeftArm.descendants().len(), 6);
    assert_eq!(BodyPartId::LeftFoot.descendants().len(), 5);
    assert_eq!(BodyPartId::LeftLeg.descendants().len(), 6);
    assert_eq!(BodyPartId::Head.descendants().len(), 6);

    // StatDefinition::for_body_part preserves parent_stat_id across wire round-trip.
    let def = StatDefinition::for_body_part(BodyPartId::HoloFaceplate, "slice-anatomy");
    assert_eq!(def.parent_stat_id, Some(BodyPartId::Head.stat_id()));
    let cmd = RegisterStatCmd(def);
    assert_eq!(cmd.to_envelope().decode::<RegisterStatCmd>().unwrap(), cmd);
}

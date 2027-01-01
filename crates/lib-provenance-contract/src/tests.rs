use chromaturm_slice_sdk::{EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent};
use lib_stat_contract::BodyPartId;

use crate::{
    AssignEntityNameCmd, DEFAULT_NAME_SEED, EntityProvenanceSnapshot, GenerateEntityNameCmd,
    JuryRigCompletedEvent, JuryRigPartCmd, JuryRigRecord, JuryRigRejectReason,
    JuryRigRejectedEvent, ProvenanceEntry, ProvenanceEventKind, ProvenanceRecordedEvent,
    ProvenanceSummarySnapshot, RecordProvenanceCmd, cyberpunk_day_tick, format_cyberpunk_day,
    generate_cyberpunk_name, pool,
};

#[test]
fn cyberpunk_day_formatter_is_deterministic_and_readable() {
    assert_eq!(format_cyberpunk_day(0), "day 1a0");
    assert_eq!(
        format_cyberpunk_day(cyberpunk_day_tick(3, 'z', 5)),
        "day 3z5"
    );
    assert_eq!(
        format_cyberpunk_day(cyberpunk_day_tick(4, 'a', 1)),
        "day 4a1"
    );
    assert_eq!(
        format_cyberpunk_day(cyberpunk_day_tick(4, 'a', 2)),
        "day 4a2"
    );
}

#[test]
fn deterministic_cyberpunk_name_generator_is_stable_across_calls() {
    let drone = EntityId::from_u64(42);
    let n1 = generate_cyberpunk_name(DEFAULT_NAME_SEED, drone, pool::DRONE, Some("Fibblecorp"));
    let n2 = generate_cyberpunk_name(DEFAULT_NAME_SEED, drone, pool::DRONE, Some("Fibblecorp"));
    assert_eq!(n1, n2);
    assert!(n1.starts_with("Fibblecorp Security Drone "));

    let pawn = generate_cyberpunk_name(DEFAULT_NAME_SEED, EntityId::from_u64(7), pool::PAWN, None);
    assert!(pawn.contains('"'));
}

#[test]
fn provenance_entry_formats_natural_cyberpunk_chronicle_lines() {
    let shot = ProvenanceEntry {
        tick: cyberpunk_day_tick(3, 'z', 5),
        kind: ProvenanceEventKind::Shot,
        actor_id: Some(EntityId::from_u64(99)),
        actor_display_name: "Fibblecorp Security Drone Herbert".into(),
        target_part: Some(BodyPartId::LeftArm),
        detail: "shot this arm".into(),
    };
    assert_eq!(
        shot.format_line(),
        "Fibblecorp Security Drone Herbert shot this arm on day 3z5"
    );

    let salvaged = ProvenanceEntry {
        tick: cyberpunk_day_tick(4, 'a', 1),
        kind: ProvenanceEventKind::Salvaged,
        actor_id: None,
        actor_display_name: String::new(),
        target_part: None,
        detail: "Salvaged from derelict drone".into(),
    };
    assert_eq!(
        salvaged.format_line(),
        "Salvaged from derelict drone on day 4a1"
    );
}

#[test]
fn contract_commands_events_and_snapshots_round_trip() {
    let e1 = EntityId::from_u64(11);
    let e2 = EntityId::from_u64(22);

    let assign = AssignEntityNameCmd::new(e1, "Fibblecorp Security Drone Herbert", pool::DRONE);
    assert_eq!(
        AssignEntityNameCmd::decode_contract(&assign.encode_contract()).unwrap(),
        assign
    );

    let gen_cmd = GenerateEntityNameCmd::new(e2, pool::TURRET).with_corp_hint("Kuroda");
    assert_eq!(
        GenerateEntityNameCmd::decode_contract(&gen_cmd.encode_contract()).unwrap(),
        gen_cmd
    );

    let rec = RecordProvenanceCmd::new(e1, ProvenanceEventKind::Shot, "shot this arm")
        .with_actor(e2)
        .with_actor_name("Fibblecorp Security Drone Herbert")
        .with_part(BodyPartId::LeftArm)
        .with_tick(cyberpunk_day_tick(3, 'z', 5));
    assert_eq!(
        RecordProvenanceCmd::decode_contract(&rec.encode_contract()).unwrap(),
        rec
    );

    let entry = ProvenanceEntry {
        tick: cyberpunk_day_tick(4, 'a', 2),
        kind: ProvenanceEventKind::JuryRigged,
        actor_id: Some(e1),
        actor_display_name: "Kira \"Wire\"".into(),
        target_part: Some(BodyPartId::LeftArm),
        detail: "Jury-rigged onto Left Arm socket".into(),
    };
    let ev = ProvenanceRecordedEvent {
        target: e2,
        entry: entry.clone(),
    };
    assert_eq!(
        ProvenanceRecordedEvent::decode_contract(&ev.encode_contract()).unwrap(),
        ev
    );

    let rig_cmd = JuryRigPartCmd::new(e1, BodyPartId::LeftArm, e2)
        .with_field_disassembly(true)
        .with_salvage_label("Derelict Drone Actuator");
    assert_eq!(
        JuryRigPartCmd::decode_contract(&rig_cmd.encode_contract()).unwrap(),
        rig_cmd
    );

    let done = JuryRigCompletedEvent {
        pawn: e1,
        target_part: BodyPartId::LeftArm,
        salvage_entity: e2,
        salvage_name: "Derelict Drone Actuator".into(),
        restored_hp: 21.0,
        stability_penalty: -2.5,
    };
    assert_eq!(
        JuryRigCompletedEvent::decode_contract(&done.encode_contract()).unwrap(),
        done
    );

    let rej = JuryRigRejectedEvent {
        pawn: e1,
        target_part: BodyPartId::LeftArm,
        salvage_entity: e2,
        reason: JuryRigRejectReason::SalvageAlreadyInstalled,
    };
    assert_eq!(
        JuryRigRejectedEvent::decode_contract(&rej.encode_contract()).unwrap(),
        rej
    );

    let rig_rec = JuryRigRecord {
        pawn: e1,
        part: BodyPartId::LeftArm,
        salvage_entity: e2,
        salvage_name: "Derelict Drone Actuator".into(),
        installed_tick: 50,
        restored_hp: 21.0,
        stability_penalty: -2.5,
    };
    let entity_snap = EntityProvenanceSnapshot {
        entity: e1,
        display_name: "Kira \"Wire\"".into(),
        archetype: pool::PAWN.into(),
        total_recorded: 1,
        entries: vec![entry],
        jury_rigged_parts: vec![rig_rec.clone()],
    };
    assert_eq!(
        EntityProvenanceSnapshot::decode(&entity_snap.encode()).unwrap(),
        entity_snap
    );

    let summary = ProvenanceSummarySnapshot {
        named_entities: 5,
        tracked_lineages: 2,
        total_history_entries: 9,
        active_jury_rigs: 1,
        rejected_jury_rigs: 2,
        focused_entity: Some(e1),
        focused_name: "Kira \"Wire\"".into(),
        focused_recent_lines: vec!["Jury-rigged onto Left Arm socket on day 4a2".into()],
        focused_jury_rigs: vec![rig_rec],
    };
    assert_eq!(
        ProvenanceSummarySnapshot::decode(&summary.encode()).unwrap(),
        summary
    );
}

#[test]
fn open_pool_commands_are_bounded_and_keep_legacy_codes() {
    let id = EntityId::from_u64(7);
    let command = GenerateEntityNameCmd::new(id, "storm_deity");
    let bytes = command.encode_contract();
    assert_eq!(
        GenerateEntityNameCmd::decode_contract(&bytes).unwrap(),
        command
    );
    for end in 0..bytes.len() {
        assert!(GenerateEntityNameCmd::decode_contract(&bytes[..end]).is_err());
    }
    let mut oversized = bytes;
    oversized[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(GenerateEntityNameCmd::decode_contract(&oversized).is_err());
    assert_eq!(
        GenerateEntityNameCmd::new(id, pool::DRONE).encode_contract()[8],
        1
    );
}

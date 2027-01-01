use chromaturm_core::{
    CoreCommand, EntityId, SaveGameSnapshot, Simulation, SimulationConfig, SpawnEntityCmd,
    Transform, TypedStore,
};
use lib_provenance_contract::{
    AssignEntityNameCmd, GenerateEntityNameCmd, JuryRigPartCmd, MAX_PROVENANCE_ENTRIES_PER_ENTITY,
    PROVENANCE_SUMMARY_KEY, ProvenanceEventKind, RecordProvenanceCmd, cyberpunk_day_tick,
    entity_provenance_key, pool,
};
use lib_stat_contract::{
    BodyPartId, StatEntrySnapshot, StatTableSnapshot, entity_stat_snapshot_key,
};

use crate::ProvenanceSlice;

/// Minimal test-only helper slice that seeds a `StatTableSnapshot` for a pawn and applies
/// `SetStatCmd` updates so `slice-provenance` can be tested headlessly without importing `slice-anatomy`.
#[derive(Debug)]
struct MockAnatomyStatsSlice {
    pawn: EntityId,
    missing_part: BodyPartId,
    restored_hp: Option<f32>,
}

impl chromaturm_core::Slice for MockAnatomyStatsSlice {
    fn id(&self) -> &'static str {
        "slice-pawn-stats"
    }

    fn subscriptions(&self) -> &[chromaturm_core::EventTopic] {
        &[chromaturm_core::EventTopic::TickStarted]
    }

    fn handled_contract_commands(&self) -> &[chromaturm_core::ContractTopic] {
        const CMDS: &[chromaturm_core::ContractTopic] =
            &[chromaturm_core::ContractTopic::of_command::<
                lib_stat_contract::SetStatCmd,
            >()];
        CMDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[chromaturm_core::CoreEvent],
        _query: &dyn chromaturm_core::WorldQuery,
        store: &mut dyn chromaturm_core::RawTypedStore,
    ) -> chromaturm_core::TickOutput {
        for cmd in
            chromaturm_core::decode_contract_commands::<lib_stat_contract::SetStatCmd>(events)
                .into_iter()
                .flatten()
        {
            if cmd.entity == self.pawn && cmd.stat_id == self.missing_part.stat_id() {
                self.restored_hp = Some(cmd.value);
            }
        }
        let mut entries = Vec::new();
        for part in BodyPartId::ALL {
            let hp = if part == self.missing_part {
                self.restored_hp.unwrap_or(0.0)
            } else {
                part.max_hp()
            };
            entries.push(StatEntrySnapshot {
                stat_id: part.stat_id(),
                base_value: hp,
                effective_value: hp,
                normalized: (hp / part.max_hp()).clamp(0.0, 1.0),
                active_modifier_count: 0,
            });
        }
        let snap = StatTableSnapshot { entries };
        let _ = store.set(entity_stat_snapshot_key(self.pawn), &snap);
        chromaturm_core::TickOutput::new()
    }
}

#[test]
fn despawned_actor_provenance_remains_readable_and_history_is_bounded() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(ProvenanceSlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(1.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "corp:security_drone".into(),
        transform: Transform::from_xyz(3.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    let pawn = ids[0];
    let drone = ids[1];

    sim.dispatch_contract_command(&AssignEntityNameCmd::new(
        drone,
        "Fibblecorp Security Drone Herbert",
        pool::DRONE,
    ));
    sim.dispatch_contract_command(
        &RecordProvenanceCmd::new(pawn, ProvenanceEventKind::Shot, "shot this arm")
            .with_actor(drone)
            .with_part(BodyPartId::LeftArm)
            .with_tick(cyberpunk_day_tick(3, 'z', 5)),
    );
    sim.sim_tick();

    // Despawn the drone; provenance entry must stay 100% readable!
    sim.enqueue_command(CoreCommand::DespawnEntity(drone));
    sim.sim_tick();

    let snap = sim
        .store()
        .get(entity_provenance_key(pawn))
        .unwrap()
        .expect("pawn provenance snapshot");
    assert_eq!(snap.entries.len(), 1);
    assert_eq!(
        snap.entries[0].format_line(),
        "Fibblecorp Security Drone Herbert shot this arm on day 3z5"
    );
    assert_eq!(snap.entries[0].actor_id, Some(drone));

    // Bounded ring growth: record 40 more entries -> capped at MAX_PROVENANCE_ENTRIES_PER_ENTITY (32).
    for i in 0..40u64 {
        sim.dispatch_contract_command(
            &RecordProvenanceCmd::new(pawn, ProvenanceEventKind::Repaired, format!("patch #{i}"))
                .with_tick(1000 + i * 100),
        );
    }
    sim.sim_tick();

    let bounded = sim
        .store()
        .get(entity_provenance_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(bounded.entries.len(), MAX_PROVENANCE_ENTRIES_PER_ENTITY);
    assert_eq!(bounded.total_recorded, 41);
}

#[test]
fn jury_rigging_guards_and_lossless_save_load_round_trip() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(ProvenanceSlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(1.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "salvage:drone_actuator".into(),
        transform: Transform::from_xyz(2.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "salvage:broken_turret".into(),
        transform: Transform::from_xyz(3.0, 1.0, 1.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    let pawn = ids[0];
    let salvage_ok = ids[1];
    let salvage_despawned = ids[2];

    sim.mount_slice(Box::new(MockAnatomyStatsSlice {
        pawn,
        missing_part: BodyPartId::LeftArm,
        restored_hp: None,
    }))
    .unwrap();
    sim.sim_tick();

    // Despawn one salvage entity.
    sim.enqueue_command(CoreCommand::DespawnEntity(salvage_despawned));
    sim.sim_tick();

    // Guard 1: already-intact RightArm must be rejected.
    sim.dispatch_contract_command(&JuryRigPartCmd::new(pawn, BodyPartId::RightArm, salvage_ok));
    // Guard 2: despawned salvage entity must be rejected.
    sim.dispatch_contract_command(&JuryRigPartCmd::new(
        pawn,
        BodyPartId::LeftArm,
        salvage_despawned,
    ));
    // Guard 3: internal organ without rig socket must be rejected.
    sim.dispatch_contract_command(&JuryRigPartCmd::new(pawn, BodyPartId::Heart, salvage_ok));
    // Guard 4: child part (`LeftHand`) whose ancestor (`LeftArm`) is missing must be rejected.
    sim.dispatch_contract_command(&JuryRigPartCmd::new(pawn, BodyPartId::LeftHand, salvage_ok));
    // Guard 5: self-installation (`pawn == salvage_entity`) must be rejected.
    sim.dispatch_contract_command(&JuryRigPartCmd::new(pawn, BodyPartId::LeftArm, pawn));
    sim.sim_tick();

    let sum_before = sim.store().get(PROVENANCE_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(sum_before.active_jury_rigs, 0);
    assert_eq!(sum_before.rejected_jury_rigs, 5);

    // Valid field jury-rig on missing LeftArm with on-the-spot disassembly!
    sim.dispatch_contract_command(
        &JuryRigPartCmd::new(pawn, BodyPartId::LeftArm, salvage_ok)
            .with_field_disassembly(true)
            .with_salvage_label("Derelict Drone Actuator"),
    );
    sim.sim_tick();

    // Guard 6: double-installing the same salvage_ok onto LeftArm must be rejected.
    sim.dispatch_contract_command(&JuryRigPartCmd::new(pawn, BodyPartId::LeftArm, salvage_ok));
    sim.sim_tick();

    let sum_after = sim.store().get(PROVENANCE_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(sum_after.active_jury_rigs, 1);
    assert_eq!(sum_after.rejected_jury_rigs, 6);

    let pawn_snap = sim
        .store()
        .get(entity_provenance_key(pawn))
        .unwrap()
        .unwrap();
    assert_eq!(pawn_snap.jury_rigged_parts.len(), 1);
    assert_eq!(pawn_snap.jury_rigged_parts[0].part, BodyPartId::LeftArm);
    assert_eq!(
        pawn_snap.jury_rigged_parts[0].salvage_name,
        "Derelict Drone Actuator"
    );

    let salvage_snap = sim
        .store()
        .get(entity_provenance_key(salvage_ok))
        .unwrap()
        .unwrap();
    assert!(salvage_snap.entries.len() >= 2);

    // Deterministic GenerateEntityNameCmd test (explicit name without lineage entries).
    let corp_id = EntityId::from_u64(555);
    sim.dispatch_contract_command(
        &GenerateEntityNameCmd::new(corp_id, pool::CORPORATION).with_corp_hint("Vexel"),
    );
    sim.sim_tick();

    // Save/load round-trip.
    let encoded = sim.capture_save_snapshot().encode();
    let decoded = SaveGameSnapshot::decode(&encoded).unwrap();
    let mut restored = Simulation::new(SimulationConfig::default());
    restored
        .mount_slice(Box::new(ProvenanceSlice::new()))
        .unwrap();
    restored.restore_save_snapshot(&decoded).unwrap();
    restored.sim_tick();

    let restored_summary = restored
        .store()
        .get(PROVENANCE_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(restored_summary.active_jury_rigs, 1);
    assert_eq!(restored_summary.rejected_jury_rigs, 6);
    assert_eq!(
        restored_summary.named_entities,
        sum_after.named_entities + 1
    );
    let restored_corp = restored
        .store()
        .get(entity_provenance_key(corp_id))
        .unwrap()
        .expect("explicitly named entity snapshot survives save/load");
    assert_eq!(restored_corp.display_name, "Vexel Holdings");
}

#[test]
fn mounted_mod_pools_resolve_in_order_and_survive_reload() {
    use chromaturm_core::{Slice, SliceManifest, StagedSliceOp, WorldQuery};
    const MOD: &str = r#"
id = "slice-tempest"
version = "1"
[[elements]]
id = "tempest:sky"
tags = ["actor_pawn","fridge"]
naming_pool = "deity"
fallbacks = ["core:actor_pawn"]
[[elements]]
id = "tempest:box"
naming_pool = "missing"
tags = ["appliance", "fridge", "deity"]
fallbacks = ["core:prop_static"]
[[elements]]
id = "tempest:corpse_lily"
tags = ["flower"]
fallbacks = ["core:prop_static"]
[naming.pools.deity]
prefixes = ["Thunder"]
roots = ["Zeus"]
suffixes = ["III"]
[naming.pools.fridge]
roots = ["Frost"]
"#;
    let mount = |sim: &mut Simulation, source: &str| {
        let m = SliceManifest::parse_toml(source).unwrap();
        sim.stage_queue()
            .stage_swap(vec![StagedSliceOp::data_only(&m, String::new())]);
    };
    let spawn = |sim: &mut Simulation, id: &str| {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: format!("tempest:{id}"),
            transform: Transform::from_xyz(0., 0., 0.),
            mesh: None,
        }));
    };
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(ProvenanceSlice::new())).unwrap();
    mount(&mut sim, MOD);
    for id in ["sky", "box", "corpse_lily"] {
        spawn(&mut sim, id);
    }
    sim.sim_tick();
    sim.sim_tick();
    let ids = sim.entity_ids();
    let read = |sim: &Simulation| {
        let saved = sim.capture_save_snapshot().slice_snapshots[crate::SLICE_ID].clone();
        let mut restored = ProvenanceSlice::new();
        restored.load(saved.clone()).unwrap();
        assert_eq!(restored.save().unwrap(), saved);
        restored
    };
    let names = read(&sim);
    assert_eq!(names.display_name(ids[0]), Some("Thunder Zeus III"));
    assert_eq!(names.display_name(ids[1]), Some("Frost"));
    assert_eq!(names.names[&ids[2]].0, pool::MACHINE);
    mount(&mut sim, &MOD.replace("Frost", "Ice"));
    spawn(&mut sim, "box");
    sim.sim_tick();
    sim.sim_tick();
    let names = read(&sim);
    assert_eq!(names.display_name(ids[1]), Some("Frost"));
    assert_eq!(names.display_name(sim.entity_ids()[3]), Some("Ice"));
    sim.stage_queue().stage_swap(vec![StagedSliceOp::Unmount {
        slice_id: "slice-tempest".into(),
    }]);
    sim.sim_tick();
    assert!(sim.naming_pool("fridge").is_none());
    spawn(&mut sim, "sky");
    sim.sim_tick();
    assert_eq!(read(&sim).names[&sim.entity_ids()[4]].0, pool::PAWN);

    let mut late = Simulation::new(SimulationConfig::default());
    mount(&mut late, MOD);
    spawn(&mut late, "sky");
    late.sim_tick();
    late.mount_slice(Box::new(ProvenanceSlice::new())).unwrap();
    late.sim_tick();
    assert_eq!(
        read(&late).display_name(late.entity_ids()[0]),
        Some("Thunder Zeus III")
    );
}

use chromaturm_core::{
    ContractTopic, CoreCommand, CoreEvent, EntityId, EventTopic, RawTypedStore, SaveGameSnapshot,
    Simulation, SimulationConfig, Slice, SliceError, Snapshot, SpawnEntityCmd, TickOutput,
    Transform, TryReserveCmd, TypedStore, VoxelPos, WorldQuery, decode_contract_commands,
};
use lib_common_sense_contract::{
    COMMON_SENSE_SUMMARY_KEY, HazardKind, JOB_KIND_CUSTOM_OPPORTUNITY, JOB_KIND_POCKET_FILL,
    JOB_KIND_SHRINK_PREP, OpportunityRuleSpec, RegisterOpportunityRuleCmd, RegisterPrepToolCmd,
    SetHazardTileCmd,
};
use lib_inventory_contract::{
    ApplyShrinkCmd, ContainerKind, ContainerUsage, EntityLocation, ItemSummary, MAT_STEEL,
    MaterialComposition, PawnInventorySnapshot, StoreInContainerCmd, WORLD_ITEMS_SNAPSHOT_KEY,
    WorldItemEntry, WorldItemsSnapshot, entity_inventory_snapshot_key,
};
use lib_jobs_contract::{
    JobCompletedEvent, JobId, JobKind, PreTaskOpportunityEvent, PrependSubJobCmd,
};
use lib_worldgen_contract::{FogVisibilitySnapshot, WORLDGEN_FOG_VISIBILITY_KEY};

use crate::{CommonSenseSlice, SHRINK_RAY_ITEM_NAME};

/// Isolated test-only mock for `slice-inventory` (owns namespace `slice_inventory`).
#[derive(Debug, Default)]
struct MockInventorySlice {
    pawn_invs: Vec<PawnInventorySnapshot>,
    world_items: WorldItemsSnapshot,
    published_once: bool,
}

impl Slice for MockInventorySlice {
    fn id(&self) -> &'static str {
        "slice-inventory"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<StoreInContainerCmd>(),
            ContractTopic::of_command::<ApplyShrinkCmd>(),
        ];
        CMDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        if !self.published_once {
            for inv in &self.pawn_invs {
                let _ = store.set(entity_inventory_snapshot_key(inv.pawn), inv);
            }
            let _ = store.set(WORLD_ITEMS_SNAPSHOT_KEY, &self.world_items);
            self.published_once = true;
        }
        for cmd in decode_contract_commands::<ApplyShrinkCmd>(events)
            .into_iter()
            .flatten()
        {
            for item in &mut self.world_items.items {
                if item.entity == cmd.item {
                    item.shrink_scale = cmd.shrink_scale;
                    item.effective_weight_kg *= cmd.shrink_scale;
                    item.effective_volume_l *= cmd.shrink_scale;
                }
            }
            let _ = store.set(WORLD_ITEMS_SNAPSHOT_KEY, &self.world_items);
        }
        TickOutput::new()
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::new(1, Vec::new()))
    }

    fn load(&mut self, _snapshot: Snapshot) -> Result<(), SliceError> {
        Ok(())
    }
}

/// Isolated test-only mock for `slice-worldgen` (owns namespace `slice_worldgen`).
#[derive(Debug, Default)]
struct MockWorldgenSlice {
    fog: FogVisibilitySnapshot,
    published_once: bool,
}

impl Slice for MockWorldgenSlice {
    fn id(&self) -> &'static str {
        "slice-worldgen"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        if !self.published_once {
            let _ = store.set(WORLDGEN_FOG_VISIBILITY_KEY, &self.fog);
            self.published_once = true;
        }
        TickOutput::new()
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::new(1, Vec::new()))
    }

    fn load(&mut self, _snapshot: Snapshot) -> Result<(), SliceError> {
        Ok(())
    }
}

/// Isolated test-only mock for `slice-jobs` emitting `PreTaskOpportunityEvent` on tick >= 2
/// (after Tier 3 inventory/worldgen snapshots have committed) and auto-completing prepended jobs.
#[derive(Debug, Default)]
struct MockJobsSlice {
    pawn: Option<EntityId>,
    ticks_seen: u32,
    emit_opportunities: Vec<PreTaskOpportunityEvent>,
    pending_complete: Vec<(JobId, EntityId, JobKind)>,
}

impl Slice for MockJobsSlice {
    fn id(&self) -> &'static str {
        "slice-jobs"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUB: &[ContractTopic] = &[
            ContractTopic::of::<PreTaskOpportunityEvent>(),
            ContractTopic::of::<JobCompletedEvent>(),
        ];
        PUB
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[ContractTopic::of_command::<PrependSubJobCmd>()];
        CMDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        for cmd in decode_contract_commands::<PrependSubJobCmd>(events)
            .into_iter()
            .flatten()
        {
            if let Some(pawn) = self.pawn {
                self.pending_complete
                    .push((cmd.sub_job.job_id, pawn, cmd.sub_job.kind));
            }
        }
        if events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_)))
        {
            self.ticks_seen = self.ticks_seen.saturating_add(1);
            if self.ticks_seen >= 2 {
                for ev in self.emit_opportunities.drain(..) {
                    out.push_contract_event(&ev);
                }
                for (job_id, pawn, kind) in self.pending_complete.drain(..) {
                    out.push_contract_event(&JobCompletedEvent { job_id, pawn, kind });
                }
            }
        }
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::new(1, Vec::new()))
    }

    fn load(&mut self, _snapshot: Snapshot) -> Result<(), SliceError> {
        Ok(())
    }
}

fn starter_inv(
    pawn: EntityId,
    pockets: EntityId,
    equipped: Vec<ItemSummary>,
) -> PawnInventorySnapshot {
    PawnInventorySnapshot {
        pawn,
        total_weight_kg: 0.0,
        max_weight_kg: 12.0,
        total_volume_l: 0.0,
        max_volume_l: 15.0,
        carried_in_hands: Vec::new(),
        equipped,
        containers: vec![ContainerUsage {
            container_entity: pockets,
            name: "Starter Pockets".into(),
            kind: ContainerKind::DefaultPockets,
            used_weight_kg: 0.0,
            max_weight_kg: 12.0,
            used_volume_l: 0.0,
            max_volume_l: 15.0,
            item_count: 0,
        }],
        contained_items: Vec::new(),
    }
}

fn world_item(entity: EntityId, name: &str, pos: VoxelPos, w: f32, v: f32) -> WorldItemEntry {
    WorldItemEntry {
        entity,
        name: name.into(),
        pos,
        effective_weight_kg: w,
        effective_volume_l: v,
        shrink_scale: 1.0,
        is_container: false,
    }
}

#[test]
fn pocket_fill_respects_fog_hazards_reservations_and_capacity() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(CommonSenseSlice::new())).unwrap();

    for pos in [
        (5.5, 1.0, 2.5),  // 0: pawn
        (6.5, 1.0, 2.5),  // 1: bulky fridge
        (5.5, 1.0, 2.5),  // 2: safe visible loot
        (7.5, 1.0, 2.5),  // 3: hazard loot
        (12.1, 1.0, 2.5), // 4: fog-of-war loot (cell x=3, unexplored)
        (6.5, 1.0, 2.5),  // 5: oversized loot (> 12kg/15L)
        (5.5, 1.0, 2.5),  // 6: reserved loot
        (20.0, 1.0, 2.5), // 7: other pawn
    ] {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: "core:item_generic".into(),
            transform: Transform::from_xyz(pos.0, pos.1, pos.2),
            mesh: None,
        }));
    }
    sim.sim_tick();
    let ids = sim.entity_ids();
    let (pawn, fridge, loot_safe, loot_hazard, loot_fog, loot_heavy, loot_reserved, other_pawn) = (
        ids[0], ids[1], ids[2], ids[3], ids[4], ids[5], ids[6], ids[7],
    );
    let pockets = EntityId::from_u64(0x504F_434B_0000_0001);

    sim.mount_slice(Box::new(MockInventorySlice {
        pawn_invs: vec![starter_inv(pawn, pockets, Vec::new())],
        world_items: WorldItemsSnapshot {
            items: vec![
                world_item(
                    fridge,
                    "Industrial Fridge",
                    VoxelPos::new(6, 1, 2),
                    55.0,
                    90.0,
                ),
                world_item(loot_safe, "Scrap Cells", VoxelPos::new(5, 1, 2), 2.0, 2.5),
                world_item(loot_hazard, "Acid Loot", VoxelPos::new(7, 1, 2), 1.5, 2.0),
                world_item(loot_fog, "Fog Loot", VoxelPos::new(12, 1, 2), 1.5, 2.0),
                world_item(loot_heavy, "Lead Ingot", VoxelPos::new(6, 1, 2), 14.0, 18.0),
                world_item(
                    loot_reserved,
                    "Reserved Chip",
                    VoxelPos::new(5, 1, 2),
                    1.0,
                    1.0,
                ),
            ],
        },
        published_once: false,
    }))
    .unwrap();
    sim.mount_slice(Box::new(MockWorldgenSlice {
        fog: FogVisibilitySnapshot {
            revealed_cells: vec![(0, 0), (1, 0), (2, 0)], // covers x=0..=11; x=12 is cell 3!
        },
        published_once: false,
    }))
    .unwrap();
    sim.mount_slice(Box::new(MockJobsSlice {
        pawn: Some(pawn),
        ticks_seen: 0,
        emit_opportunities: vec![PreTaskOpportunityEvent {
            job_id: JobId::new(10),
            pawn,
            kind: JobKind::Haul,
            target_entity: Some(fridge),
            target_voxel: Some(VoxelPos::new(6, 1, 2)),
            hook_tag: None,
        }],
        pending_complete: Vec::new(),
    }))
    .unwrap();

    sim.dispatch_contract_command(&SetHazardTileCmd {
        pos: VoxelPos::new(7, 1, 2),
        kind: HazardKind::AcidPool,
        active: true,
    });
    sim.enqueue_command(CoreCommand::TryReserve(TryReserveCmd {
        target: loot_reserved,
        claimant: other_pawn,
        ttl_ticks: 50,
    }));

    for _ in 0..4 {
        sim.sim_tick();
    }

    let summary = sim.store().get(COMMON_SENSE_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(summary.pocket_fills_queued, 1);
    assert_eq!(summary.pocket_fills_completed, 1);
    assert_eq!(summary.fog_blocked_candidates, 1);
    assert_eq!(summary.hazard_blocked_candidates, 1);
    assert_eq!(summary.capacity_blocked_candidates, 1);
}

#[test]
fn shrink_ray_auto_prep_shrinks_once_and_prevents_double_shrinking() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(CommonSenseSlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(4.5, 1.0, 2.5),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:prop_static".into(),
        transform: Transform::from_xyz(5.5, 1.0, 2.5),
        mesh: None,
    }));
    sim.sim_tick();
    let ids = sim.entity_ids();
    let (pawn, vender) = (ids[0], ids[1]);
    let pockets = EntityId::from_u64(0x504F_434B_0000_0002);
    let ray_id = EntityId::from_u64(0x9000_0034);

    let ray_summary = ItemSummary {
        entity: ray_id,
        name: SHRINK_RAY_ITEM_NAME.into(),
        location: EntityLocation::CarriedBy(pawn),
        effective_weight_kg: 1.2,
        effective_volume_l: 1.8,
        shrink_scale: 1.0,
        armor_summary: 0.0,
        composition: MaterialComposition::pure(MAT_STEEL),
        is_container: false,
    };

    sim.mount_slice(Box::new(MockInventorySlice {
        pawn_invs: vec![starter_inv(pawn, pockets, vec![ray_summary])],
        world_items: WorldItemsSnapshot {
            items: vec![world_item(
                vender,
                "Vending Machine",
                VoxelPos::new(5, 1, 2),
                80.0,
                120.0,
            )],
        },
        published_once: false,
    }))
    .unwrap();
    sim.mount_slice(Box::new(MockWorldgenSlice {
        fog: FogVisibilitySnapshot {
            revealed_cells: vec![(1, 0)],
        },
        published_once: false,
    }))
    .unwrap();
    sim.mount_slice(Box::new(MockJobsSlice {
        pawn: Some(pawn),
        ticks_seen: 0,
        emit_opportunities: vec![
            PreTaskOpportunityEvent {
                job_id: JobId::new(20),
                pawn,
                kind: JobKind::Haul,
                target_entity: Some(vender),
                target_voxel: Some(VoxelPos::new(5, 1, 2)),
                hook_tag: None,
            },
            PreTaskOpportunityEvent {
                job_id: JobId::new(21),
                pawn,
                kind: JobKind::Haul,
                target_entity: Some(vender),
                target_voxel: Some(VoxelPos::new(5, 1, 2)),
                hook_tag: None,
            },
        ],
        pending_complete: Vec::new(),
    }))
    .unwrap();
    sim.dispatch_contract_command(&RegisterPrepToolCmd {
        item_entity: ray_id,
        shrink_scale: 0.25,
    });

    for _ in 0..4 {
        sim.sim_tick();
    }

    let summary = sim.store().get(COMMON_SENSE_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(summary.shrink_preps_queued, 1);
    assert_eq!(summary.shrink_preps_completed, 1);
    assert_eq!(JOB_KIND_POCKET_FILL, 3401);
    assert_eq!(JOB_KIND_SHRINK_PREP, 3402);
}

#[test]
fn custom_opportunity_rule_and_save_load_roundtrip() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(CommonSenseSlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(3.5, 1.0, 2.5),
        mesh: None,
    }));
    sim.sim_tick();
    let pawn = sim.entity_ids()[0];

    sim.dispatch_contract_command(&RegisterOpportunityRuleCmd {
        spec: OpportunityRuleSpec {
            rule_id: "mod:sweep_before_repair".into(),
            owner_slice: "slice-demo".into(),
            match_job_kind: JobKind::Repair,
            search_radius: 4.0,
            require_visible: true,
            require_safe: true,
            required_target_tag: None,
            sub_job_kind: JobKind::Custom(JOB_KIND_CUSTOM_OPPORTUNITY),
            sub_job_title: "Sweep Floor".into(),
            work_ticks: 1,
        },
    });
    sim.sim_tick();

    sim.mount_slice(Box::new(MockWorldgenSlice {
        fog: FogVisibilitySnapshot {
            revealed_cells: vec![(0, 0)],
        },
        published_once: false,
    }))
    .unwrap();
    sim.mount_slice(Box::new(MockJobsSlice {
        pawn: Some(pawn),
        ticks_seen: 0,
        emit_opportunities: vec![PreTaskOpportunityEvent {
            job_id: JobId::new(30),
            pawn,
            kind: JobKind::Repair,
            target_entity: None,
            target_voxel: Some(VoxelPos::new(3, 1, 2)),
            hook_tag: None,
        }],
        pending_complete: Vec::new(),
    }))
    .unwrap();
    for _ in 0..4 {
        sim.sim_tick();
    }

    let summary = sim.store().get(COMMON_SENSE_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(summary.custom_rules_registered, 1);
    assert_eq!(summary.custom_rules_triggered, 1);

    let encoded = sim.capture_save_snapshot().encode();
    let decoded = SaveGameSnapshot::decode(&encoded).unwrap();
    let mut restored = Simulation::new(SimulationConfig::default());
    restored
        .mount_slice(Box::new(CommonSenseSlice::new()))
        .unwrap();
    restored.restore_save_snapshot(&decoded).unwrap();
    restored.sim_tick();

    let restored_summary = restored
        .store()
        .get(COMMON_SENSE_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(restored_summary.custom_rules_registered, 1);
    assert_eq!(restored_summary.custom_rules_triggered, 1);
}

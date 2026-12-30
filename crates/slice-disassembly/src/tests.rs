use chromaturm_core::{
    ContractTopic, CoreCommand, CoreEvent, EntityId, EventTopic, RawTypedStore, SaveGameSnapshot,
    Simulation, SimulationConfig, Slice, SpawnEntityCmd, TickOutput, Transform, TypedStore,
    VoxelPos, WorldQuery, decode_contract_commands,
};
use lib_disassembly_contract::{
    ASSEMBLY_XP, AssemblyIngredient, AssemblyRecipe, DISASSEMBLY_SUMMARY_KEY, DesignateAssembleCmd,
    DesignateDisassembleCmd, DisassemblyRecipe, RegisterAssemblyRecipeCmd,
    RegisterDisassemblyRecipeCmd, WRIST_TORCH_HP,
};
use lib_inventory_contract::{MAT_STEEL, MAT_SYNTHWEAVE, MAT_TITANIUM, MaterialComposition};
use lib_jobs_contract::{EnqueueJobCmd, JobCompletedEvent, JobPriority};
use lib_stat_contract::tags::TEMPO;
use lib_stat_contract::{
    StatEntrySnapshot, StatKey, StatTableSnapshot, StatTag, entity_stat_snapshot_key,
};

use crate::{DisassemblySlice, RECIPE_ASM_FIELD_PATCH_KIT};

/// Minimal mock job-completer slice for isolated headless unit testing of `slice-disassembly`
/// without importing any peer `slice-*` crate.
#[derive(Debug, Default)]
struct MockJobsAndStatsHarness {
    worker: Option<EntityId>,
    tempo: f32,
    wrist_torch_hp: f32,
}

impl MockJobsAndStatsHarness {
    fn new(tempo: f32, wrist_torch_hp: f32) -> Self {
        Self {
            worker: None,
            tempo,
            wrist_torch_hp,
        }
    }
}

fn entry<S: StatTag>(key: StatKey<S>, value: f32, max: f32) -> StatEntrySnapshot {
    StatEntrySnapshot {
        stat_id: key.id(),
        base_value: value,
        effective_value: value,
        normalized: (value / max.max(1.0)).clamp(0.0, 1.0),
        active_modifier_count: 0,
    }
}

impl Slice for MockJobsAndStatsHarness {
    fn id(&self) -> &'static str {
        "slice-pawn-stats"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUB: &[ContractTopic] = &[ContractTopic::of::<JobCompletedEvent>()];
        PUB
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[ContractTopic::of_command::<EnqueueJobCmd>()];
        CMDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        for ev in events {
            if let CoreEvent::EntitySpawned(s) = ev
                && s.element_id == "core:actor_pawn"
            {
                self.worker = Some(s.entity);
            }
        }
        if let Some(worker) = self.worker {
            let snap = StatTableSnapshot {
                entries: vec![
                    entry(TEMPO, self.tempo, 30.0),
                    entry(ASSEMBLY_XP, 10.0, 100.0),
                    entry(WRIST_TORCH_HP, self.wrist_torch_hp, 30.0),
                ],
            };
            let _ = store.set(entity_stat_snapshot_key(worker), &snap);
        }
        for cmd in decode_contract_commands::<EnqueueJobCmd>(events)
            .into_iter()
            .flatten()
        {
            if let Some(worker) = self.worker {
                out.push_contract_event(&JobCompletedEvent {
                    job_id: cmd.spec.job_id,
                    pawn: worker,
                    kind: cmd.spec.kind,
                });
            }
        }
        out
    }
}

#[test]
fn isolated_field_disassembly_and_assembly_spawn_multi_material_scrap_and_output() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(MockJobsAndStatsHarness::new(24.0, 30.0)))
        .unwrap();
    sim.mount_slice(Box::new(DisassemblySlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(2.5, 1.0, 2.5),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_inventory:ballistic_vest".into(),
        transform: Transform::from_xyz(2.5, 1.0, 2.5),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    let pawn = ids[0];
    let vest = ids[1];

    // Designate field disassembly (no bench required!).
    sim.dispatch_contract_command(&DesignateDisassembleCmd::new(vest, JobPriority::URGENT));
    sim.sim_tick();
    sim.sim_tick();

    let summary = sim
        .store()
        .get(DISASSEMBLY_SUMMARY_KEY)
        .unwrap()
        .expect("summary published");
    assert_eq!(summary.completed_disassemblies, 1);
    assert!(summary.total_scrap_spawned_kg > 3.0);
    assert!(!sim.entity_ids().contains(&vest));

    // 60% Steel + 40% Synthweave vest yields 2 distinct scrap entities.
    let scrap_entities: Vec<_> = sim
        .entity_ids()
        .into_iter()
        .filter(|&id| id != pawn)
        .collect();
    assert_eq!(scrap_entities.len(), 2);

    // Assemble a Field Patch Kit right in the field using those two scrap entities.
    sim.dispatch_contract_command(&DesignateAssembleCmd {
        recipe_id: RECIPE_ASM_FIELD_PATCH_KIT.into(),
        location: VoxelPos::new(2, 1, 2),
        material_entities: scrap_entities.clone(),
        priority: JobPriority::URGENT,
    });
    sim.sim_tick();
    sim.sim_tick();

    let summary_after = sim.store().get(DISASSEMBLY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(summary_after.completed_assemblies, 1);
    for old_scrap in scrap_entities {
        assert!(!sim.entity_ids().contains(&old_scrap));
    }
}

#[test]
fn custom_recipes_and_save_load_round_trip_preserve_state() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(DisassemblySlice::new())).unwrap();

    sim.dispatch_contract_command(&RegisterDisassemblyRecipeCmd {
        recipe: DisassemblyRecipe {
            recipe_id: "mod:titan_core".into(),
            owner_slice: "slice-disassembly".into(),
            element_id: "mod:titan_core".into(),
            display_name: "Titan Core".into(),
            composition: MaterialComposition::pure(MAT_TITANIUM),
            total_mass_kg: 5.0,
            base_work_ticks: 4,
        },
    });
    sim.dispatch_contract_command(&RegisterAssemblyRecipeCmd {
        recipe: AssemblyRecipe {
            recipe_id: "mod:custom_brace".into(),
            owner_slice: "slice-disassembly".into(),
            output_element_id: "mod:custom_brace".into(),
            display_name: "Custom Brace".into(),
            output_composition: MaterialComposition::new(vec![
                (MAT_STEEL, 50),
                (MAT_SYNTHWEAVE, 50),
            ])
            .unwrap(),
            output_weight_kg: 2.0,
            output_volume_l: 1.0,
            ingredients: vec![AssemblyIngredient {
                material_id: MAT_STEEL,
                required_mass_kg: 1.0,
            }],
            base_work_ticks: 3,
        },
    });
    sim.sim_tick();
    let before = sim.store().get(DISASSEMBLY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(before.registered_disassembly_recipes, 5);
    assert_eq!(before.registered_assembly_recipes, 3);

    let bytes = sim.capture_save_snapshot().encode();
    let decoded = SaveGameSnapshot::decode(&bytes).unwrap();
    let mut restored = Simulation::new(SimulationConfig::default());
    restored
        .mount_slice(Box::new(DisassemblySlice::new()))
        .unwrap();
    restored.restore_save_snapshot(&decoded).unwrap();
    restored.sim_tick();
    let after = restored
        .store()
        .get(DISASSEMBLY_SUMMARY_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(after.registered_disassembly_recipes, 5);
    assert_eq!(after.registered_assembly_recipes, 3);
}

#[test]
fn despawned_targets_and_duplicate_or_missing_assembly_materials_are_rejected() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(DisassemblySlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_inventory:ballistic_vest".into(),
        transform: Transform::from_xyz(1.5, 1.0, 1.5),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_disassembly:scrap_steel".into(),
        transform: Transform::from_xyz(1.5, 1.0, 1.5),
        mesh: None,
    }));
    sim.sim_tick();
    let ids = sim.entity_ids();
    let vest = ids[0];
    let scrap = ids[1];

    // Designate disassembly, then despawn target before job completes -> pending count drops to 0.
    sim.dispatch_contract_command(&DesignateDisassembleCmd::new(vest, JobPriority::URGENT));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(DISASSEMBLY_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .pending_disassemblies,
        1
    );
    sim.enqueue_command(CoreCommand::DespawnEntity(vest));
    sim.sim_tick();
    let after_despawn = sim.store().get(DISASSEMBLY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(after_despawn.pending_disassemblies, 0);
    assert_eq!(after_despawn.completed_disassemblies, 0);

    // Reject empty materials, duplicate materials, and double-spent materials.
    sim.dispatch_contract_command(&DesignateAssembleCmd {
        recipe_id: RECIPE_ASM_FIELD_PATCH_KIT.into(),
        location: VoxelPos::new(1, 1, 1),
        material_entities: vec![],
        priority: JobPriority::URGENT,
    });
    sim.dispatch_contract_command(&DesignateAssembleCmd {
        recipe_id: RECIPE_ASM_FIELD_PATCH_KIT.into(),
        location: VoxelPos::new(1, 1, 1),
        material_entities: vec![scrap, scrap],
        priority: JobPriority::URGENT,
    });
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(DISASSEMBLY_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .pending_assemblies,
        0
    );

    // Valid designation claims `scrap`; a second designation reusing `scrap` must be rejected.
    sim.dispatch_contract_command(&DesignateAssembleCmd {
        recipe_id: RECIPE_ASM_FIELD_PATCH_KIT.into(),
        location: VoxelPos::new(1, 1, 1),
        material_entities: vec![scrap],
        priority: JobPriority::URGENT,
    });
    sim.dispatch_contract_command(&DesignateAssembleCmd {
        recipe_id: RECIPE_ASM_FIELD_PATCH_KIT.into(),
        location: VoxelPos::new(1, 1, 1),
        material_entities: vec![scrap],
        priority: JobPriority::URGENT,
    });
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(DISASSEMBLY_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .pending_assemblies,
        1
    );
}

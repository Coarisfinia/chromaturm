use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};
use lib_inventory_contract::{MAT_STEEL, MAT_SYNTHWEAVE, MaterialComposition};
use lib_jobs_contract::JobPriority;
use lib_stat_contract::anatomy::tags as anatomy_tags;
use lib_stat_contract::tags::TEMPO;
use lib_stat_contract::{StatEntrySnapshot, StatKey, StatTableSnapshot, StatTag};

use crate::{
    ASSEMBLY_XP, AssemblyCompletedEvent, AssemblyIngredient, AssemblyRecipe, DesignateAssembleCmd,
    DesignateDisassembleCmd, DisassemblyCompletedEvent, DisassemblyRecipe,
    DisassemblySummarySnapshot, MAGNETIC_CLAMP_HP, PRECISION_DRIVER_FINGERS_HP,
    PawnAssemblyHudInfo, RegisterAssemblyRecipeCmd, RegisterDisassemblyRecipeCmd,
    TOOL_IMPLANT_BONUS, WRIST_TORCH_HP, compute_assembly_preview, compute_disassembly_preview,
    derive_assembly_skill_from_stats, hand_dexterity_from_stats,
};

fn stat_entry<S: StatTag>(key: StatKey<S>, value: f32, max: f32) -> StatEntrySnapshot {
    StatEntrySnapshot {
        stat_id: key.id(),
        base_value: value,
        effective_value: value,
        normalized: (value / max.max(1.0)).clamp(0.0, 1.0),
        active_modifier_count: 0,
    }
}

fn full_anatomy_entries(left_hand_hp: f32) -> Vec<StatEntrySnapshot> {
    let left_finger_hp = if left_hand_hp > 0.0 { 10.0 } else { 0.0 };
    vec![
        stat_entry(anatomy_tags::LEFT_HAND, left_hand_hp, 20.0),
        stat_entry(anatomy_tags::RIGHT_HAND, 20.0, 20.0),
        stat_entry(anatomy_tags::LEFT_THUMB, left_finger_hp, 10.0),
        stat_entry(anatomy_tags::LEFT_INDEX_FINGER, left_finger_hp, 10.0),
        stat_entry(anatomy_tags::LEFT_MIDDLE_FINGER, left_finger_hp, 10.0),
        stat_entry(anatomy_tags::LEFT_RING_FINGER, left_finger_hp, 10.0),
        stat_entry(anatomy_tags::LEFT_PINKY_FINGER, left_finger_hp, 10.0),
        stat_entry(anatomy_tags::RIGHT_THUMB, 10.0, 10.0),
        stat_entry(anatomy_tags::RIGHT_INDEX_FINGER, 10.0, 10.0),
        stat_entry(anatomy_tags::RIGHT_MIDDLE_FINGER, 10.0, 10.0),
        stat_entry(anatomy_tags::RIGHT_RING_FINGER, 10.0, 10.0),
        stat_entry(anatomy_tags::RIGHT_PINKY_FINGER, 10.0, 10.0),
    ]
}

#[test]
fn derived_skill_scales_with_tempo_xp_tool_implants_and_missing_hand() {
    let mut base_entries = full_anatomy_entries(20.0);
    base_entries.push(stat_entry(TEMPO, 15.0, 30.0));
    base_entries.push(stat_entry(ASSEMBLY_XP, 0.0, 100.0));
    let novice = derive_assembly_skill_from_stats(&StatTableSnapshot {
        entries: base_entries,
    });
    assert!((novice.effective_skill - 9.0).abs() < 1e-4);
    assert!((novice.dexterity.dexterity_factor - 1.0).abs() < 1e-4);
    assert_eq!(novice.dexterity.intact_hands, 2);
    assert_eq!(novice.dexterity.intact_fingers, 10);

    // High Tempo + XP + WristTorch + PrecisionDriverFingers + MagneticClamp + custom bonus
    let mut master_entries = full_anatomy_entries(20.0);
    master_entries.push(stat_entry(TEMPO, 25.0, 30.0));
    master_entries.push(stat_entry(ASSEMBLY_XP, 40.0, 100.0));
    master_entries.push(stat_entry(WRIST_TORCH_HP, 30.0, 30.0));
    master_entries.push(stat_entry(PRECISION_DRIVER_FINGERS_HP, 30.0, 30.0));
    master_entries.push(stat_entry(MAGNETIC_CLAMP_HP, 30.0, 30.0));
    master_entries.push(stat_entry(TOOL_IMPLANT_BONUS, 2.0, 30.0));
    let master = derive_assembly_skill_from_stats(&StatTableSnapshot {
        entries: master_entries,
    });
    assert!(master.effective_skill > novice.effective_skill + 30.0);
    assert!(master.recovery_rate > novice.recovery_rate);
    assert!(master.speed_multiplier > novice.speed_multiplier);

    // Missing LeftHand (and its 5 fingers) cuts dexterity in half (1.0 -> 0.50).
    let mut injured_entries = full_anatomy_entries(0.0);
    injured_entries.push(stat_entry(TEMPO, 25.0, 30.0));
    injured_entries.push(stat_entry(ASSEMBLY_XP, 40.0, 100.0));
    injured_entries.push(stat_entry(WRIST_TORCH_HP, 30.0, 30.0));
    let injured_snap = StatTableSnapshot {
        entries: injured_entries,
    };
    let dex = hand_dexterity_from_stats(&injured_snap);
    assert_eq!(dex.intact_hands, 1);
    assert_eq!(dex.intact_fingers, 5);
    assert!((dex.dexterity_factor - 0.50).abs() < 1e-4);

    let injured = derive_assembly_skill_from_stats(&injured_snap);
    assert!(injured.effective_skill < master.effective_skill * 0.55);
}

#[test]
fn multi_material_scrap_preview_yields_every_constituent_material_proportionally() {
    let comp = MaterialComposition::new(vec![(MAT_STEEL, 60), (MAT_SYNTHWEAVE, 40)]).unwrap();
    let skill = derive_assembly_skill_from_stats(&StatTableSnapshot {
        entries: vec![
            stat_entry(TEMPO, 20.0, 30.0),
            stat_entry(ASSEMBLY_XP, 20.0, 100.0),
            stat_entry(WRIST_TORCH_HP, 30.0, 30.0),
        ],
    });
    let preview = compute_disassembly_preview(&comp, 10.0, 12, skill);
    assert_eq!(preview.yields.len(), 2);
    let steel = preview
        .yields
        .iter()
        .find(|y| y.material_id == MAT_STEEL)
        .unwrap();
    let synth = preview
        .yields
        .iter()
        .find(|y| y.material_id == MAT_SYNTHWEAVE)
        .unwrap();
    assert_eq!(steel.share_pct, 60);
    assert_eq!(synth.share_pct, 40);
    assert!((steel.recovered_mass_kg / synth.recovered_mass_kg - 1.5).abs() < 1e-2);
    assert!(preview.work_ticks < 12);

    let asm = compute_assembly_preview(10, 5.0, skill);
    assert!(asm.work_ticks < 10);
    assert!(asm.quality_factor > 0.60);
}

#[test]
fn all_contract_commands_events_and_snapshots_round_trip() {
    let comp = MaterialComposition::new(vec![(MAT_STEEL, 60), (MAT_SYNTHWEAVE, 40)]).unwrap();
    let d_cmd = RegisterDisassemblyRecipeCmd {
        recipe: DisassemblyRecipe {
            recipe_id: "disasm:vest".into(),
            owner_slice: "slice-disassembly".into(),
            element_id: "slice_inventory:ballistic_vest".into(),
            display_name: "Ballistic Vest".into(),
            composition: comp.clone(),
            total_mass_kg: 8.5,
            base_work_ticks: 6,
        },
    };
    assert_eq!(
        RegisterDisassemblyRecipeCmd::decode_contract(&d_cmd.encode_contract()).unwrap(),
        d_cmd
    );

    let a_cmd = RegisterAssemblyRecipeCmd {
        recipe: AssemblyRecipe {
            recipe_id: "asm:patch_kit".into(),
            owner_slice: "slice-disassembly".into(),
            output_element_id: "slice_disassembly:field_patch_kit".into(),
            display_name: "Field Patch Kit".into(),
            output_composition: comp.clone(),
            output_weight_kg: 1.8,
            output_volume_l: 1.2,
            ingredients: vec![
                AssemblyIngredient {
                    material_id: MAT_STEEL,
                    required_mass_kg: 1.0,
                },
                AssemblyIngredient {
                    material_id: MAT_SYNTHWEAVE,
                    required_mass_kg: 0.8,
                },
            ],
            base_work_ticks: 5,
        },
    };
    assert_eq!(
        RegisterAssemblyRecipeCmd::decode_contract(&a_cmd.encode_contract()).unwrap(),
        a_cmd
    );

    let des_d = DesignateDisassembleCmd::new(EntityId::new(9, 1), JobPriority::HIGH)
        .with_material_override(comp, 6.0, 5);
    assert_eq!(
        DesignateDisassembleCmd::decode_contract(&des_d.encode_contract()).unwrap(),
        des_d
    );

    let des_a = DesignateAssembleCmd {
        recipe_id: "asm:patch_kit".into(),
        location: VoxelPos::new(4, 5, 2),
        material_entities: vec![EntityId::new(11, 0), EntityId::new(12, 0)],
        priority: JobPriority::NORMAL,
    };
    assert_eq!(
        DesignateAssembleCmd::decode_contract(&des_a.encode_contract()).unwrap(),
        des_a
    );

    let d_ev = DisassemblyCompletedEvent {
        target_entity: EntityId::new(9, 1),
        worker: EntityId::new(1, 0),
        scrap_entities: vec![EntityId::new(20, 0), EntityId::new(21, 0)],
        scrap_yields: vec![(MAT_STEEL, 3.6), (MAT_SYNTHWEAVE, 2.4)],
        recovery_rate: 0.72,
        xp_gained: 3.9,
    };
    assert_eq!(
        DisassemblyCompletedEvent::decode_contract(&d_ev.encode_contract()).unwrap(),
        d_ev
    );

    let a_ev = AssemblyCompletedEvent {
        recipe_id: "asm:patch_kit".into(),
        worker: EntityId::new(1, 0),
        assembled_entity: EntityId::new(30, 0),
        consumed_materials: vec![EntityId::new(11, 0), EntityId::new(12, 0)],
        quality_factor: 0.85,
        xp_gained: 2.9,
    };
    assert_eq!(
        AssemblyCompletedEvent::decode_contract(&a_ev.encode_contract()).unwrap(),
        a_ev
    );

    let snap = DisassemblySummarySnapshot {
        registered_disassembly_recipes: 4,
        registered_assembly_recipes: 2,
        pending_disassemblies: 1,
        pending_assemblies: 0,
        completed_disassemblies: 2,
        completed_assemblies: 1,
        total_scrap_spawned_kg: 12.4,
        focused_pawn: Some(PawnAssemblyHudInfo {
            pawn: EntityId::new(1, 0),
            effective_skill: 22.5,
            tempo_component: 12.0,
            xp_component: 4.5,
            tool_component: 6.0,
            dexterity_factor: 1.0,
            intact_hands: 2,
            intact_fingers: 10,
            recovery_rate: 0.6375,
            speed_multiplier: 1.625,
        }),
    };
    assert_eq!(
        DisassemblySummarySnapshot::decode(&snap.encode()).unwrap(),
        snap
    );
}

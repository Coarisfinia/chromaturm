use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};
use lib_jobs_contract::{JobId, JobKind};

use crate::{
    CommonSenseConfig, CommonSenseSummarySnapshot, ConfigureCommonSenseCmd, HazardKind,
    JOB_KIND_CUSTOM_OPPORTUNITY, OpportunisticPocketFillEvent, OpportunityRuleSpec,
    OpportunityRuleTriggeredEvent, RegisterOpportunityRuleCmd, RegisterPrepToolCmd,
    SetHazardTileCmd, ToolPrepExecutedEvent, UnregisterOpportunityRuleCmd,
};

#[test]
fn contract_commands_and_events_round_trip() {
    let cfg_cmd = ConfigureCommonSenseCmd {
        config: CommonSenseConfig {
            search_radius: 7.5,
            max_pocket_items_per_haul: 3,
            bulky_weight_threshold_kg: 18.0,
            bulky_volume_threshold_l: 28.0,
            shrink_ray_target_scale: 0.25,
            require_revealed_fog: true,
            require_safe_tiles: true,
        },
    };
    assert_eq!(
        ConfigureCommonSenseCmd::decode_contract(&cfg_cmd.encode_contract()).unwrap(),
        cfg_cmd
    );

    let haz_cmd = SetHazardTileCmd {
        pos: VoxelPos::new(4, 1, 2),
        kind: HazardKind::AcidPool,
        active: true,
    };
    assert_eq!(
        SetHazardTileCmd::decode_contract(&haz_cmd.encode_contract()).unwrap(),
        haz_cmd
    );

    let tool_cmd = RegisterPrepToolCmd {
        item_entity: EntityId::from_u64(42),
        shrink_scale: 0.25,
    };
    assert_eq!(
        RegisterPrepToolCmd::decode_contract(&tool_cmd.encode_contract()).unwrap(),
        tool_cmd
    );

    let rule_cmd = RegisterOpportunityRuleCmd {
        spec: OpportunityRuleSpec {
            rule_id: "mod:clean_floor".into(),
            owner_slice: "slice-demo".into(),
            match_job_kind: JobKind::Repair,
            search_radius: 5.0,
            require_visible: true,
            require_safe: true,
            required_target_tag: Some("debris".into()),
            sub_job_kind: JobKind::Custom(JOB_KIND_CUSTOM_OPPORTUNITY),
            sub_job_title: "Sweep Debris".into(),
            work_ticks: 2,
        },
    };
    assert_eq!(
        RegisterOpportunityRuleCmd::decode_contract(&rule_cmd.encode_contract()).unwrap(),
        rule_cmd
    );

    let unreg = UnregisterOpportunityRuleCmd {
        rule_id: "mod:clean_floor".into(),
    };
    assert_eq!(
        UnregisterOpportunityRuleCmd::decode_contract(&unreg.encode_contract()).unwrap(),
        unreg
    );

    let pocket_ev = OpportunisticPocketFillEvent {
        pawn: EntityId::from_u64(1),
        parent_job_id: JobId::new(10),
        sub_job_id: JobId::new(100),
        item: EntityId::from_u64(2),
        container: EntityId::from_u64(3),
        weight_kg: 1.5,
        volume_l: 2.0,
    };
    assert_eq!(
        OpportunisticPocketFillEvent::decode_contract(&pocket_ev.encode_contract()).unwrap(),
        pocket_ev
    );

    let prep_ev = ToolPrepExecutedEvent {
        pawn: EntityId::from_u64(1),
        parent_job_id: JobId::new(10),
        sub_job_id: JobId::new(101),
        target_entity: EntityId::from_u64(5),
        tool_entity: EntityId::from_u64(6),
        applied_shrink_scale: 0.25,
    };
    assert_eq!(
        ToolPrepExecutedEvent::decode_contract(&prep_ev.encode_contract()).unwrap(),
        prep_ev
    );

    let rule_ev = OpportunityRuleTriggeredEvent {
        rule_id: "mod:clean_floor".into(),
        pawn: EntityId::from_u64(1),
        parent_job_id: JobId::new(10),
        sub_job_id: JobId::new(102),
        target_entity: Some(EntityId::from_u64(9)),
        target_voxel: Some(VoxelPos::new(2, 1, 3)),
    };
    assert_eq!(
        OpportunityRuleTriggeredEvent::decode_contract(&rule_ev.encode_contract()).unwrap(),
        rule_ev
    );

    let snap = CommonSenseSummarySnapshot {
        pocket_fills_queued: 2,
        pocket_fills_completed: 1,
        shrink_preps_queued: 1,
        shrink_preps_completed: 1,
        custom_rules_registered: 1,
        custom_rules_triggered: 1,
        active_hazard_tiles: 3,
        fog_blocked_candidates: 2,
        hazard_blocked_candidates: 1,
        capacity_blocked_candidates: 1,
        search_radius: 6.0,
        require_revealed_fog: true,
        require_safe_tiles: true,
    };
    assert_eq!(
        CommonSenseSummarySnapshot::decode(&snap.encode()).unwrap(),
        snap
    );
}

#[test]
fn invalid_shrink_scale_is_rejected() {
    let bad = RegisterPrepToolCmd {
        item_entity: EntityId::from_u64(7),
        shrink_scale: 0.25,
    };
    let mut bytes = bad.encode_contract();
    bytes[8..12].copy_from_slice(&0.001_f32.to_le_bytes());
    assert!(RegisterPrepToolCmd::decode_contract(&bytes).is_err());
}

#[test]
fn multibyte_utf8_string_truncates_on_char_boundary() {
    let long_utf8 = "é".repeat(100); // 200 UTF-8 bytes > MAX_TEXT_LEN (128)
    let cmd = UnregisterOpportunityRuleCmd { rule_id: long_utf8 };
    let decoded = UnregisterOpportunityRuleCmd::decode_contract(&cmd.encode_contract())
        .expect("must truncate cleanly on UTF-8 char boundary");
    assert!(decoded.rule_id.len() <= crate::codec::MAX_TEXT_LEN);
    assert!(decoded.rule_id.chars().all(|c| c == 'é'));
}

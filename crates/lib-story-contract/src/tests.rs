//! Round-trip codec and contract invariant tests for `lib-story-contract`.

use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};
use lib_factions_contract::{FactionBaseId, FactionId};
use lib_worldgen_contract::WorldSeed;

use crate::{
    ArmRecallProtocolCmd, BasementVatDiscoveredEvent, BoardSkyLinerCmd, CaptureOrRebuildVatCmd,
    ConstructBroadcastSpireCmd, DestroyFabricationVatCmd, DiscoverBasementVatCmd,
    ExodusDestination, ExodusLaunchedEvent, ExtractRootSigningKeyCmd, FabricationVatDestroyedEvent,
    FabricationVatSnapshot, FactionEcologySnapshot, HijackSkyLinerCmd, LaunchExodusCmd,
    OPEN_FACEPLATE_TAG, PawnBlueprintSpec, PawnFabricatedEvent, REDACTED_ORIGIN_BATCH_TAG,
    RecallProtocolArmedEvent, RecallProtocolSnapshot, RegisterFabricationVatCmd,
    RegisterFactionEcologyCmd, RegisterSkyLinerCmd, RegisterStarterOriginCmd,
    RootFirmwarePatchTransmittedEvent, SetVatBlueprintCmd, ShuttleAnatomyPartState,
    ShuttleCargoEntry, ShuttleId, ShuttleManifestSnapshot, ShuttlePawnManifest,
    ShuttleRecordSnapshot, SoftCapProxyWarEvent, StoryAct, StoryResolution, StoryResolvedEvent,
    StorySummarySnapshot, TransmitRootFirmwarePatchCmd, VAT_YIELD_TELEMETRY, VatId, VatOwnerKind,
    ZeroDayRecallFiredEvent,
};

#[test]
fn all_story_commands_roundtrip_cleanly() {
    let bp = PawnBlueprintSpec {
        blueprint_id: "enclave_v2".into(),
        label: "Free Runner Mk II".into(),
        bandwidth: 22,
        tempo: 18,
        stability: 20,
        chrome_tags: vec!["nanomesh".into(), "cyber_deck".into()],
        faceplate_firmware_tag: OPEN_FACEPLATE_TAG.into(),
        open_firmware: true,
    };

    let c1 = RegisterStarterOriginCmd {
        pawn_id: EntityId::from_u64(10),
        display_name: "Nyx-09".into(),
        open_faceplate: false,
    };
    assert_eq!(
        RegisterStarterOriginCmd::decode_contract(&c1.encode_contract()).unwrap(),
        c1
    );

    let c2 = RegisterFabricationVatCmd {
        vat_id: VatId::new(1),
        base_id: FactionBaseId::new(100),
        faction_id: FactionId::new(200),
        owner: VatOwnerKind::Megacorp,
        pos: VoxelPos::new(10, -12, 4),
        production_interval_ticks: 30,
        blueprint: bp.clone(),
    };
    assert_eq!(
        RegisterFabricationVatCmd::decode_contract(&c2.encode_contract()).unwrap(),
        c2
    );

    let c3 = RegisterFactionEcologyCmd {
        faction_id: FactionId::new(200),
        is_megacorp: true,
        initial_population: 8,
        soft_pop_cap: 12,
    };
    assert_eq!(
        RegisterFactionEcologyCmd::decode_contract(&c3.encode_contract()).unwrap(),
        c3
    );

    let c4 = DiscoverBasementVatCmd {
        base_id: FactionBaseId::new(100),
        actor_id: EntityId::from_u64(10),
    };
    assert_eq!(
        DiscoverBasementVatCmd::decode_contract(&c4.encode_contract()).unwrap(),
        c4
    );

    let c5 = ArmRecallProtocolCmd {
        countdown_ticks: 60,
        relay_entity_ids: vec![EntityId::from_u64(50), EntityId::from_u64(51)],
    };
    assert_eq!(
        ArmRecallProtocolCmd::decode_contract(&c5.encode_contract()).unwrap(),
        c5
    );

    let c6 = ExtractRootSigningKeyCmd {
        actor_id: EntityId::from_u64(10),
        vat_id: VatId::new(1),
    };
    assert_eq!(
        ExtractRootSigningKeyCmd::decode_contract(&c6.encode_contract()).unwrap(),
        c6
    );

    let c7 = ConstructBroadcastSpireCmd {
        spire_entity_id: EntityId::from_u64(77),
        pos: VoxelPos::new(4, 24, 2),
    };
    assert_eq!(
        ConstructBroadcastSpireCmd::decode_contract(&c7.encode_contract()).unwrap(),
        c7
    );

    let c8 = TransmitRootFirmwarePatchCmd {
        spire_entity_id: EntityId::from_u64(77),
    };
    assert_eq!(
        TransmitRootFirmwarePatchCmd::decode_contract(&c8.encode_contract()).unwrap(),
        c8
    );

    let c9 = CaptureOrRebuildVatCmd {
        vat_id: VatId::new(9),
        player_base_id: FactionBaseId::new(1),
        player_faction_id: FactionId::new(1),
        pos: VoxelPos::new(2, -8, 2),
        disassembled_from: Some(VatId::new(1)),
        blueprint: bp.clone(),
    };
    assert_eq!(
        CaptureOrRebuildVatCmd::decode_contract(&c9.encode_contract()).unwrap(),
        c9
    );

    let c10 = SetVatBlueprintCmd {
        vat_id: VatId::new(9),
        blueprint: bp,
    };
    assert_eq!(
        SetVatBlueprintCmd::decode_contract(&c10.encode_contract()).unwrap(),
        c10
    );

    let c11 = DestroyFabricationVatCmd {
        vat_id: VatId::new(1),
        actor_id: EntityId::from_u64(10),
    };
    assert_eq!(
        DestroyFabricationVatCmd::decode_contract(&c11.encode_contract()).unwrap(),
        c11
    );

    let c12 = RegisterSkyLinerCmd {
        shuttle_id: ShuttleId::new(42),
        base_id: FactionBaseId::new(100),
        rooftop_pos: VoxelPos::new(44, 22, 6),
        max_passengers: 8,
    };
    assert_eq!(
        RegisterSkyLinerCmd::decode_contract(&c12.encode_contract()).unwrap(),
        c12
    );

    let c13 = HijackSkyLinerCmd {
        shuttle_id: ShuttleId::new(42),
        actor_id: EntityId::from_u64(10),
    };
    assert_eq!(
        HijackSkyLinerCmd::decode_contract(&c13.encode_contract()).unwrap(),
        c13
    );

    let c14 = BoardSkyLinerCmd {
        shuttle_id: ShuttleId::new(42),
        pawn_id: EntityId::from_u64(10),
        anatomy_parts: vec![ShuttleAnatomyPartState {
            part_id: 3,
            hp: 25.0,
            max_hp: 30.0,
            cyber_tag: "nanomesh".into(),
        }],
        extra_pocket_cargo: vec![ShuttleCargoEntry {
            item_id: EntityId::from_u64(900),
            label: "Shrunk Vending Machine".into(),
            is_shrunk: true,
            shrink_factor: 0.125,
            mass_kg: 1.5,
            tags: vec!["vending_machine".into(), "shrunk".into()],
        }],
        extra_provenance_lines: vec![REDACTED_ORIGIN_BATCH_TAG.into()],
    };
    assert_eq!(
        BoardSkyLinerCmd::decode_contract(&c14.encode_contract()).unwrap(),
        c14
    );

    let c15 = LaunchExodusCmd {
        shuttle_id: ShuttleId::new(42),
        destination: ExodusDestination::DifferentCity { distance_km: 100 },
        next_seed: WorldSeed::new(0xBEEF_CAFE),
    };
    assert_eq!(
        LaunchExodusCmd::decode_contract(&c15.encode_contract()).unwrap(),
        c15
    );
}

#[test]
fn all_story_events_and_snapshots_roundtrip_cleanly() {
    let e1 = PawnFabricatedEvent {
        vat_id: VatId::new(1),
        source_faction_id: FactionId::new(10),
        recipient_faction_id: FactionId::new(20),
        is_deserter: true,
        batch_number: 3,
    };
    assert_eq!(
        PawnFabricatedEvent::decode_contract(&e1.encode_contract()).unwrap(),
        e1
    );

    let e2 = SoftCapProxyWarEvent {
        attacker_faction_id: FactionId::new(20),
        target_megacorp_id: FactionId::new(10),
        excess_burned: 4,
        remaining_population: 12,
    };
    assert_eq!(
        SoftCapProxyWarEvent::decode_contract(&e2.encode_contract()).unwrap(),
        e2
    );

    let e3 = BasementVatDiscoveredEvent {
        base_id: FactionBaseId::new(100),
        vat_id: VatId::new(1),
        actor_id: EntityId::from_u64(5),
        compliant_pct: 67,
        desertion_pct: 33,
        telemetry_line: VAT_YIELD_TELEMETRY.into(),
    };
    assert_eq!(
        BasementVatDiscoveredEvent::decode_contract(&e3.encode_contract()).unwrap(),
        e3
    );

    let e4 = RecallProtocolArmedEvent {
        armed_at_tick: 50,
        deadline_tick: 110,
        relay_count: 3,
    };
    assert_eq!(
        RecallProtocolArmedEvent::decode_contract(&e4.encode_contract()).unwrap(),
        e4
    );

    let e5 = ZeroDayRecallFiredEvent {
        tick: 110,
        affected_pawns: 2,
        spared_open_faceplates: 1,
    };
    assert_eq!(
        ZeroDayRecallFiredEvent::decode_contract(&e5.encode_contract()).unwrap(),
        e5
    );

    let e6 = RootFirmwarePatchTransmittedEvent {
        spire_entity_id: EntityId::from_u64(77),
        tick: 80,
        liberated_pawns: 5,
    };
    assert_eq!(
        RootFirmwarePatchTransmittedEvent::decode_contract(&e6.encode_contract()).unwrap(),
        e6
    );

    let e7 = FabricationVatDestroyedEvent {
        vat_id: VatId::new(1),
        actor_id: EntityId::from_u64(5),
        remaining_megacorp_vats: 0,
    };
    assert_eq!(
        FabricationVatDestroyedEvent::decode_contract(&e7.encode_contract()).unwrap(),
        e7
    );

    let e8 = ExodusLaunchedEvent {
        shuttle_id: ShuttleId::new(42),
        destination: ExodusDestination::DifferentPlanet,
        next_seed: WorldSeed::new(777),
        landing_pos: VoxelPos::new(0, 1, 2),
        boarded_pawns: 3,
        shrunk_cargo_items: 2,
        world_generation_index: 2,
    };
    assert_eq!(
        ExodusLaunchedEvent::decode_contract(&e8.encode_contract()).unwrap(),
        e8
    );

    let e9 = StoryResolvedEvent {
        resolution: StoryResolution::ExodusDifferentPlanet,
        is_continuation: true,
        tick: 120,
    };
    assert_eq!(
        StoryResolvedEvent::decode_contract(&e9.encode_contract()).unwrap(),
        e9
    );

    let manifest = ShuttleManifestSnapshot {
        shuttle_id: ShuttleId::new(42),
        world_generation_index: 2,
        destination: ExodusDestination::DifferentPlanet,
        destination_seed: WorldSeed::new(777),
        landing_pos: VoxelPos::new(0, 1, 2),
        launched_at_tick: 120,
        pawns: vec![ShuttlePawnManifest {
            pawn_id: EntityId::from_u64(10),
            display_name: "Nyx-09".into(),
            origin_batch_tag: REDACTED_ORIGIN_BATCH_TAG.into(),
            faceplate_firmware_tag: OPEN_FACEPLATE_TAG.into(),
            open_faceplate: true,
            bandwidth: 18.0,
            tempo: 16.0,
            stability: 17.0,
            anatomy_parts: vec![ShuttleAnatomyPartState {
                part_id: 0,
                hp: 30.0,
                max_hp: 30.0,
                cyber_tag: "holo_faceplate".into(),
            }],
            pocket_cargo: vec![ShuttleCargoEntry {
                item_id: EntityId::from_u64(900),
                label: "Shrunk Living Vending Machine".into(),
                is_shrunk: true,
                shrink_factor: 0.125,
                mass_kg: 1.2,
                tags: vec!["vending_machine".into()],
            }],
            provenance_lines: vec!["ORIGIN // [REDACTED]".into()],
        }],
    };
    assert_eq!(
        ShuttleManifestSnapshot::decode(&manifest.encode()).unwrap(),
        manifest
    );
    assert_eq!(manifest.total_shrunk_cargo(), 1);

    let summary = StorySummarySnapshot {
        act: StoryAct::Resolved,
        resolution: StoryResolution::LiberationUsurpation,
        world_generation_index: 1,
        root_keys_extracted: 1,
        broadcast_spire_built: true,
        root_patch_transmitted: true,
        synthetic_printing_extinct: false,
        total_fabricated: 12,
        total_deserters: 4,
        total_proxy_wars: 1,
        total_excess_burned: 3,
        recall: RecallProtocolSnapshot {
            armed: false,
            fired: false,
            neutralized_by_root_patch: true,
            armed_at_tick: 40,
            deadline_tick: 100,
            relay_count: 2,
            affected_pawn_count: 0,
            spared_open_faceplate_count: 1,
        },
        vats: vec![FabricationVatSnapshot {
            vat_id: VatId::new(1),
            base_id: FactionBaseId::new(100),
            faction_id: FactionId::new(200),
            owner: VatOwnerKind::PlayerEnclave,
            pos: VoxelPos::new(0, -8, 2),
            discovered: true,
            destroyed: false,
            root_key_extracted: true,
            blueprint_label: "Free Runner".into(),
            batches_produced: 9,
            compliant_produced: 6,
            deserters_produced: 3,
        }],
        factions: vec![FactionEcologySnapshot {
            faction_id: FactionId::new(200),
            is_megacorp: true,
            population: 10,
            soft_pop_cap: 12,
            desertion_received: 0,
            excess_burned_total: 3,
            proxy_wars_launched: 1,
        }],
        shuttles: vec![ShuttleRecordSnapshot {
            shuttle_id: ShuttleId::new(42),
            base_id: FactionBaseId::new(100),
            rooftop_pos: VoxelPos::new(44, 22, 6),
            max_passengers: 8,
            hijacked_by: Some(EntityId::from_u64(10)),
            launched: false,
            boarded_count: 1,
        }],
    };
    assert_eq!(
        StorySummarySnapshot::decode(&summary.encode()).unwrap(),
        summary
    );
}

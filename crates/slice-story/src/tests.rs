//! Deterministic headless integration tests for `slice-story` (GitHub Issue #67).

use chromaturm_core::{
    CoreCommand, EntityId, Simulation, SimulationConfig, Slice, SpawnEntityCmd, Transform,
    TypedStore, VoxelPos,
};
use chromaturm_slice_sdk::{
    CoreEvent, CorePrimitive, ElementRegistration, EventTopic, FallbackChain, RawTypedStore,
    TAG_ACTOR_PAWN, TickOutput, WorldQuery,
};
use lib_factions_contract::{FactionBaseId, FactionId};
use lib_story_contract::{
    ArmRecallProtocolCmd, BoardSkyLinerCmd, CaptureOrRebuildVatCmd, ConstructBroadcastSpireCmd,
    DestroyFabricationVatCmd, DiscoverBasementVatCmd, ExodusDestination, ExtractRootSigningKeyCmd,
    FACEPLATE_BACKDOOR_FREE_TAG, HijackSkyLinerCmd, LaunchExodusCmd, OPEN_FACEPLATE_TAG,
    PawnBlueprintSpec, REDACTED_ORIGIN_BATCH_TAG, RegisterFabricationVatCmd,
    RegisterFactionEcologyCmd, RegisterSkyLinerCmd, RegisterStarterOriginCmd, SHUTTLE_MANIFEST_KEY,
    STORY_SUMMARY_KEY, SetVatBlueprintCmd, ShuttleAnatomyPartState, ShuttleCargoEntry, ShuttleId,
    StoryAct, StoryResolution, TransmitRootFirmwarePatchCmd, VatId, VatOwnerKind,
};
use lib_worldgen_contract::{DEFAULT_ROOFTOP_LANDING_Y, WorldSeed};

use crate::StorySlice;

/// Minimal test fixture slice registering an open backdoor-free `#68` faceplate pawn element.
#[derive(Debug)]
struct OpenFaceplateFixture;

impl Slice for OpenFaceplateFixture {
    fn id(&self) -> &'static str {
        "test-open-faceplate-fixture"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "test_open:runner",
                FallbackChain::builder().floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN)
            .with_tag(OPEN_FACEPLATE_TAG),
            ElementRegistration::new(
                "test_open:diy_runner",
                FallbackChain::builder().floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN)
            .with_tag(FACEPLATE_BACKDOOR_FREE_TAG),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        TickOutput::new()
    }
}

fn make_sim() -> Simulation {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(StorySlice::new())).unwrap();
    sim
}

#[test]
fn ecology_one_third_desertion_and_soft_cap_proxy_wars() {
    let mut sim = make_sim();
    let corp = FactionId::new(100);
    let gang = FactionId::new(200);
    let base = FactionBaseId::new(10);

    sim.dispatch_contract_command(&RegisterFactionEcologyCmd {
        faction_id: corp,
        is_megacorp: true,
        initial_population: 4,
        soft_pop_cap: 6,
    });
    sim.dispatch_contract_command(&RegisterFactionEcologyCmd {
        faction_id: gang,
        is_megacorp: false,
        initial_population: 2,
        soft_pop_cap: 4,
    });
    sim.dispatch_contract_command(&RegisterFabricationVatCmd {
        vat_id: VatId::new(1),
        base_id: base,
        faction_id: corp,
        owner: VatOwnerKind::Megacorp,
        pos: VoxelPos::new(20, -10, 2),
        production_interval_ticks: 5,
        blueprint: PawnBlueprintSpec::default(),
    });

    // Advance 46 ticks -> 9 batches printed (exact 1/3 desertion = 3 deserters, 6 compliant).
    for _ in 0..46 {
        sim.sim_tick();
    }

    let snap = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(snap.total_fabricated, 9);
    assert_eq!(snap.total_deserters, 3);
    assert!(
        snap.total_proxy_wars >= 1,
        "exceeding soft_pop_cap must trigger excess-burning proxy wars"
    );
    assert!(snap.total_excess_burned >= 1);

    // Every faction remains bounded at or below its soft cap after proxy wars!
    for fac in &snap.factions {
        assert!(
            fac.population <= fac.soft_pop_cap,
            "faction {:?} pop {} exceeded soft_pop_cap {}",
            fac.faction_id,
            fac.population,
            fac.soft_pop_cap
        );
    }
}

#[test]
fn act1_zero_exposition_act2_revelation_and_act3_recall_spares_open_faceplates() {
    let mut sim = make_sim();
    sim.mount_slice(Box::new(OpenFaceplateFixture)).unwrap();
    let relay = EntityId::from_u64(99);

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(0.0, 0.0, 0.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test_open:runner".into(),
        transform: Transform::from_xyz(2.0, 0.0, 0.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test_open:diy_runner".into(),
        transform: Transform::from_xyz(4.0, 0.0, 0.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    assert_eq!(ids.len(), 3);
    let pawn_corp = ids[0];
    let pawn_open = ids[1];
    let pawn_diy = ids[2];

    // Act 1: Blank Serial
    sim.dispatch_contract_command(&RegisterStarterOriginCmd {
        pawn_id: pawn_corp,
        display_name: "Kestrel-01".into(),
        open_faceplate: false,
    });
    sim.dispatch_contract_command(&RegisterStarterOriginCmd {
        pawn_id: pawn_open,
        display_name: "Sable-Open".into(),
        open_faceplate: false, // detected via entity manifest tag OPEN_FACEPLATE_TAG!
    });
    sim.dispatch_contract_command(&RegisterStarterOriginCmd {
        pawn_id: pawn_diy,
        display_name: "Vex-DIY".into(),
        open_faceplate: false, // detected via #68 faceplate:backdoor_free tag!
    });
    sim.dispatch_contract_command(&RegisterFabricationVatCmd {
        vat_id: VatId::new(1),
        base_id: FactionBaseId::new(50),
        faction_id: FactionId::new(500),
        owner: VatOwnerKind::Megacorp,
        pos: VoxelPos::new(40, -12, 2),
        production_interval_ticks: 100,
        blueprint: PawnBlueprintSpec::default(),
    });
    sim.sim_tick();

    let snap1 = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(snap1.act, StoryAct::Act1BlankSerial);
    assert_eq!(snap1.discovered_vat_count(), 0);

    // Act 2: Organic discovery via basement breach -> auto-arms Act 3 Recall Protocol
    sim.dispatch_contract_command(&DiscoverBasementVatCmd {
        base_id: FactionBaseId::new(50),
        actor_id: pawn_corp,
    });
    sim.sim_tick();

    let snap2 = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(snap2.discovered_vat_count(), 1);
    assert_eq!(snap2.act, StoryAct::Act3RecallProtocol);
    assert!(snap2.recall.armed);

    // Override countdown short with a relay camera and let Recall fire.
    sim.dispatch_contract_command(&ArmRecallProtocolCmd {
        countdown_ticks: 3,
        relay_entity_ids: vec![relay],
    });
    for _ in 0..5 {
        sim.sim_tick();
    }

    let snap3 = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap3.recall.fired);
    assert_eq!(snap3.recall.affected_pawn_count, 1);
    assert_eq!(
        snap3.recall.spared_open_faceplate_count, 2,
        "pawns carrying open_faceplate_backdoor_free or #68 faceplate:backdoor_free must be spared"
    );
}

#[test]
fn resolution1_liberation_then_usurpation() {
    let mut sim = make_sim();
    let actor = EntityId::from_u64(10);
    let spire = EntityId::from_u64(77);
    let corp_base = FactionBaseId::new(50);
    let corp_fac = FactionId::new(500);
    let player_base = FactionBaseId::new(1);
    let player_fac = FactionId::new(1);

    sim.dispatch_contract_command(&RegisterFabricationVatCmd {
        vat_id: VatId::new(1),
        base_id: corp_base,
        faction_id: corp_fac,
        owner: VatOwnerKind::Megacorp,
        pos: VoxelPos::new(40, -10, 2),
        production_interval_ticks: 200,
        blueprint: PawnBlueprintSpec::default(),
    });
    sim.dispatch_contract_command(&DiscoverBasementVatCmd {
        base_id: corp_base,
        actor_id: actor,
    });
    sim.sim_tick();

    // Attempting Usurpation BEFORE breaking the signal must be blocked.
    sim.dispatch_contract_command(&CaptureOrRebuildVatCmd {
        vat_id: VatId::new(9),
        player_base_id: player_base,
        player_faction_id: player_fac,
        pos: VoxelPos::new(0, -8, 2),
        disassembled_from: None,
        blueprint: PawnBlueprintSpec::default(),
    });
    sim.sim_tick();
    let blocked = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(blocked.active_player_vat_count(), 0);

    // Step 1: Extract root signing key, build Rooftop Broadcast Spire, transmit open-source patch.
    sim.dispatch_contract_command(&ExtractRootSigningKeyCmd {
        actor_id: actor,
        vat_id: VatId::new(1),
    });
    sim.dispatch_contract_command(&ConstructBroadcastSpireCmd {
        spire_entity_id: spire,
        pos: VoxelPos::new(2, 24, 2),
    });
    sim.dispatch_contract_command(&TransmitRootFirmwarePatchCmd {
        spire_entity_id: spire,
    });
    sim.sim_tick();

    let liberated = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert!(liberated.root_patch_transmitted);
    assert!(liberated.recall.neutralized_by_root_patch);
    assert!(!liberated.recall.armed);

    // Step 2: Disassemble & rebuild Fabrication Vat in player basement with custom blueprint.
    let custom_bp = PawnBlueprintSpec {
        blueprint_id: "enclave_custom".into(),
        label: "Free Enclave Runner".into(),
        bandwidth: 24,
        tempo: 20,
        stability: 22,
        chrome_tags: vec!["nanomesh".into()],
        faceplate_firmware_tag: OPEN_FACEPLATE_TAG.into(),
        open_firmware: true,
    };
    sim.dispatch_contract_command(&CaptureOrRebuildVatCmd {
        vat_id: VatId::new(9),
        player_base_id: player_base,
        player_faction_id: player_fac,
        pos: VoxelPos::new(0, -8, 2),
        disassembled_from: Some(VatId::new(1)),
        blueprint: custom_bp.clone(),
    });
    sim.dispatch_contract_command(&SetVatBlueprintCmd {
        vat_id: VatId::new(9),
        blueprint: custom_bp,
    });

    // Advance enough ticks for player vat to print 3+ compliant pawns and dominate the city.
    for _ in 0..65 {
        sim.sim_tick();
    }

    let resolved = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(resolved.act, StoryAct::Resolved);
    assert_eq!(resolved.resolution, StoryResolution::LiberationUsurpation);
}

#[test]
fn resolution2_scorched_earth_ends_synthetic_printing_forever() {
    let mut sim = make_sim();
    let actor = EntityId::from_u64(10);

    sim.dispatch_contract_command(&RegisterFabricationVatCmd {
        vat_id: VatId::new(1),
        base_id: FactionBaseId::new(50),
        faction_id: FactionId::new(500),
        owner: VatOwnerKind::Megacorp,
        pos: VoxelPos::new(40, -10, 2),
        production_interval_ticks: 10,
        blueprint: PawnBlueprintSpec::default(),
    });
    sim.dispatch_contract_command(&RegisterFabricationVatCmd {
        vat_id: VatId::new(2),
        base_id: FactionBaseId::new(51),
        faction_id: FactionId::new(501),
        owner: VatOwnerKind::Megacorp,
        pos: VoxelPos::new(-40, -10, 2),
        production_interval_ticks: 10,
        blueprint: PawnBlueprintSpec::default(),
    });
    sim.sim_tick();

    sim.dispatch_contract_command(&DestroyFabricationVatCmd {
        vat_id: VatId::new(1),
        actor_id: actor,
    });
    sim.sim_tick();
    assert!(
        !sim.store()
            .get(STORY_SUMMARY_KEY)
            .unwrap()
            .unwrap()
            .synthetic_printing_extinct
    );

    sim.dispatch_contract_command(&DestroyFabricationVatCmd {
        vat_id: VatId::new(2),
        actor_id: actor,
    });
    sim.sim_tick();

    let snap = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap.synthetic_printing_extinct);
    assert_eq!(snap.act, StoryAct::Resolved);
    assert_eq!(snap.resolution, StoryResolution::ScorchedEarth);
}

#[test]
fn resolution3_exodus_preserves_shuttle_manifest_and_save_load_lossless() {
    let mut sim = make_sim();
    let pawn = EntityId::from_u64(10);
    let shuttle = ShuttleId::new(42);

    sim.dispatch_contract_command(&RegisterStarterOriginCmd {
        pawn_id: pawn,
        display_name: "Vex-Prime".into(),
        open_faceplate: true,
    });
    sim.dispatch_contract_command(&RegisterSkyLinerCmd {
        shuttle_id: shuttle,
        base_id: FactionBaseId::new(50),
        rooftop_pos: VoxelPos::new(44, 24, 4),
        max_passengers: 6,
    });
    sim.dispatch_contract_command(&HijackSkyLinerCmd {
        shuttle_id: shuttle,
        actor_id: pawn,
    });
    sim.dispatch_contract_command(&BoardSkyLinerCmd {
        shuttle_id: shuttle,
        pawn_id: pawn,
        anatomy_parts: vec![ShuttleAnatomyPartState {
            part_id: 0,
            hp: 30.0,
            max_hp: 30.0,
            cyber_tag: "holo_faceplate".into(),
        }],
        extra_pocket_cargo: vec![ShuttleCargoEntry {
            item_id: EntityId::from_u64(900),
            label: "Shrunk Living Vending Machine".into(),
            is_shrunk: true,
            shrink_factor: 0.125,
            mass_kg: 1.25,
            tags: vec!["vending_machine".into(), "shrunk".into()],
        }],
        extra_provenance_lines: vec![REDACTED_ORIGIN_BATCH_TAG.into()],
    });
    sim.dispatch_contract_command(&LaunchExodusCmd {
        shuttle_id: shuttle,
        destination: ExodusDestination::DifferentCity { distance_km: 100 },
        next_seed: WorldSeed::new(0xC177_2077),
    });
    sim.sim_tick();

    let snap = sim.store().get(STORY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(snap.resolution, StoryResolution::ExodusDifferentCity);
    assert!(snap.resolution.is_continuation());
    assert_eq!(snap.world_generation_index, 2);

    let manifest = sim.store().get(SHUTTLE_MANIFEST_KEY).unwrap().unwrap();
    assert_eq!(manifest.destination_seed, WorldSeed::new(0xC177_2077));
    assert_eq!(manifest.landing_pos.y, DEFAULT_ROOFTOP_LANDING_Y + 1);
    assert_eq!(manifest.pawns.len(), 1);
    assert_eq!(manifest.total_shrunk_cargo(), 1);
    assert_eq!(manifest.pawns[0].anatomy_parts.len(), 1);
    assert_eq!(
        manifest.pawns[0].origin_batch_tag,
        REDACTED_ORIGIN_BATCH_TAG
    );

    // Lossless binary save/load round-trip on StorySlice.
    let mut slice_a = StorySlice::new();
    let mut slice_b = StorySlice::new();
    slice_a.state.world_generation_index = 2;
    slice_a.state.resolution = StoryResolution::ExodusDifferentCity;
    slice_a.state.last_shuttle_manifest = Some(manifest.clone());
    let saved = slice_a.save().unwrap();
    slice_b.load(saved).unwrap();
    assert_eq!(slice_b.state().world_generation_index, 2);
    assert_eq!(
        slice_b.state().resolution,
        StoryResolution::ExodusDifferentCity
    );
    assert_eq!(slice_b.state().last_shuttle_manifest, Some(manifest));
}

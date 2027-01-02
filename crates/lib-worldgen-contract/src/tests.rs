use chromaturm_slice_sdk::{
    ChunkCoord, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};

use crate::{
    AmbientHazardKind, BiomeSpec, ChunkGeneratedEvent, ChunkWorldgenSnapshot, FogRevealedEvent,
    GenerateRegionCmd, MarkChunkModifiedCmd, PrefabMarker, PrefabMarkerKind, PrefabVoxel,
    PrefabWeight, RegisterBiomeCmd, RegisterPrefabCmd, RevealFogCmd, RoomPrefabDesc,
    SetWorldGenModeCmd, SetWorldSeedCmd, StratumLayer, UnregisterBiomeCmd, UnregisterPrefabCmd,
    WorldGenMode, WorldGenModeChangedEvent, WorldSeed, WorldgenSummarySnapshot,
    chunk_coord_for_voxel, chunk_metadata_key, chunk_origin_voxel, define_biome_tag,
    define_prefab_tag,
};

define_biome_tag!(pub struct TestUndercity = "test:undercity", const TEST_UNDERCITY);
define_prefab_tag!(pub struct TestClinic = "test:clinic", const TEST_CLINIC);

#[test]
fn stratum_layer_maps_all_five_vertical_bands() {
    assert_eq!(StratumLayer::from_world_y(40), StratumLayer::Skyline);
    assert_eq!(StratumLayer::from_world_y(16), StratumLayer::Skyline);
    assert_eq!(StratumLayer::from_world_y(15), StratumLayer::Street);
    assert_eq!(StratumLayer::from_world_y(0), StratumLayer::Street);
    assert_eq!(StratumLayer::from_world_y(-1), StratumLayer::Undercity);
    assert_eq!(StratumLayer::from_world_y(-32), StratumLayer::Undercity);
    assert_eq!(StratumLayer::from_world_y(-33), StratumLayer::SunkenOldCity);
    assert_eq!(StratumLayer::from_world_y(-64), StratumLayer::SunkenOldCity);
    assert_eq!(
        StratumLayer::from_world_y(-65),
        StratumLayer::GeothermalCore
    );
}

#[test]
fn chunk_coord_and_origin_roundtrip_for_negative_coords() {
    let pos = VoxelPos::new(-1, -33, 32);
    let chunk = chunk_coord_for_voxel(pos);
    assert_eq!(chunk, ChunkCoord::new(-1, -2, 1));
    assert_eq!(chunk_origin_voxel(chunk), VoxelPos::new(-32, -64, 32));
    assert_ne!(
        chunk_metadata_key(chunk).id,
        chunk_metadata_key(ChunkCoord::new(0, 0, 0)).id
    );
}

#[test]
fn contract_commands_and_events_roundtrip_wire_encoding() {
    let spec = BiomeSpec::for_key(
        TEST_UNDERCITY,
        "Test Undercity",
        "slice-test",
        StratumLayer::Undercity,
        -32,
        -1,
        0,
        500,
        1,
        2,
        6,
    )
    .with_cavern_density(520)
    .with_hazard(AmbientHazardKind::FloodedCoolant)
    .with_ambient_light([10, 180, 220])
    .with_prefab_weights(vec![PrefabWeight {
        prefab_id: TEST_CLINIC.id(),
        weight: 10,
    }]);

    let reg_biome = RegisterBiomeCmd::new(spec);
    let decoded_biome = RegisterBiomeCmd::decode_contract(&reg_biome.encode_contract()).unwrap();
    assert_eq!(decoded_biome, reg_biome);

    let unreg_biome = UnregisterBiomeCmd::for_key(TEST_UNDERCITY, "slice-test");
    assert_eq!(
        UnregisterBiomeCmd::decode_contract(&unreg_biome.encode_contract()).unwrap(),
        unreg_biome
    );

    let prefab = RoomPrefabDesc::for_key(TEST_CLINIC, "Clinic", "slice-test", 6, 4, 4)
        .with_voxels(vec![
            PrefabVoxel {
                offset: VoxelPos::new(0, 0, 0),
                material: 1,
            },
            PrefabVoxel {
                offset: VoxelPos::new(2, 1, 0),
                material: 0,
            },
        ])
        .with_markers(vec![PrefabMarker {
            offset: VoxelPos::new(2, 1, 0),
            kind: PrefabMarkerKind::BackWindow,
        }]);
    let reg_prefab = RegisterPrefabCmd::new(prefab);
    assert_eq!(
        RegisterPrefabCmd::decode_contract(&reg_prefab.encode_contract()).unwrap(),
        reg_prefab
    );

    let unreg_prefab = UnregisterPrefabCmd::for_key(TEST_CLINIC, "slice-test");
    assert_eq!(
        UnregisterPrefabCmd::decode_contract(&unreg_prefab.encode_contract()).unwrap(),
        unreg_prefab
    );

    let seed_cmd = SetWorldSeedCmd::new(WorldSeed(0xCAFE_BABE));
    assert_eq!(
        SetWorldSeedCmd::decode_contract(&seed_cmd.encode_contract()).unwrap(),
        seed_cmd
    );

    let gen_cmd = GenerateRegionCmd::new(VoxelPos::new(0, -10, 0), VoxelPos::new(15, -1, 5))
        .with_force_regenerate(true);
    assert_eq!(
        GenerateRegionCmd::decode_contract(&gen_cmd.encode_contract()).unwrap(),
        gen_cmd
    );

    let fog_cmd = RevealFogCmd::new(VoxelPos::new(4, -3, 2), 8);
    assert_eq!(
        RevealFogCmd::decode_contract(&fog_cmd.encode_contract()).unwrap(),
        fog_cmd
    );

    let mod_cmd = MarkChunkModifiedCmd::new(ChunkCoord::new(0, -1, 0));
    assert_eq!(
        MarkChunkModifiedCmd::decode_contract(&mod_cmd.encode_contract()).unwrap(),
        mod_cmd
    );

    let chunk_ev = ChunkGeneratedEvent {
        chunk: ChunkCoord::new(0, -1, 0),
        seed: WorldSeed(0x1234),
        primary_biome_id: TEST_UNDERCITY.id(),
        stratum: StratumLayer::Undercity,
        voxels_written: 420,
        prefabs_stamped: 2,
    };
    assert_eq!(
        ChunkGeneratedEvent::decode_contract(&chunk_ev.encode_contract()).unwrap(),
        chunk_ev
    );

    let fog_ev = FogRevealedEvent {
        chunk: ChunkCoord::new(0, -1, 0),
        center: VoxelPos::new(4, -3, 2),
        newly_revealed_cells: 6,
        total_revealed_cells: 12,
        biome_id: TEST_UNDERCITY.id(),
    };
    assert_eq!(
        FogRevealedEvent::decode_contract(&fog_ev.encode_contract()).unwrap(),
        fog_ev
    );

    let summary = WorldgenSummarySnapshot {
        seed: WorldSeed(99),
        mode: WorldGenMode::PlanetarySuperflat,
        registered_biomes: 9,
        registered_prefabs: 5,
        generated_chunks: 4,
        modified_chunks: 1,
        revealed_cells: 12,
    };
    assert_eq!(
        WorldgenSummarySnapshot::decode(&summary.encode()).unwrap(),
        summary
    );

    let mode_cmd = SetWorldGenModeCmd::planetary_superflat(0);
    assert_eq!(
        SetWorldGenModeCmd::decode_contract(&mode_cmd.encode_contract()).unwrap(),
        mode_cmd
    );
    let mode_ev = WorldGenModeChangedEvent {
        mode: WorldGenMode::CityTransferLanding,
        seed: WorldSeed(99),
        surface_y: 20,
        landing_pos: VoxelPos::new(0, 21, 2),
    };
    assert_eq!(
        WorldGenModeChangedEvent::decode_contract(&mode_ev.encode_contract()).unwrap(),
        mode_ev
    );

    let chunk_snap = ChunkWorldgenSnapshot {
        chunk: ChunkCoord::new(0, -1, 0),
        primary_biome_id: TEST_UNDERCITY.id(),
        stratum: StratumLayer::Undercity,
        modified: true,
        revealed_cells: 6,
        prefabs_stamped: 2,
    };
    assert_eq!(
        ChunkWorldgenSnapshot::decode(&chunk_snap.encode()).unwrap(),
        chunk_snap
    );
}

//! Headless integration tests for `slice-worldgen` against `chromaturm-core`.

use chromaturm_core::{
    ChunkCoord, CoreCommand, SetVoxelCmd, Simulation, SimulationConfig, Slice, TypedStore, VoxelPos,
};
use lib_worldgen_contract::{
    AmbientHazardKind, BiomeSpec, GenerateRegionCmd, MarkChunkModifiedCmd, PrefabVoxel,
    PrefabWeight, RegisterBiomeCmd, RegisterPrefabCmd, RevealFogCmd, RoomPrefabDesc,
    SetWorldSeedCmd, StratumLayer, UnregisterBiomeCmd, WORLDGEN_STATUS_KEY, WorldSeed,
    chunk_metadata_key, define_biome_tag, define_prefab_tag,
};
use slice_worldgen::{WorldgenSlice, select_biome};

define_biome_tag!(pub struct TestUndercityWest = "test:undercity_west", const TEST_UNDERCITY_WEST);
define_biome_tag!(pub struct TestUndercityEast = "test:undercity_east", const TEST_UNDERCITY_EAST);
define_biome_tag!(pub struct TestCore = "test:geothermal_core", const TEST_CORE);
define_prefab_tag!(pub struct TestRoom = "test:modular_room", const TEST_ROOM);

fn sample_prefab() -> RoomPrefabDesc {
    let mut voxels = Vec::new();
    for y in 0..5 {
        for x in 0..8 {
            for z in 0..5 {
                let mat = if y == 0 {
                    2
                } else if y == 4 || z == 0 || x == 0 || x == 7 {
                    // Leave back window & side doorways open
                    let is_window = z == 0 && y == 2 && (2..=5).contains(&x);
                    let is_door = (x == 0 || x == 7) && (y == 1 || y == 2) && (z == 2 || z == 3);
                    if is_window || is_door { 0 } else { 1 }
                } else {
                    0
                };
                voxels.push(PrefabVoxel {
                    offset: VoxelPos::new(x, y, z),
                    material: mat,
                });
            }
        }
    }
    RoomPrefabDesc::for_key(TEST_ROOM, "Test Modular Room", "slice-test", 8, 5, 5)
        .with_voxels(voxels)
}

fn register_test_biomes(sim: &mut Simulation) {
    sim.dispatch_contract_command(&RegisterPrefabCmd::new(sample_prefab()));
    sim.dispatch_contract_command(&RegisterBiomeCmd::new(
        BiomeSpec::for_key(
            TEST_UNDERCITY_WEST,
            "Undercity West",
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
        .with_prefab_weights(vec![PrefabWeight {
            prefab_id: TEST_ROOM.id(),
            weight: 10,
        }]),
    ));
    sim.dispatch_contract_command(&RegisterBiomeCmd::new(
        BiomeSpec::for_key(
            TEST_UNDERCITY_EAST,
            "Undercity East",
            "slice-test",
            StratumLayer::Undercity,
            -32,
            -1,
            501,
            1000,
            5,
            2,
            3,
        )
        .with_prefab_weights(vec![PrefabWeight {
            prefab_id: TEST_ROOM.id(),
            weight: 10,
        }]),
    ));
    sim.dispatch_contract_command(&RegisterBiomeCmd::new(
        BiomeSpec::for_key(
            TEST_CORE,
            "Geothermal Core",
            "slice-test",
            StratumLayer::GeothermalCore,
            -256,
            -65,
            0,
            1000,
            1,
            5,
            4,
        )
        .with_hazard(AmbientHazardKind::ThermalVent),
    ));
}

#[test]
fn deterministic_same_seed_produces_bit_identical_voxels_and_prefabs() {
    let seed = WorldSeed(0xABCD_1234_5678_0027);
    let region = GenerateRegionCmd::new(VoxelPos::new(0, -10, 0), VoxelPos::new(21, -1, 4));

    let run = |s: WorldSeed| {
        let mut sim = Simulation::new(SimulationConfig::default());
        sim.mount_slice(Box::new(WorldgenSlice::new(s))).unwrap();
        register_test_biomes(&mut sim);
        sim.dispatch_contract_command(&region);
        sim.sim_tick();
        sim.sim_tick();

        let mut voxels = Vec::new();
        for y in -10..=-1 {
            for x in 0..=21 {
                for z in 0..=4 {
                    voxels.push(sim.voxels().get(VoxelPos::new(x, y, z)));
                }
            }
        }
        let summary = sim.store().get(WORLDGEN_STATUS_KEY).unwrap().unwrap();
        let chunk_meta = sim
            .store()
            .get(chunk_metadata_key(ChunkCoord::new(0, -1, 0)))
            .unwrap()
            .unwrap();
        (voxels, summary, chunk_meta)
    };

    let (voxels_a, summary_a, meta_a) = run(seed);
    let (voxels_b, summary_b, meta_b) = run(seed);
    assert_eq!(
        voxels_a, voxels_b,
        "same seed must generate identical voxels"
    );
    assert_eq!(summary_a, summary_b);
    assert_eq!(meta_a, meta_b);
    assert!(
        voxels_a.iter().any(|&m| m != 0),
        "region must contain solid voxels"
    );
    assert!(
        meta_a.prefabs_stamped >= 1,
        "modular room prefabs must be stamped"
    );
    assert!(
        !meta_a.modified,
        "freshly generated chunk must not be marked modified"
    );
}

#[test]
fn fog_of_war_reveal_modified_chunk_tracking_and_save_load_roundtrip() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(WorldgenSlice::new(WorldSeed(42))))
        .unwrap();
    register_test_biomes(&mut sim);

    // Generate undercity chunk (0, -1, 0)
    sim.dispatch_contract_command(&GenerateRegionCmd::new(
        VoxelPos::new(0, -10, 0),
        VoxelPos::new(19, -1, 4),
    ));
    sim.sim_tick();
    sim.sim_tick();

    let chunk = ChunkCoord::new(0, -1, 0);
    let meta_before = sim
        .store()
        .get(chunk_metadata_key(chunk))
        .unwrap()
        .expect("chunk metadata published");
    assert!(!meta_before.modified);
    assert_eq!(meta_before.revealed_cells, 0);

    // Reveal 2.5D fog-of-war pocket
    sim.dispatch_contract_command(&RevealFogCmd::new(VoxelPos::new(6, -5, 2), 8));
    sim.sim_tick();
    let meta_fog = sim.store().get(chunk_metadata_key(chunk)).unwrap().unwrap();
    assert!(
        meta_fog.revealed_cells > 0,
        "RevealFogCmd must reveal fog cells in chunk"
    );

    // External player voxel modification marks chunk dirty
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(5, -3, 2),
        material: 6,
    }));
    sim.sim_tick();
    sim.sim_tick();
    let meta_mod = sim.store().get(chunk_metadata_key(chunk)).unwrap().unwrap();
    assert!(
        meta_mod.modified,
        "external VoxelChanged in generated chunk must mark chunk modified"
    );

    // Explicit MarkChunkModifiedCmd + SetWorldSeedCmd
    let other_chunk = ChunkCoord::new(1, -1, 0);
    sim.dispatch_contract_command(&MarkChunkModifiedCmd::new(other_chunk));
    sim.dispatch_contract_command(&SetWorldSeedCmd::new(WorldSeed(999)));
    sim.sim_tick();

    let summary_before = sim.store().get(WORLDGEN_STATUS_KEY).unwrap().unwrap();
    assert_eq!(summary_before.seed, WorldSeed(999));
    assert_eq!(summary_before.modified_chunks, 2);

    // Save/load round-trip via Simulation capture/restore
    let save = sim.capture_save_snapshot();
    let bytes = save.encode();
    let decoded = chromaturm_core::SaveGameSnapshot::decode(&bytes).unwrap();

    let mut restored_sim = Simulation::new(SimulationConfig::default());
    restored_sim
        .mount_slice(Box::new(WorldgenSlice::default()))
        .unwrap();
    restored_sim.restore_save_snapshot(&decoded).unwrap();
    restored_sim.sim_tick();

    let summary_after = restored_sim
        .store()
        .get(WORLDGEN_STATUS_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(summary_after, summary_before);
}

#[test]
fn empty_biomes_and_unregister_never_panic() {
    let mut slice = WorldgenSlice::new(WorldSeed(7));
    assert!(select_biome(slice.state(), 0, -5).is_none());

    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(WorldgenSlice::new(WorldSeed(7))))
        .unwrap();
    // Generate with zero biomes registered -> must not panic!
    sim.dispatch_contract_command(&GenerateRegionCmd::new(
        VoxelPos::new(0, -10, 0),
        VoxelPos::new(10, -1, 4),
    ));
    sim.sim_tick();
    assert_eq!(sim.voxels().solid_voxel_count(), 0);

    // Register and then unregister biome
    register_test_biomes(&mut sim);
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(WORLDGEN_STATUS_KEY)
            .unwrap()
            .unwrap()
            .registered_biomes,
        3
    );

    sim.dispatch_contract_command(&UnregisterBiomeCmd::for_key(
        TEST_UNDERCITY_WEST,
        "slice-test",
    ));
    sim.sim_tick();
    assert_eq!(
        sim.store()
            .get(WORLDGEN_STATUS_KEY)
            .unwrap()
            .unwrap()
            .registered_biomes,
        2
    );

    // Direct slice snapshot round-trip
    let snap = slice.save().unwrap();
    slice.load(snap).unwrap();
}

#[test]
fn skyline_region_in_chunk_y0_reports_skyline_stratum() {
    define_biome_tag!(pub struct TestSkyline = "test:skyline_spire", const TEST_SKYLINE);
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(WorldgenSlice::new(WorldSeed(123))))
        .unwrap();
    sim.dispatch_contract_command(&RegisterBiomeCmd::new(BiomeSpec::for_key(
        TEST_SKYLINE,
        "Test Skyline",
        "slice-test",
        StratumLayer::Skyline,
        16,
        128,
        0,
        1000,
        5,
        2,
        3,
    )));
    sim.dispatch_contract_command(&GenerateRegionCmd::new(
        VoxelPos::new(0, 16, 0),
        VoxelPos::new(15, 21, 4),
    ));
    sim.sim_tick();
    let meta = sim
        .store()
        .get(chunk_metadata_key(ChunkCoord::new(0, 0, 0)))
        .unwrap()
        .expect("chunk (0, 0, 0) metadata");
    assert_eq!(meta.primary_biome_id, TEST_SKYLINE.id());
    assert_eq!(meta.stratum, StratumLayer::Skyline);
}

#[test]
fn exodus_superflat_and_city_transfer_landing_modes() {
    use lib_worldgen_contract::{
        DEFAULT_ROOFTOP_LANDING_Y, DEFAULT_ROOFTOP_PAD_MATERIAL, DEFAULT_SUPERFLAT_STONE_MATERIAL,
        DEFAULT_SUPERFLAT_SURFACE_MATERIAL, SetWorldGenModeCmd, WorldGenMode,
    };

    // 1. Different Planet: Minecraft Superflat-style flat plains with infinite stone downwards.
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(WorldgenSlice::new(WorldSeed(9001))))
        .unwrap();
    sim.dispatch_contract_command(&SetWorldGenModeCmd::planetary_superflat(0));
    sim.dispatch_contract_command(&GenerateRegionCmd::new(
        VoxelPos::new(-4, -8, 0),
        VoxelPos::new(4, 4, 2),
    ));
    sim.sim_tick();

    let summary = sim.store().get(WORLDGEN_STATUS_KEY).unwrap().unwrap();
    assert_eq!(summary.mode, WorldGenMode::PlanetarySuperflat);
    assert_eq!(
        sim.voxels().get(VoxelPos::new(0, 0, 1)),
        DEFAULT_SUPERFLAT_SURFACE_MATERIAL
    );
    assert_eq!(
        sim.voxels().get(VoxelPos::new(0, -7, 1)),
        DEFAULT_SUPERFLAT_STONE_MATERIAL
    );
    assert_eq!(sim.voxels().get(VoxelPos::new(0, 3, 1)), 0);

    // 2. Different City (100 km away): fresh city seed + neutral Megacorp rooftop landing pad.
    register_test_biomes(&mut sim);
    sim.dispatch_contract_command(&SetWorldGenModeCmd::city_transfer_landing(
        DEFAULT_ROOFTOP_LANDING_Y,
    ));
    sim.dispatch_contract_command(&GenerateRegionCmd::new(
        VoxelPos::new(-6, DEFAULT_ROOFTOP_LANDING_Y - 2, 0),
        VoxelPos::new(6, DEFAULT_ROOFTOP_LANDING_Y + 4, 2),
    ));
    sim.sim_tick();

    let city_summary = sim.store().get(WORLDGEN_STATUS_KEY).unwrap().unwrap();
    assert_eq!(city_summary.mode, WorldGenMode::CityTransferLanding);
    assert_eq!(
        sim.voxels()
            .get(VoxelPos::new(0, DEFAULT_ROOFTOP_LANDING_Y, 1)),
        DEFAULT_ROOFTOP_PAD_MATERIAL
    );
    assert_eq!(
        sim.voxels()
            .get(VoxelPos::new(0, DEFAULT_ROOFTOP_LANDING_Y + 1, 1)),
        0
    );

    // Save/load preserves WorldGenMode cleanly.
    let saved = sim.capture_save_snapshot();
    let blob = saved.slice_snapshots.get("slice-worldgen").unwrap().clone();
    let mut restored = WorldgenSlice::new(WorldSeed(1));
    restored.load(blob).unwrap();
    assert_eq!(restored.mode(), WorldGenMode::CityTransferLanding);
}

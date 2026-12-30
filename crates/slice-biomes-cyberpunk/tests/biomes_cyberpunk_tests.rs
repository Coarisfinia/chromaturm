//! Headless integration tests for `slice-biomes-cyberpunk`.

use std::collections::BTreeSet;

use chromaturm_core::{Simulation, SimulationConfig, Slice, TypedStore, VoxelPos};
use lib_worldgen_contract::{GenerateRegionCmd, StratumLayer, WORLDGEN_STATUS_KEY, WorldSeed};
use slice_biomes_cyberpunk::{
    SLICE_ID, build_cyberpunk_biomes_slice, cyberpunk_biomes, cyberpunk_prefabs,
};

#[test]
fn cyberpunk_biomes_cover_all_five_strata_and_horizontal_districts() {
    let biomes = cyberpunk_biomes();
    assert_eq!(biomes.len(), 9);
    for b in &biomes {
        b.validate()
            .expect("every cyberpunk BiomeSpec must validate");
    }

    let strata: BTreeSet<StratumLayer> = biomes.iter().map(|b| b.stratum).collect();
    for s in StratumLayer::ALL {
        assert!(strata.contains(&s), "missing stratum {s:?}");
    }

    // Verify horizontal district diversity on Skyline, Street, Undercity, and SunkenOldCity
    for s in [
        StratumLayer::Skyline,
        StratumLayer::Street,
        StratumLayer::Undercity,
        StratumLayer::SunkenOldCity,
    ] {
        let count = biomes.iter().filter(|b| b.stratum == s).count();
        assert!(
            count >= 2,
            "stratum {s:?} must have >= 2 horizontal district biomes, got {count}"
        );
    }

    let prefabs = cyberpunk_prefabs();
    assert_eq!(prefabs.len(), 5);
    for p in &prefabs {
        p.validate()
            .expect("every cyberpunk RoomPrefabDesc must validate");
    }
}

#[test]
fn cyberpunk_biomes_slice_save_load_and_clean_unmount() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(build_cyberpunk_biomes_slice()))
        .unwrap();

    // Tick 0: slice emits RegisterBiomeCmd & RegisterPrefabCmd even if slice-worldgen is absent -> no panic!
    sim.sim_tick();
    assert_eq!(sim.active_slice_ids(), vec![SLICE_ID]);

    // Unmount cleanly
    sim.queue_unmount_slice(SLICE_ID);
    sim.sim_tick();
    assert!(sim.active_slice_ids().is_empty());

    // Verify standalone snapshot round-trip
    let mut slice = build_cyberpunk_biomes_slice();
    let snap = slice.save().unwrap();
    slice.load(snap).unwrap();

    // Verify unused contract types compile cleanly with zero slice-worldgen dependency
    let _ = (
        WorldSeed(1),
        GenerateRegionCmd::new(VoxelPos::new(0, 0, 0), VoxelPos::new(1, 1, 1)),
        WORLDGEN_STATUS_KEY,
    );
    assert!(sim.store().get(WORLDGEN_STATUS_KEY).unwrap().is_none());
}

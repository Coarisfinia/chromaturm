//! Golden `CHROMATURM_SAVE_V1` save-migration fixture test (GitHub Issue #43).
//!
//! Ensures the committed binary fixture `tests/fixtures/golden_save_v1.bin` always
//! decodes, passes SHA-256 integrity validation, preserves exact simulation invariants,
//! and restores cleanly into a live [`Simulation`] across future schema changes.

use chromaturm_core::{
    ChunkCoord, CoreCommand, EntityId, SAVE_FORMAT_VERSION, SAVE_MAGIC, SaveGameSnapshot,
    SetVoxelCmd, Simulation, SimulationConfig, SpawnEntityCmd, Transform, TypedKey, TypedStore,
    Vec3, VoxelPos, save_sha256_hex,
};

const GOLDEN_SAVE_V1_BYTES: &[u8] = include_bytes!("fixtures/golden_save_v1.bin");
const EXPECTED_GOLDEN_SHA256: &str =
    "68b1df384fc29e2d4201d268c63be28e78fc8b55044c64f5a444b09e2790dabd";

/// Deterministic canonical v1 save snapshot generator used to produce `golden_save_v1.bin`.
fn build_canonical_v1_snapshot() -> SaveGameSnapshot {
    let mut sim = Simulation::new(SimulationConfig {
        tick_hz: 20,
        ..SimulationConfig::default()
    });

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".to_string(),
        transform: Transform::from_xyz(2.5, 1.0, 3.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:prop_static".to_string(),
        transform: Transform::from_xyz(6.0, 1.0, 4.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(2, 0, 3),
        material: 1,
    }));
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(3, 0, 3),
        material: 2,
    }));
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(4, 0, 3),
        material: 3,
    }));

    let marker_key = TypedKey::<u64>::new("golden_v1", 7);
    sim.store_mut()
        .set(marker_key, &0xC0FF_EE43_u64)
        .expect("set typed store marker");

    for _ in 0..5 {
        sim.sim_tick();
    }

    sim.capture_save_snapshot()
}

#[test]
fn golden_save_v1_fixture_decodes_and_restores_exact_invariants() {
    assert!(
        GOLDEN_SAVE_V1_BYTES.starts_with(SAVE_MAGIC),
        "golden fixture must begin with CHROMATURM_SAVE_V1 magic"
    );

    let decoded =
        SaveGameSnapshot::decode(GOLDEN_SAVE_V1_BYTES).expect("golden v1 fixture must decode");
    assert_eq!(decoded.format_version, SAVE_FORMAT_VERSION);
    assert_eq!(decoded.tick, 5);
    assert_eq!(decoded.config_tick_hz, 20);
    assert_eq!(decoded.entities.records.len(), 2);
    assert_eq!(decoded.voxel_chunks.len(), 1);
    assert!(decoded.voxel_chunks.contains_key(&ChunkCoord::new(0, 0, 0)));
    assert_eq!(decoded.typed_store.len(), 1);

    // Byte-for-byte determinism: canonical generator and pinned SHA-256 match the committed fixture.
    let regenerated = build_canonical_v1_snapshot();
    assert_eq!(save_sha256_hex(&decoded), EXPECTED_GOLDEN_SHA256);
    assert_eq!(
        save_sha256_hex(&decoded),
        save_sha256_hex(&regenerated),
        "golden fixture SHA-256 must match canonical v1 snapshot"
    );
    assert_eq!(decoded.encode(), GOLDEN_SAVE_V1_BYTES);

    // Restore into a fresh Simulation and verify live world state.
    let mut restored = Simulation::new(SimulationConfig::default());
    restored
        .restore_save_snapshot(&decoded)
        .expect("restore golden v1 snapshot");
    assert_eq!(restored.tick(), 5);
    assert_eq!(restored.entities().len(), 2);

    let pawn = restored
        .entities()
        .get(EntityId::new(0, 1))
        .expect("pawn entity 0:1 restored");
    assert_eq!(pawn.element_id, "core:actor_pawn");
    assert_eq!(pawn.transform.position, Vec3::new(2.5, 1.0, 3.0));

    let marker_key = TypedKey::<u64>::new("golden_v1", 7);
    assert_eq!(
        restored.store().get(marker_key).unwrap(),
        Some(0xC0FF_EE43_u64)
    );
}

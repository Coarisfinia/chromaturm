use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EntityId, EventTopic, ExpressionId,
    FallbackChain, MoveEntityCmd, RawTypedStore, RenderMeshId, SetExpressionCmd, SetVoxelCmd,
    Slice, SliceError, Snapshot, SpawnEntityCmd, TickOutput, Transform, TryReserveCmd, TypedKey,
    TypedStore, VoxelPos, WorldQuery,
};

use crate::{
    AsyncAutosaveWorker, SAVE_HEADER_BYTES, SAVE_MAGIC, SaveError, SaveGameSnapshot, Simulation,
    SimulationConfig,
};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_temp_path(label: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "chromaturm_save_test_{}_{}_{}.save",
        std::process::id(),
        label,
        n
    ))
}

#[derive(Debug)]
struct CounterSlice {
    id: &'static str,
    element_id: &'static str,
    ticks_seen: u64,
    counter: u32,
}

impl CounterSlice {
    fn new(id: &'static str, element_id: &'static str) -> Self {
        Self {
            id,
            element_id,
            ticks_seen: 0,
            counter: 0,
        }
    }
}

impl Slice for CounterSlice {
    fn id(&self) -> &'static str {
        self.id
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::EntityLifecycle]
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                self.element_id,
                FallbackChain::builder().floor(CorePrimitive::ActorPawn),
            )
            .with_tag("actor_pawn"),
        ]
    }

    fn on_tick(
        &mut self,
        tick: u64,
        _events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        self.ticks_seen += 1;
        self.counter = self.counter.wrapping_add(3);

        let kv_key = TypedKey::<u32>::new(self.id, 1);
        let _ = store.set(kv_key, &self.counter);

        let mut out = TickOutput::new();
        let entities = query.entities_with_tag("actor_pawn");
        if let Some(&first) = entities.first() {
            if let Some(mut tr) = query.entity_transform(first) {
                tr.position.x += 0.25;
                out.push_command(CoreCommand::MoveEntity(MoveEntityCmd {
                    entity: first,
                    transform: tr,
                }));
            }
            if tick.is_multiple_of(2) {
                out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                    first,
                    ExpressionId::Happy,
                    20,
                    3,
                    self.id,
                )));
            }
        }
        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let mut payload = Vec::with_capacity(12);
        payload.extend_from_slice(&self.ticks_seen.to_le_bytes());
        payload.extend_from_slice(&self.counter.to_le_bytes());
        Ok(Snapshot::new(1, payload))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != 1 || snapshot.payload.len() != 12 {
            return Err(SliceError::new("invalid CounterSlice snapshot"));
        }
        self.ticks_seen = u64::from_le_bytes(snapshot.payload[0..8].try_into().unwrap());
        self.counter = u32::from_le_bytes(snapshot.payload[8..12].try_into().unwrap());
        Ok(())
    }
}

fn build_populated_sim() -> Simulation {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(CounterSlice::new(
        "slice-alpha",
        "slice_alpha:runner",
    )))
    .unwrap();

    // Populate voxels across negative and positive chunks.
    for x in -2..=3 {
        sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
            pos: VoxelPos::new(x, 0, -1),
            material: 1,
        }));
    }
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: VoxelPos::new(33, 5, 34),
        material: 7,
    }));

    // Spawn 3 entities, then despawn middle one to exercise generational slot reuse.
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_alpha:runner".to_string(),
        transform: Transform::from_xyz(1.0, 2.0, 3.0),
        mesh: Some(RenderMeshId(10)),
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_alpha:runner".to_string(),
        transform: Transform::from_xyz(4.0, 2.0, 3.0),
        mesh: Some(RenderMeshId(11)),
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_alpha:runner".to_string(),
        transform: Transform::from_xyz(7.0, 2.0, 3.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    assert_eq!(ids.len(), 3);
    sim.enqueue_command(CoreCommand::DespawnEntity(ids[1]));
    sim.enqueue_command(CoreCommand::TryReserve(TryReserveCmd {
        target: ids[2],
        claimant: ids[0],
        ttl_ticks: 10,
    }));
    sim.sim_tick();
    sim.sim_tick();
    sim
}

#[test]
fn deterministic_byte_for_byte_save_and_continuation_matches_uninterrupted_run() {
    let mut sim_continuous = build_populated_sim();

    // Saving identical state twice produces byte-for-byte identical output + SHA-256.
    let snap1 = sim_continuous.capture_save_snapshot();
    let snap2 = sim_continuous.capture_save_snapshot();
    let bytes1 = snap1.encode();
    let bytes2 = snap2.encode();
    assert_eq!(bytes1, bytes2, "identical state must encode identically");
    assert_eq!(snap1.sha256_bytes(), snap2.sha256_bytes());
    assert_eq!(snap1.sha256_hex(), snap2.sha256_hex());
    assert_eq!(&bytes1[..SAVE_MAGIC.len()], SAVE_MAGIC);

    // Restore into a fresh simulation with the same slice mounted.
    let mut sim_restored = Simulation::new(SimulationConfig::default());
    sim_restored
        .mount_slice(Box::new(CounterSlice::new(
            "slice-alpha",
            "slice_alpha:runner",
        )))
        .unwrap();
    sim_restored.restore_save_bytes(&bytes1).unwrap();

    // Spawn a new entity on both sims to verify generational slot reuse matches identically!
    let spawn_cmd = CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_alpha:runner".to_string(),
        transform: Transform::from_xyz(-3.0, 1.0, 2.0),
        mesh: Some(RenderMeshId(99)),
    });
    sim_continuous.enqueue_command(spawn_cmd.clone());
    sim_restored.enqueue_command(spawn_cmd);

    // Run both for 15 ticks and assert bit-for-bit identical final state!
    for _ in 0..15 {
        let d1 = sim_continuous.sim_tick();
        let d2 = sim_restored.sim_tick();
        assert_eq!(d1.tick, d2.tick);
        assert_eq!(d1.transform_updates, d2.transform_updates);
        assert_eq!(d1.expression_updates, d2.expression_updates);
    }

    let final_cont = sim_continuous.capture_save_snapshot();
    let final_rest = sim_restored.capture_save_snapshot();
    assert_eq!(final_cont.encode(), final_rest.encode());
    assert_eq!(final_cont.sha256_hex(), final_rest.sha256_hex());
    assert_eq!(sim_continuous.voxels().column_top_y(33, 34), Some(5));
    assert_eq!(sim_restored.voxels().column_top_y(33, 34), Some(5));
}

#[test]
fn rejects_corrupted_checksum_truncation_trailing_bytes_bad_magic_and_unknown_version() {
    let sim = build_populated_sim();
    let valid = sim.capture_save_snapshot().encode();
    assert!(valid.len() > SAVE_HEADER_BYTES);

    // 1. Corrupted payload bit -> ChecksumMismatch
    let mut bad_payload = valid.clone();
    let last = bad_payload.len() - 1;
    bad_payload[last] ^= 0x01;
    assert!(matches!(
        SaveGameSnapshot::decode(&bad_payload),
        Err(SaveError::ChecksumMismatch { .. })
    ));

    // 2. Corrupted SHA-256 header bit -> ChecksumMismatch
    let mut bad_hash = valid.clone();
    bad_hash[30] ^= 0x80;
    assert!(matches!(
        SaveGameSnapshot::decode(&bad_hash),
        Err(SaveError::ChecksumMismatch { .. })
    ));

    // 3. Truncated header and truncated payload -> Truncated
    assert_eq!(
        SaveGameSnapshot::decode(&valid[..10]),
        Err(SaveError::Truncated)
    );
    assert_eq!(
        SaveGameSnapshot::decode(&valid[..SAVE_HEADER_BYTES - 1]),
        Err(SaveError::Truncated)
    );
    assert_eq!(
        SaveGameSnapshot::decode(&valid[..valid.len() - 3]),
        Err(SaveError::Truncated)
    );

    // 4. Trailing byte -> TrailingBytes
    let mut with_trailing = valid.clone();
    with_trailing.push(0xAA);
    assert_eq!(
        SaveGameSnapshot::decode(&with_trailing),
        Err(SaveError::TrailingBytes)
    );

    // 5. Invalid magic -> InvalidMagic
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        SaveGameSnapshot::decode(&bad_magic),
        Err(SaveError::InvalidMagic)
    );

    // 6. Unknown version -> UnsupportedVersion
    let mut bad_ver = valid.clone();
    bad_ver[18..22].copy_from_slice(&99_u32.to_le_bytes());
    assert_eq!(
        SaveGameSnapshot::decode(&bad_ver),
        Err(SaveError::UnsupportedVersion {
            found: 99,
            expected: 1,
        })
    );
}

#[test]
fn dormant_tombstone_roundtrips_across_save_load_remount_and_explicit_purge() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(CounterSlice::new(
        "slice-barista",
        "slice_barista:bot",
    )))
    .unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "slice_barista:bot".to_string(),
        transform: Transform::from_xyz(2.0, 1.0, 2.0),
        mesh: Some(RenderMeshId(42)),
    }));
    // Tick 4 times so CounterSlice accumulates state (15 after initial spawn subpass + 4 ticks).
    for _ in 0..4 {
        sim.sim_tick();
    }
    let counter_before_unmount: u32 = sim
        .store()
        .get(TypedKey::new("slice-barista", 1))
        .unwrap()
        .expect("counter persisted in TypedStore");
    assert_eq!(counter_before_unmount, 15);
    let bot_id: EntityId = sim.entity_ids()[0];
    assert_eq!(
        sim.entities().get(bot_id).unwrap().active_element_id,
        "slice_barista:bot"
    );

    // Unmount slice-barista at tick barrier -> entity falls back to core:actor_pawn with tombstone.
    sim.queue_unmount_slice("slice-barista");
    sim.sim_tick();
    {
        let rec = sim.entities().get(bot_id).unwrap();
        assert_eq!(rec.active_element_id, "core:actor_pawn");
        let tomb = rec.tombstone.as_ref().expect("tombstone must be preserved");
        assert_eq!(tomb.original_element_id, "slice_barista:bot");
        assert_eq!(tomb.owner_slice_id, "slice-barista");
        assert!(!tomb.serialized_blob.is_empty());
    }
    assert!(sim.dormant_slice_snapshots().contains_key("slice-barista"));

    // Save to bytes and restore into a brand-new Simulation without slice-barista mounted.
    let saved_bytes = sim.capture_save_snapshot().encode();
    let mut restored = Simulation::new(SimulationConfig::default());
    restored.restore_save_bytes(&saved_bytes).unwrap();
    {
        let rec = restored.entities().get(bot_id).unwrap();
        assert_eq!(rec.active_element_id, "core:actor_pawn");
        assert!(rec.tombstone.is_some());
        assert!(
            restored
                .dormant_slice_snapshots()
                .contains_key("slice-barista")
        );
    }

    // Re-mount slice-barista -> entity and slice state restore losslessly!
    restored.queue_mount_slice(Box::new(CounterSlice::new(
        "slice-barista",
        "slice_barista:bot",
    )));
    restored.sim_tick();
    {
        let rec = restored.entities().get(bot_id).unwrap();
        assert_eq!(rec.element_id, "slice_barista:bot");
        assert_eq!(rec.active_element_id, "slice_barista:bot");
        assert!(rec.tombstone.is_none());
    }
    // Counter was 15 before unmount; 1 tick after remount -> 15 + 3 = 18!
    let kv_val: Option<u32> = restored
        .store()
        .get(TypedKey::new("slice-barista", 1))
        .unwrap();
    assert_eq!(kv_val, Some(counter_before_unmount + 3));

    // Unmount again and verify selective PurgeDormantTombstones command.
    restored.queue_unmount_slice("slice-barista");
    restored.sim_tick();
    assert!(restored.entities().get(bot_id).unwrap().tombstone.is_some());

    // Purging an unrelated slice must NOT touch slice-barista's tombstone.
    restored.enqueue_command(CoreCommand::PurgeDormantTombstones {
        slice_id: Some("slice-other".to_string()),
    });
    restored.sim_tick();
    assert!(restored.entities().get(bot_id).unwrap().tombstone.is_some());
    assert!(
        restored
            .dormant_slice_snapshots()
            .contains_key("slice-barista")
    );

    // Purging slice-barista strips both the entity tombstone and dormant slice snapshot.
    restored.enqueue_command(CoreCommand::PurgeDormantTombstones {
        slice_id: Some("slice-barista".to_string()),
    });
    restored.sim_tick();
    let rec = restored.entities().get(bot_id).unwrap();
    assert!(rec.tombstone.is_none());
    assert_eq!(rec.element_id, "core:actor_pawn");
    assert_eq!(rec.active_element_id, "core:actor_pawn");
    assert!(
        !restored
            .dormant_slice_snapshots()
            .contains_key("slice-barista")
    );
}

#[test]
fn cow_snapshot_shares_voxel_chunks_and_async_autosave_writes_atomically() {
    let mut sim = build_populated_sim();
    let snapshot = sim.capture_save_snapshot();

    // Verify COW sharing: captured Arc<VoxelChunk> shares ownership with live VoxelGrid!
    assert!(!snapshot.voxel_chunks.is_empty());
    for (&coord, snap_chunk) in &snapshot.voxel_chunks {
        let live_chunk = sim.voxels().chunk_arc(coord).expect("chunk must exist");
        assert!(Arc::ptr_eq(snap_chunk, &live_chunk));
        assert!(Arc::strong_count(snap_chunk) >= 2);
    }

    // Mutate a voxel in the live sim -> COW must isolate the captured snapshot!
    let mutated_pos = VoxelPos::new(33, 5, 34);
    assert_eq!(sim.voxels().get(mutated_pos), 7);
    sim.enqueue_command(CoreCommand::SetVoxel(SetVoxelCmd {
        pos: mutated_pos,
        material: 99,
    }));
    sim.sim_tick();
    assert_eq!(sim.voxels().get(mutated_pos), 99);
    let expected_sha = snapshot.sha256_bytes();

    // Hand off snapshot to AsyncAutosaveWorker while continuing to tick sim.
    let save_path = unique_temp_path("async_cow");
    let tmp_path = super::snapshot::temp_path_for(&save_path);
    let _ = fs::remove_file(&save_path);
    let _ = fs::remove_file(&tmp_path);

    {
        let worker = AsyncAutosaveWorker::new();
        worker.request_autosave(snapshot.clone(), save_path.clone());

        // Sim keeps ticking concurrently with zero blocking!
        for _ in 0..5 {
            sim.sim_tick();
        }

        let outcomes = worker.flush();
        assert_eq!(outcomes.len(), 1);
        let receipt = outcomes[0].as_ref().expect("autosave should succeed");
        assert_eq!(receipt.path, save_path);
        assert_eq!(receipt.tick, snapshot.tick);
        assert_eq!(receipt.sha256, expected_sha);
        assert!(receipt.bytes_written > SAVE_HEADER_BYTES);
    } // Drop joins worker thread cleanly.

    // Zero leftover `.tmp` file, and disk file reloads identically (still material 7, not 99!).
    assert!(save_path.is_file());
    assert!(
        !tmp_path.exists(),
        "atomic rename must leave zero .tmp file"
    );

    let reloaded = SaveGameSnapshot::load_from_file(&save_path).unwrap();
    assert_eq!(reloaded.sha256_bytes(), expected_sha);
    assert_eq!(reloaded.tick, snapshot.tick);

    let mut check_sim = Simulation::new(SimulationConfig::default());
    check_sim
        .mount_slice(Box::new(CounterSlice::new(
            "slice-alpha",
            "slice_alpha:runner",
        )))
        .unwrap();
    check_sim.restore_save_snapshot(&reloaded).unwrap();
    assert_eq!(
        check_sim.voxels().get(mutated_pos),
        7,
        "COW snapshot must preserve pre-mutation voxel material"
    );

    let _ = fs::remove_file(&save_path);
}

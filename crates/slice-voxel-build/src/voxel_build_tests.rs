use super::*;
use chromaturm_slice_sdk::{EmptyWorldQuery, StoreError, TypedKeyHeader};

struct NoopStore;
impl RawTypedStore for NoopStore {
    fn get_raw(&self, _key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(None)
    }
    fn set_raw(&mut self, _key: &TypedKeyHeader, _value: Vec<u8>) -> Result<(), StoreError> {
        Ok(())
    }
    fn remove_raw(&mut self, _key: &TypedKeyHeader) -> Result<bool, StoreError> {
        Ok(false)
    }
    fn get_raw_any_schema(
        &self,
        _namespace: &str,
        _id: u64,
    ) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
        Ok(None)
    }
    fn remove_any_schema(&mut self, _namespace: &str, _id: u64) -> Result<bool, StoreError> {
        Ok(false)
    }
}

#[test]
fn emits_batched_set_voxel_commands_from_designate_build_contracts_up_to_budget() {
    let mut slice = VoxelBuildSlice::new(2);
    let mut store = NoopStore;
    let events = [
        CoreEvent::TickStarted(0),
        CoreEvent::contract_command(&DesignateBuild {
            pos: VoxelPos::new(0, 0, 0),
            material: MAT_NEON_CONCRETE,
        }),
        CoreEvent::contract_command(&DesignateBuild {
            pos: VoxelPos::new(1, 0, 0),
            material: MAT_NEON_CONCRETE,
        }),
        CoreEvent::contract_command(&DesignateBuild {
            pos: VoxelPos::new(2, 0, 0),
            material: MAT_CATWALK_GRATE,
        }),
    ];

    let out = slice.on_tick(0, &events, &EmptyWorldQuery, &mut store);
    assert_eq!(out.commands.len(), 2);
    assert_eq!(slice.pending_count(), 1);
}

#[test]
fn lossless_snapshot_roundtrip_preserves_total_placed_and_pending_queue() {
    let mut original = VoxelBuildSlice::new(1);
    let mut store = NoopStore;
    original.enqueue_build(VoxelPos::new(1, 2, 3), MAT_NEON_CONCRETE);
    original.enqueue_build(VoxelPos::new(4, 5, 6), MAT_CATWALK_GRATE);
    original.enqueue_build(VoxelPos::new(7, 8, 9), MAT_NEON_CYAN);

    // Place first voxel and simulate VoxelChanged feedback so total_placed = 1 and 2 remain queued.
    let _ = original.on_tick(
        0,
        &[
            CoreEvent::TickStarted(0),
            CoreEvent::VoxelChanged(chromaturm_slice_sdk::VoxelChangedEvent {
                pos: VoxelPos::new(1, 2, 3),
                old_material: 0,
                new_material: MAT_NEON_CONCRETE,
            }),
        ],
        &EmptyWorldQuery,
        &mut store,
    );
    assert_eq!(original.total_placed(), 1);
    assert_eq!(original.pending_count(), 2);

    let snap = original.save().expect("save succeeds");
    let mut restored = VoxelBuildSlice::new(1);
    restored.load(snap).expect("load succeeds");
    assert_eq!(restored.total_placed(), 1);
    assert_eq!(restored.pending_count(), 2);

    // Subsequent ticks emit identical SetVoxel commands in exact FIFO order.
    for tick in 1..=2 {
        let a = original.on_tick(
            tick,
            &[CoreEvent::TickStarted(tick)],
            &EmptyWorldQuery,
            &mut store,
        );
        let b = restored.on_tick(
            tick,
            &[CoreEvent::TickStarted(tick)],
            &EmptyWorldQuery,
            &mut store,
        );
        assert_eq!(a, b);
        assert_eq!(a.commands.len(), 1);
    }
    assert_eq!(restored.pending_count(), 0);
}

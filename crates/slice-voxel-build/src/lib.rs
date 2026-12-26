//! Uniform vertical slice: `slice-voxel-build`.
//!
//! Processes queued voxel build designations and tracks total built blocks in Tier 3 `TypedStore`.

use std::collections::VecDeque;

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EventTopic, FallbackChain,
    RawTypedStore, SetVoxelCmd, Slice, SliceError, Snapshot, TickOutput, TypedKey, TypedStore,
    VoxelMaterialId, VoxelPos,
};

/// Tier 3 shared counter tracking how many voxels this slice has constructed.
pub const BUILT_VOXEL_COUNT_KEY: TypedKey<u64> = TypedKey::new("slice_voxel_build", 1);

/// Material IDs used by the vertical slice zero rooftop apartment scene.
pub const MAT_NEON_CONCRETE: VoxelMaterialId = 1;
pub const MAT_CATWALK_GRATE: VoxelMaterialId = 2;
pub const MAT_NEON_CYAN: VoxelMaterialId = 3;
pub const MAT_NEON_MAGENTA: VoxelMaterialId = 4;
pub const MAT_CHROME_STEEL: VoxelMaterialId = 5;
pub const MAT_NEON_AMBER: VoxelMaterialId = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildDesignation {
    pub pos: VoxelPos,
    pub material: VoxelMaterialId,
}

#[derive(Debug, Default)]
pub struct VoxelBuildSlice {
    queue: VecDeque<BuildDesignation>,
    max_placements_per_tick: usize,
    total_placed: u64,
}

impl VoxelBuildSlice {
    pub fn new(max_placements_per_tick: usize) -> Self {
        Self {
            queue: VecDeque::new(),
            max_placements_per_tick: max_placements_per_tick.max(1),
            total_placed: 0,
        }
    }

    pub fn enqueue_build(&mut self, pos: VoxelPos, material: VoxelMaterialId) {
        self.queue.push_back(BuildDesignation { pos, material });
    }

    pub fn pending_count(&self) -> usize {
        self.queue.len()
    }
}

impl Slice for VoxelBuildSlice {
    fn id(&self) -> &'static str {
        "slice-voxel-build"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::VoxelChanged]
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_voxel_build:neon_concrete_wall",
                FallbackChain::builder()
                    .prefer_tag("tag:structural_wall")
                    .floor(CorePrimitive::VoxelSolid),
            )
            .with_tag("structural_wall")
            .with_tag("solid_block"),
            ElementRegistration::new(
                "slice_voxel_build:catwalk_grate",
                FallbackChain::builder()
                    .prefer_tag("tag:walkable_floor")
                    .floor(CorePrimitive::VoxelSolid),
            )
            .with_tag("walkable_floor"),
            ElementRegistration::new(
                "slice_voxel_build:neon_cyan_trim",
                FallbackChain::builder()
                    .prefer_tag("tag:emissive_trim")
                    .floor(CorePrimitive::VoxelSolid),
            )
            .with_tag("emissive_trim"),
            ElementRegistration::new(
                "slice_voxel_build:neon_magenta_trim",
                FallbackChain::builder()
                    .prefer_tag("tag:emissive_trim")
                    .floor(CorePrimitive::VoxelSolid),
            )
            .with_tag("emissive_trim"),
            ElementRegistration::new(
                "slice_voxel_build:chrome_steel_frame",
                FallbackChain::builder()
                    .prefer_tag("tag:structural_wall")
                    .floor(CorePrimitive::VoxelSolid),
            )
            .with_tag("structural_wall"),
            ElementRegistration::new(
                "slice_voxel_build:neon_amber_beacon",
                FallbackChain::builder()
                    .prefer_tag("tag:emissive_trim")
                    .floor(CorePrimitive::VoxelSolid),
            )
            .with_tag("emissive_trim"),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();

        for event in events {
            if let CoreEvent::VoxelChanged(changed) = event
                && changed.new_material != 0
                && changed.old_material == 0
            {
                self.total_placed += 1;
                let _ = store.set(BUILT_VOXEL_COUNT_KEY, &self.total_placed);
            }
        }

        for _ in 0..self.max_placements_per_tick {
            if let Some(job) = self.queue.pop_front() {
                out.push_command(CoreCommand::SetVoxel(SetVoxelCmd {
                    pos: job.pos,
                    material: job.material,
                }));
            } else {
                break;
            }
        }

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::new(1, self.total_placed.to_le_bytes().to_vec()))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != 1 {
            return Err(SliceError::new(format!(
                "unsupported slice-voxel-build snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() == 8 {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&snapshot.payload);
            self.total_placed = u64::from_le_bytes(bytes);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_batched_set_voxel_commands_up_to_tick_budget() {
        let mut slice = VoxelBuildSlice::new(2);
        slice.enqueue_build(VoxelPos::new(0, 0, 0), MAT_NEON_CONCRETE);
        slice.enqueue_build(VoxelPos::new(1, 0, 0), MAT_NEON_CONCRETE);
        slice.enqueue_build(VoxelPos::new(2, 0, 0), MAT_CATWALK_GRATE);

        struct NoopStore;
        impl RawTypedStore for NoopStore {
            fn get_raw(
                &self,
                _key: &chromaturm_slice_sdk::TypedKeyHeader,
            ) -> Result<Option<Vec<u8>>, chromaturm_slice_sdk::StoreError> {
                Ok(None)
            }
            fn set_raw(
                &mut self,
                _key: &chromaturm_slice_sdk::TypedKeyHeader,
                _value: Vec<u8>,
            ) -> Result<(), chromaturm_slice_sdk::StoreError> {
                Ok(())
            }
            fn remove_raw(
                &mut self,
                _key: &chromaturm_slice_sdk::TypedKeyHeader,
            ) -> Result<bool, chromaturm_slice_sdk::StoreError> {
                Ok(false)
            }
        }

        let mut store = NoopStore;
        let out = slice.on_tick(0, &[CoreEvent::TickStarted(0)], &mut store);
        assert_eq!(out.commands.len(), 2);
        assert_eq!(slice.pending_count(), 1);
    }
}

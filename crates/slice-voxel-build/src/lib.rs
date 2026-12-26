//! Uniform vertical slice: `slice-voxel-build`.
//!
//! Processes queued voxel build designations and tracks total built blocks in Tier 3 `TypedStore`.

use std::collections::VecDeque;

use chromaturm_slice_sdk::{
    CodecError, CoreCommand, CoreEvent, CorePrimitive, ElementRegistration, EventTopic,
    FallbackChain, RawTypedStore, SchemaTyped, SetVoxelCmd, Slice, SliceError, Snapshot,
    StoreError, TickOutput, TypedKey, TypedStore, VoxelMaterialId, VoxelPos,
};
use lib_render_desc::{MaterialDef, MaterialId, SurfacePattern};

/// Tier 3 shared counter tracking how many voxels this slice has constructed.
pub const BUILT_VOXEL_COUNT_KEY: TypedKey<u64> = TypedKey::new("slice_voxel_build", 1);

/// Tier 3 strictly typed build-designation inbox read by [`VoxelBuildSlice`] each tick.
pub const PENDING_BUILD_DESIGNATIONS_KEY: TypedKey<BuildDesignationQueue> =
    TypedKey::new("slice_voxel_build", 2);

/// Material IDs used by the vertical slice zero rooftop apartment scene.
pub const MAT_NEON_CONCRETE: VoxelMaterialId = 1;
pub const MAT_CATWALK_GRATE: VoxelMaterialId = 2;
pub const MAT_NEON_CYAN: VoxelMaterialId = 3;
pub const MAT_NEON_MAGENTA: VoxelMaterialId = 4;
pub const MAT_CHROME_STEEL: VoxelMaterialId = 5;
pub const MAT_NEON_AMBER: VoxelMaterialId = 6;

/// Returns data-driven [`MaterialDef`] descriptors owned by `slice-voxel-build`.
pub fn material_defs() -> Vec<(MaterialId, MaterialDef)> {
    vec![
        (
            MAT_NEON_CONCRETE,
            MaterialDef {
                albedo: [0.052, 0.064, 0.095],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.52,
                specular: 0.48,
                shininess: 42.0,
                pattern: SurfacePattern::WetConcrete,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_CATWALK_GRATE,
            MaterialDef {
                albedo: [0.095, 0.115, 0.155],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.22,
                specular: 0.78,
                shininess: 68.0,
                pattern: SurfacePattern::CatwalkGrate,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_NEON_CYAN,
            MaterialDef {
                albedo: [0.04, 0.85, 1.0],
                emissive_rgb: [0.04, 0.92, 1.0],
                emissive_strength: 3.0,
                roughness: 0.35,
                specular: 0.5,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.42,
            },
        ),
        (
            MAT_NEON_MAGENTA,
            MaterialDef {
                albedo: [1.0, 0.10, 0.66],
                emissive_rgb: [1.0, 0.10, 0.66],
                emissive_strength: 3.0,
                roughness: 0.35,
                specular: 0.5,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.42,
            },
        ),
        (
            MAT_CHROME_STEEL,
            MaterialDef {
                albedo: [0.115, 0.140, 0.190],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.12,
                specular: 0.88,
                shininess: 84.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_NEON_AMBER,
            MaterialDef {
                albedo: [1.0, 0.60, 0.10],
                emissive_rgb: [1.0, 0.54, 0.08],
                emissive_strength: 2.7,
                roughness: 0.45,
                specular: 0.45,
                shininess: 40.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.42,
            },
        ),
    ]
}

const DESIGNATION_ENCODED_LEN: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildDesignation {
    pub pos: VoxelPos,
    pub material: VoxelMaterialId,
}

/// Strictly typed batch of queued build designations stored in Tier 3 [`TypedStore`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildDesignationQueue {
    pub designations: Vec<BuildDesignation>,
}

impl SchemaTyped for BuildDesignationQueue {
    const SCHEMA_NAME: &'static str = "chromaturm:slice_voxel_build/build_designation_queue:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.designations.len() * DESIGNATION_ENCODED_LEN);
        let count = u32::try_from(self.designations.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&count.to_le_bytes());
        for job in self.designations.iter().take(count as usize) {
            out.extend_from_slice(&job.pos.x.to_le_bytes());
            out.extend_from_slice(&job.pos.y.to_le_bytes());
            out.extend_from_slice(&job.pos.z.to_le_bytes());
            out.extend_from_slice(&job.material.to_le_bytes());
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < 4 {
            return Err(CodecError::UnexpectedEof);
        }
        let count = u32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes")) as usize;
        let expected_len = count
            .checked_mul(DESIGNATION_ENCODED_LEN)
            .and_then(|n| n.checked_add(4))
            .ok_or(CodecError::InvalidValue("build designation count overflow"))?;
        if bytes.len() < expected_len {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > expected_len {
            return Err(CodecError::TrailingBytes);
        }

        let mut designations = Vec::with_capacity(count);
        for i in 0..count {
            let o = 4 + i * DESIGNATION_ENCODED_LEN;
            let x = i32::from_le_bytes(bytes[o..o + 4].try_into().expect("4 bytes"));
            let y = i32::from_le_bytes(bytes[o + 4..o + 8].try_into().expect("4 bytes"));
            let z = i32::from_le_bytes(bytes[o + 8..o + 12].try_into().expect("4 bytes"));
            let material = u16::from_le_bytes(bytes[o + 12..o + 14].try_into().expect("2 bytes"));
            designations.push(BuildDesignation {
                pos: VoxelPos::new(x, y, z),
                material,
            });
        }
        Ok(Self { designations })
    }
}

/// Appends a typed build designation into Tier 3 [`TypedStore`] so `slice-voxel-build`
/// consumes it on the next simulation tick and emits [`CoreCommand::SetVoxel`] through the bus.
pub fn enqueue_build_designation(
    store: &mut dyn RawTypedStore,
    pos: VoxelPos,
    material: VoxelMaterialId,
) -> Result<(), StoreError> {
    let mut queue = store
        .get(PENDING_BUILD_DESIGNATIONS_KEY)?
        .unwrap_or_default();
    queue.designations.push(BuildDesignation { pos, material });
    store.set(PENDING_BUILD_DESIGNATIONS_KEY, &queue)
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

        if let Ok(Some(pending)) = store.get(PENDING_BUILD_DESIGNATIONS_KEY)
            && !pending.designations.is_empty()
        {
            self.queue.extend(pending.designations);
            let _ = store.remove(PENDING_BUILD_DESIGNATIONS_KEY);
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

    #[test]
    fn build_designation_queue_roundtrips_and_drains_from_typed_store() {
        use std::collections::BTreeMap;

        #[derive(Default)]
        struct LocalStore {
            entries: BTreeMap<(String, u64), (u64, Vec<u8>)>,
        }

        impl RawTypedStore for LocalStore {
            fn get_raw(
                &self,
                key: &chromaturm_slice_sdk::TypedKeyHeader,
            ) -> Result<Option<Vec<u8>>, StoreError> {
                match self.entries.get(&(key.namespace.clone(), key.id)) {
                    Some((hash, bytes)) if *hash == key.schema_hash => Ok(Some(bytes.clone())),
                    Some((found, _)) => Err(StoreError::SchemaMismatch {
                        expected: key.schema_hash,
                        found: *found,
                    }),
                    None => Ok(None),
                }
            }

            fn set_raw(
                &mut self,
                key: &chromaturm_slice_sdk::TypedKeyHeader,
                value: Vec<u8>,
            ) -> Result<(), StoreError> {
                self.entries
                    .insert((key.namespace.clone(), key.id), (key.schema_hash, value));
                Ok(())
            }

            fn remove_raw(
                &mut self,
                key: &chromaturm_slice_sdk::TypedKeyHeader,
            ) -> Result<bool, StoreError> {
                Ok(self
                    .entries
                    .remove(&(key.namespace.clone(), key.id))
                    .is_some())
            }
        }

        let mut store = LocalStore::default();
        enqueue_build_designation(&mut store, VoxelPos::new(1, 3, 1), MAT_NEON_CONCRETE).unwrap();
        enqueue_build_designation(&mut store, VoxelPos::new(2, 0, 1), MAT_CATWALK_GRATE).unwrap();

        let queued = store
            .get(PENDING_BUILD_DESIGNATIONS_KEY)
            .unwrap()
            .expect("queued designations");
        assert_eq!(queued.designations.len(), 2);

        let mut slice = VoxelBuildSlice::new(4);
        let out = slice.on_tick(0, &[CoreEvent::TickStarted(0)], &mut store);
        assert_eq!(out.commands.len(), 2);
        assert_eq!(store.get(PENDING_BUILD_DESIGNATIONS_KEY).unwrap(), None);
    }
}

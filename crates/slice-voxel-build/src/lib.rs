//! Uniform vertical slice: `slice-voxel-build`.
//!
//! Accepts typed [`DesignateBuild`] Tier 4 contract commands through the Central Event Bus,
//! processes queued voxel build designations up to a per-tick placement budget, and tracks
//! total built blocks in Tier 3 `TypedStore`.

use std::collections::VecDeque;

use chromaturm_slice_sdk::{
    CodecError, ContractTopic, CoreCommand, CoreEvent, CorePrimitive, ElementRegistration,
    EventTopic, FallbackChain, RawTypedStore, SetVoxelCmd, Slice, SliceContractCommand, SliceError,
    Snapshot, TickOutput, TypedKey, TypedStore, VoxelMaterialId, VoxelPos, WorldQuery,
    decode_contract_commands, fnv1a_64_str,
};
use lib_render_desc::{MaterialDef, MaterialId, SurfacePattern};

/// Tier 3 shared counter tracking how many voxels this slice has constructed.
pub const BUILT_VOXEL_COUNT_KEY: TypedKey<u64> = TypedKey::new("slice_voxel_build", 1);

/// Material IDs used by the vertical slice zero rooftop apartment scene.
pub const MAT_NEON_CONCRETE: VoxelMaterialId = 1;
pub const MAT_CATWALK_GRATE: VoxelMaterialId = 2;
pub const MAT_NEON_CYAN: VoxelMaterialId = 3;
pub const MAT_NEON_MAGENTA: VoxelMaterialId = 4;
pub const MAT_CHROME_STEEL: VoxelMaterialId = 5;
pub const MAT_NEON_AMBER: VoxelMaterialId = 6;

const SNAPSHOT_VERSION: u32 = 2;
const DESIGNATION_ENCODED_LEN: usize = 14;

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

/// Tier 4 typed slice command designating a voxel placement processed by [`VoxelBuildSlice`].
///
/// Replaces the legacy `TypedStore` inbox hack so Shell UI and peer slices dispatch build
/// orders strictly through [`CoreCommand::DispatchContract`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesignateBuild {
    pub pos: VoxelPos,
    pub material: VoxelMaterialId,
}

impl SliceContractCommand for DesignateBuild {
    const INTERFACE_ID: &'static str = "chromaturm:voxel-build/designate@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:voxel-build/designate@0.1.0|DesignateBuild(x:i32,y:i32,z:i32,mat:u16)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(DESIGNATION_ENCODED_LEN);
        out.extend_from_slice(&self.pos.x.to_le_bytes());
        out.extend_from_slice(&self.pos.y.to_le_bytes());
        out.extend_from_slice(&self.pos.z.to_le_bytes());
        out.extend_from_slice(&self.material.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        if bytes.len() < DESIGNATION_ENCODED_LEN {
            return Err(CodecError::UnexpectedEof);
        }
        if bytes.len() > DESIGNATION_ENCODED_LEN {
            return Err(CodecError::TrailingBytes);
        }
        let x = i32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes"));
        let y = i32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
        let z = i32::from_le_bytes(bytes[8..12].try_into().expect("4 bytes"));
        let material = u16::from_le_bytes(bytes[12..14].try_into().expect("2 bytes"));
        Ok(Self {
            pos: VoxelPos::new(x, y, z),
            material,
        })
    }
}

/// Type alias matching a single queued build job.
pub type BuildDesignation = DesignateBuild;

#[derive(Debug, Default)]
pub struct VoxelBuildSlice {
    queue: VecDeque<DesignateBuild>,
    max_placements_per_tick: usize,
    total_placed: u64,
    /// Tracks remaining per-tick placement budget across intra-tick sub-passes.
    budget_tick: Option<u64>,
    placed_this_tick: usize,
}

impl VoxelBuildSlice {
    pub fn new(max_placements_per_tick: usize) -> Self {
        Self {
            queue: VecDeque::new(),
            max_placements_per_tick: max_placements_per_tick.max(1),
            total_placed: 0,
            budget_tick: None,
            placed_this_tick: 0,
        }
    }

    pub fn enqueue_build(&mut self, pos: VoxelPos, material: VoxelMaterialId) {
        self.queue.push_back(DesignateBuild { pos, material });
    }

    pub fn pending_count(&self) -> usize {
        self.queue.len()
    }

    pub const fn total_placed(&self) -> u64 {
        self.total_placed
    }
}

impl Slice for VoxelBuildSlice {
    fn id(&self) -> &'static str {
        "slice-voxel-build"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::VoxelChanged]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[ContractTopic::of_command::<DesignateBuild>()];
        COMMANDS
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
        tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        if self.budget_tick != Some(tick) {
            self.budget_tick = Some(tick);
            self.placed_this_tick = 0;
        }

        for event in events {
            if let CoreEvent::VoxelChanged(changed) = event
                && changed.new_material != 0
                && changed.old_material == 0
            {
                self.total_placed += 1;
                let _ = store.set(BUILT_VOXEL_COUNT_KEY, &self.total_placed);
            }
        }

        for job in decode_contract_commands::<DesignateBuild>(events)
            .into_iter()
            .flatten()
        {
            self.queue.push_back(job);
        }

        while self.placed_this_tick < self.max_placements_per_tick {
            if let Some(job) = self.queue.pop_front() {
                self.placed_this_tick += 1;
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
        let count = u32::try_from(self.queue.len())
            .map_err(|_| SliceError::new("build queue too large for snapshot"))?;
        let mut bytes = Vec::with_capacity(12 + self.queue.len() * DESIGNATION_ENCODED_LEN);
        bytes.extend_from_slice(&self.total_placed.to_le_bytes());
        bytes.extend_from_slice(&count.to_le_bytes());
        for job in &self.queue {
            bytes.extend_from_slice(&job.encode_contract());
        }
        Ok(Snapshot::new(SNAPSHOT_VERSION, bytes))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-voxel-build snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() < 12 {
            return Err(SliceError::new(
                "truncated slice-voxel-build snapshot payload",
            ));
        }
        let total_placed = u64::from_le_bytes(snapshot.payload[0..8].try_into().expect("8 bytes"));
        let count =
            u32::from_le_bytes(snapshot.payload[8..12].try_into().expect("4 bytes")) as usize;
        let expected_len = count
            .checked_mul(DESIGNATION_ENCODED_LEN)
            .and_then(|n| n.checked_add(12))
            .ok_or_else(|| SliceError::new("slice-voxel-build snapshot count overflow"))?;
        if snapshot.payload.len() != expected_len {
            return Err(SliceError::new(
                "corrupt slice-voxel-build snapshot payload",
            ));
        }

        let mut queue = VecDeque::with_capacity(count);
        for i in 0..count {
            let o = 12 + i * DESIGNATION_ENCODED_LEN;
            let job =
                DesignateBuild::decode_contract(&snapshot.payload[o..o + DESIGNATION_ENCODED_LEN])
                    .map_err(|err| {
                        SliceError::new(format!("corrupt DesignateBuild in snapshot: {err}"))
                    })?;
            queue.push_back(job);
        }

        self.total_placed = total_placed;
        self.queue = queue;
        self.budget_tick = None;
        self.placed_this_tick = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
}

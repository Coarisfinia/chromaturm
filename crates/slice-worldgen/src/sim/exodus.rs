//! Multi-world Exodus terrain generation (`#67`):
//! - [`WorldGenMode::PlanetarySuperflat`]: Minecraft Superflat-style flat plains surface at
//!   `surface_y`, open sky above, and **infinite solid stone downwards** (`y < surface_y`).
//! - [`WorldGenMode::CityTransferLanding`]: Stamps a clean neutral Megacorp tower rooftop
//!   landing pad directly under the arriving orbital shuttle.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{
    ChunkCoord, CoreCommand, SetVoxelCmd, TickOutput, VoxelMaterialId, VoxelPos,
};
use lib_worldgen_contract::{
    BiomeId, CHUNK_SIZE, ChunkGeneratedEvent, GenerateRegionCmd, StratumLayer,
    chunk_coord_for_voxel,
};

use crate::state::{GeneratedChunkRecord, WorldgenState};

/// Generates a bounded region in [`lib_worldgen_contract::WorldGenMode::PlanetarySuperflat`] mode:
/// - `y > state.surface_y` -> open sky (`0`)
/// - `y == state.surface_y` -> flat plains surface (`state.surface_material`)
/// - `y < state.surface_y` -> solid infinite stone downwards (`state.subsurface_material`)
pub fn generate_superflat_region(
    state: &mut WorldgenState,
    cmd: GenerateRegionCmd,
    target_chunks: BTreeSet<ChunkCoord>,
    out: &mut TickOutput,
) {
    let mut chunk_voxels_written: BTreeMap<ChunkCoord, u32> = BTreeMap::new();

    for y in cmd.min_pos.y..=cmd.max_pos.y {
        let material: VoxelMaterialId = if y > state.surface_y {
            0
        } else if y == state.surface_y {
            state.surface_material
        } else {
            state.subsurface_material
        };

        for x in cmd.min_pos.x..=cmd.max_pos.x {
            for z in cmd.min_pos.z..=cmd.max_pos.z {
                let pos = VoxelPos::new(x, y, z);
                let chunk = chunk_coord_for_voxel(pos);
                if !target_chunks.contains(&chunk) {
                    continue;
                }
                if material != 0 || cmd.force_regenerate || state.force_clear_air {
                    state.suppress_self_voxel_events.insert(pos);
                    out.push_command(CoreCommand::SetVoxel(SetVoxelCmd { pos, material }));
                    let written = chunk_voxels_written.entry(chunk).or_insert(0);
                    *written = written.saturating_add(1);
                }
            }
        }
    }

    for chunk in target_chunks {
        let voxels_written = chunk_voxels_written.get(&chunk).copied().unwrap_or(0);
        let stratum = StratumLayer::from_world_y(chunk.y * CHUNK_SIZE);
        state.generated_chunks.insert(
            chunk,
            GeneratedChunkRecord {
                primary_biome_id: BiomeId(0),
                stratum,
                voxels_written,
                prefabs_stamped: 0,
            },
        );
        state.dirty_chunks.insert(chunk);
        state.dirty_summary = true;

        out.push_contract_event(&ChunkGeneratedEvent {
            chunk,
            seed: state.seed,
            primary_biome_id: BiomeId(0),
            stratum,
            voxels_written,
            prefabs_stamped: 0,
        });
    }
}

/// Stamps a flat neutral Megacorp rooftop landing pad at `y == state.surface_y` (with clear air
/// airspace above) into `planned_voxels` when in [`lib_worldgen_contract::WorldGenMode::CityTransferLanding`].
pub fn apply_city_transfer_rooftop_pad(
    state: &WorldgenState,
    cmd: GenerateRegionCmd,
    planned_voxels: &mut BTreeMap<VoxelPos, VoxelMaterialId>,
) {
    let pad_min_x = -6;
    let pad_max_x = 6;
    let pad_y = state.surface_y;
    let clearance_max_y = pad_y.saturating_add(5);

    let min_x = cmd.min_pos.x.max(pad_min_x);
    let max_x = cmd.max_pos.x.min(pad_max_x);
    if min_x > max_x {
        return;
    }

    for x in min_x..=max_x {
        for z in cmd.min_pos.z..=cmd.max_pos.z {
            if pad_y >= cmd.min_pos.y && pad_y <= cmd.max_pos.y {
                planned_voxels.insert(VoxelPos::new(x, pad_y, z), state.surface_material);
            }
            for y in (pad_y + 1).max(cmd.min_pos.y)..=clearance_max_y.min(cmd.max_pos.y) {
                planned_voxels.insert(VoxelPos::new(x, y, z), 0);
            }
        }
    }
}

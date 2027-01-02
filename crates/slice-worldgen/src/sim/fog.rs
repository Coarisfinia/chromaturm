//! 2.5D fog-of-war exploration and Tier 3 snapshot flushing for `slice-worldgen`.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{ChunkCoord, RawTypedStore, TickOutput, TypedStore, VoxelPos};
use lib_door_contract::RevealZoneBounds;
use lib_worldgen_contract::{
    BiomeId, CHUNK_SIZE, ChunkWorldgenSnapshot, FOG_CELL_SIZE, FogRevealedEvent,
    FogVisibilitySnapshot, HaloBufferSnapshot, HaloBufferUpdatedEvent, RevealFogCmd, RevealZoneCmd,
    WORLDGEN_FOG_VISIBILITY_KEY, WORLDGEN_HALO_BUFFER_KEY, WORLDGEN_STATUS_KEY,
    WorldgenSummarySnapshot, chunk_metadata_key,
};

use crate::state::{FogCellCoord, HALO_RADIUS_CELLS_X, HALO_RADIUS_CELLS_Y, WorldgenState};

use super::select_biome;

/// Reveals 2.5D fog-of-war macro cells within `cmd.radius` voxels of `cmd.center`.
pub fn reveal_fog(state: &mut WorldgenState, cmd: RevealFogCmd, out: &mut TickOutput) {
    reveal_fog_with_occluders(state, cmd, &[], out);
}

/// Reveals 2.5D fog-of-war macro cells within `cmd.radius` voxels of `cmd.center`, skipping
/// cells that fall inside any closed fog-occluding door's unrevealed [`RevealZoneBounds`].
pub fn reveal_fog_with_occluders(
    state: &mut WorldgenState,
    cmd: RevealFogCmd,
    occluded_zones: &[RevealZoneBounds],
    out: &mut TickOutput,
) {
    let radius = i32::from(cmd.radius).min(64);
    let cell_radius = (radius + FOG_CELL_SIZE - 1) / FOG_CELL_SIZE;
    let center_cell = FogCellCoord::from_voxel(cmd.center);

    let mut newly_by_chunk: BTreeMap<ChunkCoord, u32> = BTreeMap::new();
    let center_chunk_z = cmd.center.z.div_euclid(CHUNK_SIZE);

    for dy in -cell_radius..=cell_radius {
        for dx in -cell_radius..=cell_radius {
            if dx * dx + dy * dy > cell_radius * cell_radius {
                continue;
            }
            let cell = FogCellCoord {
                cell_x: center_cell.cell_x + dx,
                cell_y: center_cell.cell_y + dy,
            };
            let cell_min_x = cell.cell_x.saturating_mul(FOG_CELL_SIZE);
            let cell_max_x = cell_min_x.saturating_add(FOG_CELL_SIZE - 1);
            let cell_min_y = cell.cell_y.saturating_mul(FOG_CELL_SIZE);
            let cell_max_y = cell_min_y.saturating_add(FOG_CELL_SIZE - 1);
            let is_occluded = occluded_zones.iter().any(|z| {
                cell_max_x >= z.min_pos.x
                    && cell_min_x <= z.max_pos.x
                    && cell_max_y >= z.min_pos.y
                    && cell_min_y <= z.max_pos.y
            });
            if is_occluded {
                continue;
            }
            if state.revealed_fog_cells.insert(cell) {
                state.halo_fog_cells.remove(&cell);
                let (cx, cy) = cell.chunk_xy();
                let chunk = ChunkCoord::new(cx, cy, center_chunk_z);
                *newly_by_chunk.entry(chunk).or_insert(0) += 1;
            }
        }
    }

    if newly_by_chunk.is_empty() {
        return;
    }

    let newly_halo = expand_halo_around_revealed(state);
    let total_revealed = state.revealed_fog_cells.len() as u32;
    let biome_id =
        select_biome(state, cmd.center.x, cmd.center.y).map_or(BiomeId(0), |b| b.biome_id);

    state.dirty_summary = true;
    for (chunk, newly_revealed_cells) in newly_by_chunk {
        state.dirty_chunks.insert(chunk);
        out.push_contract_event(&FogRevealedEvent {
            chunk,
            center: cmd.center,
            newly_revealed_cells,
            total_revealed_cells: total_revealed,
            biome_id,
        });
    }
    if newly_halo > 0 {
        out.push_contract_event(&HaloBufferUpdatedEvent {
            frontier_center: cmd.center,
            newly_pregenerated_cells: newly_halo,
            total_halo_cells: state.halo_fog_cells.len() as u32,
        });
    }
}

/// Reveals all 2.5D fog-of-war macro cells intersecting the inclusive bounds `[cmd.min_pos, cmd.max_pos]`.
pub fn reveal_zone(state: &mut WorldgenState, cmd: RevealZoneCmd, out: &mut TickOutput) {
    if cmd.min_pos.x > cmd.max_pos.x
        || cmd.min_pos.y > cmd.max_pos.y
        || cmd.min_pos.z > cmd.max_pos.z
    {
        return;
    }
    let min_cell = FogCellCoord::from_voxel(cmd.min_pos);
    let max_cell = FogCellCoord::from_voxel(cmd.max_pos);
    if (max_cell.cell_x as i64 - min_cell.cell_x as i64) > 64
        || (max_cell.cell_y as i64 - min_cell.cell_y as i64) > 64
    {
        return;
    }

    let center = VoxelPos::new(
        cmd.min_pos.x + (cmd.max_pos.x - cmd.min_pos.x) / 2,
        cmd.min_pos.y + (cmd.max_pos.y - cmd.min_pos.y) / 2,
        cmd.min_pos.z + (cmd.max_pos.z - cmd.min_pos.z) / 2,
    );
    let center_chunk_z = center.z.div_euclid(CHUNK_SIZE);
    let mut newly_by_chunk: BTreeMap<ChunkCoord, u32> = BTreeMap::new();

    for cy in min_cell.cell_y..=max_cell.cell_y {
        for cx in min_cell.cell_x..=max_cell.cell_x {
            let cell = FogCellCoord {
                cell_x: cx,
                cell_y: cy,
            };
            if state.revealed_fog_cells.insert(cell) {
                state.halo_fog_cells.remove(&cell);
                let (chunk_x, chunk_y) = cell.chunk_xy();
                let chunk = ChunkCoord::new(chunk_x, chunk_y, center_chunk_z);
                *newly_by_chunk.entry(chunk).or_insert(0) += 1;
            }
        }
    }

    if newly_by_chunk.is_empty() {
        return;
    }

    let newly_halo = expand_halo_around_revealed(state);
    let total_revealed = state.revealed_fog_cells.len() as u32;
    let biome_id = select_biome(state, center.x, center.y).map_or(BiomeId(0), |b| b.biome_id);

    state.dirty_summary = true;
    for (chunk, newly_revealed_cells) in newly_by_chunk {
        state.dirty_chunks.insert(chunk);
        out.push_contract_event(&FogRevealedEvent {
            chunk,
            center,
            newly_revealed_cells,
            total_revealed_cells: total_revealed,
            biome_id,
        });
    }
    if newly_halo > 0 {
        out.push_contract_event(&HaloBufferUpdatedEvent {
            frontier_center: center,
            newly_pregenerated_cells: newly_halo,
            total_halo_cells: state.halo_fog_cells.len() as u32,
        });
    }
}

/// Expands the 1-room pre-generated fogged halo buffer around all revealed frontier cells.
/// Returns the number of newly pre-generated halo cells added.
fn expand_halo_around_revealed(state: &mut WorldgenState) -> u32 {
    let mut newly_added = 0u32;
    let revealed_copy: Vec<FogCellCoord> = state.revealed_fog_cells.iter().copied().collect();
    for cell in revealed_copy {
        for dy in -HALO_RADIUS_CELLS_Y..=HALO_RADIUS_CELLS_Y {
            for dx in -HALO_RADIUS_CELLS_X..=HALO_RADIUS_CELLS_X {
                let neighbor = FogCellCoord {
                    cell_x: cell.cell_x.saturating_add(dx),
                    cell_y: cell.cell_y.saturating_add(dy),
                };
                if !state.revealed_fog_cells.contains(&neighbor)
                    && state.halo_fog_cells.insert(neighbor)
                {
                    newly_added = newly_added.saturating_add(1);
                }
            }
        }
    }
    newly_added
}

/// Publishes dirty Tier 3 `TypedStore` summary and chunk metadata snapshots.
pub fn flush_store_snapshots(state: &mut WorldgenState, store: &mut dyn RawTypedStore) {
    if state.dirty_summary {
        let summary = WorldgenSummarySnapshot {
            seed: state.seed,
            mode: state.mode,
            registered_biomes: state.biomes.len() as u32,
            registered_prefabs: state.prefabs.len() as u32,
            generated_chunks: state.generated_chunks.len() as u32,
            modified_chunks: state.modified_chunks.len() as u32,
            revealed_cells: state.revealed_fog_cells.len() as u32,
        };
        let _ = store.set(WORLDGEN_STATUS_KEY, &summary);
        let fog_snap = FogVisibilitySnapshot {
            revealed_cells: state
                .revealed_fog_cells
                .iter()
                .map(|c| (c.cell_x, c.cell_y))
                .collect(),
        };
        let _ = store.set(WORLDGEN_FOG_VISIBILITY_KEY, &fog_snap);
        let halo_snap = HaloBufferSnapshot {
            halo_cells: state
                .halo_fog_cells
                .iter()
                .map(|c| (c.cell_x, c.cell_y))
                .collect(),
        };
        let _ = store.set(WORLDGEN_HALO_BUFFER_KEY, &halo_snap);
        state.dirty_summary = false;
    }

    if !state.dirty_chunks.is_empty() {
        let chunks: Vec<ChunkCoord> = state.dirty_chunks.iter().copied().collect();
        state.dirty_chunks.clear();
        for chunk in chunks {
            if let Some(rec) = state.generated_chunks.get(&chunk) {
                let snap = ChunkWorldgenSnapshot {
                    chunk,
                    primary_biome_id: rec.primary_biome_id,
                    stratum: rec.stratum,
                    modified: state.modified_chunks.contains(&chunk),
                    revealed_cells: state.revealed_cells_in_chunk(chunk),
                    prefabs_stamped: rec.prefabs_stamped,
                };
                let _ = store.set(chunk_metadata_key(chunk), &snap);
            }
        }
    }
}

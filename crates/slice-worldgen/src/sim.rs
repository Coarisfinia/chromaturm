//! Deterministic data-driven procedural worldgen simulation logic:
//! - Integer/hash spatial noise (100% platform-independent, zero float drift)
//! - Horizontal + vertical multi-layer biome selection across all registered [`BiomeSpec`]s
//! - Hybrid strata noise + macro-grid modular [`RoomPrefabDesc`] stamping
//! - 2.5D fog-of-war exploration & lazy modified-chunk tracking

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{
    ChunkCoord, CoreCommand, RawTypedStore, SetVoxelCmd, TickOutput, TypedStore, VoxelMaterialId,
    VoxelPos,
};
use lib_worldgen_contract::{
    BiomeId, BiomeSpec, CHUNK_SIZE, ChunkGeneratedEvent, ChunkWorldgenSnapshot, FOG_CELL_SIZE,
    FogRevealedEvent, FogVisibilitySnapshot, GenerateRegionCmd, RevealFogCmd, RoomPrefabDesc,
    StratumLayer, WORLDGEN_FOG_VISIBILITY_KEY, WORLDGEN_STATUS_KEY, WorldSeed,
    WorldgenSummarySnapshot, chunk_coord_for_voxel, chunk_metadata_key,
};

use crate::state::{FogCellCoord, GeneratedChunkRecord, WorldgenState};

/// Hard per-request voxel safety cap preventing runaway memory usage on huge regions.
const MAX_REGION_VOXELS: usize = 32_768;

/// Horizontal district width in voxels for spatially coherent multi-biome horizontal bands.
const DISTRICT_SPAN_X: i32 = 16;

/// Macro-grid spacing for modular room prefab placement (X width, Y story height).
const MACRO_ROOM_STEP_X: i32 = 10;
const MACRO_ROOM_STEP_Y: i32 = 5;

const SALT_DISTRICT_X: u64 = 0xD157_81C7_0001;
const SALT_STRATA_CARVE: u64 = 0x578A_7A00_0002;
const SALT_PREFAB_PICK: u64 = 0x98EF_AB00_0003;

/// Deterministic spatially-coherent horizontal district noise in `0..=1000` for `(x, stratum)`.
///
/// Adjacent columns within a 16-voxel district interpolate smoothly via integer math so
/// horizontal biomes form recognizable contiguous districts on EVERY vertical stratum.
pub fn horizontal_district_noise_permille(seed: WorldSeed, x: i32, stratum: StratumLayer) -> u16 {
    let cell = x.div_euclid(DISTRICT_SPAN_X);
    let frac = x.rem_euclid(DISTRICT_SPAN_X) as u64;
    let s = i32::from(stratum.as_u8());
    let v0 = seed.mix_coords(SALT_DISTRICT_X, cell, s, 0) % 1001;
    let v1 = seed.mix_coords(SALT_DISTRICT_X, cell + 1, s, 0) % 1001;
    let span = DISTRICT_SPAN_X as u64;
    let lerped = (v0 * (span - frac) + v1 * frac) / span;
    lerped as u16
}

/// Deterministic 3D strata-carving noise in `0..=1000` (coherent across 2x2x2 voxel cells).
pub fn strata_carve_noise_permille(seed: WorldSeed, x: i32, y: i32, z: i32) -> u16 {
    let cx = x.div_euclid(2);
    let cy = y.div_euclid(2);
    let cz = z.div_euclid(2);
    (seed.mix_coords(SALT_STRATA_CARVE, cx, cy, cz) % 1001) as u16
}

/// Deterministically selects a registered [`BiomeSpec`] from BOTH vertical (`y`) and
/// horizontal (`x`) coordinates. Returns `None` cleanly if zero biomes are registered.
pub fn select_biome(state: &WorldgenState, x: i32, y: i32) -> Option<&BiomeSpec> {
    if state.biomes.is_empty() {
        return None;
    }

    let stratum = StratumLayer::from_world_y(y);
    let band = horizontal_district_noise_permille(state.seed, x, stratum);

    // 1. Exact vertical range + exact horizontal district noise band match.
    let mut vertical_matches: Vec<&BiomeSpec> = state
        .biomes
        .values()
        .filter(|b| y >= b.min_y && y <= b.max_y)
        .collect();

    if vertical_matches.is_empty() {
        // Fallback: any biome matching the StratumLayer.
        vertical_matches = state
            .biomes
            .values()
            .filter(|b| b.stratum == stratum)
            .collect();
    }

    if vertical_matches.is_empty() {
        // Final deterministic fallback: first registered biome (BTreeMap order).
        return state.biomes.values().next();
    }

    let band_matches: Vec<&BiomeSpec> = vertical_matches
        .iter()
        .copied()
        .filter(|b| band >= b.horizontal_band_min && band <= b.horizontal_band_max)
        .collect();

    if !band_matches.is_empty() {
        let idx = (seed_pick_index(
            state.seed,
            x.div_euclid(DISTRICT_SPAN_X),
            y,
            band_matches.len(),
        )) % band_matches.len();
        return Some(band_matches[idx]);
    }

    // Nearest horizontal band fallback within this vertical stratum.
    vertical_matches.into_iter().min_by_key(|b| {
        if band < b.horizontal_band_min {
            b.horizontal_band_min - band
        } else {
            band - b.horizontal_band_max
        }
    })
}

fn seed_pick_index(seed: WorldSeed, cx: i32, cy: i32, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    (seed.mix_coords(SALT_PREFAB_PICK, cx, cy, 0) as usize) % len
}

/// Deterministically selects a weighted registered [`RoomPrefabDesc`] for `biome` at macro cell `(gx, gy)`.
fn pick_prefab_for_cell<'a>(
    state: &'a WorldgenState,
    biome: &BiomeSpec,
    gx: i32,
    gy: i32,
) -> Option<&'a RoomPrefabDesc> {
    let mut eligible: Vec<(&RoomPrefabDesc, u32)> = Vec::new();
    let mut total_weight: u32 = 0;

    for pw in &biome.prefab_weights {
        if let Some(prefab) = state.prefabs.get(&pw.prefab_id) {
            let w = u32::from(pw.weight);
            if w > 0 {
                total_weight = total_weight.saturating_add(w);
                eligible.push((prefab, w));
            }
        }
    }

    if eligible.is_empty() || total_weight == 0 {
        return None;
    }

    let roll = (state
        .seed
        .mix_coords(SALT_PREFAB_PICK, gx, gy, biome.stratum.as_u8() as i32)
        % u64::from(total_weight)) as u32;
    let mut acc = 0u32;
    for (prefab, w) in eligible {
        acc += w;
        if roll < acc {
            return Some(prefab);
        }
    }
    None
}

/// Generates a bounded inclusive voxel region `[cmd.min_pos, cmd.max_pos]` deterministically
/// from `state.seed`, registered biomes, and registered modular room prefabs.
pub fn generate_region(state: &mut WorldgenState, cmd: GenerateRegionCmd, out: &mut TickOutput) {
    if state.biomes.is_empty() {
        return;
    }
    if cmd.min_pos.x > cmd.max_pos.x
        || cmd.min_pos.y > cmd.max_pos.y
        || cmd.min_pos.z > cmd.max_pos.z
    {
        return;
    }

    let dx = (cmd.max_pos.x as i64 - cmd.min_pos.x as i64 + 1).max(0) as usize;
    let dy = (cmd.max_pos.y as i64 - cmd.min_pos.y as i64 + 1).max(0) as usize;
    let dz = (cmd.max_pos.z as i64 - cmd.min_pos.z as i64 + 1).max(0) as usize;
    if dx.saturating_mul(dy).saturating_mul(dz) > MAX_REGION_VOXELS {
        return;
    }

    // Determine which chunks intersect this region and are eligible to generate.
    let min_c = chunk_coord_for_voxel(cmd.min_pos);
    let max_c = chunk_coord_for_voxel(cmd.max_pos);
    let mut target_chunks = BTreeSet::new();
    for cx in min_c.x..=max_c.x {
        for cy in min_c.y..=max_c.y {
            for cz in min_c.z..=max_c.z {
                let c = ChunkCoord::new(cx, cy, cz);
                let already_gen = state.generated_chunks.contains_key(&c);
                let is_modified = state.modified_chunks.contains(&c);
                if (!already_gen) || (cmd.force_regenerate && !is_modified) {
                    target_chunks.insert(c);
                }
            }
        }
    }
    if target_chunks.is_empty() {
        return;
    }

    // Phase 1: Hybrid Strata Noise carving across all voxels in target chunks.
    let mut planned_voxels: BTreeMap<VoxelPos, VoxelMaterialId> = BTreeMap::new();
    let mut chunk_biome_counts: BTreeMap<ChunkCoord, BTreeMap<BiomeId, u32>> = BTreeMap::new();

    for y in cmd.min_pos.y..=cmd.max_pos.y {
        let local_floor = y.rem_euclid(MACRO_ROOM_STEP_Y);
        for x in cmd.min_pos.x..=cmd.max_pos.x {
            let Some(biome) = select_biome(state, x, y) else {
                continue;
            };
            let biome_id = biome.biome_id;
            let primary = biome.primary_material;
            let secondary = biome.secondary_material;
            let accent = biome.accent_material;
            let cavern_density = biome.cavern_density_permille;

            for z in cmd.min_pos.z..=cmd.max_pos.z {
                let pos = VoxelPos::new(x, y, z);
                let chunk = chunk_coord_for_voxel(pos);
                if !target_chunks.contains(&chunk) {
                    continue;
                }

                *chunk_biome_counts
                    .entry(chunk)
                    .or_default()
                    .entry(biome_id)
                    .or_insert(0) += 1;

                let is_back_wall = z == cmd.min_pos.z;
                let is_pillar = x.rem_euclid(MACRO_ROOM_STEP_X) == 0;
                let carve = strata_carve_noise_permille(state.seed, x, y, z);

                let mat = if local_floor == 0 {
                    // Structural catwalk/slab floor deck every 5 tiles vertically.
                    if x.rem_euclid(4) == 2 && z == cmd.max_pos.z {
                        accent
                    } else {
                        secondary
                    }
                } else if is_back_wall {
                    // Back stratum wall with occasional carved window/vent pockets.
                    if local_floor == 2 && carve < cavern_density / 2 {
                        0
                    } else if local_floor == 3 && x.rem_euclid(6) == 3 {
                        accent
                    } else {
                        primary
                    }
                } else if is_pillar && (z == cmd.min_pos.z + 1 || z == cmd.max_pos.z) {
                    primary
                } else if carve < cavern_density {
                    // Carved open tunnel / cavern pocket.
                    0
                } else if local_floor == 4 {
                    primary
                } else {
                    0
                };

                planned_voxels.insert(pos, mat);
            }
        }
    }

    // Phase 2: Modular Room Prefab stamping on the macro room grid.
    let mut chunk_prefab_counts: BTreeMap<ChunkCoord, u16> = BTreeMap::new();
    let gx_min = cmd.min_pos.x.div_euclid(MACRO_ROOM_STEP_X);
    let gx_max = cmd.max_pos.x.div_euclid(MACRO_ROOM_STEP_X);
    let gy_min = cmd.min_pos.y.div_euclid(MACRO_ROOM_STEP_Y);
    let gy_max = cmd.max_pos.y.div_euclid(MACRO_ROOM_STEP_Y);

    for gy in gy_min..=gy_max {
        let origin_y = gy * MACRO_ROOM_STEP_Y;
        for gx in gx_min..=gx_max {
            let origin_x = gx * MACRO_ROOM_STEP_X + 1;
            let origin_z = cmd.min_pos.z;

            let Some(biome) = select_biome(state, origin_x, origin_y) else {
                continue;
            };
            let Some(prefab) = pick_prefab_for_cell(state, biome, gx, gy) else {
                continue;
            };

            let end_x = origin_x + i32::from(prefab.width) - 1;
            let end_y = origin_y + i32::from(prefab.height) - 1;
            let end_z = origin_z + i32::from(prefab.depth) - 1;
            if origin_x < cmd.min_pos.x
                || end_x > cmd.max_pos.x
                || origin_y < cmd.min_pos.y
                || end_y > cmd.max_pos.y
                || origin_z < cmd.min_pos.z
                || end_z > cmd.max_pos.z
            {
                continue;
            }

            let origin_chunk = chunk_coord_for_voxel(VoxelPos::new(origin_x, origin_y, origin_z));
            if !target_chunks.contains(&origin_chunk) {
                continue;
            }

            for pv in &prefab.voxels {
                let pos = VoxelPos::new(
                    origin_x + pv.offset.x,
                    origin_y + pv.offset.y,
                    origin_z + pv.offset.z,
                );
                let chunk = chunk_coord_for_voxel(pos);
                if target_chunks.contains(&chunk) {
                    planned_voxels.insert(pos, pv.material);
                }
            }
            let count = chunk_prefab_counts.entry(origin_chunk).or_insert(0);
            *count = count.saturating_add(1);
        }
    }

    // Phase 3: Emit deterministic CoreCommand::SetVoxel writes and ChunkGeneratedEvents.
    let mut chunk_voxels_written: BTreeMap<ChunkCoord, u32> = BTreeMap::new();
    for (pos, material) in planned_voxels {
        let chunk = chunk_coord_for_voxel(pos);
        // Only emit non-air writes on fresh generation, or all writes when regenerating.
        if material != 0 || cmd.force_regenerate {
            state.suppress_self_voxel_events.insert(pos);
            out.push_command(CoreCommand::SetVoxel(SetVoxelCmd { pos, material }));
            let written = chunk_voxels_written.entry(chunk).or_insert(0);
            *written = written.saturating_add(1);
        }
    }

    for chunk in target_chunks {
        let primary_biome_id = chunk_biome_counts
            .get(&chunk)
            .and_then(|counts| {
                counts
                    .iter()
                    .max_by_key(|&(_, count)| *count)
                    .map(|(&id, _)| id)
            })
            .unwrap_or(BiomeId(0));
        let stratum = state
            .biomes
            .get(&primary_biome_id)
            .map(|b| b.stratum)
            .unwrap_or_else(|| StratumLayer::from_world_y(chunk.y * CHUNK_SIZE));
        let voxels_written = chunk_voxels_written.get(&chunk).copied().unwrap_or(0);
        let prefabs_stamped = chunk_prefab_counts.get(&chunk).copied().unwrap_or(0);

        state.generated_chunks.insert(
            chunk,
            GeneratedChunkRecord {
                primary_biome_id,
                stratum,
                voxels_written,
                prefabs_stamped,
            },
        );
        state.dirty_chunks.insert(chunk);
        state.dirty_summary = true;

        out.push_contract_event(&ChunkGeneratedEvent {
            chunk,
            seed: state.seed,
            primary_biome_id,
            stratum,
            voxels_written,
            prefabs_stamped,
        });
    }
}

/// Reveals 2.5D fog-of-war macro cells within `cmd.radius` voxels of `cmd.center`.
pub fn reveal_fog(state: &mut WorldgenState, cmd: RevealFogCmd, out: &mut TickOutput) {
    let radius = i32::from(cmd.radius).min(64);
    let cell_radius = (radius + FOG_CELL_SIZE - 1) / FOG_CELL_SIZE;
    let center_cell = FogCellCoord::from_voxel(cmd.center);

    let mut newly_by_chunk: BTreeMap<ChunkCoord, u32> = BTreeMap::new();
    let center_chunk_z = cmd.center.z.div_euclid(32);

    for dy in -cell_radius..=cell_radius {
        for dx in -cell_radius..=cell_radius {
            if dx * dx + dy * dy > cell_radius * cell_radius {
                continue;
            }
            let cell = FogCellCoord {
                cell_x: center_cell.cell_x + dx,
                cell_y: center_cell.cell_y + dy,
            };
            if state.revealed_fog_cells.insert(cell) {
                let (cx, cy) = cell.chunk_xy();
                let chunk = ChunkCoord::new(cx, cy, center_chunk_z);
                *newly_by_chunk.entry(chunk).or_insert(0) += 1;
            }
        }
    }

    if newly_by_chunk.is_empty() {
        return;
    }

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
}

/// Publishes dirty Tier 3 `TypedStore` summary and chunk metadata snapshots.
pub fn flush_store_snapshots(state: &mut WorldgenState, store: &mut dyn RawTypedStore) {
    if state.dirty_summary {
        let summary = WorldgenSummarySnapshot {
            seed: state.seed,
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

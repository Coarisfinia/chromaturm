//! Pure, deterministic 3D A* pathfinder operating over immutable COW `Arc<VoxelChunk>` snapshots.
//!
//! Strictly domain-agnostic: knows only voxel solidity (`material != 0`) and pure-data
//! [`PathCostProfile`] / [`PathShaftHint`] parameters.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

use chromaturm_slice_sdk::{ChunkCoord, PathCostProfile, VoxelPos};

use crate::voxel::{VoxelChunk, world_to_chunk_and_local};

/// Hard safety cap on A* node expansions per path request.
pub const MAX_ALLOWED_EXPANSIONS: u32 = 65_536;

/// Reads a voxel material from an immutable COW chunk snapshot (`0` = empty/air).
#[inline]
pub fn cow_grid_get(chunks: &BTreeMap<ChunkCoord, Arc<VoxelChunk>>, pos: VoxelPos) -> u16 {
    let (coord, (lx, ly, lz)) = world_to_chunk_and_local(pos);
    chunks.get(&coord).map_or(0, |chunk| chunk.get(lx, ly, lz))
}

#[inline]
fn vertical_step_cost(profile: &PathCostProfile, curr: VoxelPos, next_y: i32) -> Option<u32> {
    let going_up = next_y > curr.y;
    let lo_y = curr.y.min(next_y);
    let hi_y = curr.y.max(next_y);

    let mut best_cost = profile.climb_cost_milli.map(|c| c.max(1));

    for hint in &profile.shaft_hints {
        if hint.x != curr.x || hint.z != curr.z {
            continue;
        }
        if lo_y < hint.min_y || hi_y > hint.max_y {
            continue;
        }
        let dir_ok = if going_up {
            hint.allow_up
        } else {
            hint.allow_down
        };
        if !dir_ok {
            continue;
        }
        let shaft_cost = hint.vertical_cost_milli.max(1);
        best_cost = Some(best_cost.map_or(shaft_cost, |cur| cur.min(shaft_cost)));
    }

    best_cost
}

#[inline]
fn heuristic(pos: VoxelPos, goal: VoxelPos, min_horiz: u32, min_vert: u32) -> u32 {
    let dx = pos.x.abs_diff(goal.x);
    let dy = pos.y.abs_diff(goal.y);
    let dz = pos.z.abs_diff(goal.z);
    let horiz = dx.saturating_add(dz).saturating_mul(min_horiz);
    let vert = dy.saturating_mul(min_vert);
    horiz.saturating_add(vert)
}

/// Computes a deterministic shortest path from `start` to `goal` over an immutable COW chunk map.
///
/// Returns `Some(path)` including both `start` and `goal`, or `None` if `goal` is solid or
/// unreachable within `profile.max_expansions`.
pub fn find_path_on_cow_chunks(
    chunks: &BTreeMap<ChunkCoord, Arc<VoxelChunk>>,
    start: VoxelPos,
    goal: VoxelPos,
    profile: &PathCostProfile,
) -> Option<Vec<VoxelPos>> {
    if start == goal {
        return Some(vec![start]);
    }
    if cow_grid_get(chunks, goal) != 0 {
        return None;
    }

    let horiz_cost = profile.horizontal_cost_milli.max(1);
    let mut min_vert_cost = profile.climb_cost_milli.map_or(horiz_cost, |c| c.max(1));
    for hint in &profile.shaft_hints {
        min_vert_cost = min_vert_cost.min(hint.vertical_cost_milli.max(1));
    }
    let max_expansions = profile.max_expansions.clamp(1, MAX_ALLOWED_EXPANSIONS);

    // Deterministic tie-breaking via (f, g, y, x, z).
    type OpenNode = Reverse<(u32, u32, i32, i32, i32)>;
    let mut open: BinaryHeap<OpenNode> = BinaryHeap::new();
    let mut g_scores: BTreeMap<VoxelPos, u32> = BTreeMap::new();
    let mut came_from: BTreeMap<VoxelPos, VoxelPos> = BTreeMap::new();

    let h0 = heuristic(start, goal, horiz_cost, min_vert_cost);
    g_scores.insert(start, 0);
    open.push(Reverse((h0, 0, start.y, start.x, start.z)));

    let mut expansions: u32 = 0;

    while let Some(Reverse((_f, g, cy, cx, cz))) = open.pop() {
        let curr = VoxelPos::new(cx, cy, cz);
        if g_scores.get(&curr).copied().unwrap_or(u32::MAX) < g {
            continue;
        }
        if curr == goal {
            let mut path = Vec::new();
            let mut cursor = goal;
            path.push(cursor);
            while let Some(&prev) = came_from.get(&cursor) {
                cursor = prev;
                path.push(cursor);
                if cursor == start {
                    break;
                }
            }
            path.reverse();
            return Some(path);
        }

        expansions = expansions.saturating_add(1);
        if expansions > max_expansions {
            return None;
        }

        // 4 horizontal cardinal neighbors
        let horiz_neighbors = [
            VoxelPos::new(curr.x + 1, curr.y, curr.z),
            VoxelPos::new(curr.x - 1, curr.y, curr.z),
            VoxelPos::new(curr.x, curr.y, curr.z + 1),
            VoxelPos::new(curr.x, curr.y, curr.z - 1),
        ];
        for next in horiz_neighbors {
            if cow_grid_get(chunks, next) != 0 {
                continue;
            }
            let tentative_g = g.saturating_add(horiz_cost);
            if tentative_g < g_scores.get(&next).copied().unwrap_or(u32::MAX) {
                g_scores.insert(next, tentative_g);
                came_from.insert(next, curr);
                let f =
                    tentative_g.saturating_add(heuristic(next, goal, horiz_cost, min_vert_cost));
                open.push(Reverse((f, tentative_g, next.y, next.x, next.z)));
            }
        }

        // 2 vertical neighbors (up/down via shaft hint or free climb)
        for dy in [-1_i32, 1_i32] {
            let next_y = curr.y.saturating_add(dy);
            let next = VoxelPos::new(curr.x, next_y, curr.z);
            if cow_grid_get(chunks, next) != 0 {
                continue;
            }
            let Some(step_cost) = vertical_step_cost(profile, curr, next_y) else {
                continue;
            };
            let tentative_g = g.saturating_add(step_cost);
            if tentative_g < g_scores.get(&next).copied().unwrap_or(u32::MAX) {
                g_scores.insert(next, tentative_g);
                came_from.insert(next, curr);
                let f =
                    tentative_g.saturating_add(heuristic(next, goal, horiz_cost, min_vert_cost));
                open.push(Reverse((f, tentative_g, next.y, next.x, next.z)));
            }
        }
    }

    None
}

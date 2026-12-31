//! Thin Shell visual overlays appended to [`DynamicVoxelMesh`]:
//! - Selected pawn neon ground ring
//! - Interactive door open/closed visual frames & lock/clearance indicator strips
//! - 2.5D Fog-of-War holographic shroud over unrevealed macro cells
//!
//! Strictly presentation-only (reads immutable snapshots from `lib-door-contract` and
//! `lib-worldgen-contract`; zero gameplay logic in `core-shell`).

use chromaturm_core::{EntityId, VoxelMaterialId, VoxelPos};
use lib_door_contract::{DoorState, DoorsSummarySnapshot};
use lib_render_desc::{DEFAULT_MAT_FOG_SHROUD, DEFAULT_MAT_SELECTION_RING};
use lib_transit_contract::TransitSummarySnapshot;
use lib_worldgen_contract::{FOG_CELL_SIZE, FogVisibilitySnapshot};

use crate::render_consumer::RenderDeltaConsumer;

use super::PointLight;
use super::entities::{DynamicVoxelMesh, push_voxel_box};
use super::math::Vec3f;
use super::transit_overlays::append_foreground_transit_overlays;

/// Optional immutable visual overlay inputs supplied by the app/shell for rendering.
#[derive(Debug, Clone, Copy)]
pub struct SceneVisualOverlays<'a> {
    pub selected_pawn: Option<EntityId>,
    pub doors: Option<&'a DoorsSummarySnapshot>,
    pub fog_visibility: Option<&'a FogVisibilitySnapshot>,
    /// Inclusive voxel bounds `(min_pos, max_pos)` where unrevealed 2.5D fog shroud is drawn.
    pub fog_bounds: Option<(VoxelPos, VoxelPos)>,
    /// Foreground `+Z` cyberpunk boulevard & flying-car sky-lane traffic snapshot.
    pub transit: Option<&'a TransitSummarySnapshot>,
    pub door_frame_material: VoxelMaterialId,
    pub door_closed_glow_material: VoxelMaterialId,
    pub door_open_glow_material: VoxelMaterialId,
}

/// Appends selection ring, door state indicators, and 2.5D fog-of-war shroud boxes to `mesh`.
pub fn append_scene_overlays(
    mesh: &mut DynamicVoxelMesh,
    consumer: &RenderDeltaConsumer,
    alpha: f32,
    cutaway_y: i32,
    front_cutaway_z: Option<i32>,
    overlays: &SceneVisualOverlays<'_>,
) {
    let cutaway_limit = cutaway_y as f32 + 0.05;
    let front_z_limit = front_cutaway_z.map(|z| z as f32 + 0.95);

    // 1. Crisp neon cyan selection ring beneath the currently selected pawn.
    if let Some(pawn_id) = overlays.selected_pawn
        && let Some(renderable) = consumer.renderable(pawn_id)
    {
        let tf = consumer
            .interpolated_transform(pawn_id, alpha)
            .unwrap_or(renderable.curr_transform);
        let p = Vec3f::from(tf.position);
        if p.y <= cutaway_limit && front_z_limit.is_none_or(|z_lim| p.z <= z_lim) {
            let r = 0.56_f32;
            let t = 0.09_f32;
            let y0 = p.y + 0.02;
            let y1 = p.y + 0.11;
            // Front, back, left, right glowing neon bracket bars forming a crisp ring.
            push_voxel_box(
                mesh,
                Vec3f::new(p.x - r, y0, p.z + r - t),
                Vec3f::new(p.x + r, y1, p.z + r),
                DEFAULT_MAT_SELECTION_RING,
            );
            push_voxel_box(
                mesh,
                Vec3f::new(p.x - r, y0, p.z - r),
                Vec3f::new(p.x + r, y1, p.z - r + t),
                DEFAULT_MAT_SELECTION_RING,
            );
            push_voxel_box(
                mesh,
                Vec3f::new(p.x - r, y0, p.z - r + t),
                Vec3f::new(p.x - r + t, y1, p.z + r - t),
                DEFAULT_MAT_SELECTION_RING,
            );
            push_voxel_box(
                mesh,
                Vec3f::new(p.x + r - t, y0, p.z - r + t),
                Vec3f::new(p.x + r, y1, p.z + r - t),
                DEFAULT_MAT_SELECTION_RING,
            );
            mesh.lights.push(PointLight {
                position: Vec3f::new(p.x, p.y + 0.35, p.z + 0.25),
                color: Vec3f::new(0.06, 0.96, 1.0),
                intensity: 1.15,
                radius: 3.2,
            });
        }
    }

    // 2. Interactive door architectural frame, open/closed bulkhead & status beacon.
    if let Some(doors_snap) = overlays.doors {
        for door in &doors_snap.doors {
            let x0 = door.pos.x as f32;
            let y0 = door.pos.y as f32;
            let z0 = door.pos.z as f32;
            let h = f32::from(door.height_voxels.max(1));
            if y0 > cutaway_limit || front_z_limit.is_some_and(|z_lim| z0 > z_lim) {
                continue;
            }
            let status_mat = match door.state {
                DoorState::Closed => overlays.door_closed_glow_material,
                DoorState::Open => overlays.door_open_glow_material,
            };
            // Top lintel beam & glowing status strip visible in 2.5D cross-section.
            push_voxel_box(
                mesh,
                Vec3f::new(x0 - 0.08, y0 + h - 0.14, z0 - 0.22),
                Vec3f::new(x0 + 1.08, y0 + h + 0.18, z0 + 1.22),
                overlays.door_frame_material,
            );
            push_voxel_box(
                mesh,
                Vec3f::new(x0 - 0.12, y0 + h + 0.02, z0 + 0.10),
                Vec3f::new(x0 + 1.12, y0 + h + 0.22, z0 + 0.95),
                status_mat,
            );
            // Vertical neon lock/clearance bar along the door face.
            if door.state == DoorState::Closed {
                push_voxel_box(
                    mesh,
                    Vec3f::new(x0 - 0.06, y0 + 0.25, z0 + 0.35),
                    Vec3f::new(x0 + 1.06, y0 + h - 0.25, z0 + 0.65),
                    status_mat,
                );
            }
            let light_color = match door.state {
                DoorState::Closed => Vec3f::new(1.0, 0.36, 0.10),
                DoorState::Open => Vec3f::new(0.12, 0.98, 0.64),
            };
            mesh.lights.push(PointLight {
                position: Vec3f::new(x0 + 0.5, y0 + h * 0.65, z0 + 1.15),
                color: light_color,
                intensity: 1.45,
                radius: 5.5,
            });
        }
    }

    // 3. 2.5D Fog-of-War holographic shroud covering unrevealed macro cells.
    if let (Some(fog), Some((min_b, max_b))) = (overlays.fog_visibility, overlays.fog_bounds) {
        let min_cx = min_b.x.div_euclid(FOG_CELL_SIZE);
        let max_cx = max_b.x.div_euclid(FOG_CELL_SIZE);
        let min_cy = min_b.y.div_euclid(FOG_CELL_SIZE);
        let max_cy = max_b.y.div_euclid(FOG_CELL_SIZE);
        let shroud_z_max = front_cutaway_z.map_or(max_b.z as f32 + 1.0, |fz| {
            (fz as f32 + 0.88).min(max_b.z as f32 + 1.0)
        });
        let shroud_z_min = (shroud_z_max - 0.22).max(min_b.z as f32);

        for cy in min_cy..=max_cy {
            for cx in min_cx..=max_cx {
                let sample = VoxelPos::new(cx * FOG_CELL_SIZE, cy * FOG_CELL_SIZE, min_b.z);
                if fog.is_voxel_revealed(sample) {
                    continue;
                }
                let x0 = (cx * FOG_CELL_SIZE).max(min_b.x) as f32;
                let x1 = ((cx + 1) * FOG_CELL_SIZE).min(max_b.x + 1) as f32;
                let y0 = (cy * FOG_CELL_SIZE).max(min_b.y) as f32;
                let y1 = ((cy + 1) * FOG_CELL_SIZE).min(max_b.y + 1) as f32;
                if x1 <= x0 || y1 <= y0 || y0 > cutaway_limit {
                    continue;
                }
                push_voxel_box(
                    mesh,
                    Vec3f::new(x0, y0, shroud_z_min),
                    Vec3f::new(x1, y1.min(cutaway_limit), shroud_z_max),
                    DEFAULT_MAT_FOG_SHROUD,
                );
            }
        }
    }

    // 4. Foreground `+Z` cyberpunk boulevard & flying-car sky-lane traffic.
    if let Some(transit) = overlays.transit {
        append_foreground_transit_overlays(mesh, transit);
    }
}

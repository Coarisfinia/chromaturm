//! Pure screen-space raycasting & entity picking for the Thin Shell (`core-shell`).
//!
//! Strictly stateless input translation: converts screen-space left/right clicks into
//! typed Central Event Bus commands (`SelectPawnCmd`, `OrderDoorToggleCmd`) with zero
//! gameplay or fog-of-war logic in `core-shell`.

use std::ops::{Add, Sub};

use chromaturm_core::{CoreCommand, EntityId, TAG_ACTOR_PAWN};
use lib_door_contract::{DoorsSummarySnapshot, OrderDoorToggleCmd};
use lib_transit_contract::TAG_FOREGROUND_TRANSIT;
use lib_ui_contract::SelectPawnCmd;

use crate::render_consumer::RenderDeltaConsumer;

use super::Camera;
use super::math::Vec3f;

/// World-space 3D ray originating at the camera eye.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3f,
    pub direction: Vec3f,
}

impl Ray {
    /// Evaluates the point at distance `t` along this ray.
    pub fn at(self, t: f32) -> Vec3f {
        self.origin.add(self.direction.scale(t))
    }
}

/// World-space axis-aligned bounding box used for entity/door viewport picking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3f,
    pub max: Vec3f,
}

impl Aabb {
    pub const fn new(min: Vec3f, max: Vec3f) -> Self {
        Self { min, max }
    }

    /// Slab ray-AABB intersection returning the nearest positive hit distance `t >= 0.0`.
    pub fn intersect_ray(self, ray: Ray) -> Option<f32> {
        let mut t_min = 0.0_f32;
        let mut t_max = f32::INFINITY;

        for (orig, dir, bmin, bmax) in [
            (ray.origin.x, ray.direction.x, self.min.x, self.max.x),
            (ray.origin.y, ray.direction.y, self.min.y, self.max.y),
            (ray.origin.z, ray.direction.z, self.min.z, self.max.z),
        ] {
            if dir.abs() < 1e-7 {
                if orig < bmin || orig > bmax {
                    return None;
                }
            } else {
                let inv_d = 1.0 / dir;
                let mut t0 = (bmin - orig) * inv_d;
                let mut t1 = (bmax - orig) * inv_d;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                t_min = t_min.max(t0);
                t_max = t_max.min(t1);
                if t_max < t_min {
                    return None;
                }
            }
        }

        Some(t_min)
    }
}

/// Mouse button relevant to 2.5D viewport picking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportMouseButton {
    Left,
    Right,
}

/// High-level interactive category of a picked 2.5D entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickTargetKind {
    Pawn,
    Door,
}

/// Picked world entity along with its ray-hit distance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportPick {
    pub entity_id: EntityId,
    pub kind: PickTargetKind,
    pub distance: f32,
}

/// Candidate pickable bounding box in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickCandidate {
    pub entity_id: EntityId,
    pub kind: PickTargetKind,
    pub bounds: Aabb,
}

/// Computes a normalized world-space picking ray through pixel `(screen_x, screen_y)`
/// for a right-handed perspective [`Camera`] and viewport `(width, height)`.
pub fn screen_to_world_ray(
    camera: &Camera,
    screen_x: f32,
    screen_y: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> Ray {
    let w = viewport_width.max(1.0);
    let h = viewport_height.max(1.0);
    let aspect = w / h;

    // NDC x in [-1, 1] left->right; NDC y in [-1, 1] bottom->top.
    let ndc_x = (screen_x / w) * 2.0 - 1.0;
    let ndc_y = 1.0 - (screen_y / h) * 2.0;

    let forward = camera.target.sub(camera.position).normalize();
    let right = forward.cross(camera.up).normalize();
    let up = right.cross(forward).normalize();

    let half_tan = (camera.fov_y_degrees.to_radians() * 0.5).tan();
    let dir = forward
        .add(right.scale(ndc_x * aspect * half_tan))
        .add(up.scale(ndc_y * half_tan))
        .normalize();

    Ray {
        origin: camera.position,
        direction: dir,
    }
}

/// Picks the closest [`PickCandidate`] intersected by `ray`.
pub fn pick_closest_candidate(ray: Ray, candidates: &[PickCandidate]) -> Option<ViewportPick> {
    let mut best: Option<ViewportPick> = None;
    for candidate in candidates {
        if let Some(dist) = candidate.bounds.intersect_ray(ray) {
            let is_closer = best.is_none_or(|b| dist < b.distance);
            if is_closer {
                best = Some(ViewportPick {
                    entity_id: candidate.entity_id,
                    kind: candidate.kind,
                    distance: dist,
                });
            }
        }
    }
    best
}

/// Returns `true` if a renderable's tags mark it as strictly click-through foreground `+Z`
/// transit geometry (boulevard or flying-car vehicles must NEVER intercept `0`-plane picking).
pub fn is_foreground_click_through(tags: &[String]) -> bool {
    tags.iter().any(|t| t == TAG_FOREGROUND_TRANSIT)
}

/// Collects pickable pawns and interactive doors from `consumer` and `doors` and returns
/// the closest hit under `(screen_x, screen_y)`.
///
/// Foreground `+Z` transit vehicles and boulevard geometry are strictly click-through and
/// never generate [`PickCandidate`] entries.
pub fn pick_viewport_entity(
    camera: &Camera,
    viewport: (f32, f32),
    cursor: (f32, f32),
    consumer: &RenderDeltaConsumer,
    doors: Option<&DoorsSummarySnapshot>,
    alpha: f32,
) -> Option<ViewportPick> {
    let ray = screen_to_world_ray(camera, cursor.0, cursor.1, viewport.0, viewport.1);
    let cutaway_limit = consumer.cutaway_y() as f32 + 0.05;
    let front_z_limit = consumer.front_cutaway_z().map(|z| z as f32 + 0.95);
    let mut candidates = Vec::new();

    for (&entity_id, renderable) in consumer.renderables() {
        if is_foreground_click_through(&renderable.tags) {
            continue;
        }
        if renderable.tags.iter().any(|t| t == TAG_ACTOR_PAWN) {
            let pos = Vec3f::from(
                consumer
                    .interpolated_transform(entity_id, alpha)
                    .unwrap_or(renderable.curr_transform)
                    .position,
            );
            if pos.y > cutaway_limit || front_z_limit.is_some_and(|z_lim| pos.z > z_lim) {
                continue;
            }
            candidates.push(PickCandidate {
                entity_id,
                kind: PickTargetKind::Pawn,
                bounds: Aabb::new(
                    Vec3f::new(pos.x - 0.50, pos.y, pos.z - 0.45),
                    Vec3f::new(pos.x + 0.50, pos.y + 1.90, pos.z + 0.45),
                ),
            });
        }
    }

    if let Some(doors_snap) = doors {
        for door in &doors_snap.doors {
            if (door.pos.y as f32) > cutaway_limit
                || front_z_limit.is_some_and(|z_lim| (door.pos.z as f32) > z_lim)
            {
                continue;
            }
            let min = Vec3f::new(
                door.pos.x as f32 - 0.15,
                door.pos.y as f32,
                door.pos.z as f32 - 0.65,
            );
            let max = Vec3f::new(
                door.pos.x as f32 + 1.15,
                door.pos.y as f32 + f32::from(door.height_voxels.max(1)),
                door.pos.z as f32 + 1.65,
            );
            candidates.push(PickCandidate {
                entity_id: door.door_id,
                kind: PickTargetKind::Door,
                bounds: Aabb::new(min, max),
            });
        }
    }

    pick_closest_candidate(ray, &candidates)
}

/// Pure Thin Shell click translator:
/// - **Left-click on a pawn** -> `SelectPawnCmd { pawn: Some(pawn_id) }`
/// - **Right-click on a door** while a pawn is selected -> `OrderDoorToggleCmd::toggle(pawn, door)`
pub fn translate_viewport_click(
    button: ViewportMouseButton,
    pick: Option<ViewportPick>,
    selected_pawn: Option<EntityId>,
) -> Option<CoreCommand> {
    let hit = pick?;
    match (button, hit.kind) {
        (ViewportMouseButton::Left, PickTargetKind::Pawn) => {
            Some(CoreCommand::dispatch_contract(&SelectPawnCmd {
                pawn: Some(hit.entity_id),
            }))
        }
        (ViewportMouseButton::Right, PickTargetKind::Door) => {
            let pawn_id = selected_pawn?;
            Some(CoreCommand::dispatch_contract(&OrderDoorToggleCmd::toggle(
                pawn_id,
                hit.entity_id,
            )))
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "picking_tests.rs"]
mod tests;

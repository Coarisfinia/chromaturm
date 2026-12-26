//! Read-only [`WorldQuery`] host interface mirroring `interface world-query`
//! in `wit/core-protocol.wit` (Architecture Section 3, Tier 1).
//!
//! Slices query authoritative Core spatial, voxel, tag, and reservation state
//! directly instead of mirroring voxel grids or using element-ID substring hacks.

use crate::types::{EntityId, Transform, Vec3, VoxelMaterialId, VoxelPos};

/// Read-only view of authoritative Thin Core world state passed to [`crate::Slice::on_tick`].
pub trait WorldQuery {
    /// Returns the voxel material ID at `pos` (`0` = empty/air).
    fn get_voxel(&self, pos: VoxelPos) -> VoxelMaterialId;

    /// Returns the highest solid (`material != 0`) voxel `y` coordinate in column `(x, z)`, if any.
    fn column_top_y(&self, x: i32, z: i32) -> Option<i32>;

    /// Returns the live world-space [`Transform`] of `entity`, or `None` if despawned/unknown.
    fn entity_transform(&self, entity: EntityId) -> Option<Transform>;

    /// Returns `true` if `entity` is alive and its active element carries semantic `tag`.
    fn entity_has_tag(&self, entity: EntityId, tag: &str) -> bool;

    /// Returns all live entities carrying semantic `tag` in deterministic order.
    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId>;

    /// Returns all live entities whose position lies within `radius` world units of `center`
    /// in deterministic order.
    fn entities_in_radius(&self, center: Vec3, radius: f32) -> Vec<EntityId>;

    /// Returns the current claimant [`EntityId`] holding an active reservation lease on `target`,
    /// or `None` if `target` is unreserved (or its lease has expired).
    fn is_reserved(&self, target: EntityId) -> Option<EntityId>;
}

/// Empty no-op [`WorldQuery`] useful for isolated slice unit tests that do not inspect world state.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EmptyWorldQuery;

impl WorldQuery for EmptyWorldQuery {
    fn get_voxel(&self, _pos: VoxelPos) -> VoxelMaterialId {
        0
    }

    fn column_top_y(&self, _x: i32, _z: i32) -> Option<i32> {
        None
    }

    fn entity_transform(&self, _entity: EntityId) -> Option<Transform> {
        None
    }

    fn entity_has_tag(&self, _entity: EntityId, _tag: &str) -> bool {
        false
    }

    fn entities_with_tag(&self, _tag: &str) -> Vec<EntityId> {
        Vec::new()
    }

    fn entities_in_radius(&self, _center: Vec3, _radius: f32) -> Vec<EntityId> {
        Vec::new()
    }

    fn is_reserved(&self, _target: EntityId) -> Option<EntityId> {
        None
    }
}

//! Read-only [`WorldQuery`] host interface mirroring `interface world-query`
//! in `wit/core-protocol.wit` (Architecture Section 3, Tier 1).
//!
//! Slices query authoritative Core spatial, voxel, tag, and reservation state
//! directly instead of mirroring voxel grids or using element-ID substring hacks.

use crate::types::{ChunkCoord, EntityId, Transform, Vec3, VoxelMaterialId, VoxelPos};

/// Ordered semantic metadata of an element, even when no instance exists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementMetadata {
    pub naming_pool: Option<String>,
    pub tags: Vec<String>,
}

/// Name components contributed by mounted manifests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamingPool {
    pub prefixes: Vec<String>,
    pub roots: Vec<String>,
    pub suffixes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamingCatalog {
    pub bindings: std::collections::BTreeMap<String, String>,
    pub pools: std::collections::BTreeMap<String, NamingPool>,
}

/// Read-only view of authoritative Thin Core world state passed to [`crate::Slice::on_tick`].
pub trait WorldQuery {
    /// Metadata for the currently active element after fallback resolution.
    fn entity_metadata(&self, _entity: EntityId) -> ElementMetadata {
        ElementMetadata::default()
    }

    /// Registered metadata for an exact ID, including items without a live instance.
    fn element_metadata(&self, _id: &str) -> ElementMetadata {
        ElementMetadata::default()
    }
    fn naming_pool(&self, _name: &str) -> Option<NamingPool> {
        None
    }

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

    /// Live positions in input order. Optionally require an unobstructed column above the entity.
    fn positions(&self, ids: &[EntityId], open_sky: bool) -> Vec<(EntityId, Vec3)> {
        ids.iter()
            .filter_map(|&id| {
                let p = self.entity_transform(id)?.position;
                if open_sky
                    && self
                        .column_top_y(p.x.floor() as i32, p.z.floor() as i32)
                        .is_some_and(|y| y > p.y.floor() as i32)
                {
                    return None;
                }
                Some((id, p))
            })
            .collect()
    }
    /// Sorted unique live entities in the supplied chunk union.
    fn entities_in_chunks(&self, _chunks: &[ChunkCoord]) -> Vec<EntityId> {
        Vec::new()
    }

    /// A single host call, including the semantic filter.
    fn entities_in_radius_with_tag(&self, center: Vec3, radius: f32, tag: &str) -> Vec<EntityId> {
        self.entities_in_radius(center, radius)
            .into_iter()
            .filter(|&id| self.entity_has_tag(id, tag))
            .collect()
    }

    /// Cache token local to this world. Compare only for equality.
    fn chunk_version(&self, _chunk: ChunkCoord) -> u64 {
        0
    }

    /// Ignore the origin cell, include the destination. Invalid rays or more than
    /// 4096 voxel transitions fail closed.
    fn has_line_of_sight(&self, _from: Vec3, _to: Vec3) -> bool {
        false
    }

    /// Visible entities in an inclusive cone. The direction need not be normalized.
    /// The cutoff is the cosine of the half angle, in [-1,1]. Excludes the origin.
    fn entities_in_fov(
        &self,
        origin: Vec3,
        direction: Vec3,
        radius: f32,
        min_cos: f32,
    ) -> Vec<EntityId> {
        let [x, y, z] = [direction.x, direction.y, direction.z].map(f64::from);
        let length_squared = x * x + y * y + z * z;
        if !length_squared.is_finite() || length_squared == 0. || !(-1.0..=1.0).contains(&min_cos) {
            return vec![];
        }
        self.entities_in_radius(origin, radius)
            .into_iter()
            .filter(|&id| {
                let Some(t) = self.entity_transform(id) else {
                    return false;
                };
                let p = t.position;
                let dx = f64::from(p.x) - f64::from(origin.x);
                let dy = f64::from(p.y) - f64::from(origin.y);
                let dz = f64::from(p.z) - f64::from(origin.z);
                let distance_squared = dx * dx + dy * dy + dz * dz;
                let dot = dx * x + dy * y + dz * z;
                let cutoff = f64::from(min_cos);
                let limit = cutoff * cutoff * length_squared * distance_squared;
                // Squaring avoids rounding a pair of square roots. The inequality
                // reverses on the negative side of an obtuse cone.
                let inside = if cutoff >= 0. {
                    dot >= 0. && dot * dot >= limit
                } else {
                    dot >= 0. || dot * dot <= limit
                };
                distance_squared > 0. && inside && self.has_line_of_sight(origin, p)
            })
            .collect()
    }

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

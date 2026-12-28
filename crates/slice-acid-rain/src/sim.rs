use chromaturm_slice_sdk::{Vec3, WorldQuery};

/// Returns `true` if at least one solid voxel exists directly above `position` (`y' > entity_y`)
/// according to the authoritative Core [`WorldQuery`].
pub fn is_sheltered(query: &dyn WorldQuery, position: Vec3) -> bool {
    let vx = position.x.floor() as i32;
    let vy = position.y.floor() as i32;
    let vz = position.z.floor() as i32;
    query.column_top_y(vx, vz).is_some_and(|top_y| top_y > vy)
}

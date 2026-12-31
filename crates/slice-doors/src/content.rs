use crate::*;
use lib_render_desc::*;
pub(crate) fn register(registry: &mut VoxelPrefabRegistry) {
    let door = exterior_door_prefab();
    registry.register_element(ELEMENT_EXTERIOR_DOOR, door.clone());
    registry.register_tag("door", door);
}
fn exterior_door_prefab() -> VoxelPrefab {
    VoxelPrefab::new(vec![
        // Compact architectural jamb posts flanking the doorway (dynamic overlay renders live state).
        VoxelBoxSpec::fixed([-0.48, 0.0, -0.52], [0.48, 3.05, -0.36], MAT_DOOR_BULKHEAD),
        VoxelBoxSpec::fixed([-0.48, 0.0, 0.36], [0.48, 3.05, 0.52], MAT_DOOR_BULKHEAD),
    ])
}

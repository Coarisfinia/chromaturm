use lib_render_desc::{slots::*, *};
pub(crate) fn register(registry: &mut VoxelPrefabRegistry) {
    let bed = neon_bed_prefab();
    registry.register_element("slice_needs:neon_bed", bed.clone());
    registry.register_tag("bed", bed);
}
fn neon_bed_prefab() -> VoxelPrefab {
    VoxelPrefab::new(vec![
        VoxelBoxSpec::fixed([-0.52, 0.0, -0.88], [0.52, 0.24, 0.88], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.46, 0.04, -0.82], [0.54, 0.14, 0.82], MAT_NEON_MAGENTA),
        VoxelBoxSpec::fixed([-0.48, 0.24, -0.82], [0.48, 0.50, 0.82], MAT_NEON_CONCRETE),
        VoxelBoxSpec::fixed([-0.36, 0.50, -0.74], [0.36, 0.66, -0.40], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.52, 0.24, -0.92], [0.52, 0.96, -0.78], MAT_NEON_CYAN),
    ])
}

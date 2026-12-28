use chromaturm_slice_sdk::VoxelMaterialId;
use lib_render_desc::{MaterialDef, MaterialId, SurfacePattern};

/// Material IDs used by the vertical slice zero rooftop apartment scene.
pub const MAT_NEON_CONCRETE: VoxelMaterialId = 1;
pub const MAT_CATWALK_GRATE: VoxelMaterialId = 2;
pub const MAT_NEON_CYAN: VoxelMaterialId = 3;
pub const MAT_NEON_MAGENTA: VoxelMaterialId = 4;
pub const MAT_CHROME_STEEL: VoxelMaterialId = 5;
pub const MAT_NEON_AMBER: VoxelMaterialId = 6;

/// Returns data-driven [`MaterialDef`] descriptors owned by `slice-voxel-build`.
pub fn material_defs() -> Vec<(MaterialId, MaterialDef)> {
    vec![
        (
            MAT_NEON_CONCRETE,
            MaterialDef {
                albedo: [0.052, 0.064, 0.095],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.52,
                specular: 0.48,
                shininess: 42.0,
                pattern: SurfacePattern::WetConcrete,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_CATWALK_GRATE,
            MaterialDef {
                albedo: [0.095, 0.115, 0.155],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.22,
                specular: 0.78,
                shininess: 68.0,
                pattern: SurfacePattern::CatwalkGrate,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_NEON_CYAN,
            MaterialDef {
                albedo: [0.04, 0.85, 1.0],
                emissive_rgb: [0.04, 0.92, 1.0],
                emissive_strength: 3.0,
                roughness: 0.35,
                specular: 0.5,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.42,
            },
        ),
        (
            MAT_NEON_MAGENTA,
            MaterialDef {
                albedo: [1.0, 0.10, 0.66],
                emissive_rgb: [1.0, 0.10, 0.66],
                emissive_strength: 3.0,
                roughness: 0.35,
                specular: 0.5,
                shininess: 48.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.42,
            },
        ),
        (
            MAT_CHROME_STEEL,
            MaterialDef {
                albedo: [0.115, 0.140, 0.190],
                emissive_rgb: [0.0, 0.0, 0.0],
                emissive_strength: 0.0,
                roughness: 0.12,
                specular: 0.88,
                shininess: 84.0,
                pattern: SurfacePattern::BrushedSteel,
                neon_white_mix: 0.0,
            },
        ),
        (
            MAT_NEON_AMBER,
            MaterialDef {
                albedo: [1.0, 0.60, 0.10],
                emissive_rgb: [1.0, 0.54, 0.08],
                emissive_strength: 2.7,
                roughness: 0.45,
                specular: 0.45,
                shininess: 40.0,
                pattern: SurfacePattern::NeonTube,
                neon_white_mix: 0.42,
            },
        ),
    ]
}

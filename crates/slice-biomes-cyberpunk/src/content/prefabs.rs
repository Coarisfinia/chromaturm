//! 5 modular stylized-voxel cyberpunk room prefabs with back-wall windows and open doorways.

use chromaturm_slice_sdk::{VoxelMaterialId, VoxelPos};
use lib_worldgen_contract::{
    PrefabMarker, PrefabMarkerKind, PrefabVoxel, RoomPrefabDesc, define_prefab_tag,
};

use super::{MAT_AMBER, MAT_CATWALK, MAT_CHROME, MAT_CONCRETE, MAT_CYAN, MAT_MAGENTA};
use crate::SLICE_ID;

define_prefab_tag!(pub struct RipperdocClinic = "slice_biomes_cyberpunk:ripperdoc_clinic", const PREFAB_RIPPERDOC_CLINIC);
define_prefab_tag!(pub struct SunkenServerVaultRoom = "slice_biomes_cyberpunk:sunken_server_vault_room", const PREFAB_SUNKEN_SERVER_VAULT);
define_prefab_tag!(pub struct UndercitySubway = "slice_biomes_cyberpunk:undercity_subway", const PREFAB_UNDERCITY_SUBWAY);
define_prefab_tag!(pub struct StreetStorefront = "slice_biomes_cyberpunk:street_storefront", const PREFAB_STREET_STOREFRONT);
define_prefab_tag!(pub struct MaintenanceShaft = "slice_biomes_cyberpunk:maintenance_shaft", const PREFAB_MAINTENANCE_SHAFT);

/// Builds a hollow 2.5D room shell (`width x height x depth`) with floor, ceiling,
/// back wall with window opening, and side walls with open doorways (`y = 1..=2`).
fn build_hollow_room_voxels(
    width: u8,
    height: u8,
    depth: u8,
    wall_mat: VoxelMaterialId,
    floor_mat: VoxelMaterialId,
    trim_mat: VoxelMaterialId,
    has_back_window: bool,
) -> Vec<PrefabVoxel> {
    let w = i32::from(width);
    let h = i32::from(height);
    let d = i32::from(depth);
    let mut voxels = Vec::new();

    for y in 0..h {
        for x in 0..w {
            for z in 0..d {
                let is_floor = y == 0;
                let is_ceiling = y == h - 1;
                let is_back = z == 0;
                let is_side = x == 0 || x == w - 1;
                let is_doorway = is_side && (y == 1 || y == 2) && (z == d / 2 || z == d / 2 + 1);
                let is_window = has_back_window && is_back && y == 2 && x >= 2 && x <= w - 3;

                let mat = if is_floor {
                    floor_mat
                } else if is_ceiling {
                    if z == d - 1 && x >= 1 && x <= w - 2 {
                        trim_mat
                    } else {
                        wall_mat
                    }
                } else if is_window || is_doorway {
                    0
                } else if is_back || is_side {
                    wall_mat
                } else {
                    0
                };
                voxels.push(PrefabVoxel {
                    offset: VoxelPos::new(x, y, z),
                    material: mat,
                });
            }
        }
    }
    voxels
}

fn set_local(voxels: &mut Vec<PrefabVoxel>, x: i32, y: i32, z: i32, material: VoxelMaterialId) {
    let pos = VoxelPos::new(x, y, z);
    if let Some(existing) = voxels.iter_mut().find(|v| v.offset == pos) {
        existing.material = material;
    } else {
        voxels.push(PrefabVoxel {
            offset: pos,
            material,
        });
    }
}

/// Returns all 5 modular cyberpunk room prefabs (simple stylized voxel assemblies).
pub fn cyberpunk_prefabs() -> Vec<RoomPrefabDesc> {
    // 1. Abandoned Ripperdoc Clinic (8x5x5)
    let mut clinic_voxels =
        build_hollow_room_voxels(8, 5, 5, MAT_CONCRETE, MAT_CATWALK, MAT_CYAN, true);
    set_local(&mut clinic_voxels, 3, 1, 2, MAT_CHROME);
    set_local(&mut clinic_voxels, 4, 1, 2, MAT_CHROME);
    set_local(&mut clinic_voxels, 3, 3, 1, MAT_CYAN);
    set_local(&mut clinic_voxels, 4, 3, 1, MAT_CYAN);
    let ripperdoc_clinic = RoomPrefabDesc::for_key(
        PREFAB_RIPPERDOC_CLINIC,
        "Abandoned Ripperdoc Clinic",
        SLICE_ID,
        8,
        5,
        5,
    )
    .with_voxels(clinic_voxels)
    .with_markers(vec![
        PrefabMarker {
            offset: VoxelPos::new(4, 1, 2),
            kind: PrefabMarkerKind::LootCache,
        },
        PrefabMarker {
            offset: VoxelPos::new(4, 2, 0),
            kind: PrefabMarkerKind::BackWindow,
        },
        PrefabMarker {
            offset: VoxelPos::new(0, 1, 2),
            kind: PrefabMarkerKind::Doorway,
        },
    ]);

    // 2. Sunken Server Vault (8x5x5)
    let mut vault_voxels =
        build_hollow_room_voxels(8, 5, 5, MAT_CHROME, MAT_CATWALK, MAT_CYAN, false);
    for y in 1..=3 {
        set_local(&mut vault_voxels, 2, y, 1, MAT_CHROME);
        set_local(&mut vault_voxels, 5, y, 1, MAT_CHROME);
    }
    set_local(&mut vault_voxels, 2, 2, 2, MAT_CYAN);
    set_local(&mut vault_voxels, 5, 2, 2, MAT_CYAN);
    let sunken_server_vault = RoomPrefabDesc::for_key(
        PREFAB_SUNKEN_SERVER_VAULT,
        "Sunken Server Vault",
        SLICE_ID,
        8,
        5,
        5,
    )
    .with_voxels(vault_voxels)
    .with_markers(vec![
        PrefabMarker {
            offset: VoxelPos::new(2, 1, 2),
            kind: PrefabMarkerKind::PropTerminal,
        },
        PrefabMarker {
            offset: VoxelPos::new(5, 1, 2),
            kind: PrefabMarkerKind::LootCache,
        },
    ]);

    // 3. Undercity Subway Tunnel (8x5x5)
    let mut subway_voxels =
        build_hollow_room_voxels(8, 5, 5, MAT_CONCRETE, MAT_CATWALK, MAT_AMBER, true);
    for y in 1..=3 {
        for z in 1..=4 {
            set_local(&mut subway_voxels, 0, y, z, 0);
            set_local(&mut subway_voxels, 7, y, z, 0);
        }
    }
    set_local(&mut subway_voxels, 3, 3, 0, MAT_AMBER);
    set_local(&mut subway_voxels, 4, 3, 0, MAT_AMBER);
    let undercity_subway = RoomPrefabDesc::for_key(
        PREFAB_UNDERCITY_SUBWAY,
        "Undercity Subway Tunnel",
        SLICE_ID,
        8,
        5,
        5,
    )
    .with_voxels(subway_voxels)
    .with_markers(vec![
        PrefabMarker {
            offset: VoxelPos::new(0, 1, 2),
            kind: PrefabMarkerKind::Doorway,
        },
        PrefabMarker {
            offset: VoxelPos::new(7, 1, 2),
            kind: PrefabMarkerKind::Doorway,
        },
        PrefabMarker {
            offset: VoxelPos::new(4, 3, 1),
            kind: PrefabMarkerKind::VentShaft,
        },
    ]);

    // 4. Street Storefront (8x5x5)
    let mut store_voxels =
        build_hollow_room_voxels(8, 5, 5, MAT_CONCRETE, MAT_CATWALK, MAT_MAGENTA, true);
    set_local(&mut store_voxels, 2, 1, 2, MAT_CHROME);
    set_local(&mut store_voxels, 3, 1, 2, MAT_CHROME);
    set_local(&mut store_voxels, 4, 1, 2, MAT_AMBER);
    let street_storefront = RoomPrefabDesc::for_key(
        PREFAB_STREET_STOREFRONT,
        "Street Storefront",
        SLICE_ID,
        8,
        5,
        5,
    )
    .with_voxels(store_voxels)
    .with_markers(vec![
        PrefabMarker {
            offset: VoxelPos::new(5, 1, 2),
            kind: PrefabMarkerKind::VendingSlot,
        },
        PrefabMarker {
            offset: VoxelPos::new(4, 2, 0),
            kind: PrefabMarkerKind::BackWindow,
        },
    ]);

    // 5. Maintenance Shaft (6x5x5)
    let mut shaft_voxels =
        build_hollow_room_voxels(6, 5, 5, MAT_CHROME, MAT_CATWALK, MAT_AMBER, true);
    for y in 1..=3 {
        set_local(&mut shaft_voxels, 3, y, 1, MAT_CHROME);
    }
    set_local(&mut shaft_voxels, 2, 3, 0, MAT_AMBER);
    let maintenance_shaft = RoomPrefabDesc::for_key(
        PREFAB_MAINTENANCE_SHAFT,
        "Maintenance Shaft",
        SLICE_ID,
        6,
        5,
        5,
    )
    .with_voxels(shaft_voxels)
    .with_markers(vec![
        PrefabMarker {
            offset: VoxelPos::new(3, 2, 1),
            kind: PrefabMarkerKind::VentShaft,
        },
        PrefabMarker {
            offset: VoxelPos::new(2, 3, 1),
            kind: PrefabMarkerKind::LightFixture,
        },
    ]);

    vec![
        ripperdoc_clinic,
        sunken_server_vault,
        undercity_subway,
        street_storefront,
        maintenance_shaft,
    ]
}

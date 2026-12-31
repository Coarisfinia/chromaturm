//! Thin Shell foreground `+Z` cyberpunk boulevard & flying-car sky-lane overlays.
//!
//! Strictly presentation-only: consumes immutable [`TransitSummarySnapshot`] data from
//! `lib-transit-contract` and appends blocky voxel assemblies & neon headlights/taillights
//! to [`DynamicVoxelMesh`]. Never mutates gameplay state and never registers picking bounds
//! (all foreground `+Z` geometry is 100% click-through).

use lib_render_desc::{
    DEFAULT_MAT_BOULEVARD_ASPHALT, DEFAULT_MAT_BOULEVARD_CROSSWALK, DEFAULT_MAT_BOULEVARD_CURB,
    DEFAULT_MAT_BOULEVARD_LANE_GLOW, DEFAULT_MAT_TRANSIT_DELIVERY, DEFAULT_MAT_TRANSIT_GHOST,
    DEFAULT_MAT_TRANSIT_HEADLIGHT, DEFAULT_MAT_TRANSIT_MEGACORP, DEFAULT_MAT_TRANSIT_RAIDER,
    DEFAULT_MAT_TRANSIT_SHUTTLE, DEFAULT_MAT_TRANSIT_SPINNER, DEFAULT_MAT_TRANSIT_TAILLIGHT,
    MaterialId,
};
use lib_transit_contract::{
    ForegroundVehicleSnapshot, TransitSummarySnapshot, VehicleKind, VehiclePhase,
};

use super::PointLight;
use super::entities::{DynamicVoxelMesh, push_voxel_box};
use super::math::Vec3f;

/// Appends the `+Z` rain-slicked cyberpunk boulevard, crosswalks, glowing lane markings,
/// and foreground `+Z` ground/sky-lane vehicles with neon headlights & taillights to `mesh`.
pub fn append_foreground_transit_overlays(
    mesh: &mut DynamicVoxelMesh,
    transit: &TransitSummarySnapshot,
) {
    append_boulevard_strip(mesh, transit);

    for vehicle in &transit.vehicles {
        append_foreground_vehicle(mesh, vehicle);
    }
}

fn append_boulevard_strip(mesh: &mut DynamicVoxelMesh, transit: &TransitSummarySnapshot) {
    let x0 = transit.boulevard_min_x.max(-4.0);
    let x1 = transit.boulevard_max_x.min(38.0);
    let y_surface = transit.boulevard_y;
    let z_center = transit.boulevard_z;
    let z_min = z_center - 1.35;
    let z_max = z_center + 1.35;

    // Rain-slicked dark asphalt road deck along +Z in front of all towers.
    push_voxel_box(
        mesh,
        Vec3f::new(x0, y_surface - 0.35, z_min),
        Vec3f::new(x1, y_surface, z_max),
        DEFAULT_MAT_BOULEVARD_ASPHALT,
    );

    // Raised brushed-steel curb lips bordering the tower sidewalk and outer boulevard edge.
    push_voxel_box(
        mesh,
        Vec3f::new(x0, y_surface, z_min - 0.18),
        Vec3f::new(x1, y_surface + 0.16, z_min + 0.08),
        DEFAULT_MAT_BOULEVARD_CURB,
    );
    push_voxel_box(
        mesh,
        Vec3f::new(x0, y_surface, z_max - 0.08),
        Vec3f::new(x1, y_surface + 0.16, z_max + 0.18),
        DEFAULT_MAT_BOULEVARD_CURB,
    );

    // Glowing amber dashed lane divider markings down the center of the boulevard.
    let mut dash_x = x0 + 0.5;
    while dash_x + 1.4 <= x1 {
        push_voxel_box(
            mesh,
            Vec3f::new(dash_x, y_surface + 0.01, z_center - 0.07),
            Vec3f::new(dash_x + 1.35, y_surface + 0.07, z_center + 0.07),
            DEFAULT_MAT_BOULEVARD_LANE_GLOW,
        );
        dash_x += 3.0;
    }

    // Illuminated cyan zebra crosswalk directly outside the ground-floor tower exit door.
    let crosswalk_x0 = 20.6_f32;
    let crosswalk_x1 = 22.8_f32;
    for stripe in 0..5 {
        let sz0 = z_min + 0.22 + (stripe as f32) * 0.48;
        let sz1 = sz0 + 0.24;
        push_voxel_box(
            mesh,
            Vec3f::new(crosswalk_x0, y_surface + 0.015, sz0),
            Vec3f::new(crosswalk_x1, y_surface + 0.065, sz1),
            DEFAULT_MAT_BOULEVARD_CROSSWALK,
        );
    }

    // Subtle boulevard street-reflection accent light near the exit crosswalk.
    mesh.lights.push(PointLight {
        position: Vec3f::new(21.7, y_surface + 0.85, z_center),
        color: Vec3f::new(0.14, 0.86, 1.0),
        intensity: 1.05,
        radius: 6.5,
    });
}

fn chassis_material(kind: VehicleKind, is_faded: bool) -> MaterialId {
    if is_faded {
        return DEFAULT_MAT_TRANSIT_GHOST;
    }
    match kind {
        VehicleKind::AmbientSpinner => DEFAULT_MAT_TRANSIT_SPINNER,
        VehicleKind::DeliveryVan => DEFAULT_MAT_TRANSIT_DELIVERY,
        VehicleKind::GangTruck | VehicleKind::RaiderHoverVan => DEFAULT_MAT_TRANSIT_RAIDER,
        VehicleKind::MegacorpDrone | VehicleKind::RestockCourier => DEFAULT_MAT_TRANSIT_MEGACORP,
        VehicleKind::InterTowerShuttle => DEFAULT_MAT_TRANSIT_SHUTTLE,
    }
}

fn vehicle_dimensions(kind: VehicleKind) -> (f32, f32, f32) {
    // Returns (half_length_x, height_y, half_width_z)
    match kind {
        VehicleKind::AmbientSpinner => (1.05, 0.62, 0.46),
        VehicleKind::DeliveryVan => (1.35, 0.96, 0.52),
        VehicleKind::GangTruck => (1.50, 1.08, 0.56),
        VehicleKind::RaiderHoverVan => (1.35, 0.88, 0.52),
        VehicleKind::MegacorpDrone => (0.88, 0.58, 0.42),
        VehicleKind::RestockCourier => (1.15, 0.72, 0.46),
        VehicleKind::InterTowerShuttle => (1.45, 0.84, 0.54),
    }
}

fn append_foreground_vehicle(mesh: &mut DynamicVoxelMesh, veh: &ForegroundVehicleSnapshot) {
    let is_faded = veh.depth_fade_alpha < 0.99;
    let body_mat = chassis_material(veh.kind, is_faded);
    let accent_mat = if is_faded {
        DEFAULT_MAT_TRANSIT_GHOST
    } else {
        DEFAULT_MAT_BOULEVARD_CURB
    };
    let (half_l, height, half_w) = vehicle_dimensions(veh.kind);

    let cx = veh.pos[0];
    let base_y = veh.pos[1]
        + if veh.kind.is_ground_vehicle() {
            0.16
        } else {
            0.0
        };
    let cz = veh.pos[2];
    let dir = if veh.vel_x < 0.0 { -1.0_f32 } else { 1.0_f32 };

    // Main lower chassis hull.
    push_voxel_box(
        mesh,
        Vec3f::new(cx - half_l, base_y, cz - half_w),
        Vec3f::new(cx + half_l, base_y + height * 0.58, cz + half_w),
        body_mat,
    );

    // Upper cabin / canopy deck.
    let cab_min_x = cx - half_l * 0.58;
    let cab_max_x = cx + half_l * 0.52;
    push_voxel_box(
        mesh,
        Vec3f::new(cab_min_x, base_y + height * 0.56, cz - half_w * 0.84),
        Vec3f::new(cab_max_x, base_y + height, cz + half_w * 0.84),
        body_mat,
    );

    // Ground wheels or hover-thruster pods beneath chassis.
    if veh.kind.is_ground_vehicle() {
        for wheel_x in [cx - half_l * 0.62, cx + half_l * 0.62] {
            push_voxel_box(
                mesh,
                Vec3f::new(wheel_x - 0.24, veh.pos[1], cz - half_w * 0.96),
                Vec3f::new(wheel_x + 0.24, base_y + 0.08, cz + half_w * 0.96),
                accent_mat,
            );
        }
    } else {
        // Glowing hover-thruster pads for flying cars / drones / shuttles.
        let thruster_mat = if is_faded {
            DEFAULT_MAT_TRANSIT_GHOST
        } else {
            DEFAULT_MAT_BOULEVARD_CROSSWALK
        };
        for pod_x in [cx - half_l * 0.55, cx + half_l * 0.55] {
            push_voxel_box(
                mesh,
                Vec3f::new(pod_x - 0.22, base_y - 0.12, cz - half_w * 0.72),
                Vec3f::new(pod_x + 0.22, base_y, cz + half_w * 0.72),
                thruster_mat,
            );
        }
    }

    // Neon headlights (front in travel direction) & crimson taillights (rear).
    let front_x = cx + dir * (half_l + 0.04);
    let rear_x = cx - dir * (half_l + 0.04);
    let light_y0 = base_y + height * 0.18;
    let light_y1 = base_y + height * 0.42;

    push_voxel_box(
        mesh,
        Vec3f::new(front_x - 0.06, light_y0, cz - half_w * 0.75),
        Vec3f::new(front_x + 0.06, light_y1, cz + half_w * 0.75),
        DEFAULT_MAT_TRANSIT_HEADLIGHT,
    );
    push_voxel_box(
        mesh,
        Vec3f::new(rear_x - 0.06, light_y0, cz - half_w * 0.75),
        Vec3f::new(rear_x + 0.06, light_y1, cz + half_w * 0.75),
        DEFAULT_MAT_TRANSIT_TAILLIGHT,
    );

    // Dynamic neon headlight & taillight beams cutting through the acid rain.
    let alpha_scale = veh.depth_fade_alpha.clamp(0.25, 1.0);
    let beam_boost = if veh.phase == VehiclePhase::Disembarking {
        1.25
    } else {
        1.0
    };
    mesh.lights.push(PointLight {
        position: Vec3f::new(front_x + dir * 0.65, light_y0 + 0.15, cz),
        color: Vec3f::new(0.68, 0.94, 1.0),
        intensity: 1.35 * alpha_scale * beam_boost,
        radius: 5.5,
    });
    mesh.lights.push(PointLight {
        position: Vec3f::new(rear_x - dir * 0.45, light_y0 + 0.15, cz),
        color: Vec3f::new(1.0, 0.10, 0.18),
        intensity: 0.95 * alpha_scale,
        radius: 4.0,
    });
}

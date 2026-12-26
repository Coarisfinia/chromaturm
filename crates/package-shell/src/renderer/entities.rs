//! Simple blocky voxel assemblies for live `RenderDeltaConsumer` entities and spark bursts.
//!
//! Strictly follows the project's simple-voxel-shapes rule: every entity and VFX placeholder
//! is assembled purely from axis-aligned voxel boxes (detailed `.glb` assets are tracked in
//! `docs/asset-todos.md`).

use std::ops::Add;

use chromaturm_core::{
    CHUNK_SIZE, ExpressionId, SparkEffectEvent, VoxelGrid, VoxelMaterialId, VoxelPos,
};
use slice_acid_rain::{WeatherPhase, WeatherState};
use slice_voxel_build::{
    MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE, MAT_NEON_CYAN, MAT_NEON_MAGENTA,
};

use crate::render_consumer::RenderDeltaConsumer;

use super::math::Vec3f;
use super::mesher::VoxelVertex;
use super::{MAT_ACID_GREEN, MAT_ACID_RAIN_STREAK, MAT_NEON_RED, MAT_SPARK_WHITE, PointLight};

/// Dynamic voxel-box mesh built per frame from `RenderDeltaConsumer` entities, sparks, and weather.
#[derive(Debug, Clone, Default)]
pub struct DynamicVoxelMesh {
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
    pub lights: Vec<PointLight>,
    pub entity_count: usize,
    pub spark_count: usize,
    pub rain_streak_count: usize,
}

impl DynamicVoxelMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Builds blocky voxel assemblies for every live renderable entity (interpolated at `alpha`)
/// and active `RenderDelta::spark_effects`, respecting `cutaway_y`.
pub fn build_dynamic_voxel_mesh(
    consumer: &RenderDeltaConsumer,
    alpha: f32,
    cutaway_y: i32,
) -> DynamicVoxelMesh {
    build_dynamic_voxel_mesh_with_weather(consumer, alpha, cutaway_y, None, None)
}

/// Builds blocky voxel assemblies for live entities, spark bursts, and weather-driven
/// roof-aware acid-rain streaks (`slice-acid-rain`), strictly using simple voxel boxes.
pub fn build_dynamic_voxel_mesh_with_weather(
    consumer: &RenderDeltaConsumer,
    alpha: f32,
    cutaway_y: i32,
    grid: Option<&VoxelGrid>,
    weather: Option<WeatherState>,
) -> DynamicVoxelMesh {
    let mut mesh = DynamicVoxelMesh::default();
    let cutaway_limit = cutaway_y as f32 + 0.05;

    for (&entity_id, renderable) in consumer.renderables() {
        let transform = consumer
            .interpolated_transform(entity_id, alpha)
            .unwrap_or(renderable.curr_transform);
        let pos = Vec3f::from(transform.position);

        // Hide upper-level entities cleanly when above the active floor cutaway plane.
        if pos.y > cutaway_limit {
            continue;
        }

        mesh.entity_count += 1;
        let id = renderable.active_element_id.as_str();

        if id.contains("synth_noodle_vender") || id.contains("vender") {
            append_vending_machine(&mut mesh, pos);
        } else if id.contains("runner_pawn") || id.contains("actor_pawn") || id.contains("pawn") {
            append_runner_pawn(&mut mesh, pos, renderable.expression);
        } else if id.contains("neon_bed") || id.contains("bed") {
            append_neon_bed(&mut mesh, pos);
        } else if id.contains("rain_collector") {
            append_rain_collector(&mut mesh, pos);
        } else if id.contains("acid_puddle") {
            append_acid_puddle(&mut mesh, pos);
        } else if id.contains("terminal") || id.contains("electronic") || id.contains("outdoor_gear")
        {
            append_rooftop_terminal(&mut mesh, pos);
        } else {
            append_generic_voxel_prop(&mut mesh, pos);
        }
    }

    for spark in consumer.recent_sparks() {
        let pos = Vec3f::from(spark.position);
        if pos.y > cutaway_limit {
            continue;
        }
        mesh.spark_count += 1;
        append_spark_burst(&mut mesh, pos, spark);
    }

    if let (Some(voxel_grid), Some(weather_state)) = (grid, weather)
        && weather_state.phase != WeatherPhase::Clear
    {
        append_acid_rain_streaks(&mut mesh, voxel_grid, weather_state, cutaway_y);
    }

    mesh
}

/// Maps a colonist's [`ExpressionId`] to its glowing blocky visor material.
pub fn visor_material_for_expression(expression: ExpressionId) -> VoxelMaterialId {
    match expression {
        ExpressionId::Neutral | ExpressionId::Happy => MAT_NEON_CYAN,
        ExpressionId::Annoyed | ExpressionId::CyberpsychosisTwitch => MAT_NEON_RED,
        ExpressionId::Caffeinated => MAT_NEON_MAGENTA,
        ExpressionId::Exhausted => MAT_NEON_AMBER,
    }
}

fn visor_light_color(expression: ExpressionId) -> Vec3f {
    match expression {
        ExpressionId::Neutral | ExpressionId::Happy => Vec3f::new(0.06, 0.90, 1.0),
        ExpressionId::Annoyed | ExpressionId::CyberpsychosisTwitch => Vec3f::new(1.0, 0.16, 0.10),
        ExpressionId::Caffeinated => Vec3f::new(1.0, 0.12, 0.68),
        ExpressionId::Exhausted => Vec3f::new(1.0, 0.58, 0.12),
    }
}

/// Simple blocky voxel kiosk for `slice_faulty_vending:synth_noodle_vender`.
fn append_vending_machine(mesh: &mut DynamicVoxelMesh, base: Vec3f) {
    // Steel base plinth.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.48, 0.0, -0.40)),
        base.add(Vec3f::new(0.48, 0.18, 0.42)),
        MAT_CHROME_STEEL,
    );
    // Main dark chassis body.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.44, 0.18, -0.38)),
        base.add(Vec3f::new(0.44, 1.72, 0.34)),
        MAT_NEON_CONCRETE,
    );
    // Side brushed-steel frame rails.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.50, 0.16, -0.40)),
        base.add(Vec3f::new(-0.40, 1.92, 0.38)),
        MAT_CHROME_STEEL,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(0.40, 0.16, -0.40)),
        base.add(Vec3f::new(0.50, 1.92, 0.38)),
        MAT_CHROME_STEEL,
    );
    // Top glowing magenta marquee header.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.44, 1.72, -0.36)),
        base.add(Vec3f::new(0.44, 2.02, 0.42)),
        MAT_NEON_MAGENTA,
    );
    // Front glowing cyan noodle-display glass block (+Z front).
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.34, 0.88, 0.32)),
        base.add(Vec3f::new(0.34, 1.60, 0.42)),
        MAT_NEON_CYAN,
    );
    // Lower amber dispense slot trim.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.24, 0.34, 0.32)),
        base.add(Vec3f::new(0.24, 0.56, 0.40)),
        MAT_NEON_AMBER,
    );

    mesh.lights.push(PointLight {
        position: base.add(Vec3f::new(0.0, 1.4, 0.95)),
        color: Vec3f::new(0.10, 0.88, 1.0),
        intensity: 1.45,
        radius: 5.5,
    });
}

/// Simple blocky voxel humanoid assembly for `slice_movement:runner_pawn`.
fn append_runner_pawn(mesh: &mut DynamicVoxelMesh, base: Vec3f, expression: ExpressionId) {
    let visor_mat = visor_material_for_expression(expression);

    // Blocky boots & legs.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.22, 0.0, -0.14)),
        base.add(Vec3f::new(-0.04, 0.66, 0.14)),
        MAT_NEON_CONCRETE,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(0.04, 0.0, -0.14)),
        base.add(Vec3f::new(0.22, 0.66, 0.14)),
        MAT_NEON_CONCRETE,
    );
    // Blocky cyberpunk jacket torso.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.28, 0.66, -0.18)),
        base.add(Vec3f::new(0.28, 1.28, 0.18)),
        MAT_CHROME_STEEL,
    );
    // Jacket collar/trim bar reflecting runner status.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.26, 1.16, -0.20)),
        base.add(Vec3f::new(0.26, 1.26, 0.20)),
        visor_mat,
    );
    // Blocky left & right arms.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.42, 0.72, -0.12)),
        base.add(Vec3f::new(-0.28, 1.24, 0.12)),
        MAT_NEON_CONCRETE,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(0.28, 0.72, -0.12)),
        base.add(Vec3f::new(0.42, 1.24, 0.12)),
        MAT_NEON_CONCRETE,
    );
    // Blocky head cube.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.20, 1.30, -0.18)),
        base.add(Vec3f::new(0.20, 1.72, 0.18)),
        MAT_CHROME_STEEL,
    );
    // Glowing wrap-around expression visor block (clearly visible from every 3/4 angle).
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.23, 1.44, -0.22)),
        base.add(Vec3f::new(0.23, 1.58, 0.22)),
        visor_mat,
    );

    // For Annoyed/reactive states, add a crisp floating blocky exclamation/alert pip above head.
    if matches!(
        expression,
        ExpressionId::Annoyed | ExpressionId::CyberpsychosisTwitch
    ) {
        push_voxel_box(
            mesh,
            base.add(Vec3f::new(-0.07, 1.94, -0.07)),
            base.add(Vec3f::new(0.07, 2.08, 0.07)),
            MAT_NEON_RED,
        );
        push_voxel_box(
            mesh,
            base.add(Vec3f::new(-0.07, 2.14, -0.07)),
            base.add(Vec3f::new(0.07, 2.44, 0.07)),
            MAT_NEON_RED,
        );
    }

    mesh.lights.push(PointLight {
        position: base.add(Vec3f::new(0.0, 1.65, 0.35)),
        color: visor_light_color(expression),
        intensity: 1.05,
        radius: 4.0,
    });
}

/// Simple blocky voxel bed assembly for `slice_needs:neon_bed`.
fn append_neon_bed(mesh: &mut DynamicVoxelMesh, base: Vec3f) {
    // Dark steel frame base.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.52, 0.0, -0.88)),
        base.add(Vec3f::new(0.52, 0.24, 0.88)),
        MAT_CHROME_STEEL,
    );
    // Under-bed magenta glow strip.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.46, 0.04, -0.82)),
        base.add(Vec3f::new(0.54, 0.14, 0.82)),
        MAT_NEON_MAGENTA,
    );
    // Blocky mattress slab.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.48, 0.24, -0.82)),
        base.add(Vec3f::new(0.48, 0.50, 0.82)),
        MAT_NEON_CONCRETE,
    );
    // Pillow block.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.36, 0.50, -0.74)),
        base.add(Vec3f::new(0.36, 0.66, -0.40)),
        MAT_CHROME_STEEL,
    );
    // Glowing cyan headboard bar.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.52, 0.24, -0.92)),
        base.add(Vec3f::new(0.52, 0.96, -0.78)),
        MAT_NEON_CYAN,
    );
}

/// Fallback simple blocky voxel crate for any unspecialized element ID.
fn append_generic_voxel_prop(mesh: &mut DynamicVoxelMesh, base: Vec3f) {
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.40, 0.0, -0.40)),
        base.add(Vec3f::new(0.40, 0.80, 0.40)),
        MAT_CHROME_STEEL,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.18, 0.80, -0.18)),
        base.add(Vec3f::new(0.18, 0.96, 0.18)),
        MAT_NEON_AMBER,
    );
}

/// Simple blocky voxel rainwater collector tank for `slice_acid_rain:rain_collector`.
fn append_rain_collector(mesh: &mut DynamicVoxelMesh, base: Vec3f) {
    // Dark steel catchment base & corner struts.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.46, 0.0, -0.46)),
        base.add(Vec3f::new(0.46, 0.20, 0.46)),
        MAT_CHROME_STEEL,
    );
    // Glowing acid-green collected liquid tank core.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.34, 0.20, -0.34)),
        base.add(Vec3f::new(0.34, 0.92, 0.34)),
        MAT_ACID_GREEN,
    );
    // Top steel funnel rim blocks.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.48, 0.92, -0.48)),
        base.add(Vec3f::new(0.48, 1.08, -0.34)),
        MAT_CHROME_STEEL,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.48, 0.92, 0.34)),
        base.add(Vec3f::new(0.48, 1.08, 0.48)),
        MAT_CHROME_STEEL,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.48, 0.92, -0.34)),
        base.add(Vec3f::new(-0.34, 1.08, 0.34)),
        MAT_CHROME_STEEL,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(0.34, 0.92, -0.34)),
        base.add(Vec3f::new(0.48, 1.08, 0.34)),
        MAT_CHROME_STEEL,
    );

    mesh.lights.push(PointLight {
        position: base.add(Vec3f::new(0.0, 1.15, 0.0)),
        color: Vec3f::new(0.18, 1.0, 0.40),
        intensity: 1.5,
        radius: 5.5,
    });
}

/// Simple blocky glowing acid puddle slab for `slice_acid_rain:acid_puddle`.
fn append_acid_puddle(mesh: &mut DynamicVoxelMesh, base: Vec3f) {
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.55, 0.0, -0.42)),
        base.add(Vec3f::new(0.55, 0.07, 0.42)),
        MAT_ACID_GREEN,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.32, 0.0, 0.42)),
        base.add(Vec3f::new(0.28, 0.06, 0.62)),
        MAT_ACID_GREEN,
    );

    mesh.lights.push(PointLight {
        position: base.add(Vec3f::new(0.0, 0.45, 0.0)),
        color: Vec3f::new(0.16, 1.0, 0.36),
        intensity: 1.15,
        radius: 4.5,
    });
}

/// Simple blocky rooftop relay terminal for exposed outdoor electronics (`AcidRainSlice` sparks).
fn append_rooftop_terminal(mesh: &mut DynamicVoxelMesh, base: Vec3f) {
    // Steel pedestal & dark server chassis.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.44, 0.0, -0.36)),
        base.add(Vec3f::new(0.44, 0.20, 0.38)),
        MAT_CHROME_STEEL,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.40, 0.20, -0.32)),
        base.add(Vec3f::new(0.40, 1.42, 0.30)),
        MAT_NEON_CONCRETE,
    );
    // Steel roof cap & antenna post.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.44, 1.42, -0.36)),
        base.add(Vec3f::new(0.44, 1.56, 0.34)),
        MAT_CHROME_STEEL,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(0.22, 1.56, -0.10)),
        base.add(Vec3f::new(0.34, 1.98, 0.02)),
        MAT_CHROME_STEEL,
    );
    // Front glowing cyan telemetry display & amber warning strip.
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.30, 0.78, 0.28)),
        base.add(Vec3f::new(0.30, 1.28, 0.36)),
        MAT_NEON_CYAN,
    );
    push_voxel_box(
        mesh,
        base.add(Vec3f::new(-0.26, 0.42, 0.28)),
        base.add(Vec3f::new(0.26, 0.56, 0.35)),
        MAT_NEON_AMBER,
    );
}

/// Emits deterministic falling simple blocky voxel rain streaks & exposed-surface splash pips
/// strictly above the highest solid voxel in each column so rain never clips into sheltered rooms.
fn append_acid_rain_streaks(
    mesh: &mut DynamicVoxelMesh,
    grid: &VoxelGrid,
    weather: WeatherState,
    cutaway_y: i32,
) {
    let intensity = weather.intensity.clamp(0.2, 1.0);
    let is_downpour = weather.phase == WeatherPhase::AcidDownpour;
    let streak_layers = if is_downpour { 2 } else { 1 };
    // Always scan real world roof height (not capped by `cutaway_y`) so a hidden upper roof
    // still shelters interior rooms beneath it during cutaway inspection.
    let roof_scan_max_y = CHUNK_SIZE as i32 - 1;
    let cutaway_ceiling = cutaway_y as f32 + 1.0;
    let splash_cutaway_limit = cutaway_y as f32 + 0.05;

    // Deterministic grid across the rooftop footprint + immediate outer air perimeter.
    for gx in -1_i32..=11 {
        for gz in -1_i32..=11 {
            // Keep the corner antenna beacon column uncluttered for clean silhouette framing.
            if gx <= 0 && gz <= 0 {
                continue;
            }
            let h = rain_hash(gx, gz, weather.ticks_in_phase);
            // Keep density crisp & atmospheric without obscuring characters or signage.
            let threshold = if is_downpour { 0.64 } else { 0.80 };
            if h < threshold {
                continue;
            }

            let top_solid_y = highest_solid_y_in_column(grid, gx, gz, roof_scan_max_y);
            let floor_surface_y = top_solid_y.map_or(0.0, |y| (y + 1) as f32);

            let jitter_x = rain_hash(gx * 13 + 7, gz * 17 + 3, 1) * 0.72 + 0.14;
            let jitter_z = rain_hash(gx * 19 + 5, gz * 23 + 11, 2) * 0.72 + 0.14;
            let rx = gx as f32 + jitter_x;
            let rz = gz as f32 + jitter_z;

            // Place a tiny glowing acid-green voxel splash pip only when the exposed surface
            // itself is at or below the active cutaway plane.
            if top_solid_y.is_some()
                && h > 0.74
                && floor_surface_y <= splash_cutaway_limit
                && floor_surface_y + 0.07 <= cutaway_ceiling
            {
                push_voxel_box(
                    mesh,
                    Vec3f::new(rx - 0.055, floor_surface_y, rz - 0.055),
                    Vec3f::new(rx + 0.055, floor_surface_y + 0.07, rz + 0.055),
                    MAT_ACID_GREEN,
                );
            }

            for layer in 0..streak_layers {
                let h_y = rain_hash(
                    gx * 31 + layer * 11,
                    gz * 29 + layer * 7,
                    weather.ticks_in_phase + 5,
                );
                let length = 0.58 + h_y * 0.58 * intensity;
                let base_y = floor_surface_y + 0.45 + (layer as f32) * 2.8 + h_y * 2.5;
                let top_y = (base_y + length).min(cutaway_ceiling).min(11.2);
                if top_y - base_y < 0.12 {
                    continue;
                }
                let half_w = if is_downpour { 0.025 } else { 0.020 };
                let mat = if h_y > 0.50 {
                    MAT_ACID_RAIN_STREAK
                } else {
                    MAT_ACID_GREEN
                };

                push_voxel_box(
                    mesh,
                    Vec3f::new(rx - half_w, base_y, rz - half_w),
                    Vec3f::new(rx + half_w, top_y, rz + half_w),
                    mat,
                );
                mesh.rain_streak_count += 1;
            }
        }
    }

    // Soft acid-emerald atmospheric bounce lights across the exposed upper terrace & outer plaza.
    let storm_boost = if is_downpour { 1.45 } else { 0.75 } * intensity;
    mesh.lights.push(PointLight {
        position: Vec3f::new(4.5, 8.2, 4.2),
        color: Vec3f::new(0.18, 1.0, 0.42),
        intensity: storm_boost,
        radius: 9.5,
    });
    mesh.lights.push(PointLight {
        position: Vec3f::new(9.0, 3.2, 8.5),
        color: Vec3f::new(0.14, 0.95, 0.46),
        intensity: storm_boost * 0.9,
        radius: 8.5,
    });
}

fn highest_solid_y_in_column(grid: &VoxelGrid, x: i32, z: i32, max_y: i32) -> Option<i32> {
    (0..=max_y)
        .rev()
        .find(|&y| grid.get(VoxelPos::new(x, y, z)) != 0)
}

#[inline]
fn rain_hash(x: i32, z: i32, salt: u32) -> f32 {
    let mut n = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((z as u32).wrapping_mul(668_265_263))
        .wrapping_add(salt.wrapping_mul(1_442_695_041));
    n ^= n >> 13;
    n = n.wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    (n & 0xFFFF) as f32 / 65_535.0
}

/// Blocky burst of glowing amber/white spark cubes emitted from a `SparkEffectEvent`.
fn append_spark_burst(mesh: &mut DynamicVoxelMesh, origin: Vec3f, spark: &SparkEffectEvent) {
    // Anchor burst near the upper-right dispenser corner so the cyan screen stays crisp & readable.
    let center = origin.add(Vec3f::new(0.28, 1.48, 0.56));
    let scale = spark.intensity.clamp(0.5, 2.0);

    // Deterministic radial blocky spark cubes (bright white-gold core + flying amber sparks).
    const SPARK_OFFSETS: [([f32; 3], f32, bool); 9] = [
        ([0.00, 0.00, 0.04], 0.10, true),
        ([0.34, 0.32, 0.24], 0.09, true),
        ([-0.38, 0.44, 0.26], 0.08, false),
        ([0.58, -0.04, 0.42], 0.08, false),
        ([-0.14, 0.68, 0.22], 0.08, true),
        ([0.24, 0.66, 0.36], 0.08, false),
        ([0.74, 0.38, 0.48], 0.07, false),
        ([0.42, -0.34, 0.48], 0.07, false),
        ([-0.46, -0.18, 0.38], 0.07, true),
    ];

    for &(offset, half_size, is_hot_core) in &SPARK_OFFSETS {
        let p = center.add(Vec3f::new(
            offset[0] * scale,
            offset[1] * scale,
            offset[2] * scale,
        ));
        let r = half_size * scale.sqrt();
        let mat = if is_hot_core {
            MAT_SPARK_WHITE
        } else {
            MAT_NEON_AMBER
        };
        push_voxel_box(
            mesh,
            Vec3f::new(p.x - r, p.y - r, p.z - r),
            Vec3f::new(p.x + r, p.y + r, p.z + r),
            mat,
        );
    }

    mesh.lights.push(PointLight {
        position: center.add(Vec3f::new(0.10, 0.15, 0.45)),
        color: Vec3f::new(1.0, 0.72, 0.22),
        intensity: 1.9 * scale,
        radius: 6.0,
    });
}

/// Emits one axis-aligned blocky voxel box `[min, max]` with CCW outward-facing quads.
pub fn push_voxel_box(
    mesh: &mut DynamicVoxelMesh,
    min: Vec3f,
    max: Vec3f,
    material: VoxelMaterialId,
) {
    struct BoxFace {
        normal: [f32; 3],
        corners: [[f32; 3]; 4],
        aos: [f32; 4],
    }

    let faces = [
        // +X
        BoxFace {
            normal: [1.0, 0.0, 0.0],
            corners: [
                [max.x, min.y, max.z],
                [max.x, min.y, min.z],
                [max.x, max.y, min.z],
                [max.x, max.y, max.z],
            ],
            aos: [0.78, 0.78, 1.0, 1.0],
        },
        // -X
        BoxFace {
            normal: [-1.0, 0.0, 0.0],
            corners: [
                [min.x, min.y, min.z],
                [min.x, min.y, max.z],
                [min.x, max.y, max.z],
                [min.x, max.y, min.z],
            ],
            aos: [0.78, 0.78, 1.0, 1.0],
        },
        // +Y
        BoxFace {
            normal: [0.0, 1.0, 0.0],
            corners: [
                [min.x, max.y, max.z],
                [max.x, max.y, max.z],
                [max.x, max.y, min.z],
                [min.x, max.y, min.z],
            ],
            aos: [1.0, 1.0, 1.0, 1.0],
        },
        // -Y
        BoxFace {
            normal: [0.0, -1.0, 0.0],
            corners: [
                [min.x, min.y, min.z],
                [max.x, min.y, min.z],
                [max.x, min.y, max.z],
                [min.x, min.y, max.z],
            ],
            aos: [0.65, 0.65, 0.65, 0.65],
        },
        // +Z
        BoxFace {
            normal: [0.0, 0.0, 1.0],
            corners: [
                [min.x, min.y, max.z],
                [max.x, min.y, max.z],
                [max.x, max.y, max.z],
                [min.x, max.y, max.z],
            ],
            aos: [0.78, 0.78, 1.0, 1.0],
        },
        // -Z
        BoxFace {
            normal: [0.0, 0.0, -1.0],
            corners: [
                [max.x, min.y, min.z],
                [min.x, min.y, min.z],
                [min.x, max.y, min.z],
                [max.x, max.y, min.z],
            ],
            aos: [0.78, 0.78, 1.0, 1.0],
        },
    ];

    const UVS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

    for face in faces {
        let base_idx = mesh.vertices.len() as u32;
        let normal_v = Vec3f::from(face.normal);
        for i in 0..4 {
            mesh.vertices.push(VoxelVertex {
                position: Vec3f::from(face.corners[i]),
                normal: normal_v,
                uv: UVS[i],
                ao: face.aos[i],
                material,
            });
        }
        mesh.indices.extend_from_slice(&[
            base_idx,
            base_idx + 1,
            base_idx + 2,
            base_idx,
            base_idx + 2,
            base_idx + 3,
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_core::{
        EntityId, ExpressionDelta, RenderDelta, RenderableSpawn, Transform, Vec3,
    };

    #[test]
    fn builds_blocky_assemblies_for_entities_and_sparks_with_cutaway() {
        let mut consumer = RenderDeltaConsumer::new(4);
        let vender = EntityId::new(0, 1);
        let runner_low = EntityId::new(1, 1);
        let runner_high = EntityId::new(2, 1);

        let mut delta = RenderDelta::new(0);
        delta.spawned_renderables.push(RenderableSpawn {
            entity: vender,
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            active_element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            transform: Transform::from_xyz(4.0, 1.0, 2.0),
            mesh: None,
        });
        delta.spawned_renderables.push(RenderableSpawn {
            entity: runner_low,
            element_id: "slice_movement:runner_pawn".into(),
            active_element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(4.0, 1.0, 4.0),
            mesh: None,
        });
        delta.spawned_renderables.push(RenderableSpawn {
            entity: runner_high,
            element_id: "slice_movement:runner_pawn".into(),
            active_element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(3.0, 6.0, 3.0),
            mesh: None,
        });
        delta.expression_updates.push(ExpressionDelta {
            entity: runner_low,
            expression: ExpressionId::Annoyed,
            atlas_index: ExpressionId::Annoyed.atlas_index(),
        });
        delta.spark_effects.push(SparkEffectEvent {
            position: Vec3::new(4.0, 1.0, 2.0),
            intensity: 1.0,
        });
        consumer.consume(delta);

        // Full view includes all 3 entities + 1 spark burst.
        let full = build_dynamic_voxel_mesh(&consumer, 0.5, 16);
        assert_eq!(full.entity_count, 3);
        assert_eq!(full.spark_count, 1);
        assert!(full.triangle_count() > 100);

        // Cutaway at y=4 hides the upper-floor runner at y=6.
        let cut = build_dynamic_voxel_mesh(&consumer, 0.5, 4);
        assert_eq!(cut.entity_count, 2);
        assert_eq!(cut.spark_count, 1);
    }

    #[test]
    fn acid_rain_respects_real_roof_shelter_and_cutaway_ceiling() {
        let mut grid = VoxelGrid::new();
        // Ground slab across x in 0..10, z in 0..10, plus a real solid roof at y = 5 over 1..6 x 1..6.
        for x in 0..10 {
            for z in 0..10 {
                grid.set(VoxelPos::new(x, 0, z), MAT_NEON_CONCRETE);
            }
        }
        for x in 1..6 {
            for z in 1..6 {
                grid.set(VoxelPos::new(x, 5, z), MAT_NEON_CONCRETE);
            }
        }

        let consumer = RenderDeltaConsumer::new(4);
        let weather = WeatherState {
            phase: WeatherPhase::AcidDownpour,
            ticks_in_phase: 2,
            phase_duration: 20,
            cycle_count: 0,
            intensity: 0.95,
        };

        let mesh = build_dynamic_voxel_mesh_with_weather(
            &consumer,
            0.5,
            4,
            Some(&grid),
            Some(weather),
        );
        assert!(
            mesh.rain_streak_count > 0,
            "exposed outer columns should still receive falling rain streaks under cutaway"
        );

        let cutaway_ceiling = 5.0_f32; // cutaway_y (4) + 1.0
        for v in &mesh.vertices {
            assert!(
                v.position.y <= cutaway_ceiling + 1e-4,
                "rain vertex at {:?} exceeded cutaway ceiling {}",
                v.position,
                cutaway_ceiling
            );
            let inside_sheltered_footprint = v.position.x >= 1.0
                && v.position.x <= 6.0
                && v.position.z >= 1.0
                && v.position.z <= 6.0;
            assert!(
                !inside_sheltered_footprint,
                "rain/splash vertex {:?} leaked into sheltered interior beneath real y=5 roof",
                v.position
            );
        }
    }
}

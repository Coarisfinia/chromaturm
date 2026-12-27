//! Data-driven simple blocky voxel assemblies for live `RenderDeltaConsumer` entities,
//! spark bursts, and weather-driven precipitation streaks.
//!
//! Strictly follows Chromaturm's simple-voxel-shapes rule and hard layering rules:
//! - Zero `slice-*` imports and zero substring element-ID hacks.
//! - Resolves entity prefabs exclusively from [`lib_render_desc::VoxelPrefabRegistry`].
//! - Reads roof heights exclusively from [`RenderDeltaConsumer::chunks()`] (never `Simulation::voxels()`).

use std::ops::Add;

use chromaturm_core::{CHUNK_SIZE, ExpressionId, SparkEffectEvent, VoxelMaterialId};
use lib_render_desc::{
    BoxMaterial, EffectMaterials, ExpressionVisual, LightColorSource, MaterialPalette, VoxelPrefab,
    VoxelPrefabRegistry, WeatherVisualPhase, WeatherVisualState,
};

use crate::render_consumer::{ChunkSnapshotCache, RenderDeltaConsumer};

use super::PointLight;
use super::math::Vec3f;
use super::mesher::VoxelVertex;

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

/// Converts a core [`ExpressionId`] into a zero-dependency [`ExpressionVisual`] slot.
pub const fn expression_to_visual(expression: ExpressionId) -> ExpressionVisual {
    match expression {
        ExpressionId::Neutral => ExpressionVisual::Neutral,
        ExpressionId::Happy => ExpressionVisual::Happy,
        ExpressionId::Annoyed => ExpressionVisual::Annoyed,
        ExpressionId::Caffeinated => ExpressionVisual::Caffeinated,
        ExpressionId::Exhausted => ExpressionVisual::Exhausted,
        ExpressionId::CyberpsychosisTwitch => ExpressionVisual::CyberpsychosisTwitch,
    }
}

/// Builds blocky voxel assemblies for live entities, spark bursts, and roof-aware
/// precipitation streaks strictly from `consumer`, `prefabs`, `palette`, and `weather`.
pub fn build_dynamic_voxel_mesh(
    consumer: &RenderDeltaConsumer,
    prefabs: &VoxelPrefabRegistry,
    palette: &MaterialPalette,
    alpha: f32,
    cutaway_y: i32,
    weather: Option<WeatherVisualState>,
) -> DynamicVoxelMesh {
    build_dynamic_voxel_mesh_with_cutaways(
        consumer,
        prefabs,
        palette,
        alpha,
        cutaway_y,
        consumer.front_cutaway_z(),
        weather,
    )
}

/// Builds blocky voxel assemblies with explicit horizontal (`cutaway_y`) and front-facade
/// (`front_cutaway_z`) cutaway bounds.
pub fn build_dynamic_voxel_mesh_with_cutaways(
    consumer: &RenderDeltaConsumer,
    prefabs: &VoxelPrefabRegistry,
    palette: &MaterialPalette,
    alpha: f32,
    cutaway_y: i32,
    front_cutaway_z: Option<i32>,
    weather: Option<WeatherVisualState>,
) -> DynamicVoxelMesh {
    let mut mesh = DynamicVoxelMesh::default();
    let cutaway_limit = cutaway_y as f32 + 0.05;
    let front_z_limit = front_cutaway_z.map(|z| z as f32 + 0.95);
    let effects = palette.effects();

    for (&entity_id, renderable) in consumer.renderables() {
        let transform = consumer
            .interpolated_transform(entity_id, alpha)
            .unwrap_or(renderable.curr_transform);
        let pos = Vec3f::from(transform.position);

        // Hide upper-level or front-culled entities cleanly outside active cutaway planes.
        if pos.y > cutaway_limit || front_z_limit.is_some_and(|z_lim| pos.z > z_lim) {
            continue;
        }

        mesh.entity_count += 1;
        let prefab = prefabs.resolve(&renderable.active_element_id, &renderable.tags);
        let expr_visual = expression_to_visual(renderable.expression);
        append_voxel_prefab(&mut mesh, pos, prefab, expr_visual);
    }

    for spark in consumer.recent_sparks() {
        let pos = Vec3f::from(spark.position);
        if pos.y > cutaway_limit || front_z_limit.is_some_and(|z_lim| pos.z > z_lim) {
            continue;
        }
        mesh.spark_count += 1;
        append_spark_burst(&mut mesh, pos, spark, effects);
    }

    if let Some(weather_state) = weather
        && weather_state.is_precipitating()
        && consumer.chunks().chunk_count() > 0
    {
        append_precipitation_streaks(
            &mut mesh,
            consumer.chunks(),
            weather_state,
            cutaway_y,
            front_cutaway_z,
            effects,
        );
    }

    mesh
}

fn append_voxel_prefab(
    mesh: &mut DynamicVoxelMesh,
    base: Vec3f,
    prefab: &VoxelPrefab,
    expression: ExpressionVisual,
) {
    let visor_style = prefab
        .visor_table
        .map(|table| table.style_for(expression))
        .unwrap_or_default();

    let resolve_mat = |mat: BoxMaterial| -> VoxelMaterialId {
        match mat {
            BoxMaterial::Fixed(id) => id,
            BoxMaterial::ExpressionVisor => visor_style.material,
            BoxMaterial::ExpressionAlertPip => visor_style.alert_pip_material,
        }
    };

    for spec in &prefab.boxes {
        push_voxel_box(
            mesh,
            base.add(Vec3f::from(spec.min)),
            base.add(Vec3f::from(spec.max)),
            resolve_mat(spec.material),
        );
    }

    if visor_style.show_alert_pip {
        for spec in &prefab.alert_pip_boxes {
            push_voxel_box(
                mesh,
                base.add(Vec3f::from(spec.min)),
                base.add(Vec3f::from(spec.max)),
                resolve_mat(spec.material),
            );
        }
    }

    for light in &prefab.lights {
        let color = match light.color {
            LightColorSource::Fixed(rgb) => Vec3f::from(rgb),
            LightColorSource::ExpressionVisor => Vec3f::from(visor_style.light_rgb),
        };
        mesh.lights.push(PointLight {
            position: base.add(Vec3f::from(light.offset)),
            color,
            intensity: light.intensity,
            radius: light.radius,
        });
    }
}

/// Emits deterministic falling simple blocky voxel rain streaks & exposed-surface splash pips
/// strictly above the highest solid voxel in each cached column so rain never clips into
/// sheltered rooms.
fn append_precipitation_streaks(
    mesh: &mut DynamicVoxelMesh,
    chunks: &ChunkSnapshotCache,
    weather: WeatherVisualState,
    cutaway_y: i32,
    front_cutaway_z: Option<i32>,
    effects: EffectMaterials,
) {
    let intensity = weather.intensity.clamp(0.2, 1.0);
    let is_downpour = weather.phase == WeatherVisualPhase::AcidDownpour;
    let streak_layers = if is_downpour { 2 } else { 1 };
    let (min_b, max_b) = chunks.voxel_bounds().unwrap_or((
        chromaturm_core::VoxelPos::new(0, 0, 0),
        chromaturm_core::VoxelPos::new(10, 9, 10),
    ));

    // Always scan real world roof height (not capped by `cutaway_y`) so a hidden upper roof
    // still shelters interior rooms beneath it during cutaway inspection.
    let roof_scan_max_y = max_b.y.max(CHUNK_SIZE as i32 - 1);
    let cutaway_ceiling = cutaway_y as f32 + 1.0;
    let splash_cutaway_limit = cutaway_y as f32 + 0.05;
    let rain_sky_cap = (max_b.y as f32 + 5.2).max(11.2);

    let min_gx = min_b.x - 1;
    let max_gx = max_b.x + 1;
    let min_gz = min_b.z - 1;
    let max_gz = match front_cutaway_z {
        Some(front_z) => (max_b.z + 1).min(front_z),
        None => max_b.z + 1,
    };

    for gx in min_gx..=max_gx {
        for gz in min_gz..=max_gz {
            // Keep the corner beacon column uncluttered for clean silhouette framing.
            if front_cutaway_z.is_none() && gx <= 0 && gz <= 0 {
                continue;
            }
            let h = rain_hash(gx, gz, weather.phase_tick);
            let threshold = if is_downpour { 0.64 } else { 0.80 };
            if h < threshold {
                continue;
            }

            let top_solid_y = chunks.highest_solid_y_in_column(gx, gz, roof_scan_max_y);
            let floor_surface_y = top_solid_y.map_or(0.0, |y| (y + 1) as f32);

            let jitter_x = rain_hash(gx * 13 + 7, gz * 17 + 3, 1) * 0.72 + 0.14;
            let jitter_z = rain_hash(gx * 19 + 5, gz * 23 + 11, 2) * 0.72 + 0.14;
            let rx = gx as f32 + jitter_x;
            let rz = gz as f32 + jitter_z;

            if top_solid_y.is_some()
                && h > 0.74
                && floor_surface_y <= splash_cutaway_limit
                && floor_surface_y + 0.07 <= cutaway_ceiling
            {
                push_voxel_box(
                    mesh,
                    Vec3f::new(rx - 0.055, floor_surface_y, rz - 0.055),
                    Vec3f::new(rx + 0.055, floor_surface_y + 0.07, rz + 0.055),
                    effects.rain_splash,
                );
            }

            for layer in 0..streak_layers {
                let h_y = rain_hash(
                    gx * 31 + layer * 11,
                    gz * 29 + layer * 7,
                    weather.phase_tick + 5,
                );
                let length = 0.58 + h_y * 0.58 * intensity;
                let base_y = floor_surface_y + 0.45 + (layer as f32) * 2.8 + h_y * 2.5;
                let top_y = (base_y + length).min(cutaway_ceiling).min(rain_sky_cap);
                if top_y - base_y < 0.12 {
                    continue;
                }
                let half_w = if is_downpour { 0.025 } else { 0.020 };
                let mat = if h_y > 0.50 {
                    effects.rain_streak_primary
                } else {
                    effects.rain_streak_secondary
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

    // Soft emerald atmospheric bounce lights across the exposed upper terrace & outer plaza.
    let storm_boost = if is_downpour { 1.45 } else { 0.75 } * intensity;
    let mid_x = (min_b.x + max_b.x) as f32 * 0.5;
    let mid_z = (min_b.z + max_b.z.min(front_cutaway_z.unwrap_or(max_b.z))) as f32 * 0.5;
    mesh.lights.push(PointLight {
        position: Vec3f::new(mid_x, max_b.y as f32 + 1.8, mid_z),
        color: Vec3f::new(0.18, 1.0, 0.42),
        intensity: storm_boost,
        radius: 10.5,
    });
    mesh.lights.push(PointLight {
        position: Vec3f::new(max_b.x as f32 - 1.5, max_b.y as f32 + 0.8, mid_z + 1.5),
        color: Vec3f::new(0.14, 0.95, 0.46),
        intensity: storm_boost * 0.9,
        radius: 9.0,
    });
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

/// Blocky burst of glowing spark cubes emitted from a `SparkEffectEvent`.
fn append_spark_burst(
    mesh: &mut DynamicVoxelMesh,
    origin: Vec3f,
    spark: &SparkEffectEvent,
    effects: EffectMaterials,
) {
    let center = origin.add(Vec3f::new(0.28, 1.48, 0.56));
    let scale = spark.intensity.clamp(0.5, 2.0);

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
            effects.spark_core
        } else {
            effects.spark_trail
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
    use std::sync::Arc;

    use chromaturm_core::{
        ChunkCoord, DirtyChunkSnapshot, EntityId, ExpressionDelta, RenderDelta, RenderableSpawn,
        Transform, Vec3, VoxelChunk,
    };
    use lib_render_desc::{ExpressionVisorTable, VisorStyle, VoxelBoxSpec};

    use super::*;

    fn test_prefabs() -> VoxelPrefabRegistry {
        let mut reg = VoxelPrefabRegistry::default();
        let mut actor = VoxelPrefab::new(vec![
            VoxelBoxSpec::fixed([-0.28, 0.0, -0.18], [0.28, 1.28, 0.18], 1),
            VoxelBoxSpec::visor([-0.23, 1.44, -0.22], [0.23, 1.58, 0.22]),
        ]);
        actor.alert_pip_boxes = vec![VoxelBoxSpec::alert_pip(
            [-0.07, 1.94, -0.07],
            [0.07, 2.08, 0.07],
        )];
        actor.visor_table = Some(ExpressionVisorTable {
            annoyed: VisorStyle {
                material: 7,
                light_rgb: [1.0, 0.16, 0.10],
                show_alert_pip: true,
                alert_pip_material: 7,
            },
            ..ExpressionVisorTable::default()
        });
        reg.register_element("test:actor", actor);
        reg
    }

    #[test]
    fn builds_blocky_assemblies_for_entities_and_sparks_with_cutaway() {
        let mut consumer = RenderDeltaConsumer::new(4);
        let prop = EntityId::new(0, 1);
        let actor_low = EntityId::new(1, 1);
        let actor_high = EntityId::new(2, 1);

        let mut delta = RenderDelta::new(0);
        delta.spawned_renderables.push(RenderableSpawn {
            entity: prop,
            element_id: "test:kiosk".into(),
            active_element_id: "test:kiosk".into(),
            tags: Vec::new(),
            transform: Transform::from_xyz(4.0, 1.0, 2.0),
            mesh: None,
        });
        delta.spawned_renderables.push(RenderableSpawn {
            entity: actor_low,
            element_id: "test:actor".into(),
            active_element_id: "test:actor".into(),
            tags: Vec::new(),
            transform: Transform::from_xyz(4.0, 1.0, 4.0),
            mesh: None,
        });
        delta.spawned_renderables.push(RenderableSpawn {
            entity: actor_high,
            element_id: "test:actor".into(),
            active_element_id: "test:actor".into(),
            tags: Vec::new(),
            transform: Transform::from_xyz(3.0, 6.0, 3.0),
            mesh: None,
        });
        delta.expression_updates.push(ExpressionDelta {
            entity: actor_low,
            expression: ExpressionId::Annoyed,
            atlas_index: ExpressionId::Annoyed.atlas_index(),
        });
        delta.spark_effects.push(SparkEffectEvent {
            position: Vec3::new(4.0, 1.0, 2.0),
            intensity: 1.0,
        });
        consumer.consume(delta);

        let prefabs = test_prefabs();
        let palette = MaterialPalette::new();

        // Full view includes all 3 entities + 1 spark burst.
        let full = build_dynamic_voxel_mesh(&consumer, &prefabs, &palette, 0.5, 16, None);
        assert_eq!(full.entity_count, 3);
        assert_eq!(full.spark_count, 1);
        assert!(full.triangle_count() > 100);

        // Cutaway at y=4 hides the upper-floor actor at y=6.
        let cut = build_dynamic_voxel_mesh(&consumer, &prefabs, &palette, 0.5, 4, None);
        assert_eq!(cut.entity_count, 2);
        assert_eq!(cut.spark_count, 1);
    }

    #[test]
    fn acid_rain_respects_real_roof_shelter_and_cutaway_ceiling() {
        let mut chunk = VoxelChunk::new();
        for x in 0..10 {
            for z in 0..10 {
                chunk.set(x, 0, z, 1);
            }
        }
        for x in 1..6 {
            for z in 1..6 {
                chunk.set(x, 5, z, 1);
            }
        }

        let mut consumer = RenderDeltaConsumer::new(4);
        let mut delta = RenderDelta::new(0);
        delta.dirty_chunks.push(DirtyChunkSnapshot {
            coord: ChunkCoord::new(0, 0, 0),
            chunk: Some(Arc::new(chunk)),
        });
        consumer.consume(delta);

        let weather = WeatherVisualState {
            phase: WeatherVisualPhase::AcidDownpour,
            intensity: 0.95,
            phase_tick: 2,
            phase_duration: 20,
            cycle_count: 0,
        };

        let mesh = build_dynamic_voxel_mesh(
            &consumer,
            &VoxelPrefabRegistry::default(),
            &MaterialPalette::new(),
            0.5,
            4,
            Some(weather),
        );
        assert!(
            mesh.rain_streak_count > 0,
            "exposed outer columns should still receive falling rain streaks under cutaway"
        );

        let cutaway_ceiling = 5.0_f32;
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

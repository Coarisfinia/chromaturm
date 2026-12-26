//! Simple blocky voxel assemblies for live `RenderDeltaConsumer` entities and spark bursts.
//!
//! Strictly follows the project's simple-voxel-shapes rule: every entity and VFX placeholder
//! is assembled purely from axis-aligned voxel boxes (detailed `.glb` assets are tracked in
//! `docs/asset-todos.md`).

use std::ops::Add;

use chromaturm_core::{ExpressionId, SparkEffectEvent, VoxelMaterialId};
use slice_voxel_build::{
    MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE, MAT_NEON_CYAN, MAT_NEON_MAGENTA,
};

use crate::render_consumer::RenderDeltaConsumer;

use super::math::Vec3f;
use super::mesher::VoxelVertex;
use super::{MAT_NEON_RED, MAT_SPARK_WHITE, PointLight};

/// Dynamic voxel-box mesh built per frame from `RenderDeltaConsumer` entities and sparks.
#[derive(Debug, Clone, Default)]
pub struct DynamicVoxelMesh {
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
    pub lights: Vec<PointLight>,
    pub entity_count: usize,
    pub spark_count: usize,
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
}

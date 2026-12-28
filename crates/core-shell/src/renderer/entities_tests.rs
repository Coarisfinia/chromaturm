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

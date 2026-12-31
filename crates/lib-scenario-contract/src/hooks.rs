use chromaturm_slice_sdk::{build::DesignateBuild, weather::WEATHER_STATE_KEY, *};
use lib_render_desc::{slots::*, *};
/// Canonical telemetry counter/gauge keys exposed by the native catalog's HUD telemetry reader.
pub const TELEMETRY_BUILT_VOXEL_COUNT: &str = "slice_voxel_build.built_voxel_count";
pub const TELEMETRY_VENDING_MALFUNCTIONS: &str = "slice_faulty_vending.malfunctions";
pub const TELEMETRY_AVERAGE_MOOD: &str = "slice_needs.average_mood";

/// Canonical entity handles seeded when starting a new rooftop enclave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnclaveActors {
    /// Runner A positioned at `(1.0, 1.0, 1.0)` — can be sheltered by building a roof above `(1, *, 1)`.
    pub runner_a: EntityId,
    /// Runner B positioned at `(3.0, 1.0, 1.0)` — left exposed unless covered.
    pub runner_b: EntityId,
    /// Synth-Noodle Vending Machine positioned at `(3.0, 1.0, 2.0)` — exposed outdoor electronics.
    pub vending_machine: EntityId,
}

impl EnclaveActors {
    pub fn from_spawned(spawned: &[EntityId]) -> Self {
        assert!(
            spawned.len() >= 3,
            "expected at least 3 seeded enclave actors, got {}",
            spawned.len()
        );
        Self {
            runner_a: spawned[0],
            runner_b: spawned[1],
            vending_machine: spawned[2],
        }
    }
}

pub fn initial_spawns() -> Vec<SpawnEntityCmd> {
    vec![
        SpawnEntityCmd {
            element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(1.0, 1.0, 1.0),
            mesh: None,
        },
        SpawnEntityCmd {
            element_id: "slice_movement:runner_pawn".into(),
            transform: Transform::from_xyz(3.0, 1.0, 1.0),
            mesh: None,
        },
        SpawnEntityCmd {
            element_id: "slice_faulty_vending:synth_noodle_vender".into(),
            transform: Transform::from_xyz(3.0, 1.0, 2.0),
            mesh: None,
        },
    ]
}
pub fn build_voxel_command(pos: VoxelPos, material: VoxelMaterialId) -> CoreCommand {
    CoreCommand::dispatch_contract(&DesignateBuild { pos, material })
}
pub fn weather(store: &dyn RawTypedStore) -> Option<WeatherVisualState> {
    store.get(WEATHER_STATE_KEY).ok().flatten().map(Into::into)
}
#[derive(Debug, Default)]
pub struct Telemetry {
    pub counters: Vec<(&'static str, u64)>,
    pub gauges: Vec<(&'static str, f32)>,
}
pub fn telemetry(store: &dyn RawTypedStore) -> Telemetry {
    let mut telemetry = Telemetry::default();
    let built = store
        .get(TypedKey::new("slice_voxel_build", 1))
        .ok()
        .flatten()
        .unwrap_or(0);
    let malfunctions = store
        .get(TypedKey::new("slice_faulty_vending", 1))
        .ok()
        .flatten()
        .unwrap_or(0);
    telemetry
        .counters
        .push((TELEMETRY_BUILT_VOXEL_COUNT, built));
    telemetry
        .counters
        .push((TELEMETRY_VENDING_MALFUNCTIONS, malfunctions));
    if let Some(avg) = store.get(TypedKey::new("slice_needs", 1)).ok().flatten() {
        telemetry.gauges.push((TELEMETRY_AVERAGE_MOOD, avg));
    }
    telemetry
}
pub fn palette() -> MaterialPalette {
    let mut palette = MaterialPalette::new();
    palette.register(
        MAT_NEON_RED,
        MaterialDef {
            albedo: [1.0, 0.04, 0.03],
            emissive_rgb: [1.0, 0.06, 0.04],
            emissive_strength: 2.9,
            roughness: 0.35,
            specular: 0.55,
            shininess: 48.0,
            pattern: SurfacePattern::NeonTube,
            neon_white_mix: 0.10,
        },
    );
    palette.register(
        MAT_SPARK_WHITE,
        MaterialDef {
            albedo: [1.0, 0.94, 0.72],
            emissive_rgb: [1.0, 0.86, 0.45],
            emissive_strength: 3.5,
            roughness: 0.20,
            specular: 0.8,
            shininess: 64.0,
            pattern: SurfacePattern::SparkCore,
            neon_white_mix: 0.0,
        },
    );

    palette.set_effects(EffectMaterials {
        spark_core: MAT_SPARK_WHITE,
        spark_trail: MAT_NEON_AMBER,
        rain_streak_primary: MAT_ACID_RAIN_STREAK,
        rain_streak_secondary: MAT_ACID_GREEN,
        rain_splash: MAT_ACID_GREEN,
    });

    palette
}

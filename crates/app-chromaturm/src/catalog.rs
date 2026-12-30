//! Native dev-mode slice catalog & visual descriptor assembly for `app-chromaturm`.
//!
//! Bridges the eleven workspace `slice-*` crates into `core-shell`'s slice-agnostic
//! [`SliceCatalog`] and `lib-render-desc`'s [`MaterialPalette`] / [`VoxelPrefabRegistry`].

use std::path::{Path, PathBuf};

use chromaturm_core::{
    CoreCommand, EntityId, SliceManifest, SpawnEntityCmd, TAG_ACTOR_PAWN, TAG_POWERED_ELECTRONIC,
    Transform, TypedStore,
};
use chromaturm_shell::catalog::{CatalogLoadError, SliceCatalog, SliceCatalogEntry};
use chromaturm_shell::ui::HudTelemetry;
use lib_render_desc::{
    EffectMaterials, ExpressionVisorTable, LightColorSource, MaterialDef, MaterialId,
    MaterialPalette, PrefabLightSpec, SurfacePattern, VisorStyle, VoxelBoxSpec, VoxelPrefab,
    VoxelPrefabRegistry, WeatherVisualState,
};
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, ELEMENT_ACID_PUDDLE, ELEMENT_RAIN_COLLECTOR, MAT_ACID_GREEN,
    MAT_ACID_RAIN_STREAK, WEATHER_STATE_KEY,
};
use slice_anatomy::AnatomySlice;
use slice_coffee::build_coffee_slice;
use slice_faulty_vending::{FaultyVendingSlice, VENDING_MALFUNCTIONS_KEY};
use slice_movement::MovementSlice;
use slice_nanomesh::build_nanomesh_slice;
use slice_needs::{AVERAGE_MOOD_KEY, NeedsSlice};
use slice_pawn_stats::PawnStatsSlice;
use slice_stat_baseline::build_baseline_stats_slice;
use slice_stat_mood::StatMoodSlice;
use slice_stat_thirst::StatThirstSlice;
use slice_ui_base::UiBaseSlice;
use slice_voxel_build::{
    BUILT_VOXEL_COUNT_KEY, DesignateBuild, MAT_CHROME_STEEL, MAT_NEON_AMBER, MAT_NEON_CONCRETE,
    MAT_NEON_CYAN, MAT_NEON_MAGENTA, VoxelBuildSlice,
};

/// Ordered canonical IDs of the thirteen uniform workspace vertical slices.
pub const WORKSPACE_SLICE_IDS: [&str; 13] = [
    "slice-voxel-build",
    "slice-movement",
    "slice-needs",
    "slice-faulty-vending",
    "slice-acid-rain",
    "slice-pawn-stats",
    "slice-stat-baseline",
    "slice-stat-mood",
    "slice-stat-thirst",
    "slice-nanomesh",
    "slice-coffee",
    "slice-anatomy",
    "slice-ui-base",
];

/// Canonical telemetry counter/gauge keys exposed by the native catalog's HUD telemetry reader.
pub const TELEMETRY_BUILT_VOXEL_COUNT: &str = "slice_voxel_build.built_voxel_count";
pub const TELEMETRY_VENDING_MALFUNCTIONS: &str = "slice_faulty_vending.malfunctions";
pub const TELEMETRY_AVERAGE_MOOD: &str = "slice_needs.average_mood";

/// App-level accent palette slots for expression visors and incandescent sparks.
pub const MAT_NEON_RED: MaterialId = 7;
pub const MAT_SPARK_WHITE: MaterialId = 8;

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

/// Configuration parameters for constructing the native dev-mode [`SliceCatalog`].
#[derive(Debug, Clone, PartialEq)]
pub struct NativeCatalogConfig {
    /// Directory containing the `slice-*/manifest.toml` packages (defaults to `<workspace>/crates`).
    pub slices_root: PathBuf,
    pub voxel_placements_per_tick: usize,
    pub movement_speed_per_tick: f32,
    pub hunger_decay_per_tick: f32,
    pub sleep_decay_per_tick: f32,
    pub vending_seed: u64,
    pub vending_malfunction_percent: u8,
    pub acid_rain: AcidRainConfig,
    /// Optional extra candidate manifests (e.g. simulated privileged third-party slices)
    /// shown alongside workspace slices in the Slice Changes Modal.
    pub extra_candidate_manifests: Vec<SliceManifest>,
}

impl Default for NativeCatalogConfig {
    fn default() -> Self {
        let slices_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map_or_else(|| PathBuf::from("crates"), Path::to_path_buf);

        Self {
            slices_root,
            voxel_placements_per_tick: 32,
            movement_speed_per_tick: 0.5,
            hunger_decay_per_tick: 0.25,
            sleep_decay_per_tick: 0.15,
            vending_seed: 0x5EED_C0DE_2077_0001,
            vending_malfunction_percent: 10,
            acid_rain: AcidRainConfig::default(),
            extra_candidate_manifests: Vec::new(),
        }
    }
}

/// Assembles the full data-driven [`MaterialPalette`] from slice-owned material definitions.
pub fn build_material_palette() -> MaterialPalette {
    let mut palette = MaterialPalette::new();
    palette.extend(slice_voxel_build::material_defs());
    palette.extend(slice_acid_rain::material_defs());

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

/// Assembles the data-driven blocky [`VoxelPrefabRegistry`] for all registered elements & tags.
pub fn build_prefab_registry() -> VoxelPrefabRegistry {
    let mut registry = VoxelPrefabRegistry::new(VoxelPrefab::generic_fallback(
        MAT_CHROME_STEEL,
        MAT_NEON_AMBER,
    ));

    let vending = vending_machine_prefab();
    registry.register_element("slice_faulty_vending:synth_noodle_vender", vending.clone());
    registry.register_tag("food_dispenser", vending);

    let pawn = runner_pawn_prefab();
    registry.register_element("slice_movement:runner_pawn", pawn.clone());
    registry.register_element("core:actor_pawn", pawn.clone());
    registry.register_tag(TAG_ACTOR_PAWN, pawn.clone());
    registry.register_tag("pawn", pawn.clone());
    registry.register_tag("colonist", pawn);

    let bed = neon_bed_prefab();
    registry.register_element("slice_needs:neon_bed", bed.clone());
    registry.register_tag("bed", bed);

    let collector = rain_collector_prefab();
    registry.register_element(ELEMENT_RAIN_COLLECTOR, collector.clone());
    registry.register_tag("rain_collector", collector);

    let puddle = acid_puddle_prefab();
    registry.register_element(ELEMENT_ACID_PUDDLE, puddle.clone());
    registry.register_tag("acid_puddle", puddle);

    let terminal = rooftop_terminal_prefab();
    registry.register_tag(TAG_POWERED_ELECTRONIC, terminal.clone());
    registry.register_tag("electronic", terminal.clone());
    registry.register_tag("outdoor_gear", terminal);

    registry
}

/// Builds a complete [`SliceCatalog`] wired to the eleven native workspace slices.
pub fn build_native_slice_catalog(
    cfg: &NativeCatalogConfig,
) -> Result<SliceCatalog, CatalogLoadError> {
    let mut catalog = SliceCatalog {
        entries: Vec::with_capacity(
            WORKSPACE_SLICE_IDS.len() + cfg.extra_candidate_manifests.len(),
        ),
        materials: build_material_palette(),
        prefabs: build_prefab_registry(),
        initial_spawns: vec![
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
        ],
        build_voxel_command: Some(Box::new(|pos, material| {
            CoreCommand::dispatch_contract(&DesignateBuild { pos, material })
        })),
        weather_reader: Some(Box::new(|store| {
            store
                .get(WEATHER_STATE_KEY)
                .ok()
                .flatten()
                .map(WeatherVisualState::from)
        })),
        telemetry_reader: Some(Box::new(|store| {
            let mut telemetry = HudTelemetry::new();
            let built = store.get(BUILT_VOXEL_COUNT_KEY).ok().flatten().unwrap_or(0);
            let malfunctions = store
                .get(VENDING_MALFUNCTIONS_KEY)
                .ok()
                .flatten()
                .unwrap_or(0);
            telemetry.set_counter(TELEMETRY_BUILT_VOXEL_COUNT, built);
            telemetry.set_counter(TELEMETRY_VENDING_MALFUNCTIONS, malfunctions);
            if let Some(avg_mood) = store.get(AVERAGE_MOOD_KEY).ok().flatten() {
                telemetry.set_gauge(TELEMETRY_AVERAGE_MOOD, avg_mood);
            }
            telemetry
        })),
    };

    let placements = cfg.voxel_placements_per_tick;
    let move_speed = cfg.movement_speed_per_tick;
    let hunger_decay = cfg.hunger_decay_per_tick;
    let sleep_decay = cfg.sleep_decay_per_tick;
    let vending_seed = cfg.vending_seed;
    let vending_pct = cfg.vending_malfunction_percent;
    let acid_rain_cfg = cfg.acid_rain;

    for slice_id in WORKSPACE_SLICE_IDS {
        let manifest_path = cfg.slices_root.join(slice_id).join("manifest.toml");
        let factory: Option<chromaturm_shell::catalog::SliceFactory> = match slice_id {
            "slice-voxel-build" => Some(Box::new(move || {
                Box::new(VoxelBuildSlice::new(placements)) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-movement" => Some(Box::new(move || {
                Box::new(MovementSlice::new(move_speed)) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-needs" => Some(Box::new(move || {
                Box::new(NeedsSlice::new(hunger_decay, sleep_decay))
                    as Box<dyn chromaturm_core::Slice>
            })),
            "slice-faulty-vending" => Some(Box::new(move || {
                Box::new(FaultyVendingSlice::new(vending_seed, vending_pct))
                    as Box<dyn chromaturm_core::Slice>
            })),
            "slice-acid-rain" => Some(Box::new(move || {
                Box::new(AcidRainSlice::new(acid_rain_cfg)) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-pawn-stats" => Some(Box::new(move || {
                Box::new(PawnStatsSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-stat-baseline" => Some(Box::new(move || {
                Box::new(build_baseline_stats_slice()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-stat-mood" => Some(Box::new(move || {
                Box::new(StatMoodSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-stat-thirst" => Some(Box::new(move || {
                Box::new(StatThirstSlice::default()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-nanomesh" => Some(Box::new(move || {
                Box::new(build_nanomesh_slice()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-coffee" => Some(Box::new(move || {
                Box::new(build_coffee_slice()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-anatomy" => Some(Box::new(move || {
                Box::new(AnatomySlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-ui-base" => Some(Box::new(move || {
                Box::new(UiBaseSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            _ => None,
        };
        let entry = SliceCatalogEntry::from_manifest_file(&manifest_path, factory)?;
        catalog.push_entry(entry);
    }

    for manifest in &cfg.extra_candidate_manifests {
        catalog.push_entry(SliceCatalogEntry::from_manifest(manifest.clone(), None));
    }

    Ok(catalog)
}

fn runner_visor_table() -> ExpressionVisorTable {
    let cyan = VisorStyle {
        material: MAT_NEON_CYAN,
        light_rgb: [0.06, 0.90, 1.0],
        show_alert_pip: false,
        alert_pip_material: MAT_NEON_RED,
    };
    let red_alert = VisorStyle {
        material: MAT_NEON_RED,
        light_rgb: [1.0, 0.16, 0.10],
        show_alert_pip: true,
        alert_pip_material: MAT_NEON_RED,
    };
    ExpressionVisorTable {
        neutral: cyan,
        happy: cyan,
        annoyed: red_alert,
        caffeinated: VisorStyle {
            material: MAT_NEON_MAGENTA,
            light_rgb: [1.0, 0.12, 0.68],
            show_alert_pip: false,
            alert_pip_material: MAT_NEON_RED,
        },
        exhausted: VisorStyle {
            material: MAT_NEON_AMBER,
            light_rgb: [1.0, 0.58, 0.12],
            show_alert_pip: false,
            alert_pip_material: MAT_NEON_RED,
        },
        cyberpsychosis_twitch: red_alert,
    }
}

fn runner_pawn_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            // Blocky boots & legs.
            VoxelBoxSpec::fixed([-0.22, 0.0, -0.14], [-0.04, 0.66, 0.14], MAT_NEON_CONCRETE),
            VoxelBoxSpec::fixed([0.04, 0.0, -0.14], [0.22, 0.66, 0.14], MAT_NEON_CONCRETE),
            // Blocky cyberpunk jacket torso.
            VoxelBoxSpec::fixed([-0.28, 0.66, -0.18], [0.28, 1.28, 0.18], MAT_CHROME_STEEL),
            // Jacket collar/trim bar reflecting runner expression.
            VoxelBoxSpec::visor([-0.26, 1.16, -0.20], [0.26, 1.26, 0.20]),
            // Blocky left & right arms.
            VoxelBoxSpec::fixed([-0.42, 0.72, -0.12], [-0.28, 1.24, 0.12], MAT_NEON_CONCRETE),
            VoxelBoxSpec::fixed([0.28, 0.72, -0.12], [0.42, 1.24, 0.12], MAT_NEON_CONCRETE),
            // Blocky head cube.
            VoxelBoxSpec::fixed([-0.20, 1.30, -0.18], [0.20, 1.72, 0.18], MAT_CHROME_STEEL),
            // Glowing wrap-around expression visor block.
            VoxelBoxSpec::visor([-0.23, 1.44, -0.22], [0.23, 1.58, 0.22]),
        ],
        alert_pip_boxes: vec![
            VoxelBoxSpec::alert_pip([-0.07, 1.94, -0.07], [0.07, 2.08, 0.07]),
            VoxelBoxSpec::alert_pip([-0.07, 2.14, -0.07], [0.07, 2.44, 0.07]),
        ],
        lights: vec![PrefabLightSpec {
            offset: [0.0, 1.65, 0.35],
            color: LightColorSource::ExpressionVisor,
            intensity: 1.05,
            radius: 4.0,
        }],
        visor_table: Some(runner_visor_table()),
    }
}

fn vending_machine_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            VoxelBoxSpec::fixed([-0.48, 0.0, -0.40], [0.48, 0.18, 0.42], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.44, 0.18, -0.38], [0.44, 1.72, 0.34], MAT_NEON_CONCRETE),
            VoxelBoxSpec::fixed([-0.50, 0.16, -0.40], [-0.40, 1.92, 0.38], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([0.40, 0.16, -0.40], [0.50, 1.92, 0.38], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.44, 1.72, -0.36], [0.44, 2.02, 0.42], MAT_NEON_MAGENTA),
            VoxelBoxSpec::fixed([-0.34, 0.88, 0.32], [0.34, 1.60, 0.42], MAT_NEON_CYAN),
            VoxelBoxSpec::fixed([-0.24, 0.34, 0.32], [0.24, 0.56, 0.40], MAT_NEON_AMBER),
        ],
        alert_pip_boxes: Vec::new(),
        lights: vec![PrefabLightSpec {
            offset: [0.0, 1.4, 0.95],
            color: LightColorSource::Fixed([0.10, 0.88, 1.0]),
            intensity: 1.45,
            radius: 5.5,
        }],
        visor_table: None,
    }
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

fn rain_collector_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            VoxelBoxSpec::fixed([-0.46, 0.0, -0.46], [0.46, 0.20, 0.46], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.34, 0.20, -0.34], [0.34, 0.92, 0.34], MAT_ACID_GREEN),
            VoxelBoxSpec::fixed([-0.48, 0.92, -0.48], [0.48, 1.08, -0.34], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.48, 0.92, 0.34], [0.48, 1.08, 0.48], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([-0.48, 0.92, -0.34], [-0.34, 1.08, 0.34], MAT_CHROME_STEEL),
            VoxelBoxSpec::fixed([0.34, 0.92, -0.34], [0.48, 1.08, 0.34], MAT_CHROME_STEEL),
        ],
        alert_pip_boxes: Vec::new(),
        lights: vec![PrefabLightSpec {
            offset: [0.0, 1.15, 0.0],
            color: LightColorSource::Fixed([0.18, 1.0, 0.40]),
            intensity: 1.5,
            radius: 5.5,
        }],
        visor_table: None,
    }
}

fn acid_puddle_prefab() -> VoxelPrefab {
    VoxelPrefab {
        boxes: vec![
            VoxelBoxSpec::fixed([-0.55, 0.0, -0.42], [0.55, 0.07, 0.42], MAT_ACID_GREEN),
            VoxelBoxSpec::fixed([-0.32, 0.0, 0.42], [0.28, 0.06, 0.62], MAT_ACID_GREEN),
        ],
        alert_pip_boxes: Vec::new(),
        lights: vec![PrefabLightSpec {
            offset: [0.0, 0.45, 0.0],
            color: LightColorSource::Fixed([0.16, 1.0, 0.36]),
            intensity: 1.15,
            radius: 4.5,
        }],
        visor_table: None,
    }
}

fn rooftop_terminal_prefab() -> VoxelPrefab {
    VoxelPrefab::new(vec![
        VoxelBoxSpec::fixed([-0.44, 0.0, -0.36], [0.44, 0.20, 0.38], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.40, 0.20, -0.32], [0.40, 1.42, 0.30], MAT_NEON_CONCRETE),
        VoxelBoxSpec::fixed([-0.44, 1.42, -0.36], [0.44, 1.56, 0.34], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([0.22, 1.56, -0.10], [0.34, 1.98, 0.02], MAT_CHROME_STEEL),
        VoxelBoxSpec::fixed([-0.30, 0.78, 0.28], [0.30, 1.28, 0.36], MAT_NEON_CYAN),
        VoxelBoxSpec::fixed([-0.26, 0.42, 0.28], [0.26, 0.56, 0.35], MAT_NEON_AMBER),
    ])
}

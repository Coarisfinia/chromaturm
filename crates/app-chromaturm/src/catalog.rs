//! Native dev-mode slice catalog & visual descriptor assembly for `app-chromaturm`.
//!
//! Bridges the twenty-three workspace `slice-*` crates into `core-shell`'s slice-agnostic
//! [`SliceCatalog`] and `lib-render-desc`'s [`MaterialPalette`] / [`VoxelPrefabRegistry`].

use std::path::{Path, PathBuf};

use chromaturm_core::{
    CoreCommand, EntityId, SliceManifest, SpawnEntityCmd, Transform, TypedStore,
};
use chromaturm_shell::catalog::{CatalogLoadError, SliceCatalog, SliceCatalogEntry};
use chromaturm_shell::ui::HudTelemetry;
use lib_render_desc::{
    EffectMaterials, MaterialDef, MaterialId, MaterialPalette, SurfacePattern, WeatherVisualState,
};
use slice_acid_rain::{
    AcidRainConfig, AcidRainSlice, MAT_ACID_GREEN, MAT_ACID_RAIN_STREAK, WEATHER_STATE_KEY,
};
use slice_anatomy::AnatomySlice;
use slice_biomes_cyberpunk::build_cyberpunk_biomes_slice;
use slice_coffee::build_coffee_slice;
use slice_common_sense::CommonSenseSlice;
use slice_disassembly::DisassemblySlice;
use slice_doors::DoorsSlice;
use slice_factions::FactionsSlice;
use slice_faulty_vending::{FaultyVendingSlice, VENDING_MALFUNCTIONS_KEY};
use slice_firmware::FirmwareSlice;
use slice_foreground_transit::ForegroundTransitSlice;
use slice_inventory::InventorySlice;
use slice_jobs::JobsSlice;
use slice_movement::MovementSlice;
use slice_nanomesh::build_nanomesh_slice;
use slice_needs::{AVERAGE_MOOD_KEY, NeedsSlice};
use slice_pawn_stats::PawnStatsSlice;
use slice_provenance::ProvenanceSlice;
use slice_stat_baseline::build_baseline_stats_slice;
use slice_stat_mood::StatMoodSlice;
use slice_stat_thirst::StatThirstSlice;
use slice_transport::TransportSlice;
use slice_ui_base::UiBaseSlice;
use slice_vending::VendingSlice;
use slice_voxel_build::{BUILT_VOXEL_COUNT_KEY, DesignateBuild, MAT_NEON_AMBER, VoxelBuildSlice};
use slice_worldgen::WorldgenSlice;

pub use crate::catalog_prefabs::build_prefab_registry;

/// Ordered canonical IDs of the twenty-six uniform workspace vertical slices.
pub const WORKSPACE_SLICE_IDS: [&str; 26] = [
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
    "slice-inventory",
    "slice-transport",
    "slice-ui-base",
    "slice-worldgen",
    "slice-biomes-cyberpunk",
    "slice-jobs",
    "slice-disassembly",
    "slice-common-sense",
    "slice-provenance",
    "slice-vending",
    "slice-firmware",
    "slice-doors",
    "slice-factions",
    "slice-foreground-transit",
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
    palette.extend(slice_inventory::material_defs());
    palette.extend(slice_transport::material_defs());
    palette.extend(slice_doors::material_defs());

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

/// Builds a complete [`SliceCatalog`] wired to the twenty-three native workspace slices.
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
            "slice-inventory" => Some(Box::new(move || {
                Box::new(InventorySlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-transport" => Some(Box::new(move || {
                Box::new(TransportSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-ui-base" => Some(Box::new(move || {
                Box::new(UiBaseSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-worldgen" => Some(Box::new(move || {
                Box::new(WorldgenSlice::default()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-biomes-cyberpunk" => Some(Box::new(move || {
                Box::new(build_cyberpunk_biomes_slice()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-jobs" => Some(Box::new(move || {
                Box::new(JobsSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-disassembly" => Some(Box::new(move || {
                Box::new(DisassemblySlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-common-sense" => Some(Box::new(move || {
                Box::new(CommonSenseSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-provenance" => Some(Box::new(move || {
                Box::new(ProvenanceSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-vending" => Some(Box::new(move || {
                Box::new(VendingSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-firmware" => Some(Box::new(move || {
                Box::new(FirmwareSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-doors" => Some(Box::new(move || {
                Box::new(DoorsSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-factions" => Some(Box::new(move || {
                Box::new(FactionsSlice::new()) as Box<dyn chromaturm_core::Slice>
            })),
            "slice-foreground-transit" => Some(Box::new(move || {
                Box::new(ForegroundTransitSlice::new()) as Box<dyn chromaturm_core::Slice>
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

//! Compile workspace guests once, or use a packaged directory supplied by the launcher.
use chromaturm_core::{
    DiscoveredSlice, Simulation, Slice, SliceResourceLimits, SliceRuntimeHost, WasiCapabilityScope,
    WasmtimeSliceHost, slice_loader,
};
use chromaturm_shell::{
    catalog::{SliceCatalog, SliceCatalogEntry},
    ui::HudTelemetry,
};
use lib_render_desc::{MaterialPalette, VoxelPrefab, VoxelPrefabRegistry, slots::*};
use lib_scenario_contract::hooks;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, OnceLock},
};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Options {
    mount_order: u32,
    compact: bool,
    compact_weather: bool,
}

fn packages() -> Result<Vec<DiscoveredSlice>, Error> {
    if let Some(dir) = env::var_os("CHROMATURM_SLICES") {
        return Ok(slice_loader::discover_slices(Path::new(&dir))?);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let target = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    static BUILT: OnceLock<bool> = OnceLock::new();
    if !BUILT.get_or_init(|| {
        Command::new(env!("CARGO"))
            .current_dir(root)
            .args([
                "build",
                "--locked",
                "--release",
                "--target",
                "wasm32-wasip3",
                "--bins",
                "-p",
                "slice-*",
            ])
            .status()
            .is_ok_and(|s| s.success())
    }) {
        return Err("failed to build WASI guests (requires wasm32-wasip3)".into());
    }
    Ok(slice_loader::discover_workspace(
        &root.join("crates"),
        &target.join("wasm32-wasip3/release"),
    )?)
}

pub fn catalog(scenario: &str, rain: bool) -> Result<SliceCatalog, Error> {
    let mut packages = packages()?
        .into_iter()
        .map(|pkg| {
            let opts: Options = toml::from_str(&fs::read_to_string(&pkg.manifest_path)?)?;
            Ok((opts, pkg))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    packages.sort_by(|(a, x), (b, y)| {
        (a.mount_order, &x.manifest.id).cmp(&(b.mount_order, &y.manifest.id))
    });
    let mut catalog = SliceCatalog::new();
    catalog.materials = hooks::palette();
    catalog.prefabs = VoxelPrefabRegistry::new(VoxelPrefab::generic_fallback(
        MAT_CHROME_STEEL,
        MAT_NEON_AMBER,
    ));
    catalog.initial_spawns = hooks::initial_spawns();
    catalog.build_voxel_command = Some(Box::new(hooks::build_voxel_command));
    catalog.weather_reader = Some(Box::new(hooks::weather));
    catalog.telemetry_reader = Some(Box::new(|store| {
        let values = hooks::telemetry(store);
        let mut hud = HudTelemetry::new();
        for (key, value) in values.counters {
            hud.set_counter(key, value);
        }
        for (key, value) in values.gauges {
            hud.set_gauge(key, value);
        }
        hud
    }));
    // Bulk scene setup sends thousands of commands in a single frame, including
    // synchronous store callbacks. Keep the engine's normal gameplay limits intact.
    let limits = SliceResourceLimits::default();
    let limits = if env::var_os("CHROMATURM_SLICES").is_none()
        && matches!(scenario, "tower" | "roof" | "stress" | "enclave")
    {
        limits
            .with_fuel_per_tick(500_000_000)
            .with_epoch_timeout_ms(10000)
    } else {
        limits
    };
    let host = Arc::new(WasmtimeSliceHost::with_limits(limits)?);
    for (opts, pkg) in packages {
        if matches!(scenario, "roof" | "stress")
            && !(opts.compact || opts.compact_weather && (rain || scenario == "stress"))
        {
            continue;
        }
        let mut entry = SliceCatalogEntry::from_manifest(pkg.manifest, None);
        entry.sha256 = pkg.sha256;
        if !entry.manifest.elevated_capabilities().is_empty() {
            // Privileged candidates remain visible to the modal but are never
            // instantiated during automatic scenario discovery.
            catalog.push_entry(entry);
            continue;
        }
        if let Some(path) = pkg.wasm_path {
            let host = host.clone();
            let mut scope = WasiCapabilityScope::validate_manifest_request(
                &entry.manifest,
                env::temp_dir().join("chromaturm").join(&entry.manifest.id),
                &Default::default(),
            )?;
            scope.scenario = Some(if rain {
                format!("{scenario}-rain")
            } else {
                scenario.to_owned()
            });
            let artifact =
                host.compile_slice(&entry.manifest, Some(&fs::read(path)?), &entry.sha256)?;
            let guest = host.instantiate_wasm_slice(&artifact, scope.clone())?;
            let visuals = guest.visuals();
            catalog.materials.extend(visuals.materials);
            catalog.prefabs.merge(visuals.prefabs);
            let first = std::sync::Mutex::new(Some(guest));
            entry.factory = Some(Box::new(move || {
                if let Some(guest) = first.lock().expect("component instance lock").take() {
                    return Box::new(guest) as Box<dyn Slice>;
                }
                host.instantiate_slice(&artifact, scope.clone())
                    .expect("validated WASI component")
            }));
        }
        catalog.push_entry(entry);
    }
    Ok(catalog)
}

pub(crate) fn mount(
    sim: &mut Simulation,
    scenario: &str,
    rain: bool,
) -> (MaterialPalette, VoxelPrefabRegistry) {
    let catalog = catalog(scenario, rain).expect("load scenario components");
    for entry in catalog.entries {
        if let Some(factory) = entry.factory {
            sim.mount_slice(factory()).expect("mount component");
        }
    }
    (catalog.materials, catalog.prefabs)
}

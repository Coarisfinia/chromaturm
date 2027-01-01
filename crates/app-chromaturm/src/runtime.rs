//! Compile workspace guests once, or use a packaged directory supplied by the launcher.
mod city;
use chromaturm_core::{
    DiscoveredSlice, Simulation, SliceResourceLimits, SliceRuntimeHost, WasiCapabilityScope,
    WasmtimeSliceHost, slice_loader,
};
use chromaturm_shell::{
    catalog::{SliceCatalog, SliceCatalogEntry},
    ui::HudTelemetry,
};
pub(crate) use city::city_catalog;
use lib_render_desc::{VoxelPrefab, VoxelPrefabRegistry, slots::*};
use lib_scenario_contract::hooks;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, OnceLock},
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Options {
    mount_order: u32,
    compact: bool,
    compact_weather: bool,
}

fn packaged(root: &Path) -> Result<Vec<DiscoveredSlice>, Error> {
    if !root.is_dir() {
        return Err(format!(
            "CHROMATURM_SLICES must be an existing directory: {}",
            root.display()
        )
        .into());
    }
    let packages = slice_loader::discover_slices(root)
        .map_err(|e| format!("CHROMATURM_SLICES {}: {e}", root.display()))?;
    if packages.is_empty() {
        return Err(format!("CHROMATURM_SLICES {} contains no manifests", root.display()).into());
    }
    Ok(packages)
}

fn packages() -> Result<Vec<DiscoveredSlice>, Error> {
    if let Some(dir) = env::var_os("CHROMATURM_SLICES") {
        return packaged(Path::new(&dir));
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
    catalog_with_host(scenario, rain, WasmtimeSliceHost::new()?)
}

pub fn catalog_with_host(
    scenario: &str,
    rain: bool,
    host: WasmtimeSliceHost,
) -> Result<SliceCatalog, Error> {
    assemble(packages()?, scenario, rain, host)
}

fn assemble(
    packages: Vec<DiscoveredSlice>,
    scenario: &str,
    rain: bool,
    mut host: WasmtimeSliceHost,
) -> Result<SliceCatalog, Error> {
    let mut packages = packages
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
    catalog.setup_guard = Some(
        host.begin_setup(
            SliceResourceLimits::default()
                .with_fuel_per_tick(500_000_000)
                .with_epoch_timeout_ms(10_000),
        ),
    );
    let host = Arc::new(host);
    let mut verified = std::collections::BTreeMap::<String, Arc<[u8]>>::new();
    for (opts, pkg) in packages {
        if matches!(scenario, "roof" | "stress")
            && !(opts.compact || opts.compact_weather && (rain || scenario == "stress"))
        {
            continue;
        }
        let mut entry = SliceCatalogEntry::from_manifest(pkg.manifest, None);
        entry.sha256 = pkg.sha256;
        if let Some(path) = pkg.wasm_path {
            let host = host.clone();
            let manifest = entry.manifest.clone();
            let hash = entry.sha256.clone();
            let preset = if rain {
                format!("{scenario}-rain")
            } else {
                scenario.to_owned()
            };
            // Bind the bytes verified at discovery to the eventual approval.
            let raw = fs::read(&path)?;
            let bytes = if let Some(shared) = verified.get(&hash).filter(|b| b.as_ref() == raw) {
                Arc::clone(shared)
            } else {
                if slice_loader::sha256_hex(&raw) != hash {
                    return Err(
                        format!("component changed during discovery: {}", path.display()).into(),
                    );
                }
                let shared: Arc<[u8]> = raw.into();
                verified.insert(hash.clone(), Arc::clone(&shared));
                shared
            };
            entry.factory = Some(Box::new(move |approved| {
                let mut scope = WasiCapabilityScope::validate_manifest_request(
                    &manifest,
                    env::temp_dir().join("chromaturm").join(&manifest.id),
                    approved,
                )
                .map_err(|e| e.to_string())?;
                scope.scenario = Some(preset.clone());
                let artifact = host
                    .compile_slice(&manifest, Some(&bytes), &hash)
                    .map_err(|e| e.to_string())?;
                // Display passes process the full HUD on demand, outside the 4 ms
                // simulation budget. Keep fuel, memory, and capability limits intact.
                if manifest.projection_only {
                    let limits = host.limits().with_epoch_timeout_ms(50);
                    return host
                        .instantiate_wasm_slice_with_limits(&artifact, scope, limits)
                        .map(|guest| Box::new(guest) as Box<dyn chromaturm_core::Slice>)
                        .map_err(|e| e.to_string());
                }
                host.instantiate_slice(&artifact, scope)
                    .map_err(|e| e.to_string())
            }));
        }
        catalog.push_entry(entry);
    }
    Ok(catalog)
}

pub(crate) fn mount(
    sim: &mut Simulation,
    mut catalog: SliceCatalog,
) -> Result<SliceCatalog, Error> {
    let ids: Vec<_> = catalog
        .entries
        .iter()
        .filter(|e| e.manifest.elevated_capabilities().is_empty())
        .map(|e| e.manifest.id.clone())
        .collect();
    if ids.is_empty() {
        return Err("no available components for this scenario (check CHROMATURM_SLICES and manifest permissions)".into());
    }
    for id in ids {
        let visuals = catalog
            .mount_selected(sim, &id, &Default::default())
            .map_err(|reason| format!("cannot mount {id}: {reason}"))?;
        catalog.register_visuals(visuals);
    }
    Ok(catalog)
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

//! Runtime-generated packages for the headless city benchmark.
use super::*;
use chromaturm_core::StagedSliceOp;
use std::sync::atomic::{AtomicUsize, Ordering};

const COMPONENTS: usize = 500;
const DATA_PACKS: usize = 20;

struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("Failed to clean city staging directory: {e}");
        }
    }
}

fn stage(count: usize, binary: &[u8]) -> Result<Stage, Error> {
    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    let path = env::temp_dir().join(format!(
        "chromaturm-city-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path)?;
    let dir = Stage(path);
    let shared = dir.0.join("probe.wasm");
    fs::write(&shared, binary)?;
    for index in 0..count + DATA_PACKS {
        let id = format!("city_probe_{index:03}");
        let package = dir.0.join(&id);
        fs::create_dir(&package)?;
        let payload = if index < count {
            let path = package.join("slice.wasm");
            if fs::hard_link(&shared, &path).is_err() {
                fs::copy(&shared, path)?;
            }
            "wasm = \"slice.wasm\"".to_string()
        } else {
            format!(
                "[[elements]]\nid = \"{id}:fixture\"\ntags = [\"fixture\"]\nfallbacks = [\"core:prop_static\"]"
            )
        };
        fs::write(
            package.join("manifest.toml"),
            format!("id = \"{id}\"\nversion = \"1.0.0\"\nmount_order = 9999\n{payload}\n"),
        )?;
    }
    Ok(dir)
}

fn probe_binary() -> Result<Vec<u8>, Error> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    if !Command::new(env!("CARGO"))
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            "wasm32-wasip3",
            "-p",
            "lib-ui-contract",
            "--example",
            "city_probe",
        ])
        .status()?
        .success()
    {
        return Err("failed to compile the WASI city probe".into());
    }
    let target = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    Ok(fs::read(
        target.join("wasm32-wasip3/release/examples/city_probe.wasm"),
    )?)
}

pub(crate) fn city_catalog(sim: &mut Simulation) -> Result<SliceCatalog, Error> {
    if env::var_os("CHROMATURM_SLICES").is_some() {
        return Err("unset CHROMATURM_SLICES to benchmark all workspace components".into());
    }
    let mut real = packages()?;
    let count = COMPONENTS.saturating_sub(real.len()).max(1);
    let dir = stage(count, &probe_binary()?)?;
    let mut data = Vec::new();
    for pkg in slice_loader::discover_slices(&dir.0)? {
        if pkg.wasm_path.is_some() {
            real.push(pkg);
        } else {
            data.push(StagedSliceOp::MountDataOnly {
                naming: pkg.manifest.naming_catalog(),
                slice_id: pkg.manifest.id,
                sha256: pkg.sha256,
                elements: pkg
                    .manifest
                    .elements
                    .iter()
                    .map(|e| e.to_element_registration())
                    .collect(),
            });
        }
    }
    sim.stage_queue().stage_swap(data);
    // Stress budgets include the cost of hundreds of synchronous pawn callbacks.
    let limits = SliceResourceLimits::default()
        .with_fuel_per_tick(100_000_000)
        .with_epoch_timeout_ms(1000);
    let expected = real.len();
    let catalog = assemble(real, "city", false, WasmtimeSliceHost::with_limits(limits)?)?;
    let mut catalog = mount(sim, catalog)?;
    if sim.active_slice_ids().len() != expected || expected < COMPONENTS {
        return Err("incomplete city component set".into());
    }
    // Factories own the verified byte buffers and are no longer needed.
    catalog.entries.clear();
    Ok(catalog)
}

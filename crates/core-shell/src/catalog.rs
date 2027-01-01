//! Generic dependency-injected [`SliceCatalog`] decoupling `core-shell` from all `slice-*` crates.
//!
//! Composition roots (`crates/app-*`) or future WASI `.wasm` loaders populate a [`SliceCatalog`]
//! with candidate manifests, slice factories, visual descriptor palettes (`lib-render-desc`),
//! initial spawn templates, and optional store hooks.

use std::fmt;
use std::fs;
use std::path::Path;

use chromaturm_core::{
    Capability, CoreCommand, RawTypedStore, Slice, SliceManifest, SpawnEntityCmd, VoxelMaterialId,
    VoxelPos,
};
use lib_crypto::sha256_hex;
use lib_render_desc::{MaterialPalette, VoxelPrefabRegistry, WeatherVisualState};

use crate::ui::HudTelemetry;

/// Factory creating a fresh [`Slice`] instance when approved in the Slice Changes Modal.
pub type SliceFactory = Box<
    dyn Fn(&std::collections::BTreeSet<Capability>) -> Result<Box<dyn Slice>, String> + Send + Sync,
>;

/// Optional slice-defined build-designation builder translating a UI build click
/// into a typed [`CoreCommand`] (e.g., [`CoreCommand::DispatchContract`] for `DesignateBuild`).
pub type BuildVoxelCommandBuilder =
    Box<dyn Fn(VoxelPos, VoxelMaterialId) -> CoreCommand + Send + Sync>;

/// Optional reader translating slice-owned weather state in `TypedStore` into [`WeatherVisualState`].
pub type WeatherVisualReader =
    Box<dyn Fn(&dyn RawTypedStore) -> Option<WeatherVisualState> + Send + Sync>;

/// Optional reader populating generic [`HudTelemetry`] metrics from `TypedStore`.
pub type TelemetryReader = Box<dyn Fn(&dyn RawTypedStore) -> HudTelemetry + Send + Sync>;

/// One candidate slice entry presented in the Slice Changes Modal.
pub struct SliceCatalogEntry {
    pub manifest: SliceManifest,
    pub sha256: String,
    pub factory: Option<SliceFactory>,
}

impl fmt::Debug for SliceCatalogEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SliceCatalogEntry")
            .field("manifest_id", &self.manifest.id)
            .field("version", &self.manifest.version)
            .field("sha256", &self.sha256)
            .field("has_factory", &self.factory.is_some())
            .finish()
    }
}

impl SliceCatalogEntry {
    pub(crate) fn available(&self) -> bool {
        self.factory.is_some()
            || (self.manifest.wasm_entry.is_none()
                && (!self.manifest.text_assets.is_empty()
                    || !self.manifest.elements.is_empty()
                    || !self.manifest.naming_pools.is_empty()))
    }

    /// Constructs a catalog entry from an in-memory [`SliceManifest`] and optional native factory.
    pub fn from_manifest(manifest: SliceManifest, factory: Option<SliceFactory>) -> Self {
        let fingerprint = canonical_manifest_fingerprint(&manifest);
        let sha256 = sha256_hex(fingerprint.as_bytes());
        Self {
            manifest,
            sha256,
            factory,
        }
    }

    /// Reads and hashes a `manifest.toml` file from disk, pairing it with an optional factory.
    pub fn from_manifest_file(
        manifest_path: &Path,
        factory: Option<SliceFactory>,
    ) -> Result<Self, CatalogLoadError> {
        let raw = fs::read_to_string(manifest_path).map_err(|err| CatalogLoadError::Io {
            path: manifest_path.display().to_string(),
            reason: err.to_string(),
        })?;
        let manifest =
            SliceManifest::parse_toml(&raw).map_err(|reason| CatalogLoadError::Parse {
                path: manifest_path.display().to_string(),
                reason,
            })?;
        let sha256 = sha256_hex(raw.as_bytes());
        Ok(Self {
            manifest,
            sha256,
            factory,
        })
    }
}

/// Error returned while loading slice manifests into a [`SliceCatalog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogLoadError {
    Io { path: String, reason: String },
    Parse { path: String, reason: String },
}

impl fmt::Display for CatalogLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, reason } => {
                write!(f, "failed to read slice manifest '{path}': {reason}")
            }
            Self::Parse { path, reason } => {
                write!(f, "failed to parse slice manifest '{path}': {reason}")
            }
        }
    }
}

impl std::error::Error for CatalogLoadError {}

/// Injected descriptor & slice provider passed into [`crate::app_session::ShellAppSession`].
///
/// Decouples `chromaturm-shell` completely from concrete `slice-*` crates.
#[derive(Default)]
pub struct SliceCatalog {
    pub entries: Vec<SliceCatalogEntry>,
    pub setup_guard: Option<chromaturm_core::wasm_host::SetupGuard>,
    pub materials: MaterialPalette,
    pub prefabs: VoxelPrefabRegistry,
    pub initial_spawns: Vec<SpawnEntityCmd>,
    pub build_voxel_command: Option<BuildVoxelCommandBuilder>,
    pub weather_reader: Option<WeatherVisualReader>,
    pub telemetry_reader: Option<TelemetryReader>,
}

impl fmt::Debug for SliceCatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SliceCatalog")
            .field("entries", &self.entries)
            .field("material_count", &self.materials.len())
            .field("prefab_element_count", &self.prefabs.element_count())
            .field("prefab_tag_count", &self.prefabs.tag_count())
            .field("initial_spawns", &self.initial_spawns.len())
            .field(
                "has_build_voxel_command",
                &self.build_voxel_command.is_some(),
            )
            .field("has_weather_reader", &self.weather_reader.is_some())
            .field("has_telemetry_reader", &self.telemetry_reader.is_some())
            .finish()
    }
}

impl SliceCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_entry(&mut self, entry: SliceCatalogEntry) {
        self.entries.push(entry);
    }

    pub fn mount_selected(
        &self,
        sim: &mut chromaturm_core::Simulation,
        id: &str,
        approvals: &std::collections::BTreeSet<Capability>,
    ) -> Result<lib_render_desc::Visuals, String> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.manifest.id == id && e.available())
            .ok_or_else(|| format!("{id} unavailable: missing component"))?;
        let Some(factory) = entry.factory.as_ref() else {
            sim.stage_queue()
                .stage_swap(vec![chromaturm_core::StagedSliceOp::data_only(
                    &entry.manifest,
                    entry.sha256.clone(),
                )]);
            return Ok(Default::default());
        };
        let guest = factory(approvals)?;
        let visuals = guest.visuals();
        sim.mount_with_manifest(guest, Some(&entry.manifest))
            .map_err(|e| e.to_string())?;
        Ok(visuals)
    }

    pub fn register_visuals(&mut self, visuals: lib_render_desc::Visuals) {
        self.materials.extend(visuals.materials);
        self.prefabs.merge(visuals.prefabs);
    }

    pub fn read_weather(&self, store: &dyn RawTypedStore) -> Option<WeatherVisualState> {
        self.weather_reader
            .as_ref()
            .and_then(|reader| reader(store))
    }

    pub fn read_telemetry(&self, store: &dyn RawTypedStore) -> HudTelemetry {
        self.telemetry_reader
            .as_ref()
            .map_or_else(HudTelemetry::default, |reader| reader(store))
    }
}

pub fn canonical_manifest_fingerprint(manifest: &SliceManifest) -> String {
    let caps: Vec<String> = manifest
        .capabilities
        .iter()
        .map(Capability::to_canonical_string)
        .collect();
    let elems: Vec<&str> = manifest.elements.iter().map(|e| e.id.as_str()).collect();
    format!(
        "id={};version={};desc={};wasm={};caps={};elements={}",
        manifest.id,
        manifest.version,
        manifest.description,
        manifest.wasm_entry.as_deref().unwrap_or(""),
        caps.join(","),
        elems.join(","),
    )
}

#[test]
fn data_only_catalog_contributions_merge_by_owner_and_unmount_cleanly() {
    use chromaturm_core::{Simulation, WorldQuery};

    let mut catalog = SliceCatalog::new();
    let mut sim = Simulation::new(Default::default());
    for id in ["zeta", "alpha"] {
        let manifest = SliceManifest::parse_toml(&format!(
            r#"id = "{id}"
version = "1"
[naming.pools.weather]
roots = ["{id}"]
"#
        ))
        .unwrap();
        catalog.push_entry(SliceCatalogEntry::from_manifest(manifest, None));
        catalog
            .mount_selected(&mut sim, id, &Default::default())
            .unwrap();
    }
    sim.sim_tick();
    assert_eq!(sim.naming_pool("weather").unwrap().roots, ["alpha", "zeta"]);
    sim.queue_unmount_slice("alpha");
    sim.sim_tick();
    assert_eq!(sim.naming_pool("weather").unwrap().roots, ["zeta"]);
}

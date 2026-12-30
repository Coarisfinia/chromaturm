//! Uniform vertical content slice: `slice-biomes-cyberpunk`.
//!
//! Proves true slice-extensibility for Chromaturm's procedural worldgen by registering all
//! 9 cyberpunk biomes (spanning all 5 vertical strata + horizontal districts) and 5 modular
//! room prefabs purely through `lib-worldgen-contract` Tier 4 commands (`RegisterBiomeCmd` /
//! `RegisterPrefabCmd`). Unmounting this slice leaves `slice-worldgen` cleanly intact with
//! zero panics.

use chromaturm_slice_sdk::{
    BuiltSlice, ContentEntry, CoreEvent, CorePrimitive, EntrySpec, EventTopic, FallbackChain,
    RawTypedStore, SliceBuilder, SliceError, Snapshot, TickOutput, WorldQuery,
};
use lib_worldgen_contract::{
    RegisterBiomeCmd, RegisterPrefabCmd, UnregisterBiomeCmd, UnregisterPrefabCmd,
};

mod content;

pub use content::{
    CORP_DISTRICT_STREET, GEOTHERMAL_DARKNET_CORE, PREFAB_MAINTENANCE_SHAFT,
    PREFAB_RIPPERDOC_CLINIC, PREFAB_STREET_STOREFRONT, PREFAB_SUNKEN_SERVER_VAULT,
    PREFAB_UNDERCITY_SUBWAY, SKYLINE_PENTHOUSE, SKYLINE_SPIRE, SLUM_SPRAWL_STREET,
    SUNKEN_OLD_CITY_RUINS, SUNKEN_SERVER_VAULT, UNDERCITY_FLOODED_CISTERN,
    UNDERCITY_SERVICE_TUNNELS, cyberpunk_biomes, cyberpunk_prefabs,
};

pub const SLICE_ID: &str = "slice-biomes-cyberpunk";
pub const ELEMENT_MEGACITY_BIOMES: &str = "slice_biomes_cyberpunk:megacity_biomes";
const ENTRY_SNAPSHOT_VERSION: u32 = 1;

/// Co-located pure-Rust [`ContentEntry`] registering Chromaturm's cyberpunk biomes & prefabs.
#[derive(Debug, Default)]
pub struct CyberpunkBiomesEntry {
    registered: bool,
    pending_unregister: bool,
}

impl CyberpunkBiomesEntry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn request_unregister(&mut self) {
        self.pending_unregister = true;
    }

    fn emit_registrations(&self, out: &mut TickOutput) {
        for prefab in cyberpunk_prefabs() {
            out.push_contract_command(&RegisterPrefabCmd::new(prefab));
        }
        for biome in cyberpunk_biomes() {
            out.push_contract_command(&RegisterBiomeCmd::new(biome));
        }
    }

    fn emit_unregistrations(&self, out: &mut TickOutput) {
        for biome in cyberpunk_biomes() {
            out.push_contract_command(&UnregisterBiomeCmd {
                biome_id: biome.biome_id,
                owner_slice: SLICE_ID.to_string(),
            });
        }
        for prefab in cyberpunk_prefabs() {
            out.push_contract_command(&UnregisterPrefabCmd {
                prefab_id: prefab.prefab_id,
                owner_slice: SLICE_ID.to_string(),
            });
        }
    }
}

impl ContentEntry for CyberpunkBiomesEntry {
    fn spec(&self) -> EntrySpec {
        EntrySpec::new(
            ELEMENT_MEGACITY_BIOMES,
            "Chromaturm Cyberpunk Biomes & Prefabs",
            FallbackChain::builder().floor(CorePrimitive::PropStatic),
        )
        .with_tags(["worldgen_content", "cyberpunk_biomes"])
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted, EventTopic::SliceLifecycle]
    }

    fn on_event(
        &mut self,
        _tick: u64,
        event: &CoreEvent,
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
        _out: &mut TickOutput,
    ) {
        if let CoreEvent::SliceMounted(mounted_id) = event
            && (mounted_id == SLICE_ID || mounted_id == "slice-worldgen")
        {
            self.registered = false;
            self.pending_unregister = false;
        }
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let saw_tick_started = events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_)));
        if !saw_tick_started {
            return;
        }

        if self.pending_unregister {
            self.emit_unregistrations(out);
            self.pending_unregister = false;
            self.registered = false;
            return;
        }

        if !self.registered {
            self.emit_registrations(out);
            self.registered = true;
        }
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::new(
            ENTRY_SNAPSHOT_VERSION,
            vec![u8::from(self.registered), u8::from(self.pending_unregister)],
        ))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != ENTRY_SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-biomes-cyberpunk snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() != 2 {
            return Err(SliceError::new(
                "corrupt slice-biomes-cyberpunk snapshot length",
            ));
        }
        self.pending_unregister = snapshot.payload[1] != 0;
        self.registered = false;
        Ok(())
    }
}

/// Builds the ready-to-mount `slice-biomes-cyberpunk` [`BuiltSlice`] using [`SliceBuilder`].
pub fn build_cyberpunk_biomes_slice() -> BuiltSlice {
    SliceBuilder::new(SLICE_ID)
        .entry(CyberpunkBiomesEntry::new())
        .build()
}

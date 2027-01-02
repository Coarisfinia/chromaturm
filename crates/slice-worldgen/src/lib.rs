//! Uniform vertical slice: `slice-worldgen`.
//!
//! 100% data-driven deterministic procedural worldgen engine:
//! - Zero hardcoded cyberpunk biomes or prefabs inside this crate; all biomes and modular room
//!   prefabs are registered dynamically via `lib-worldgen-contract` Tier 4 commands.
//! - Multi-layer horizontal + vertical biome selection across all 5 strata.
//! - Hybrid strata noise carving + macro-grid modular room prefab stamping.
//! - 2.5D fog-of-war exploration + lazy modified-chunk tracking + lossless binary save/load.

use chromaturm_slice_sdk::{
    ChunkCoord, ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EventTopic,
    FallbackChain, RawTypedStore, Slice, SliceError, Snapshot, TAG_ACTOR_PAWN, TickOutput,
    TypedStore, VoxelPos, WorldQuery, decode_contract_commands,
};
use lib_door_contract::{DOORS_SUMMARY_KEY, RevealZoneBounds};
use lib_worldgen_contract::{
    BiomeId, BiomeSpec, GenerateRegionCmd, MarkChunkModifiedCmd, PrefabId, RegisterBiomeCmd,
    RegisterPrefabCmd, RevealFogCmd, RevealZoneCmd, RoomPrefabDesc, SetWorldGenModeCmd,
    SetWorldSeedCmd, UnregisterBiomeCmd, UnregisterPrefabCmd, WorldGenMode,
    WorldGenModeChangedEvent, WorldSeed, chunk_coord_for_voxel,
};

mod sim;
mod state;

pub use sim::{horizontal_district_noise_permille, select_biome, strata_carve_noise_permille};
pub use state::{FogCellCoord, GeneratedChunkRecord, WorldgenState};

pub const SLICE_ID: &str = "slice-worldgen";
pub const DEFAULT_WORLD_SEED: WorldSeed = WorldSeed(0x2077_C0DE_0001_0027);
const PAWN_SCAN_FOG_RADIUS: u16 = 6;

/// Uniform vertical slice owning procedural world generation, 2.5D fog-of-war, and
/// lazy modified-chunk tracking.
#[derive(Debug)]
pub struct WorldgenSlice {
    state: WorldgenState,
}

impl Default for WorldgenSlice {
    fn default() -> Self {
        Self::new(DEFAULT_WORLD_SEED)
    }
}

impl WorldgenSlice {
    pub fn new(seed: WorldSeed) -> Self {
        Self {
            state: WorldgenState::new(seed),
        }
    }

    pub const fn seed(&self) -> WorldSeed {
        self.state.seed
    }

    pub const fn mode(&self) -> WorldGenMode {
        self.state.mode
    }

    pub fn biome_count(&self) -> usize {
        self.state.biomes.len()
    }

    pub fn prefab_count(&self) -> usize {
        self.state.prefabs.len()
    }

    pub fn generated_chunk_count(&self) -> usize {
        self.state.generated_chunks.len()
    }

    pub fn is_chunk_modified(&self, chunk: ChunkCoord) -> bool {
        self.state.modified_chunks.contains(&chunk)
    }

    pub fn revealed_fog_cell_count(&self) -> usize {
        self.state.revealed_fog_cells.len()
    }

    pub fn halo_fog_cell_count(&self) -> usize {
        self.state.halo_fog_cells.len()
    }

    pub fn get_biome(&self, id: BiomeId) -> Option<&BiomeSpec> {
        self.state.biomes.get(&id)
    }

    pub fn get_prefab(&self, id: PrefabId) -> Option<&RoomPrefabDesc> {
        self.state.prefabs.get(&id)
    }

    pub fn state(&self) -> &WorldgenState {
        &self.state
    }
}

impl Slice for WorldgenSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::VoxelChanged,
            EventTopic::EntityMoved,
            EventTopic::SliceLifecycle,
        ]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<SetWorldSeedCmd>(),
            ContractTopic::of_command::<SetWorldGenModeCmd>(),
            ContractTopic::of_command::<RegisterBiomeCmd>(),
            ContractTopic::of_command::<UnregisterBiomeCmd>(),
            ContractTopic::of_command::<RegisterPrefabCmd>(),
            ContractTopic::of_command::<UnregisterPrefabCmd>(),
            ContractTopic::of_command::<GenerateRegionCmd>(),
            ContractTopic::of_command::<RevealFogCmd>(),
            ContractTopic::of_command::<RevealZoneCmd>(),
            ContractTopic::of_command::<MarkChunkModifiedCmd>(),
        ];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_worldgen:world_generator",
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            )
            .with_tag("worldgen")
            .with_tag("procedural"),
        ]
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();

        // Expire stale self-suppression entries from earlier ticks (e.g., no-op SetVoxel writes).
        if let Some(last_tick) = self.state.last_suppress_tick
            && tick > last_tick.saturating_add(1)
        {
            self.state.suppress_self_voxel_events.clear();
            self.state.last_suppress_tick = None;
        }

        // 1. Apply seed, mode, biome, prefab, and modified-chunk administrative commands first.
        for cmd in decode_contract_commands::<SetWorldSeedCmd>(events)
            .into_iter()
            .flatten()
        {
            if self.state.seed != cmd.seed {
                self.state.seed = cmd.seed;
                self.state.dirty_summary = true;
            }
        }

        for cmd in decode_contract_commands::<SetWorldGenModeCmd>(events)
            .into_iter()
            .flatten()
        {
            self.state.mode = cmd.mode;
            self.state.surface_y = cmd.surface_y;
            self.state.surface_material = cmd.surface_material;
            self.state.subsurface_material = cmd.subsurface_material;
            if cmd.reset_generated_chunks {
                self.state.generated_chunks.clear();
                self.state.modified_chunks.clear();
                self.state.revealed_fog_cells.clear();
                self.state.halo_fog_cells.clear();
                self.state.dirty_chunks.clear();
                self.state.force_clear_air = true;
            }
            self.state.dirty_summary = true;
            let landing_pos = VoxelPos::new(0, cmd.surface_y.saturating_add(1), 2);
            out.push_contract_event(&WorldGenModeChangedEvent {
                mode: cmd.mode,
                seed: self.state.seed,
                surface_y: cmd.surface_y,
                landing_pos,
            });
        }

        for cmd in decode_contract_commands::<RegisterBiomeCmd>(events)
            .into_iter()
            .flatten()
        {
            if cmd.spec.validate().is_ok() {
                self.state.biomes.insert(cmd.spec.biome_id, cmd.spec);
                self.state.dirty_summary = true;
            }
        }

        for cmd in decode_contract_commands::<UnregisterBiomeCmd>(events)
            .into_iter()
            .flatten()
        {
            let should_remove = self
                .state
                .biomes
                .get(&cmd.biome_id)
                .is_some_and(|existing| existing.owner_slice == cmd.owner_slice);
            if should_remove {
                self.state.biomes.remove(&cmd.biome_id);
                self.state.dirty_summary = true;
            }
        }

        for cmd in decode_contract_commands::<RegisterPrefabCmd>(events)
            .into_iter()
            .flatten()
        {
            if cmd.prefab.validate().is_ok() {
                self.state.prefabs.insert(cmd.prefab.prefab_id, cmd.prefab);
                self.state.dirty_summary = true;
            }
        }

        for cmd in decode_contract_commands::<UnregisterPrefabCmd>(events)
            .into_iter()
            .flatten()
        {
            let should_remove = self
                .state
                .prefabs
                .get(&cmd.prefab_id)
                .is_some_and(|existing| existing.owner_slice == cmd.owner_slice);
            if should_remove {
                self.state.prefabs.remove(&cmd.prefab_id);
                self.state.dirty_summary = true;
            }
        }

        for cmd in decode_contract_commands::<MarkChunkModifiedCmd>(events)
            .into_iter()
            .flatten()
        {
            if self.state.modified_chunks.insert(cmd.chunk) {
                self.state.dirty_chunks.insert(cmd.chunk);
                self.state.dirty_summary = true;
            }
        }

        // 2. Track external/player voxel mutations, pawn movement, and slice unmounts.
        for event in events {
            match event {
                CoreEvent::SliceUnmounted(unmounted_id) => {
                    let prev_biomes = self.state.biomes.len();
                    let prev_prefabs = self.state.prefabs.len();
                    self.state
                        .biomes
                        .retain(|_, spec| spec.owner_slice != *unmounted_id);
                    self.state
                        .prefabs
                        .retain(|_, prefab| prefab.owner_slice != *unmounted_id);
                    if self.state.biomes.len() != prev_biomes
                        || self.state.prefabs.len() != prev_prefabs
                    {
                        self.state.dirty_summary = true;
                    }
                }
                CoreEvent::VoxelChanged(changed) => {
                    if self.state.suppress_self_voxel_events.remove(&changed.pos) {
                        continue;
                    }
                    let chunk = chunk_coord_for_voxel(changed.pos);
                    if self.state.generated_chunks.contains_key(&chunk)
                        && self.state.modified_chunks.insert(chunk)
                    {
                        self.state.dirty_chunks.insert(chunk);
                        self.state.dirty_summary = true;
                    }
                }
                CoreEvent::EntityMoved(moved)
                    if !self.state.generated_chunks.is_empty()
                        && query.entity_has_tag(moved.entity, TAG_ACTOR_PAWN) =>
                {
                    let pos = VoxelPos::new(
                        moved.to.position.x.floor() as i32,
                        moved.to.position.y.floor() as i32,
                        moved.to.position.z.floor() as i32,
                    );
                    let chunk = chunk_coord_for_voxel(pos);
                    if self.state.generated_chunks.contains_key(&chunk) {
                        let occluded_zones: Vec<RevealZoneBounds> = store
                            .get(DOORS_SUMMARY_KEY)
                            .ok()
                            .flatten()
                            .map(|doors| {
                                doors
                                    .doors
                                    .into_iter()
                                    .filter(|d| {
                                        d.occludes_fog
                                            && d.state.is_closed()
                                            && !d.exterior_revealed
                                    })
                                    .filter_map(|d| d.linked_reveal_zone)
                                    .collect()
                            })
                            .unwrap_or_default();
                        sim::reveal_fog_with_occluders(
                            &mut self.state,
                            RevealFogCmd::new(pos, PAWN_SCAN_FOG_RADIUS),
                            &occluded_zones,
                            &mut out,
                        );
                    }
                }
                _ => {}
            }
        }

        // 3. Process region generation & explicit 2.5D fog-of-war reveals.
        for cmd in decode_contract_commands::<GenerateRegionCmd>(events)
            .into_iter()
            .flatten()
        {
            sim::generate_region(&mut self.state, cmd, &mut out);
            if !self.state.suppress_self_voxel_events.is_empty() {
                self.state.last_suppress_tick = Some(tick);
            }
        }

        for cmd in decode_contract_commands::<RevealFogCmd>(events)
            .into_iter()
            .flatten()
        {
            sim::reveal_fog(&mut self.state, cmd, &mut out);
        }

        for cmd in decode_contract_commands::<RevealZoneCmd>(events)
            .into_iter()
            .flatten()
        {
            sim::reveal_zone(&mut self.state, cmd, &mut out);
        }

        // 4. Publish dirty Tier 3 snapshots only when state changed.
        sim::flush_store_snapshots(&mut self.state, store);

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.state.encode_snapshot()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.state.decode_snapshot(snapshot)
    }
}

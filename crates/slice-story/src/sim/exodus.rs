//! Resolution 3: Ascension / Exodus (*"Above the Smog"* — Multi-World Continuation, Not Game Over).
//!
//! Hijack a heavy Corp Sky-Liner / Orbital Shuttle from a Megacorp rooftop sky-dock (`#59`),
//! load chosen pawns (preserving full roster, 42-part anatomy `#18`, inventory + shrunk pocket
//! furniture/vending machines `#34`, and `#31` provenance), and punch through the acid-rain
//! cloud deck to either a Different City (100 km away, landing directly on a neutral Megacorp
//! tower rooftop) or a Different Planet (v1 Minecraft Superflat plains with infinite stone down).

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{RawTypedStore, TickOutput, TypedStore, VoxelPos};
use lib_inventory_contract::entity_inventory_snapshot_key;
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd, entity_provenance_key};
use lib_stat_contract::tags::{BANDWIDTH, STABILITY, TEMPO};
use lib_stat_contract::{BodyPartId, entity_stat_snapshot_key};
use lib_story_contract::{
    BoardSkyLinerCmd, ExodusDestination, ExodusLaunchedEvent, HijackSkyLinerCmd, LaunchExodusCmd,
    OBEDIENCE_FIRMWARE_STUB_TAG, REDACTED_ORIGIN_BATCH_TAG, RegisterSkyLinerCmd,
    ShuttleAnatomyPartState, ShuttleCargoEntry, ShuttleManifestSnapshot, ShuttlePawnManifest,
    StoryAct, StoryResolution, StoryResolvedEvent,
};
use lib_worldgen_contract::{
    DEFAULT_ROOFTOP_LANDING_Y, DEFAULT_SUPERFLAT_SURFACE_Y, SetWorldGenModeCmd, SetWorldSeedCmd,
};

use crate::state::{ShuttleRecord, StoryState};

pub fn handle_register_skyliner(state: &mut StoryState, cmd: RegisterSkyLinerCmd) {
    state.shuttles.insert(
        cmd.shuttle_id,
        ShuttleRecord {
            shuttle_id: cmd.shuttle_id,
            base_id: cmd.base_id,
            rooftop_pos: cmd.rooftop_pos,
            max_passengers: cmd.max_passengers.max(1),
            hijacked_by: None,
            launched: false,
            boarded_pawns: BTreeMap::new(),
        },
    );
    state.dirty_summary = true;
}

pub fn handle_hijack_skyliner(
    state: &mut StoryState,
    cmd: HijackSkyLinerCmd,
    out: &mut TickOutput,
) {
    let Some(shuttle) = state.shuttles.get_mut(&cmd.shuttle_id) else {
        return;
    };
    if shuttle.launched || shuttle.hijacked_by.is_some() {
        return;
    }
    shuttle.hijacked_by = Some(cmd.actor_id);
    state.dirty_summary = true;

    out.push_contract_command(&RecordProvenanceCmd::new(
        cmd.actor_id,
        ProvenanceEventKind::Custom,
        format!(
            "Hijacked Corp Sky-Liner #{} from Megacorp rooftop sky-dock",
            cmd.shuttle_id.as_u64()
        ),
    ));
}

pub fn handle_board_skyliner(
    state: &mut StoryState,
    cmd: BoardSkyLinerCmd,
    store: &dyn RawTypedStore,
) {
    let Some(shuttle) = state.shuttles.get_mut(&cmd.shuttle_id) else {
        return;
    };
    if shuttle.launched || shuttle.hijacked_by.is_none() {
        return;
    }
    if !shuttle.boarded_pawns.contains_key(&cmd.pawn_id)
        && shuttle.boarded_pawns.len() >= usize::from(shuttle.max_passengers)
    {
        return;
    }

    // 1. Origin & Holo-Faceplate metadata.
    let origin = state.pawn_origins.get(&cmd.pawn_id);
    let mut display_name = origin
        .map(|o| o.display_name.clone())
        .unwrap_or_else(|| format!("Pawn #{}", cmd.pawn_id.to_u64()));
    let origin_batch_tag = origin
        .map(|o| o.origin_batch_tag.clone())
        .unwrap_or_else(|| REDACTED_ORIGIN_BATCH_TAG.to_string());
    let faceplate_firmware_tag = origin
        .map(|o| o.faceplate_firmware_tag.clone())
        .unwrap_or_else(|| OBEDIENCE_FIRMWARE_STUB_TAG.to_string());
    let open_faceplate = origin.is_some_and(|o| o.open_faceplate || o.liberated);

    // 2. Live baseline stats & 42-part `#18` anatomy HP from Tier 3 `slice-pawn-stats`.
    let stat_snap = store
        .get(entity_stat_snapshot_key(cmd.pawn_id))
        .ok()
        .flatten();
    let (bandwidth, tempo, stability) = stat_snap
        .as_ref()
        .map(|snap| {
            let bw = snap.get(BANDWIDTH).map_or(15.0, |v| v.effective_value);
            let tp = snap.get(TEMPO).map_or(15.0, |v| v.effective_value);
            let st = snap.get(STABILITY).map_or(15.0, |v| v.effective_value);
            (bw, tp, st)
        })
        .unwrap_or((15.0, 15.0, 15.0));

    let mut anatomy_parts = cmd.anatomy_parts;
    if anatomy_parts.is_empty()
        && let Some(snap) = stat_snap.as_ref()
    {
        for part in BodyPartId::ALL {
            if let Some(entry) = snap.get_by_id(part.stat_id()) {
                anatomy_parts.push(ShuttleAnatomyPartState {
                    part_id: part.as_u8(),
                    hp: entry.effective_value,
                    max_hp: entry.base_value,
                    cyber_tag: String::new(),
                });
            }
        }
    }

    // 3. Live inventory & shrunk pocket cargo (`#29` + `#34`) from Tier 3 `slice-inventory`.
    let mut pocket_cargo = cmd.extra_pocket_cargo;
    if let Ok(Some(inv)) = store.get(entity_inventory_snapshot_key(cmd.pawn_id)) {
        for item in inv
            .carried_in_hands
            .into_iter()
            .chain(inv.equipped)
            .chain(inv.contained_items)
        {
            if pocket_cargo.iter().any(|c| c.item_id == item.entity) {
                continue;
            }
            let is_shrunk = item.shrink_scale < 0.999;
            pocket_cargo.push(ShuttleCargoEntry {
                item_id: item.entity,
                label: item.name,
                is_shrunk,
                shrink_factor: item.shrink_scale,
                mass_kg: item.effective_weight_kg,
                tags: Vec::new(),
            });
        }
    }

    // 4. Live provenance ledger (`#31`) from Tier 3 `slice-provenance`.
    let mut provenance_lines = cmd.extra_provenance_lines;
    if let Ok(Some(prov)) = store.get(entity_provenance_key(cmd.pawn_id)) {
        if !prov.display_name.is_empty() {
            display_name = prov.display_name;
        }
        for entry in prov.entries {
            let line = entry.format_line();
            if !provenance_lines.contains(&line) {
                provenance_lines.push(line);
            }
        }
    }

    shuttle.boarded_pawns.insert(
        cmd.pawn_id,
        ShuttlePawnManifest {
            pawn_id: cmd.pawn_id,
            display_name,
            origin_batch_tag,
            faceplate_firmware_tag,
            open_faceplate,
            bandwidth,
            tempo,
            stability,
            anatomy_parts,
            pocket_cargo,
            provenance_lines,
        },
    );
    state.dirty_summary = true;
}

pub fn handle_launch_exodus(
    state: &mut StoryState,
    tick: u64,
    cmd: LaunchExodusCmd,
    out: &mut TickOutput,
) {
    let Some(shuttle) = state.shuttles.get_mut(&cmd.shuttle_id) else {
        return;
    };
    if shuttle.launched || shuttle.hijacked_by.is_none() || shuttle.boarded_pawns.is_empty() {
        return;
    }

    shuttle.launched = true;
    let pawns: Vec<ShuttlePawnManifest> = shuttle.boarded_pawns.values().cloned().collect();
    let boarded_pawns = pawns.len() as u32;

    state.world_generation_index = state.world_generation_index.saturating_add(1);
    let world_generation_index = state.world_generation_index;

    let (resolution, mode_cmd, landing_pos) = match cmd.destination {
        ExodusDestination::DifferentCity { .. } => (
            StoryResolution::ExodusDifferentCity,
            SetWorldGenModeCmd::city_transfer_landing(DEFAULT_ROOFTOP_LANDING_Y),
            VoxelPos::new(0, DEFAULT_ROOFTOP_LANDING_Y + 1, 2),
        ),
        ExodusDestination::DifferentPlanet => (
            StoryResolution::ExodusDifferentPlanet,
            SetWorldGenModeCmd::planetary_superflat(DEFAULT_SUPERFLAT_SURFACE_Y),
            VoxelPos::new(0, DEFAULT_SUPERFLAT_SURFACE_Y + 1, 2),
        ),
    };

    let manifest = ShuttleManifestSnapshot {
        shuttle_id: cmd.shuttle_id,
        world_generation_index,
        destination: cmd.destination,
        destination_seed: cmd.next_seed,
        landing_pos,
        launched_at_tick: tick,
        pawns,
    };
    let shrunk_cargo_items = manifest.total_shrunk_cargo() as u32;

    state.last_shuttle_manifest = Some(manifest);
    state.dirty_manifest = true;
    state.act = StoryAct::Resolved;
    state.resolution = resolution;
    state.dirty_summary = true;

    // Transition `slice-worldgen` to the fresh destination seed & worldgen mode!
    out.push_contract_command(&SetWorldSeedCmd::new(cmd.next_seed));
    out.push_contract_command(&mode_cmd);

    out.push_contract_event(&ExodusLaunchedEvent {
        shuttle_id: cmd.shuttle_id,
        destination: cmd.destination,
        next_seed: cmd.next_seed,
        landing_pos,
        boarded_pawns,
        shrunk_cargo_items,
        world_generation_index,
    });
    out.push_contract_event(&StoryResolvedEvent {
        resolution,
        is_continuation: true,
        tick,
    });
}

//! Lossless deterministic binary snapshot codec for `slice-story`.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{CodecError, SchemaTyped, SliceError, Snapshot};
use lib_factions_contract::{FactionBaseId, FactionId};
use lib_story_contract::codec::{
    ByteReader, write_entity, write_opt_entity, write_str, write_u32, write_u64, write_voxel_pos,
};
use lib_story_contract::{
    PawnBlueprintSpec, ShuttleId, ShuttleManifestSnapshot, ShuttlePawnManifest, StoryAct,
    StoryResolution, VatId, VatOwnerKind,
};

use super::{
    BroadcastSpireRecord, FabricationVatRecord, FactionEcologyRecord, PawnOriginRecord,
    RecallProtocolState, SNAPSHOT_VERSION, ShuttleRecord, StoryState,
};

const MAX_SNAP_ORIGINS: usize = 512;
const MAX_SNAP_VATS: usize = 256;
const MAX_SNAP_FACTIONS: usize = 256;
const MAX_SNAP_SHUTTLES: usize = 64;
const MAX_SNAP_RELAYS: usize = 256;
const MAX_SNAP_BOARDED: usize = 64;

pub(super) fn encode_state(state: &StoryState) -> Result<Snapshot, SliceError> {
    let mut out = Vec::new();
    out.push(state.act.as_u8());
    out.push(state.resolution.as_u8());
    write_u32(&mut out, state.world_generation_index);
    write_u64(&mut out, state.rng_state);
    write_u32(&mut out, state.root_keys_extracted);

    match state.broadcast_spire {
        Some(spire) => {
            out.push(1);
            write_entity(&mut out, spire.entity_id);
            write_voxel_pos(&mut out, spire.pos);
        }
        None => out.push(0),
    }

    out.push(u8::from(state.root_patch_transmitted));
    out.push(u8::from(state.synthetic_printing_extinct));
    write_u32(&mut out, state.total_fabricated);
    write_u32(&mut out, state.total_deserters);
    write_u32(&mut out, state.total_proxy_wars);
    write_u32(&mut out, state.total_excess_burned);

    // Recall protocol state
    out.push(u8::from(state.recall.armed));
    out.push(u8::from(state.recall.fired));
    out.push(u8::from(state.recall.neutralized_by_root_patch));
    write_u64(&mut out, state.recall.armed_at_tick);
    write_u64(&mut out, state.recall.deadline_tick);
    write_u32(&mut out, state.recall.affected_pawn_count);
    write_u32(&mut out, state.recall.spared_open_faceplate_count);
    let relay_len = state.recall.relay_entity_ids.len().min(MAX_SNAP_RELAYS);
    write_u32(&mut out, relay_len as u32);
    for &relay in state.recall.relay_entity_ids.iter().take(relay_len) {
        write_entity(&mut out, relay);
    }

    // Pawn origins
    let origin_len = state.pawn_origins.len().min(MAX_SNAP_ORIGINS);
    write_u32(&mut out, origin_len as u32);
    for origin in state.pawn_origins.values().take(origin_len) {
        write_entity(&mut out, origin.pawn_id);
        write_str(&mut out, &origin.display_name);
        write_str(&mut out, &origin.origin_batch_tag);
        write_str(&mut out, &origin.faceplate_firmware_tag);
        out.push(u8::from(origin.open_faceplate));
        out.push(u8::from(origin.liberated));
        out.push(u8::from(origin.recalled));
    }

    // Fabrication vats
    let vat_len = state.vats.len().min(MAX_SNAP_VATS);
    write_u32(&mut out, vat_len as u32);
    for vat in state.vats.values().take(vat_len) {
        write_u64(&mut out, vat.vat_id.as_u64());
        write_u64(&mut out, vat.base_id.as_u64());
        write_u64(&mut out, vat.faction_id.as_u64());
        out.push(vat.owner.as_u8());
        write_voxel_pos(&mut out, vat.pos);
        out.push(u8::from(vat.discovered));
        out.push(u8::from(vat.destroyed));
        out.push(u8::from(vat.root_key_extracted));
        write_u64(&mut out, vat.production_interval_ticks);
        write_u64(&mut out, vat.next_batch_tick);
        vat.blueprint.encode_into(&mut out);
        write_u32(&mut out, vat.batches_produced);
        write_u32(&mut out, vat.compliant_produced);
        write_u32(&mut out, vat.deserters_produced);
    }

    // Faction ecology
    let fac_len = state.factions.len().min(MAX_SNAP_FACTIONS);
    write_u32(&mut out, fac_len as u32);
    for fac in state.factions.values().take(fac_len) {
        write_u64(&mut out, fac.faction_id.as_u64());
        out.push(u8::from(fac.is_megacorp));
        write_u32(&mut out, fac.population);
        write_u32(&mut out, fac.soft_pop_cap);
        write_u32(&mut out, fac.desertion_received);
        write_u32(&mut out, fac.excess_burned_total);
        write_u32(&mut out, fac.proxy_wars_launched);
    }

    // Shuttles
    let shuttle_len = state.shuttles.len().min(MAX_SNAP_SHUTTLES);
    write_u32(&mut out, shuttle_len as u32);
    for shuttle in state.shuttles.values().take(shuttle_len) {
        write_u64(&mut out, shuttle.shuttle_id.as_u64());
        write_u64(&mut out, shuttle.base_id.as_u64());
        write_voxel_pos(&mut out, shuttle.rooftop_pos);
        out.push(shuttle.max_passengers);
        write_opt_entity(&mut out, shuttle.hijacked_by);
        out.push(u8::from(shuttle.launched));
        let boarded_len = shuttle.boarded_pawns.len().min(MAX_SNAP_BOARDED);
        write_u32(&mut out, boarded_len as u32);
        for pawn in shuttle.boarded_pawns.values().take(boarded_len) {
            pawn.encode_into(&mut out);
        }
    }

    // Last cross-world shuttle manifest
    match &state.last_shuttle_manifest {
        Some(manifest) => {
            out.push(1);
            let encoded = manifest.encode();
            write_u32(&mut out, encoded.len() as u32);
            out.extend_from_slice(&encoded);
        }
        None => out.push(0),
    }

    Ok(Snapshot::new(SNAPSHOT_VERSION, out))
}

pub(super) fn decode_state(snapshot: Snapshot) -> Result<StoryState, SliceError> {
    if snapshot.schema_version != SNAPSHOT_VERSION {
        return Err(SliceError::new(format!(
            "unsupported slice-story snapshot version {}",
            snapshot.schema_version
        )));
    }
    let map_err = |e: CodecError| SliceError::new(format!("corrupt slice-story snapshot: {e}"));
    let mut r = ByteReader::new(&snapshot.payload);

    let mut state = StoryState::new();
    state.act = StoryAct::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
    state.resolution = StoryResolution::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
    state.world_generation_index = r.read_u32().map_err(map_err)?;
    state.rng_state = r.read_u64().map_err(map_err)?;
    state.root_keys_extracted = r.read_u32().map_err(map_err)?;

    state.broadcast_spire = if r.read_bool().map_err(map_err)? {
        Some(BroadcastSpireRecord {
            entity_id: r.read_entity().map_err(map_err)?,
            pos: r.read_voxel_pos().map_err(map_err)?,
        })
    } else {
        None
    };

    state.root_patch_transmitted = r.read_bool().map_err(map_err)?;
    state.synthetic_printing_extinct = r.read_bool().map_err(map_err)?;
    state.total_fabricated = r.read_u32().map_err(map_err)?;
    state.total_deserters = r.read_u32().map_err(map_err)?;
    state.total_proxy_wars = r.read_u32().map_err(map_err)?;
    state.total_excess_burned = r.read_u32().map_err(map_err)?;

    let armed = r.read_bool().map_err(map_err)?;
    let fired = r.read_bool().map_err(map_err)?;
    let neutralized = r.read_bool().map_err(map_err)?;
    let armed_at_tick = r.read_u64().map_err(map_err)?;
    let deadline_tick = r.read_u64().map_err(map_err)?;
    let affected_pawn_count = r.read_u32().map_err(map_err)?;
    let spared_open_faceplate_count = r.read_u32().map_err(map_err)?;
    let relay_count = r.read_u32().map_err(map_err)? as usize;
    if relay_count > MAX_SNAP_RELAYS {
        return Err(SliceError::new("snapshot relay count exceeds limit"));
    }
    let mut relay_entity_ids = BTreeSet::new();
    for _ in 0..relay_count {
        relay_entity_ids.insert(r.read_entity().map_err(map_err)?);
    }
    state.recall = RecallProtocolState {
        armed,
        fired,
        neutralized_by_root_patch: neutralized,
        armed_at_tick,
        deadline_tick,
        relay_entity_ids,
        affected_pawn_count,
        spared_open_faceplate_count,
    };

    let origin_count = r.read_u32().map_err(map_err)? as usize;
    if origin_count > MAX_SNAP_ORIGINS {
        return Err(SliceError::new("snapshot pawn origins exceed limit"));
    }
    for _ in 0..origin_count {
        let rec = PawnOriginRecord {
            pawn_id: r.read_entity().map_err(map_err)?,
            display_name: r.read_str().map_err(map_err)?,
            origin_batch_tag: r.read_str().map_err(map_err)?,
            faceplate_firmware_tag: r.read_str().map_err(map_err)?,
            open_faceplate: r.read_bool().map_err(map_err)?,
            liberated: r.read_bool().map_err(map_err)?,
            recalled: r.read_bool().map_err(map_err)?,
        };
        state.pawn_origins.insert(rec.pawn_id, rec);
    }

    let vat_count = r.read_u32().map_err(map_err)? as usize;
    if vat_count > MAX_SNAP_VATS {
        return Err(SliceError::new("snapshot vat count exceeds limit"));
    }
    for _ in 0..vat_count {
        let vat = FabricationVatRecord {
            vat_id: VatId::new(r.read_u64().map_err(map_err)?),
            base_id: FactionBaseId::from_u64(r.read_u64().map_err(map_err)?),
            faction_id: FactionId::from_u64(r.read_u64().map_err(map_err)?),
            owner: VatOwnerKind::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?,
            pos: r.read_voxel_pos().map_err(map_err)?,
            discovered: r.read_bool().map_err(map_err)?,
            destroyed: r.read_bool().map_err(map_err)?,
            root_key_extracted: r.read_bool().map_err(map_err)?,
            production_interval_ticks: r.read_u64().map_err(map_err)?,
            next_batch_tick: r.read_u64().map_err(map_err)?,
            blueprint: PawnBlueprintSpec::decode_from(&mut r).map_err(map_err)?,
            batches_produced: r.read_u32().map_err(map_err)?,
            compliant_produced: r.read_u32().map_err(map_err)?,
            deserters_produced: r.read_u32().map_err(map_err)?,
        };
        state.vats.insert(vat.vat_id, vat);
    }

    let fac_count = r.read_u32().map_err(map_err)? as usize;
    if fac_count > MAX_SNAP_FACTIONS {
        return Err(SliceError::new(
            "snapshot faction ecology count exceeds limit",
        ));
    }
    for _ in 0..fac_count {
        let fac = FactionEcologyRecord {
            faction_id: FactionId::from_u64(r.read_u64().map_err(map_err)?),
            is_megacorp: r.read_bool().map_err(map_err)?,
            population: r.read_u32().map_err(map_err)?,
            soft_pop_cap: r.read_u32().map_err(map_err)?,
            desertion_received: r.read_u32().map_err(map_err)?,
            excess_burned_total: r.read_u32().map_err(map_err)?,
            proxy_wars_launched: r.read_u32().map_err(map_err)?,
        };
        state.factions.insert(fac.faction_id, fac);
    }

    let shuttle_count = r.read_u32().map_err(map_err)? as usize;
    if shuttle_count > MAX_SNAP_SHUTTLES {
        return Err(SliceError::new("snapshot shuttle count exceeds limit"));
    }
    for _ in 0..shuttle_count {
        let shuttle_id = ShuttleId::new(r.read_u64().map_err(map_err)?);
        let base_id = FactionBaseId::from_u64(r.read_u64().map_err(map_err)?);
        let rooftop_pos = r.read_voxel_pos().map_err(map_err)?;
        let max_passengers = r.read_u8().map_err(map_err)?;
        let hijacked_by = r.read_opt_entity().map_err(map_err)?;
        let launched = r.read_bool().map_err(map_err)?;
        let boarded_count = r.read_u32().map_err(map_err)? as usize;
        if boarded_count > MAX_SNAP_BOARDED {
            return Err(SliceError::new("snapshot boarded pawns exceed limit"));
        }
        let mut boarded_pawns = BTreeMap::new();
        for _ in 0..boarded_count {
            let pawn = ShuttlePawnManifest::decode_from(&mut r).map_err(map_err)?;
            boarded_pawns.insert(pawn.pawn_id, pawn);
        }
        state.shuttles.insert(
            shuttle_id,
            ShuttleRecord {
                shuttle_id,
                base_id,
                rooftop_pos,
                max_passengers,
                hijacked_by,
                launched,
                boarded_pawns,
            },
        );
    }

    if r.read_bool().map_err(map_err)? {
        let len = r.read_u32().map_err(map_err)? as usize;
        let bytes = r.read_slice(len).map_err(map_err)?;
        state.last_shuttle_manifest =
            Some(ShuttleManifestSnapshot::decode(bytes).map_err(map_err)?);
        state.dirty_manifest = true;
    }

    r.finish().map_err(map_err)?;
    state.recompute_next_due_tick();
    state.dirty_summary = true;
    Ok(state)
}

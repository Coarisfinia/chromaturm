//! Lossless versioned deterministic binary save/load codec for [`FactionsState`].

use chromaturm_slice_sdk::{CodecError, SliceError, Snapshot};
use lib_factions_contract::codec::{
    ByteReader, MAX_ENTITY_LIST_LEN, write_entity, write_entity_list, write_opt_entity,
    write_opt_u64, write_str, write_u32, write_u64, write_voxel,
};
use lib_factions_contract::{
    BaseHydrationState, BasePerimeterBounds, BossArchetypeDef, BountyKioskSnapshot, BountyRecord,
    BreakoutState, FactionBaseId, FactionId, FactionKind, HoldingCellSnapshot,
    MAX_BASES_IN_SNAPSHOT, MAX_BOSS_ARCHETYPES_IN_SNAPSHOT, MAX_BOUNTIES_IN_SNAPSHOT,
    MAX_FACTIONS_IN_SNAPSHOT, MAX_GARRISON_IDS, MAX_HOLDING_CELLS_IN_SNAPSHOT,
    MAX_KIOSKS_IN_SNAPSHOT, MAX_RESCUE_QUESTS_IN_SNAPSHOT, MAX_VAULTS_IN_SNAPSHOT,
    MegacorpVaultSnapshot, NpcSimTier, RescueQuestSnapshot,
};

use super::{FactionBaseRecord, FactionRecord, FactionsState, NpcTierRecord};

pub const SNAPSHOT_VERSION: u32 = 2;
const MAX_NPC_TIER_RECORDS: usize = 4096;

pub(super) fn encode_state(state: &FactionsState) -> Result<Snapshot, SliceError> {
    if state.captive_pawns.len() > MAX_ENTITY_LIST_LEN
        || state.factions.len() > MAX_FACTIONS_IN_SNAPSHOT
        || state.bases.len() > MAX_BASES_IN_SNAPSHOT
        || state.npc_tiers.len() > MAX_NPC_TIER_RECORDS
        || state.bounties.len() > MAX_BOUNTIES_IN_SNAPSHOT
        || state.kiosks.len() > MAX_KIOSKS_IN_SNAPSHOT
        || state.rescue_quests.len() > MAX_RESCUE_QUESTS_IN_SNAPSHOT
        || state.holding_cells.len() > MAX_HOLDING_CELLS_IN_SNAPSHOT
        || state.boss_archetypes.len() > MAX_BOSS_ARCHETYPES_IN_SNAPSHOT
        || state.vaults.len() > MAX_VAULTS_IN_SNAPSHOT
    {
        return Err(SliceError::new(
            "slice-factions state exceeds snapshot limit",
        ));
    }
    for b in state.bases.values() {
        if b.garrison_ids.len() > MAX_GARRISON_IDS {
            return Err(SliceError::new("garrison_ids exceeds snapshot limit"));
        }
    }

    let mut out = Vec::with_capacity(512);
    out.push(state.breakout_state.as_u8());
    write_entity_list(&mut out, &state.captive_pawns, MAX_ENTITY_LIST_LEN);
    write_opt_entity(&mut out, state.elbow_blade_holder);
    out.push(state.elbow_blade_durability);
    out.push(state.elbow_blade_max_durability);
    out.push(u8::from(state.elbow_blade_mounted));
    write_u64(&mut out, state.next_raid_id);
    write_u64(&mut out, state.next_bounty_id);
    write_u64(&mut out, state.next_rescue_quest_id);
    write_u64(&mut out, state.next_async_request_id);
    write_u32(&mut out, state.total_raids_dispatched);
    write_u32(&mut out, state.fallback_ecology_raids);
    write_u64(&mut out, state.abstract_async_ticks);

    write_u32(&mut out, u32::try_from(state.factions.len()).unwrap_or(0));
    for f in state.factions.values() {
        write_u64(&mut out, f.id.as_u64());
        write_str(&mut out, &f.name);
        out.push(f.kind.as_u8());
        write_u32(&mut out, f.active_raid_count);
        write_opt_u64(&mut out, f.base_id.map(FactionBaseId::as_u64));
    }

    write_u32(&mut out, u32::try_from(state.bases.len()).unwrap_or(0));
    for b in state.bases.values() {
        write_u64(&mut out, b.id.as_u64());
        write_u64(&mut out, b.faction_id.as_u64());
        b.bounds.encode_into(&mut out);
        out.push(b.hydration_state.as_u8());
        write_entity_list(&mut out, &b.garrison_ids, MAX_GARRISON_IDS);
        write_u32(&mut out, b.supplies);
        write_u32(&mut out, b.morale);
        write_u32(&mut out, b.raid_readiness);
    }

    write_u32(&mut out, u32::try_from(state.npc_tiers.len()).unwrap_or(0));
    for n in state.npc_tiers.values() {
        write_entity(&mut out, n.entity_id);
        out.push(n.tier.as_u8());
        write_opt_u64(&mut out, n.faction_id.map(FactionId::as_u64));
        write_opt_u64(&mut out, n.home_base_id.map(FactionBaseId::as_u64));
        write_voxel(&mut out, n.last_known_pos);
    }

    write_u32(&mut out, u32::try_from(state.bounties.len()).unwrap_or(0));
    for bo in state.bounties.values() {
        bo.encode_into(&mut out);
    }

    write_u32(&mut out, u32::try_from(state.kiosks.len()).unwrap_or(0));
    for k in state.kiosks.values() {
        k.encode_into(&mut out);
    }

    write_u32(
        &mut out,
        u32::try_from(state.rescue_quests.len()).unwrap_or(0),
    );
    for q in state.rescue_quests.values() {
        q.encode_into(&mut out);
    }

    write_u32(
        &mut out,
        u32::try_from(state.holding_cells.len()).unwrap_or(0),
    );
    for h in state.holding_cells.values() {
        h.encode_into(&mut out);
    }

    write_u32(
        &mut out,
        u32::try_from(state.boss_archetypes.len()).unwrap_or(0),
    );
    for a in state.boss_archetypes.values() {
        a.encode_into(&mut out);
    }

    write_u32(&mut out, u32::try_from(state.vaults.len()).unwrap_or(0));
    for v in state.vaults.values() {
        v.encode_into(&mut out);
    }

    Ok(Snapshot::new(SNAPSHOT_VERSION, out))
}

pub(super) fn decode_state(snapshot: Snapshot) -> Result<FactionsState, SliceError> {
    if snapshot.schema_version != SNAPSHOT_VERSION {
        return Err(SliceError::new(format!(
            "unsupported slice-factions snapshot version {}",
            snapshot.schema_version
        )));
    }
    let map_err = |e: CodecError| SliceError::new(format!("corrupt slice-factions snapshot: {e}"));
    let mut r = ByteReader::new(&snapshot.payload);

    let mut state = FactionsState::new();
    state.boss_archetypes.clear();

    state.breakout_state =
        BreakoutState::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
    state.captive_pawns = r.read_entity_list(MAX_ENTITY_LIST_LEN).map_err(map_err)?;
    state.elbow_blade_holder = r.read_opt_entity().map_err(map_err)?;
    state.elbow_blade_durability = r.read_u8().map_err(map_err)?;
    state.elbow_blade_max_durability = r.read_u8().map_err(map_err)?;
    state.elbow_blade_mounted = r.read_bool().map_err(map_err)?;
    state.next_raid_id = r.read_u64().map_err(map_err)?;
    state.next_bounty_id = r.read_u64().map_err(map_err)?;
    state.next_rescue_quest_id = r.read_u64().map_err(map_err)?;
    state.next_async_request_id = r.read_u64().map_err(map_err)?;
    state.total_raids_dispatched = r.read_u32().map_err(map_err)?;
    state.fallback_ecology_raids = r.read_u32().map_err(map_err)?;
    state.abstract_async_ticks = r.read_u64().map_err(map_err)?;

    let f_count = r.read_u32().map_err(map_err)? as usize;
    if f_count > MAX_FACTIONS_IN_SNAPSHOT {
        return Err(SliceError::new("snapshot faction count exceeds limit"));
    }
    for _ in 0..f_count {
        let id = FactionId::from_u64(r.read_u64().map_err(map_err)?);
        let name = r.read_str().map_err(map_err)?;
        let kind = FactionKind::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
        let active_raid_count = r.read_u32().map_err(map_err)?;
        let base_id = r
            .read_opt_u64()
            .map_err(map_err)?
            .map(FactionBaseId::from_u64);
        state.factions.insert(
            id,
            FactionRecord {
                id,
                name,
                kind,
                active_raid_count,
                base_id,
            },
        );
    }

    let b_count = r.read_u32().map_err(map_err)? as usize;
    if b_count > MAX_BASES_IN_SNAPSHOT {
        return Err(SliceError::new("snapshot base count exceeds limit"));
    }
    for _ in 0..b_count {
        let id = FactionBaseId::from_u64(r.read_u64().map_err(map_err)?);
        let faction_id = FactionId::from_u64(r.read_u64().map_err(map_err)?);
        let bounds = BasePerimeterBounds::decode_from(&mut r).map_err(map_err)?;
        let hydration_state =
            BaseHydrationState::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
        let garrison_ids = r.read_entity_list(MAX_GARRISON_IDS).map_err(map_err)?;
        let supplies = r.read_u32().map_err(map_err)?;
        let morale = r.read_u32().map_err(map_err)?;
        let raid_readiness = r.read_u32().map_err(map_err)?;
        state.bases.insert(
            id,
            FactionBaseRecord {
                id,
                faction_id,
                bounds,
                hydration_state,
                garrison_ids,
                supplies,
                morale,
                raid_readiness,
            },
        );
    }

    let n_count = r.read_u32().map_err(map_err)? as usize;
    if n_count > MAX_NPC_TIER_RECORDS {
        return Err(SliceError::new("snapshot npc tier count exceeds limit"));
    }
    for _ in 0..n_count {
        let entity_id = r.read_entity().map_err(map_err)?;
        let tier = NpcSimTier::from_u8(r.read_u8().map_err(map_err)?).map_err(map_err)?;
        let faction_id = r.read_opt_u64().map_err(map_err)?.map(FactionId::from_u64);
        let home_base_id = r
            .read_opt_u64()
            .map_err(map_err)?
            .map(FactionBaseId::from_u64);
        let last_known_pos = r.read_voxel().map_err(map_err)?;
        state.npc_tiers.insert(
            entity_id,
            NpcTierRecord {
                entity_id,
                tier,
                faction_id,
                home_base_id,
                last_known_pos,
            },
        );
    }

    let bo_count = r.read_u32().map_err(map_err)? as usize;
    if bo_count > MAX_BOUNTIES_IN_SNAPSHOT {
        return Err(SliceError::new("snapshot bounty count exceeds limit"));
    }
    for _ in 0..bo_count {
        let bo = BountyRecord::decode_from(&mut r).map_err(map_err)?;
        state.bounties.insert(bo.id, bo);
    }

    let k_count = r.read_u32().map_err(map_err)? as usize;
    if k_count > MAX_KIOSKS_IN_SNAPSHOT {
        return Err(SliceError::new("snapshot kiosk count exceeds limit"));
    }
    for _ in 0..k_count {
        let k = BountyKioskSnapshot::decode_from(&mut r).map_err(map_err)?;
        state.kiosks.insert(k.kiosk_id, k);
    }

    let q_count = r.read_u32().map_err(map_err)? as usize;
    if q_count > MAX_RESCUE_QUESTS_IN_SNAPSHOT {
        return Err(SliceError::new("snapshot rescue quest count exceeds limit"));
    }
    for _ in 0..q_count {
        let q = RescueQuestSnapshot::decode_from(&mut r).map_err(map_err)?;
        state.rescue_quests.insert(q.quest_id, q);
    }

    let h_count = r.read_u32().map_err(map_err)? as usize;
    if h_count > MAX_HOLDING_CELLS_IN_SNAPSHOT {
        return Err(SliceError::new("snapshot holding cell count exceeds limit"));
    }
    for _ in 0..h_count {
        let h = HoldingCellSnapshot::decode_from(&mut r).map_err(map_err)?;
        state.holding_cells.insert(h.pawn_id, h);
    }

    let a_count = r.read_u32().map_err(map_err)? as usize;
    if a_count > MAX_BOSS_ARCHETYPES_IN_SNAPSHOT {
        return Err(SliceError::new(
            "snapshot boss archetype count exceeds limit",
        ));
    }
    for _ in 0..a_count {
        let a = BossArchetypeDef::decode_from(&mut r).map_err(map_err)?;
        state.boss_archetypes.insert(a.id.clone(), a);
    }

    let v_count = r.read_u32().map_err(map_err)? as usize;
    if v_count > MAX_VAULTS_IN_SNAPSHOT {
        return Err(SliceError::new("snapshot vault count exceeds limit"));
    }
    for _ in 0..v_count {
        let v = MegacorpVaultSnapshot::decode_from(&mut r).map_err(map_err)?;
        state.vaults.insert(v.base_id, v);
    }

    r.finish().map_err(map_err)?;
    Ok(state)
}

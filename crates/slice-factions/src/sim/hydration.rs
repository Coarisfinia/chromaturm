//! Lazy base hydration, fog/halo synchronization, and bidirectional NPC boundary crossing
//! (`AbstractAsync <-> FullFidelity`, zero despawn/clone) for `slice-factions`.

use chromaturm_slice_sdk::{RawTypedStore, TickOutput, TypedStore};
use lib_factions_contract::{
    BaseHydratedEvent, BaseHydrationState, BoundaryDirection, DemoteNpcToAbstractSimCmd,
    FactionBaseId, NpcBoundaryCrossedEvent, NpcSimTier, PromoteNpcToFullSimCmd,
};
use lib_worldgen_contract::{WORLDGEN_FOG_VISIBILITY_KEY, WORLDGEN_HALO_BUFFER_KEY};

use crate::state::{FactionsState, NpcTierRecord};

pub(super) fn hydrate_base_to(
    state: &mut FactionsState,
    base_id: FactionBaseId,
    target_state: BaseHydrationState,
    out: &mut TickOutput,
) {
    let Some(base) = state.bases.get_mut(&base_id) else {
        return;
    };
    if base.hydration_state == target_state {
        return;
    }
    let previous_state = base.hydration_state;
    base.hydration_state = target_state;
    let faction_id = base.faction_id;
    let supplies = base.supplies;
    let morale = base.morale;
    let entry_point = base.bounds.entry_point;
    let garrison_ids = base.garrison_ids.clone();

    if matches!(
        target_state,
        BaseHydrationState::HaloPreGenerated | BaseHydrationState::FullyHydrated
    ) {
        for &npc_id in &garrison_ids {
            let prev_tier = state
                .npc_tiers
                .get(&npc_id)
                .map_or(NpcSimTier::AbstractAsync, |r| r.tier);
            state.npc_tiers.insert(
                npc_id,
                NpcTierRecord {
                    entity_id: npc_id,
                    tier: NpcSimTier::FullFidelity,
                    faction_id: Some(faction_id),
                    home_base_id: Some(base_id),
                    last_known_pos: entry_point,
                },
            );
            if prev_tier != NpcSimTier::FullFidelity {
                out.push_contract_event(&NpcBoundaryCrossedEvent {
                    entity_id: npc_id,
                    direction: BoundaryDirection::PromoteToFull,
                    previous_tier: prev_tier,
                    new_tier: NpcSimTier::FullFidelity,
                    base_id: Some(base_id),
                });
            }
        }
    } else {
        for &npc_id in &garrison_ids {
            let prev_tier = state
                .npc_tiers
                .get(&npc_id)
                .map_or(NpcSimTier::FullFidelity, |r| r.tier);
            state.npc_tiers.insert(
                npc_id,
                NpcTierRecord {
                    entity_id: npc_id,
                    tier: NpcSimTier::AbstractAsync,
                    faction_id: Some(faction_id),
                    home_base_id: Some(base_id),
                    last_known_pos: entry_point,
                },
            );
            if prev_tier != NpcSimTier::AbstractAsync {
                out.push_contract_event(&NpcBoundaryCrossedEvent {
                    entity_id: npc_id,
                    direction: BoundaryDirection::DemoteToAbstract,
                    previous_tier: prev_tier,
                    new_tier: NpcSimTier::AbstractAsync,
                    base_id: Some(base_id),
                });
            }
        }
    }

    out.push_contract_event(&BaseHydratedEvent {
        base_id,
        faction_id,
        previous_state,
        new_state: target_state,
        materialized_garrison_count: garrison_ids.len() as u32,
        supplies,
        morale,
    });
}

pub(super) fn handle_promote_npc(
    state: &mut FactionsState,
    cmd: PromoteNpcToFullSimCmd,
    out: &mut TickOutput,
) {
    let prev = state.npc_tiers.get(&cmd.entity_id).copied();
    let previous_tier = prev.map_or(NpcSimTier::AbstractAsync, |r| r.tier);
    let home_base_id = prev.and_then(|r| r.home_base_id);
    let faction_id = cmd.faction_id.or_else(|| prev.and_then(|r| r.faction_id));

    if let Some(base_id) = home_base_id
        && let Some(base) = state.bases.get_mut(&base_id)
    {
        base.garrison_ids.retain(|&id| id != cmd.entity_id);
    }

    state.npc_tiers.insert(
        cmd.entity_id,
        NpcTierRecord {
            entity_id: cmd.entity_id,
            tier: NpcSimTier::FullFidelity,
            faction_id,
            home_base_id,
            last_known_pos: cmd.world_pos,
        },
    );

    if previous_tier != NpcSimTier::FullFidelity {
        out.push_contract_event(&NpcBoundaryCrossedEvent {
            entity_id: cmd.entity_id,
            direction: BoundaryDirection::PromoteToFull,
            previous_tier,
            new_tier: NpcSimTier::FullFidelity,
            base_id: home_base_id,
        });
    }
}

pub(super) fn handle_demote_npc(
    state: &mut FactionsState,
    cmd: DemoteNpcToAbstractSimCmd,
    out: &mut TickOutput,
) {
    if !state.bases.contains_key(&cmd.base_id) {
        return;
    }
    let prev = state.npc_tiers.get(&cmd.entity_id).copied();
    let previous_tier = prev.map_or(NpcSimTier::FullFidelity, |r| r.tier);

    // Prune from any previous base garrison if relocating to a different base.
    if let Some(old_base_id) = prev.and_then(|r| r.home_base_id)
        && old_base_id != cmd.base_id
        && let Some(old_base) = state.bases.get_mut(&old_base_id)
    {
        old_base.garrison_ids.retain(|&id| id != cmd.entity_id);
    }

    let (faction_id, entry_point) = {
        let base = state.bases.get_mut(&cmd.base_id).expect("checked above");
        if !base.garrison_ids.contains(&cmd.entity_id) {
            base.garrison_ids.push(cmd.entity_id);
        }
        (Some(base.faction_id), base.bounds.entry_point)
    };

    state.npc_tiers.insert(
        cmd.entity_id,
        NpcTierRecord {
            entity_id: cmd.entity_id,
            tier: NpcSimTier::AbstractAsync,
            faction_id,
            home_base_id: Some(cmd.base_id),
            last_known_pos: entry_point,
        },
    );

    if previous_tier != NpcSimTier::AbstractAsync {
        out.push_contract_event(&NpcBoundaryCrossedEvent {
            entity_id: cmd.entity_id,
            direction: BoundaryDirection::DemoteToAbstract,
            previous_tier,
            new_tier: NpcSimTier::AbstractAsync,
            base_id: Some(cmd.base_id),
        });
    }
}

pub(super) fn handle_entity_despawned(
    state: &mut FactionsState,
    dead: chromaturm_slice_sdk::EntityId,
) {
    state.npc_tiers.remove(&dead);
    state.captive_pawns.retain(|&id| id != dead);
    if state.elbow_blade_holder == Some(dead) {
        state.elbow_blade_holder = None;
        state.elbow_blade_mounted = false;
    }
    for base in state.bases.values_mut() {
        base.garrison_ids.retain(|&id| id != dead);
    }
    state.kiosks.remove(&dead);
    state.holding_cells.remove(&dead);
    for bounty in state.bounties.values_mut() {
        if let lib_factions_contract::BountyStatus::InTransit {
            hunter_id,
            destination_kiosk,
        } = bounty.status
        {
            if hunter_id == dead {
                bounty.status = lib_factions_contract::BountyStatus::Active;
            } else if destination_kiosk == Some(dead) {
                bounty.status = lib_factions_contract::BountyStatus::InTransit {
                    hunter_id,
                    destination_kiosk: None,
                };
            }
        }
    }
    for vault in state.vaults.values_mut() {
        vault.megaguard_ids.retain(|&id| id != dead);
        if vault.boss_entity_id == Some(dead) {
            vault.boss_entity_id = None;
        }
        if vault.keystick_item_id == Some(dead) {
            vault.keystick_item_id = None;
        }
        if vault.keystick_holder == Some(dead) {
            vault.keystick_holder = None;
        }
    }
}

pub(super) fn sync_bases_with_fog_and_halo(
    state: &mut FactionsState,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    let fog = store.get(WORLDGEN_FOG_VISIBILITY_KEY).ok().flatten();
    let halo = store.get(WORLDGEN_HALO_BUFFER_KEY).ok().flatten();
    if fog.is_none() && halo.is_none() {
        return;
    }
    let transitions: Vec<(FactionBaseId, BaseHydrationState)> = state
        .bases
        .values()
        .filter_map(|base| {
            let entry = base.bounds.entry_point;
            if fog.as_ref().is_some_and(|f| f.is_voxel_revealed(entry))
                && base.hydration_state != BaseHydrationState::FullyHydrated
            {
                return Some((base.id, BaseHydrationState::FullyHydrated));
            }
            if base.hydration_state == BaseHydrationState::AbstractDormant
                && halo.as_ref().is_some_and(|h| h.is_voxel_in_halo(entry))
            {
                return Some((base.id, BaseHydrationState::HaloPreGenerated));
            }
            None
        })
        .collect();

    for (base_id, target_state) in transitions {
        hydrate_base_to(state, base_id, target_state, out);
    }
}

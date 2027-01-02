//! Bounty-driven Raid Doctrine dispatch & peaceful fallback ruin ecology for `slice-factions`.

use std::cmp::Reverse;

use chromaturm_slice_sdk::{EntityId, TickOutput};
use lib_factions_contract::{
    BoundaryDirection, FactionId, FactionKind, NpcBoundaryCrossedEvent, NpcSimTier,
    RaidDispatchedEvent, RaidDoctrine, TriggerRaidCheckCmd,
};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};

use crate::state::{FactionsState, NpcTierRecord};

/// Minimum raid readiness required for non-forced hostile base raid dispatch.
pub const RAID_READINESS_THRESHOLD: u32 = 50;

/// Maximum raiders departing from a persistent base in a single raid wave.
const MAX_RAIDERS_PER_WAVE: usize = 2;

/// Evaluates raid dispatch using the Public Bounty Network:
/// - Highest-bounty doctrine wins across all active bounties.
/// - Dispatches hunters physically from a persistent base with available garrison.
/// - When zero active bounties exist across all factions, falls back to peaceful ruin ecology
///   (`RogueBots` / `WildCyberfauna`).
pub(super) fn handle_trigger_raid_check(
    state: &mut FactionsState,
    cmd: TriggerRaidCheckCmd,
    out: &mut TickOutput,
) {
    // 1. Check the highest-paying open bounty on the Public Bounty Board (universal visibility).
    let global_top_bounty = state
        .bounties
        .values()
        .filter(|b| b.status.is_open())
        .max_by_key(|b| (b.amount_credits, Reverse(b.id)))
        .cloned();

    // Pick the faction with highest active bounty (or any available hunter faction chasing the top bounty).
    let hostile_candidate = state
        .factions
        .values()
        .filter_map(|f| {
            let (own_doctrine, _cnt, own_highest) = state.faction_bounty_doctrine(f.id);
            let effective_doctrine = if let Some(ref top) = global_top_bounty {
                RaidDoctrine::from_bounty_condition(Some(top.condition))
            } else {
                own_doctrine
            };
            if !effective_doctrine.is_hostile() {
                return None;
            }
            let base_id = f.base_id?;
            let base = state.bases.get(&base_id)?;
            if base.garrison_ids.is_empty() {
                return None;
            }
            if !cmd.force_dispatch && base.raid_readiness < RAID_READINESS_THRESHOLD {
                return None;
            }
            let priority =
                own_highest.max(global_top_bounty.as_ref().map_or(0, |b| b.amount_credits));
            Some((
                priority,
                own_highest,
                f.id,
                f.kind,
                effective_doctrine,
                base_id,
            ))
        })
        .max_by_key(|&(priority, own_highest, id, _, _, _)| (priority, own_highest, Reverse(id)));

    if let Some((_, _, faction_id, faction_kind, doctrine, base_id)) = hostile_candidate {
        let mut departing = Vec::new();
        let entry_point = if let Some(base) = state.bases.get_mut(&base_id) {
            let take = base.garrison_ids.len().min(MAX_RAIDERS_PER_WAVE);
            for _ in 0..take {
                departing.push(base.garrison_ids.remove(0));
            }
            base.raid_readiness = base.raid_readiness.saturating_sub(RAID_READINESS_THRESHOLD);
            base.bounds.entry_point
        } else {
            return;
        };

        if let Some(faction) = state.factions.get_mut(&faction_id) {
            faction.active_raid_count = faction.active_raid_count.saturating_add(1);
        }

        // Promote departing garrison hunters from AbstractAsync -> FullFidelity (zero despawn/clone).
        for &raider_id in &departing {
            let prev_tier = state
                .npc_tiers
                .get(&raider_id)
                .map_or(NpcSimTier::AbstractAsync, |r| r.tier);
            state.npc_tiers.insert(
                raider_id,
                NpcTierRecord {
                    entity_id: raider_id,
                    tier: NpcSimTier::FullFidelity,
                    faction_id: Some(faction_id),
                    home_base_id: Some(base_id),
                    last_known_pos: entry_point,
                },
            );
            if prev_tier != NpcSimTier::FullFidelity {
                out.push_contract_event(&NpcBoundaryCrossedEvent {
                    entity_id: raider_id,
                    direction: BoundaryDirection::PromoteToFull,
                    previous_tier: prev_tier,
                    new_tier: NpcSimTier::FullFidelity,
                    base_id: Some(base_id),
                });
            }
            let detail = match doctrine {
                RaidDoctrine::NonLethalStunBonkLootCapture => {
                    "Departed home base hunting Alive bounty (less-lethal stun/capture gear)"
                }
                RaidDoctrine::LethalBladesFirearms => {
                    "Departed home base hunting Dead/DeadOrAlive bounty (lethal hit squad)"
                }
                RaidDoctrine::Peaceful => "Departed home base on patrol",
            };
            out.push_contract_command(&RecordProvenanceCmd::new(
                raider_id,
                ProvenanceEventKind::Custom,
                detail,
            ));
        }

        let raid_id = state.allocate_raid_id();
        state.total_raids_dispatched = state.total_raids_dispatched.saturating_add(1);
        out.push_contract_event(&RaidDispatchedEvent {
            raid_id,
            faction_id,
            faction_kind,
            doctrine,
            origin_base_id: Some(base_id),
            target_pos: cmd.target_pos,
            raider_entity_ids: departing,
            is_fallback_ecology: false,
        });
        return;
    }

    // 2. Zero open bounties -> Peaceful Fallback Ruin Ecology (`RogueBots` or `WildCyberfauna`).
    if global_top_bounty.is_some() {
        return;
    }

    let raid_id = state.allocate_raid_id();
    let (eco_kind, eco_faction_id) = if raid_id % 2 == 1 {
        (
            FactionKind::RogueBots,
            FactionId::from_canonical_name("ruin_ecology:rogue_bots"),
        )
    } else {
        (
            FactionKind::WildCyberfauna,
            FactionId::from_canonical_name("ruin_ecology:wild_cyberfauna"),
        )
    };
    let raider_entity_ids = vec![EntityId::from_u64(0xEC00_0000_0000_0000 | raid_id)];
    state.total_raids_dispatched = state.total_raids_dispatched.saturating_add(1);
    state.fallback_ecology_raids = state.fallback_ecology_raids.saturating_add(1);

    out.push_contract_event(&RaidDispatchedEvent {
        raid_id,
        faction_id: eco_faction_id,
        faction_kind: eco_kind,
        doctrine: RaidDoctrine::NonLethalStunBonkLootCapture,
        origin_base_id: None,
        target_pos: cmd.target_pos,
        raider_entity_ids,
        is_fallback_ecology: true,
    });
}

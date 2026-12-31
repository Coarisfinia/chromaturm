//! Tiered Raid Doctrine dispatch & peaceful fallback ruin ecology for `slice-factions`.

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

/// Evaluates raid dispatch for either the most hostile faction with an available garrison
/// (physically departing from its persistent home base, zero magic spawning) or the peaceful
/// fallback ruin ecology (`RogueBots` / `WildCyberfauna`) when zero factions are hostile.
pub(super) fn handle_trigger_raid_check(
    state: &mut FactionsState,
    cmd: TriggerRaidCheckCmd,
    out: &mut TickOutput,
) {
    // 1. Check if any faction is hostile (`opinion < 0`).
    let hostile_candidate = state
        .factions
        .values()
        .filter(|f| f.doctrine.is_hostile())
        .filter_map(|f| {
            let base_id = f.base_id?;
            let base = state.bases.get(&base_id)?;
            if base.garrison_ids.is_empty() {
                return None;
            }
            if !cmd.force_dispatch && base.raid_readiness < RAID_READINESS_THRESHOLD {
                return None;
            }
            Some((f.opinion, f.id, f.kind, f.doctrine, base_id))
        })
        .min_by_key(|&(opinion, id, _, _, _)| (opinion, id));

    if let Some((_, faction_id, faction_kind, doctrine, base_id)) = hostile_candidate {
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

        // Promote departing garrison raiders from AbstractAsync -> FullFidelity (zero despawn/clone).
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
                    "Departed home base on Tier 1 non-lethal stun/loot raid (zero lethal weapons)"
                }
                RaidDoctrine::LethalBladesFirearms => {
                    "Departed home base on Tier 2 lethal blades/firearms raid"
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

    // 2. Zero hostile factions -> Peaceful Fallback Ruin Ecology (`RogueBots` or `WildCyberfauna`).
    let any_hostile = state.factions.values().any(|f| f.doctrine.is_hostile());
    if any_hostile {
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

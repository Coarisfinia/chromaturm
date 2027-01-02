//! Megacorp world ring placement, open Boss Archetype registry, Megaguards, and
//! Two-Path Basement Vault Breach (Path A Brute Hack vs Path B Top-Floor Keystick Heist).

use chromaturm_slice_sdk::{EntityId, RawTypedStore, TickOutput, VoxelPos};
use lib_factions_contract::codec::MAX_STR_LIST_LEN;
use lib_factions_contract::{
    AttemptVaultBruteHackCmd, BaseHydrationState, BasePerimeterBounds, BossArchetypeDef,
    BountyCondition, DEFAULT_VAULT_PULSE_BOUNTY_CREDITS, FactionBaseId, FactionBountyPulseEvent,
    FactionId, FactionKind, GenerateMegacorpWorldCmd, KeystickAcquiredEvent, LootBossKeystickCmd,
    MAX_MEGAGUARDS_PER_TOWER, MegacorpRing, MegacorpVaultSnapshot, NpcSimTier,
    OUTER_RING_MIN_DISTANCE, RegisterBossArchetypeCmd, STARTER_RING_MAX_DISTANCE,
    STARTER_RING_MEGACORP_COUNT, STARTER_RING_MIN_DISTANCE, UnlockVaultWithKeystickCmd,
    VaultBreachMethod, VaultUnsealedEvent,
};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};

use crate::content::{OUTER_CORP_TEMPLATES, STARTER_CORP_TEMPLATES, splitmix64_next};
use crate::sim::bounty::{NewBountySpec, post_bounty_internal, resolve_faceplate_id};
use crate::state::{FactionBaseRecord, FactionRecord, FactionsState, NpcTierRecord};

/// Default extremely high brute-hack difficulty for Starter Ring basement vaults.
const STARTER_VAULT_HACK_DIFFICULTY: u32 = 85;

pub(super) fn handle_register_boss_archetype(
    state: &mut FactionsState,
    cmd: RegisterBossArchetypeCmd,
) {
    if cmd.archetype.id.is_empty() {
        return;
    }
    let mut def = cmd.archetype;
    def.min_megaguards = def
        .min_megaguards
        .clamp(1, u8::try_from(MAX_MEGAGUARDS_PER_TOWER).unwrap_or(16));
    def.tags.truncate(MAX_STR_LIST_LEN);
    state.boss_archetypes.insert(def.id.clone(), def);
}

/// Deterministically spawns:
/// - **Starter Ring:** 3 nearby Megacorps close to `starter_base_pos` (never next door:
///   `STARTER_RING_MIN_DISTANCE..=STARTER_RING_MAX_DISTANCE`), drawing **without replacement**
///   from the open Boss Archetype pool so there is zero initial repetition.
/// - **Outer Ring:** Stronger escalating-tier Megacorps further out (`>= OUTER_RING_MIN_DISTANCE`),
///   assigned from the full open pool with distinct corporate vibe tags.
pub(super) fn handle_generate_megacorp_world(
    state: &mut FactionsState,
    cmd: GenerateMegacorpWorldCmd,
) {
    let mut rng = cmd.seed ^ 0x4D45_4741_434F_5250;

    // Collect Starter-eligible open boss archetypes in deterministic BTreeMap order, then Fisher-Yates shuffle.
    let mut starter_pool: Vec<BossArchetypeDef> = state
        .boss_archetypes
        .values()
        .filter(|a| a.min_ring_tier == 0)
        .cloned()
        .collect();
    if starter_pool.is_empty() {
        return;
    }
    for i in (1..starter_pool.len()).rev() {
        let j = (splitmix64_next(&mut rng) as usize) % (i + 1);
        starter_pool.swap(i, j);
    }

    let starter_count = STARTER_RING_MEGACORP_COUNT.min(starter_pool.len());
    // 3 angular sectors around starter base, guaranteed close but never next door (distance 44..=80).
    let starter_dirs: [(i32, i32); 3] = [(1, 0), (0, 1), (-1, 1)];

    for (idx, &(dx, dz)) in starter_dirs.iter().enumerate().take(starter_count) {
        let archetype = &starter_pool[idx];
        let (corp_name, vibes) = STARTER_CORP_TEMPLATES[idx % STARTER_CORP_TEMPLATES.len()];
        let span = (STARTER_RING_MAX_DISTANCE - STARTER_RING_MIN_DISTANCE - 16).max(1) as u64;
        let dist = STARTER_RING_MIN_DISTANCE + 8 + (splitmix64_next(&mut rng) % span) as i32;
        let ox = cmd.starter_base_pos.x + dx * dist;
        let oz = cmd.starter_base_pos.z + dz * dist;
        let oy = cmd.starter_base_pos.y;

        spawn_megacorp_tower(
            state,
            TowerSpawnSpec {
                slot: idx as u64,
                corp_name,
                vibes,
                ring: MegacorpRing::Starter,
                security_tier: 1,
                archetype,
                origin: VoxelPos::new(ox, oy, oz),
            },
        );
    }

    // Full open pool for Outer Ring escalating Megacorps.
    let full_pool: Vec<BossArchetypeDef> = state.boss_archetypes.values().cloned().collect();
    let outer_dirs: [(i32, i32); 4] = [(1, 1), (-1, -1), (1, -1), (-1, 0)];
    let outer_count = usize::from(cmd.outer_ring_count).min(16);

    for idx in 0..outer_count {
        let pick = (splitmix64_next(&mut rng) as usize) % full_pool.len();
        let archetype = &full_pool[pick];
        let (corp_name, vibes) = OUTER_CORP_TEMPLATES[idx % OUTER_CORP_TEMPLATES.len()];
        let (dx, dz) = outer_dirs[idx % outer_dirs.len()];
        let tier = 2u8.saturating_add((idx as u8) % 3);
        let dist =
            OUTER_RING_MIN_DISTANCE + (idx as i32) * 28 + (splitmix64_next(&mut rng) % 24) as i32;
        let ox = cmd.starter_base_pos.x + dx * dist;
        let oz = cmd.starter_base_pos.z + dz * dist;
        let oy = cmd.starter_base_pos.y;

        spawn_megacorp_tower(
            state,
            TowerSpawnSpec {
                slot: 100 + idx as u64,
                corp_name,
                vibes,
                ring: MegacorpRing::Outer,
                security_tier: tier,
                archetype,
                origin: VoxelPos::new(ox, oy, oz),
            },
        );
    }
}

struct TowerSpawnSpec<'a> {
    slot: u64,
    corp_name: &'a str,
    vibes: &'a [&'a str],
    ring: MegacorpRing,
    security_tier: u8,
    archetype: &'a BossArchetypeDef,
    origin: VoxelPos,
}

fn spawn_megacorp_tower(state: &mut FactionsState, spec: TowerSpawnSpec<'_>) {
    let TowerSpawnSpec {
        slot,
        corp_name,
        vibes,
        ring,
        security_tier,
        archetype,
        origin,
    } = spec;
    let faction_id = FactionId::new(0xC000 + slot);
    let base_id = FactionBaseId::new(0xB000 + slot);
    let boss_entity_id = EntityId::from_u64(0xB055_0000_0000_0000 | (slot + 1));
    let keystick_item_id = EntityId::from_u64(0x4E75_0000_0000_0000 | (slot + 1));

    let megaguard_count = usize::from(archetype.min_megaguards.max(1))
        .saturating_add(usize::from(security_tier.saturating_sub(1)))
        .min(MAX_MEGAGUARDS_PER_TOWER);
    let mut megaguard_ids = Vec::with_capacity(megaguard_count);
    for g in 0..megaguard_count {
        megaguard_ids.push(EntityId::from_u64(
            0x60A0_0000_0000_0000 | ((slot + 1) << 8) | (g as u64 + 1),
        ));
    }

    let mut garrison_ids = vec![boss_entity_id];
    garrison_ids.extend_from_slice(&megaguard_ids);

    let bounds = BasePerimeterBounds::new(
        origin,
        VoxelPos::new(origin.x + 16, origin.y + 18, origin.z + 12),
        VoxelPos::new(origin.x, origin.y, origin.z + 6),
    );

    state.factions.insert(
        faction_id,
        FactionRecord {
            id: faction_id,
            name: corp_name.to_string(),
            kind: FactionKind::Megacorp,
            active_raid_count: 0,
            base_id: Some(base_id),
        },
    );

    for &npc_id in &garrison_ids {
        state.npc_tiers.insert(
            npc_id,
            NpcTierRecord {
                entity_id: npc_id,
                tier: NpcSimTier::AbstractAsync,
                faction_id: Some(faction_id),
                home_base_id: Some(base_id),
                last_known_pos: bounds.entry_point,
            },
        );
    }

    state.bases.insert(
        base_id,
        FactionBaseRecord {
            id: base_id,
            faction_id,
            bounds,
            hydration_state: BaseHydrationState::AbstractDormant,
            garrison_ids,
            supplies: 120 + u32::from(security_tier) * 20,
            morale: 85,
            raid_readiness: 25 + u32::from(security_tier) * 10,
        },
    );

    let brute_hack_difficulty = STARTER_VAULT_HACK_DIFFICULTY
        .saturating_add(u32::from(security_tier.saturating_sub(1)) * 10);

    state.vaults.insert(
        base_id,
        MegacorpVaultSnapshot {
            base_id,
            faction_id,
            ring,
            security_tier,
            boss_archetype_id: archetype.id.clone(),
            vibe_tags: vibes.iter().map(|s| (*s).to_string()).collect(),
            vault_sealed: true,
            brute_hack_difficulty,
            boss_entity_id: Some(boss_entity_id),
            keystick_item_id: Some(keystick_item_id),
            keystick_holder: Some(boss_entity_id),
            megaguard_ids,
        },
    );
}

/// Path A — Extremely difficult Brute Hack on a sealed Megacorp basement vault.
/// Quiet on success; on failure, immediately fires a Faction Bounty Pulse targeting the
/// most influential pawn in the encounter (preferring the netrunner).
pub(super) fn handle_attempt_vault_brute_hack(
    state: &mut FactionsState,
    tick: u64,
    cmd: AttemptVaultBruteHackCmd,
    store: &dyn RawTypedStore,
    out: &mut TickOutput,
) {
    let Some((faction_id, difficulty, security_tier, vault_sealed)) =
        state.vaults.get(&cmd.base_id).map(|v| {
            (
                v.faction_id,
                v.brute_hack_difficulty,
                v.security_tier,
                v.vault_sealed,
            )
        })
    else {
        return;
    };
    if !vault_sealed {
        return;
    }

    let mut rng = cmd.roll_seed ^ cmd.base_id.as_u64() ^ tick;
    let roll = (splitmix64_next(&mut rng) % 100) as u32;
    let effective_score = cmd.hack_skill.saturating_add(roll / 3);

    if effective_score >= difficulty {
        if let Some(v) = state.vaults.get_mut(&cmd.base_id) {
            v.vault_sealed = false;
        }
        out.push_contract_event(&VaultUnsealedEvent {
            base_id: cmd.base_id,
            faction_id,
            method: VaultBreachMethod::BruteHack,
            actor_id: cmd.netrunner_id,
        });
        out.push_contract_command(&RecordProvenanceCmd::new(
            cmd.netrunner_id,
            ProvenanceEventKind::Custom,
            "Quietly brute-hacked Megacorp basement fabrication vault",
        ));
    } else {
        // Most influential pawn in the encounter: netrunner if present, else first encounter pawn.
        let target_pawn =
            if cmd.encounter_pawns.contains(&cmd.netrunner_id) || cmd.encounter_pawns.is_empty() {
                cmd.netrunner_id
            } else {
                cmd.encounter_pawns[0]
            };
        let amount_credits = DEFAULT_VAULT_PULSE_BOUNTY_CREDITS
            .saturating_add(u32::from(security_tier.saturating_sub(1)) * 400);
        let target_faceplate_id = resolve_faceplate_id(target_pawn, None, store);
        let bounty_id = post_bounty_internal(
            state,
            tick,
            NewBountySpec {
                issuer_faction: faction_id,
                target_pawn,
                target_faceplate_id,
                amount_credits,
                condition: BountyCondition::Alive,
                reason: "Failed basement vault brute hack triggered Faction Bounty Pulse".into(),
            },
            out,
        );
        out.push_contract_event(&FactionBountyPulseEvent {
            base_id: cmd.base_id,
            faction_id,
            target_pawn,
            bounty_id,
            amount_credits,
        });
    }
}

/// Path B — Acquire the physical penthouse Keystick from the Megacorp Boss.
pub(super) fn handle_loot_boss_keystick(
    state: &mut FactionsState,
    cmd: LootBossKeystickCmd,
    out: &mut TickOutput,
) {
    let Some(vault) = state.vaults.get_mut(&cmd.base_id) else {
        return;
    };
    if vault.keystick_item_id != Some(cmd.keystick_id) {
        return;
    }
    vault.keystick_holder = Some(cmd.actor_id);
    let faction_id = vault.faction_id;

    out.push_contract_event(&KeystickAcquiredEvent {
        base_id: cmd.base_id,
        faction_id,
        actor_id: cmd.actor_id,
        keystick_id: cmd.keystick_id,
    });
    out.push_contract_command(&RecordProvenanceCmd::new(
        cmd.actor_id,
        ProvenanceEventKind::PickedUp,
        "Looted penthouse Boss Keystick for basement vault breach",
    ));
}

/// Path B — Unseal the Megacorp basement vault using the physical Keystick.
pub(super) fn handle_unlock_vault_with_keystick(
    state: &mut FactionsState,
    cmd: UnlockVaultWithKeystickCmd,
    out: &mut TickOutput,
) {
    let Some(vault) = state.vaults.get_mut(&cmd.base_id) else {
        return;
    };
    if !vault.vault_sealed {
        return;
    }
    if vault.keystick_item_id != Some(cmd.keystick_id)
        || vault.keystick_holder != Some(cmd.actor_id)
    {
        return;
    }
    vault.vault_sealed = false;
    let faction_id = vault.faction_id;

    out.push_contract_event(&VaultUnsealedEvent {
        base_id: cmd.base_id,
        faction_id,
        method: VaultBreachMethod::KeystickHeist,
        actor_id: cmd.actor_id,
    });
    out.push_contract_command(&RecordProvenanceCmd::new(
        cmd.actor_id,
        ProvenanceEventKind::Custom,
        "Unsealed Megacorp basement vault using penthouse Boss Keystick",
    ));
}

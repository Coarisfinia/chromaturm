//! Open, data-driven Megacorp Boss Archetype definitions and world-placement templates.
//!
//! Zero closed cross-slice enums: mod slices can register additional [`BossArchetypeDef`]
//! records at runtime via `RegisterBossArchetypeCmd`.

use chromaturm_slice_sdk::{CorePrimitive, ElementRegistration, FallbackChain, TAG_ACTOR_PAWN};
use lib_factions_contract::BossArchetypeDef;

use crate::{
    ELEMENT_BOUNTY_KIOSK, ELEMENT_CYBERFAUNA, ELEMENT_GANG_THUG, ELEMENT_MEGACORP_BOSS,
    ELEMENT_MEGAGUARD, ELEMENT_ROGUE_BOT,
};

/// Element registrations contributed by `slice-factions`.
pub fn registered_elements() -> Vec<ElementRegistration> {
    vec![
        ElementRegistration::new(
            ELEMENT_GANG_THUG,
            FallbackChain::builder()
                .prefer_tag(TAG_ACTOR_PAWN)
                .floor(CorePrimitive::ActorPawn),
        )
        .with_tag(TAG_ACTOR_PAWN)
        .with_tag("faction_npc")
        .with_tag("gang_thug"),
        ElementRegistration::new(
            ELEMENT_ROGUE_BOT,
            FallbackChain::builder()
                .prefer_tag(TAG_ACTOR_PAWN)
                .floor(CorePrimitive::ActorPawn),
        )
        .with_tag(TAG_ACTOR_PAWN)
        .with_tag("faction_npc")
        .with_tag("rogue_bot"),
        ElementRegistration::new(
            ELEMENT_CYBERFAUNA,
            FallbackChain::builder()
                .prefer_tag(TAG_ACTOR_PAWN)
                .floor(CorePrimitive::ActorPawn),
        )
        .with_tag(TAG_ACTOR_PAWN)
        .with_tag("faction_npc")
        .with_tag("cyberfauna"),
        ElementRegistration::new(
            ELEMENT_MEGAGUARD,
            FallbackChain::builder()
                .prefer_tag(TAG_ACTOR_PAWN)
                .floor(CorePrimitive::ActorPawn),
        )
        .with_tag(TAG_ACTOR_PAWN)
        .with_tag("faction_npc")
        .with_tag("megaguard")
        .with_tag("armored_chrome")
        .with_tag("heavy_silhouette"),
        ElementRegistration::new(
            ELEMENT_MEGACORP_BOSS,
            FallbackChain::builder()
                .prefer_tag(TAG_ACTOR_PAWN)
                .floor(CorePrimitive::ActorPawn),
        )
        .with_tag(TAG_ACTOR_PAWN)
        .with_tag("faction_npc")
        .with_tag("megacorp_boss")
        .with_tag("keystick_carrier"),
        ElementRegistration::new(
            ELEMENT_BOUNTY_KIOSK,
            FallbackChain::builder()
                .prefer_tag("vending_machine")
                .floor(CorePrimitive::PropStatic),
        )
        .with_tag("prop")
        .with_tag("vending_machine")
        .with_tag("bounty_kiosk")
        .with_tag("pneumatic_drop_chute"),
    ]
}

/// Canonical open archetype ID for the Brain-in-a-Vat penthouse boss.
pub const ARCHETYPE_BRAIN_IN_A_VAT: &str = "slice_factions:brain_in_a_vat";

/// Canonical open archetype ID for the Chromed-Out Megaguard CEO penthouse boss.
pub const ARCHETYPE_MEGAGUARD_CEO: &str = "slice_factions:megaguard_ceo";

/// Canonical open archetype ID for the Legacy Mainframe CEO penthouse boss.
pub const ARCHETYPE_LEGACY_MAINFRAME_CEO: &str = "slice_factions:legacy_mainframe_ceo";

/// Canonical open archetype ID for the Symbiont Mogul penthouse boss.
pub const ARCHETYPE_SYMBIONT_MOGUL: &str = "slice_factions:symbiont_mogul";

/// Built-in pool of 4 distinct Megacorp Boss Archetypes (all open data records).
pub fn builtin_boss_archetypes() -> Vec<BossArchetypeDef> {
    vec![
        BossArchetypeDef {
            id: ARCHETYPE_BRAIN_IN_A_VAT.into(),
            display_name_key: "factions.boss.brain_in_a_vat".into(),
            tags: vec![
                "boss".into(),
                "biogel_brain".into(),
                "turret_linked".into(),
                "bulkhead_linked".into(),
                "tethered_megaguard".into(),
                "weak_to_netrunner".into(),
                "weak_to_power_cut".into(),
            ],
            min_megaguards: 1,
            min_ring_tier: 0,
        },
        BossArchetypeDef {
            id: ARCHETYPE_MEGAGUARD_CEO.into(),
            display_name_key: "factions.boss.megaguard_ceo".into(),
            tags: vec![
                "boss".into(),
                "megaguard".into(),
                "armored_chrome".into(),
                "frontline_dreadnought".into(),
                "weak_to_kiting".into(),
                "weak_to_servo_hack".into(),
            ],
            min_megaguards: 1,
            min_ring_tier: 0,
        },
        BossArchetypeDef {
            id: ARCHETYPE_LEGACY_MAINFRAME_CEO.into(),
            display_name_key: "factions.boss.legacy_mainframe_ceo".into(),
            tags: vec![
                "boss".into(),
                "precollapse_ai".into(),
                "armored_glass".into(),
                "vents_heat".into(),
                "locks_doors".into(),
                "posts_micro_bounties".into(),
            ],
            min_megaguards: 1,
            min_ring_tier: 0,
        },
        BossArchetypeDef {
            id: ARCHETYPE_SYMBIONT_MOGUL.into(),
            display_name_key: "factions.boss.symbiont_mogul".into(),
            tags: vec![
                "boss".into(),
                "walker_chair".into(),
                "repair_drones".into(),
                "devoted_megaguard".into(),
                "bribes_crew_when_damaged".into(),
            ],
            min_megaguards: 1,
            min_ring_tier: 0,
        },
    ]
}

/// Starter Ring Megacorp name & vibe templates.
pub const STARTER_CORP_TEMPLATES: &[(&str, &[&str])] = &[
    ("Kurogane Sec", &["chrome_security", "vat_foundry"]),
    ("Helios Bioworks", &["biogel_pharma", "vat_foundry"]),
    ("Aegis Gridline", &["mainframe_grid", "vat_foundry"]),
    ("Vesper Dynamics", &["walker_prosthetics", "vat_foundry"]),
];

/// Outer Ring escalating Megacorp name & distinct vibe templates.
pub const OUTER_CORP_TEMPLATES: &[(&str, &[&str])] = &[
    ("Stratos Orbital", &["orbital_drone_swarm", "outer_ring"]),
    ("Nyx Black-ICE Bank", &["black_ice_net_bank", "outer_ring"]),
    ("Chrysalis Pharma", &["bio_horror_pharma", "outer_ring"]),
    ("Borealis Exo-Mining", &["heavy_exo_mining", "outer_ring"]),
];

/// Deterministic SplitMix64 PRNG step for world placement and breach rolls.
pub const fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

//! Deterministic tag-driven identity generation (zero `element_id` substring sniffing).

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{EntityId, WorldQuery, fnv1a_64_pair};
use lib_disassembly_contract::{AssemblyIngredient, AssemblyRecipe, RegisterAssemblyRecipeCmd};
use lib_identity_contract::{
    MEGACORP_VAT_PALETTE, PawnIdentitySnapshot, RolePipDef, STREET_GANG_PALETTE,
    TAG_FACEPLATE_BACKDOOR_FREE, TAG_FACEPLATE_CONSUMER_STREET, TAG_FACEPLATE_FACTORY_BACKDOOR,
    TAG_FACEPLATE_MEGACORP_VAT, TAG_FACEPLATE_WORKSHOP_DIY, player_crew_palette_for_slot,
};
use lib_inventory_contract::{MAT_GOLD_ALLOY, MAT_POLYMER, MAT_STEEL, MaterialComposition};
use lib_render_desc::{
    ConsumerChassisStyle, FACEPLATE_MOD_ANTENNA_STUB, FACEPLATE_MOD_BANDANA_TRIM,
    FACEPLATE_MOD_SCRATCHED_LOGO, FACEPLATE_MOD_STATUS_LED_STRIP, FACEPLATE_MOD_TAPE_GRAFFITI,
    FaceplateLineage, HeadgearStyle, OledGlyph, OuterwearStyle, PostureStyle,
    SILHOUETTE_GEAR_BACKPACK_POUCHES, SILHOUETTE_GEAR_NETRUNNER_DECK, SILHOUETTE_GEAR_SLUNG_RIFLE,
    SILHOUETTE_GEAR_TEAM_LEAD_CREST, SilhouetteProfile,
};

use crate::{ELEMENT_WORKSHOP_FACEPLATE, SLICE_ID};

/// Default callsign prefixes used when a pawn has no `#31` provenance name yet.
const CALLSIGN_PREFIXES: [&str; 8] = [
    "KESTREL", "VEX", "NYX", "ZERO", "RAVEN", "SPARK", "HEX", "CIPHER",
];

/// Pre-batched tag membership sets for O(1) WASI host calls across arbitrarily large spawn waves.
pub(crate) struct TagBatch {
    pub(crate) excluded: BTreeSet<EntityId>,
    pub(crate) faction_npc: BTreeSet<EntityId>,
    pub(crate) megacorp_vat: BTreeSet<EntityId>,
    pub(crate) team_lead: BTreeSet<EntityId>,
    pub(crate) ranged: BTreeSet<EntityId>,
    pub(crate) cyberdeck: BTreeSet<EntityId>,
    pub(crate) backpack: BTreeSet<EntityId>,
    pub(crate) role_tags: BTreeMap<String, BTreeSet<EntityId>>,
}

impl TagBatch {
    pub(crate) fn fetch(query: &dyn WorldQuery, role_pips: &[RolePipDef]) -> Self {
        let mut team_lead: BTreeSet<EntityId> =
            query.entities_with_tag("team_lead").into_iter().collect();
        team_lead.extend(query.entities_with_tag("specialist"));
        let mut backpack: BTreeSet<EntityId> =
            query.entities_with_tag("backpack").into_iter().collect();
        backpack.extend(query.entities_with_tag("carry_pack"));
        let mut role_tags = BTreeMap::new();
        for def in role_pips {
            role_tags
                .entry(def.tag.clone())
                .or_insert_with(|| query.entities_with_tag(&def.tag).into_iter().collect());
        }
        Self {
            excluded: query
                .entities_with_tag("foreground_transit")
                .into_iter()
                .collect(),
            faction_npc: query.entities_with_tag("faction_npc").into_iter().collect(),
            megacorp_vat: query
                .entities_with_tag("megacorp_vat")
                .into_iter()
                .collect(),
            team_lead,
            ranged: query.entities_with_tag("ranged").into_iter().collect(),
            cyberdeck: query.entities_with_tag("cyberdeck").into_iter().collect(),
            backpack,
            role_tags,
        }
    }

    pub(crate) fn resolve_role_pip(
        &self,
        entity: EntityId,
        role_pips: &[RolePipDef],
    ) -> Option<RolePipDef> {
        for def in role_pips {
            if self
                .role_tags
                .get(&def.tag)
                .is_some_and(|set| set.contains(&entity))
            {
                return Some(def.clone());
            }
        }
        None
    }
}

/// Builds the `#28` salvage-assembly recipe for crafting a DIY Colony Workshop Faceplate.
pub(crate) fn workshop_faceplate_recipe_cmd() -> RegisterAssemblyRecipeCmd {
    RegisterAssemblyRecipeCmd {
        recipe: AssemblyRecipe {
            recipe_id: "slice_pawn_identity:craft_workshop_faceplate".into(),
            owner_slice: SLICE_ID.into(),
            output_element_id: ELEMENT_WORKSHOP_FACEPLATE.into(),
            display_name: "DIY Workshop Faceplate".into(),
            ingredients: vec![
                AssemblyIngredient {
                    material_id: MAT_STEEL,
                    required_mass_kg: 0.6,
                },
                AssemblyIngredient {
                    material_id: MAT_POLYMER,
                    required_mass_kg: 0.3,
                },
                AssemblyIngredient {
                    material_id: MAT_GOLD_ALLOY,
                    required_mass_kg: 0.1,
                },
            ],
            output_composition: MaterialComposition::new(vec![
                (MAT_STEEL, 60),
                (MAT_POLYMER, 30),
                (MAT_GOLD_ALLOY, 10),
            ])
            .expect("valid workshop faceplate composition"),
            output_weight_kg: 0.9,
            output_volume_l: 1.2,
            base_work_ticks: 40,
        },
    }
}

/// Generates a deterministic initial [`PawnIdentitySnapshot`] strictly from batched manifest `tags`
/// and seeded entity hash (zero `element_id` substring sniffing).
pub(crate) fn generate_initial_identity(
    seed: u64,
    entity: EntityId,
    crew_slot: usize,
    provenance_name: Option<String>,
    tags: &TagBatch,
    role_pips: &[RolePipDef],
) -> (PawnIdentitySnapshot, bool) {
    let h = fnv1a_64_pair(seed, entity.to_u64());
    let is_faction_npc = tags.faction_npc.contains(&entity);
    let is_megacorp_vat = tags.megacorp_vat.contains(&entity);
    let is_team_lead = tags.team_lead.contains(&entity);
    let is_ranged = tags.ranged.contains(&entity);
    let is_netrunner = tags.cyberdeck.contains(&entity);
    let has_pack = tags.backpack.contains(&entity);
    let role_pip = tags.resolve_role_pip(entity, role_pips);

    let mut gear_flags = 0u8;
    if is_ranged {
        gear_flags |= SILHOUETTE_GEAR_SLUNG_RIFLE;
    }
    if is_netrunner {
        gear_flags |= SILHOUETTE_GEAR_NETRUNNER_DECK;
    }
    if has_pack {
        gear_flags |= SILHOUETTE_GEAR_BACKPACK_POUCHES;
    }
    if is_team_lead {
        gear_flags |= SILHOUETTE_GEAR_TEAM_LEAD_CREST;
    }

    // 1. Megacorp / Factory-Vat Grunt: eerily identical sterile dark-glass uniformity (#67 clue).
    if is_megacorp_vat {
        let mut metadata_tags = BTreeSet::new();
        metadata_tags.insert(TAG_FACEPLATE_MEGACORP_VAT.into());
        metadata_tags.insert(TAG_FACEPLATE_FACTORY_BACKDOOR.into());
        let callsign =
            provenance_name.unwrap_or_else(|| format!("VAT-{:03}", entity.to_u64() % 1000));
        let snap = PawnIdentitySnapshot {
            entity,
            callsign,
            palette: MEGACORP_VAT_PALETTE,
            lineage: FaceplateLineage::MegacorpVat,
            consumer_chassis: ConsumerChassisStyle::BulkyCrt,
            glyph: if is_team_lead {
                OledGlyph::Chevron
            } else {
                OledGlyph::CorpBarcode
            },
            mod_flags: 0,
            silhouette: SilhouetteProfile {
                headgear: HeadgearStyle::CorpHelmet,
                outerwear: OuterwearStyle::SleekCorpJumpsuit,
                posture: PostureStyle::Standard,
                height_scale: 1.0,
                shoulder_scale: 1.0,
                gear_flags,
            },
            role_pip,
            crafted_by: None,
            metadata_tags,
            is_player_controlled: false,
            faction_livery_tag: Some("megacorp_vat".into()),
        };
        return (snap, false);
    }

    // 2. Non-player street / gang faction NPCs: cohesive faction livery + weathered consumer faceplates.
    if is_faction_npc {
        let mut metadata_tags = BTreeSet::new();
        metadata_tags.insert(TAG_FACEPLATE_CONSUMER_STREET.into());
        let chassis = ConsumerChassisStyle::ALL[(h as usize) % ConsumerChassisStyle::ALL.len()];
        let glyph = if is_team_lead {
            OledGlyph::Chevron
        } else {
            OledGlyph::HorizontalVisorBar
        };
        let headgear = if is_team_lead {
            HeadgearStyle::Mohawk
        } else {
            [
                HeadgearStyle::Beanie,
                HeadgearStyle::Hood,
                HeadgearStyle::Hardhat,
            ][((h >> 8) as usize) % 3]
        };
        let outerwear = if is_team_lead {
            OuterwearStyle::Trenchcoat
        } else {
            [OuterwearStyle::CroppedBomber, OuterwearStyle::BulkyHazmat][((h >> 16) as usize) % 2]
        };
        let callsign =
            provenance_name.unwrap_or_else(|| format!("GANG-{:02}", (entity.to_u64() % 99) + 1));
        let snap = PawnIdentitySnapshot {
            entity,
            callsign,
            palette: STREET_GANG_PALETTE,
            lineage: FaceplateLineage::ConsumerStreet,
            consumer_chassis: chassis,
            glyph,
            mod_flags: FACEPLATE_MOD_BANDANA_TRIM
                | FACEPLATE_MOD_SCRATCHED_LOGO
                | FACEPLATE_MOD_TAPE_GRAFFITI,
            silhouette: SilhouetteProfile {
                headgear,
                outerwear,
                posture: if is_team_lead {
                    PostureStyle::BroadBruiser
                } else {
                    PostureStyle::Standard
                },
                height_scale: 0.96 + ((h >> 24) % 9) as f32 * 0.01,
                shoulder_scale: 0.96 + ((h >> 32) % 11) as f32 * 0.01,
                gear_flags,
            },
            role_pip,
            crafted_by: None,
            metadata_tags,
            is_player_controlled: false,
            faction_livery_tag: Some("street_gang".into()),
        };
        return (snap, false);
    }

    // 3. Player colonist pawns: mutually distinct 3-color crew palettes & varied silhouettes.
    let palette = player_crew_palette_for_slot(crew_slot);
    let player_glyphs = [
        OledGlyph::HorizontalVisorBar,
        OledGlyph::TwinDots,
        OledGlyph::GlitchWave,
        OledGlyph::Chevron,
        OledGlyph::ScrollingTicker,
        OledGlyph::ColonyCrest,
    ];
    let glyph = player_glyphs[crew_slot % player_glyphs.len()];
    let player_headgear = [
        HeadgearStyle::Hood,
        HeadgearStyle::Mohawk,
        HeadgearStyle::Ponytail,
        HeadgearStyle::CommsAntenna,
        HeadgearStyle::Beanie,
        HeadgearStyle::Hardhat,
    ];
    let headgear = player_headgear[crew_slot % player_headgear.len()];
    let player_outerwear = [
        OuterwearStyle::Trenchcoat,
        OuterwearStyle::CroppedBomber,
        OuterwearStyle::BulkyHazmat,
        OuterwearStyle::Standard,
    ];
    let outerwear = player_outerwear[crew_slot % player_outerwear.len()];
    let posture = if is_netrunner {
        PostureStyle::SlouchedNetrunner
    } else {
        PostureStyle::ALL[crew_slot % PostureStyle::ALL.len()]
    };
    if crew_slot.is_multiple_of(2) {
        gear_flags |= SILHOUETTE_GEAR_BACKPACK_POUCHES;
    }

    // Slot 0 starts with a Workshop DIY faceplate to showcase colony craft; others start consumer.
    let (lineage, mod_flags, metadata_tags, crafted_by) = if crew_slot == 0 {
        let mut tags = BTreeSet::new();
        tags.insert(TAG_FACEPLATE_WORKSHOP_DIY.into());
        tags.insert(TAG_FACEPLATE_BACKDOOR_FREE.into());
        (
            FaceplateLineage::WorkshopDiy,
            FACEPLATE_MOD_ANTENNA_STUB | FACEPLATE_MOD_STATUS_LED_STRIP,
            tags,
            Some("Colony Workshop".into()),
        )
    } else {
        let mut tags = BTreeSet::new();
        tags.insert(TAG_FACEPLATE_CONSUMER_STREET.into());
        (
            FaceplateLineage::ConsumerStreet,
            FACEPLATE_MOD_TAPE_GRAFFITI,
            tags,
            None,
        )
    };

    let chassis = ConsumerChassisStyle::ALL[crew_slot % ConsumerChassisStyle::ALL.len()];
    let callsign = provenance_name.unwrap_or_else(|| {
        format!(
            "{}-{:02}",
            CALLSIGN_PREFIXES[crew_slot % CALLSIGN_PREFIXES.len()],
            (crew_slot + 1)
        )
    });
    let snap = PawnIdentitySnapshot {
        entity,
        callsign,
        palette,
        lineage,
        consumer_chassis: chassis,
        glyph: if lineage == FaceplateLineage::WorkshopDiy {
            OledGlyph::ColonyCrest
        } else {
            glyph
        },
        mod_flags,
        silhouette: SilhouetteProfile {
            headgear,
            outerwear,
            posture,
            height_scale: 0.94 + ((crew_slot % 5) as f32) * 0.03,
            shoulder_scale: 0.92 + ((crew_slot % 4) as f32) * 0.05,
            gear_flags,
        },
        role_pip,
        crafted_by,
        metadata_tags,
        is_player_controlled: true,
        faction_livery_tag: None,
    };
    (snap, true)
}

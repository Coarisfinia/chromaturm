use std::collections::BTreeSet;

use chromaturm_slice_sdk::{EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent};
use lib_render_desc::{
    ConsumerChassisStyle, FACEPLATE_MOD_ANTENNA_STUB, FaceplateLineage, HeadgearStyle, OledGlyph,
    OuterwearStyle, PawnPalette, PostureStyle, SILHOUETTE_GEAR_NETRUNNER_DECK, SilhouetteProfile,
};

use crate::{
    CalloutDisplayMode, CraftWorkshopFaceplateCmd, PLAYER_CREW_PALETTES, PawnIdentityChangedEvent,
    PawnIdentitySnapshot, PawnIdentitySummarySnapshot, RegisterRolePipCmd, SetPawnCallsignCmd,
    SetPawnFaceplateCmd, SetPawnPaletteCmd, SetPawnSilhouetteCmd, TAG_FACEPLATE_BACKDOOR_FREE,
    TAG_FACEPLATE_WORKSHOP_DIY, ToggleCallsignOverlayCmd, WorkshopFaceplateCraftedEvent,
    default_role_pips,
};

#[test]
fn snapshot_and_summary_round_trip() {
    let mut tags = BTreeSet::new();
    tags.insert(TAG_FACEPLATE_WORKSHOP_DIY.into());
    tags.insert(TAG_FACEPLATE_BACKDOOR_FREE.into());
    let snap = PawnIdentitySnapshot {
        entity: EntityId::from_u64(42),
        callsign: "VEX-09".into(),
        palette: PLAYER_CREW_PALETTES[0],
        lineage: FaceplateLineage::WorkshopDiy,
        consumer_chassis: ConsumerChassisStyle::BulkyCrt,
        glyph: OledGlyph::ColonyCrest,
        mod_flags: FACEPLATE_MOD_ANTENNA_STUB,
        silhouette: SilhouetteProfile {
            headgear: HeadgearStyle::Hood,
            outerwear: OuterwearStyle::Trenchcoat,
            posture: PostureStyle::SlouchedNetrunner,
            height_scale: 1.04,
            shoulder_scale: 0.96,
            gear_flags: SILHOUETTE_GEAR_NETRUNNER_DECK,
        },
        role_pip: default_role_pips().into_iter().next(),
        crafted_by: Some("Kestrel".into()),
        metadata_tags: tags,
        is_player_controlled: true,
        faction_livery_tag: None,
    };
    assert!(snap.is_backdoor_free());
    let decoded = PawnIdentitySnapshot::decode(&snap.encode()).unwrap();
    assert_eq!(snap, decoded);

    let summary = PawnIdentitySummarySnapshot {
        tracked_pawns: 7,
        megacorp_vat_faceplates: 2,
        consumer_street_faceplates: 3,
        workshop_faceplates: 2,
        callout_mode: CalloutDisplayMode::Always,
    };
    assert_eq!(
        summary,
        PawnIdentitySummarySnapshot::decode(&summary.encode()).unwrap()
    );
}

#[test]
fn command_and_event_codecs_round_trip() {
    let e = EntityId::from_u64(7);
    let pal_cmd = SetPawnPaletteCmd {
        entity: e,
        palette: PawnPalette::new([10, 20, 30], [40, 50, 60], [70, 80, 90]),
    };
    assert_eq!(
        pal_cmd,
        SetPawnPaletteCmd::decode_contract(&pal_cmd.encode_contract()).unwrap()
    );

    let fp_cmd = SetPawnFaceplateCmd {
        entity: e,
        lineage: FaceplateLineage::WorkshopDiy,
        consumer_chassis: ConsumerChassisStyle::DualLensOptics,
        glyph: OledGlyph::Chevron,
        mod_flags: FACEPLATE_MOD_ANTENNA_STUB,
        crafted_by: Some("Nyx".into()),
        metadata_tags: BTreeSet::from([TAG_FACEPLATE_BACKDOOR_FREE.into()]),
    };
    assert_eq!(
        fp_cmd,
        SetPawnFaceplateCmd::decode_contract(&fp_cmd.encode_contract()).unwrap()
    );

    let sil_cmd = SetPawnSilhouetteCmd {
        entity: e,
        silhouette: SilhouetteProfile::default(),
    };
    assert_eq!(
        sil_cmd,
        SetPawnSilhouetteCmd::decode_contract(&sil_cmd.encode_contract()).unwrap()
    );

    let callsign_cmd = SetPawnCallsignCmd {
        entity: e,
        callsign: "ZERO".into(),
    };
    assert_eq!(
        callsign_cmd,
        SetPawnCallsignCmd::decode_contract(&callsign_cmd.encode_contract()).unwrap()
    );

    let craft_cmd = CraftWorkshopFaceplateCmd {
        crafter: e,
        target: EntityId::from_u64(8),
        glyph: OledGlyph::ColonyCrest,
        mod_flags: FACEPLATE_MOD_ANTENNA_STUB,
    };
    assert_eq!(
        craft_cmd,
        CraftWorkshopFaceplateCmd::decode_contract(&craft_cmd.encode_contract()).unwrap()
    );

    let toggle = ToggleCallsignOverlayCmd {
        mode: CalloutDisplayMode::Off,
    };
    assert_eq!(
        toggle,
        ToggleCallsignOverlayCmd::decode_contract(&toggle.encode_contract()).unwrap()
    );

    let reg = RegisterRolePipCmd {
        def: default_role_pips().remove(0),
    };
    assert_eq!(
        reg,
        RegisterRolePipCmd::decode_contract(&reg.encode_contract()).unwrap()
    );

    let ev = PawnIdentityChangedEvent {
        entity: e,
        lineage: FaceplateLineage::WorkshopDiy,
        backdoor_free: true,
    };
    assert_eq!(
        ev,
        PawnIdentityChangedEvent::decode_contract(&ev.encode_contract()).unwrap()
    );

    let crafted = WorkshopFaceplateCraftedEvent {
        crafter: e,
        target: EntityId::from_u64(9),
        crafter_name: "Kestrel".into(),
        glyph: OledGlyph::ColonyCrest,
    };
    assert_eq!(
        crafted,
        WorkshopFaceplateCraftedEvent::decode_contract(&crafted.encode_contract()).unwrap()
    );
}

#[test]
fn crew_palettes_are_mutually_distinct() {
    for (i, left) in PLAYER_CREW_PALETTES.iter().enumerate() {
        for right in PLAYER_CREW_PALETTES.iter().skip(i + 1) {
            assert_ne!(left, right);
        }
    }
}

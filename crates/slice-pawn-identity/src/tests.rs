use chromaturm_core::{
    CoreCommand, ElementRegistration, FallbackChain, Simulation, SimulationConfig, SpawnEntityCmd,
    Transform,
};
use chromaturm_slice_sdk::{RawTypedStore, Slice, TickOutput, TypedStore, WorldQuery};
use lib_identity_contract::{
    CalloutDisplayMode, CraftWorkshopFaceplateCmd, PAWN_IDENTITY_SUMMARY_KEY, RegisterRolePipCmd,
    RolePipDef, SetPawnCallsignCmd, SetPawnPaletteCmd, TAG_FACEPLATE_BACKDOOR_FREE,
    TAG_FACEPLATE_FACTORY_BACKDOOR, TAG_FACEPLATE_WORKSHOP_DIY, ToggleCallsignOverlayCmd,
    entity_pawn_identity_key,
};
use lib_render_desc::{
    FACEPLATE_MOD_ANTENNA_STUB, FACEPLATE_MOD_FARADAY_MESH, FaceplateLineage, OledGlyph,
    PawnPalette, SILHOUETTE_GEAR_NETRUNNER_DECK, SILHOUETTE_GEAR_SLUNG_RIFLE,
};

use crate::PawnIdentitySlice;

#[derive(Debug)]
struct TestFixtureSlice;
impl Slice for TestFixtureSlice {
    fn id(&self) -> &'static str {
        "test-fixture"
    }
    fn subscriptions(&self) -> &[chromaturm_slice_sdk::EventTopic] {
        &[]
    }
    fn registered_elements(&self) -> Vec<ElementRegistration> {
        let fb = || FallbackChain::from_entries(&["core:actor_pawn".into()]).unwrap();
        vec![
            ElementRegistration {
                element_id: "test:colonist".into(),
                tags: vec!["actor_pawn".into(), "colonist_pawn".into()],
                fallbacks: fb(),
            },
            ElementRegistration {
                element_id: "test:marksman".into(),
                tags: vec!["actor_pawn".into(), "colonist_pawn".into(), "ranged".into()],
                fallbacks: fb(),
            },
            ElementRegistration {
                element_id: "test:netrunner".into(),
                tags: vec![
                    "actor_pawn".into(),
                    "colonist_pawn".into(),
                    "cyberdeck".into(),
                ],
                fallbacks: fb(),
            },
            ElementRegistration {
                element_id: "test:megacorp_grunt".into(),
                tags: vec![
                    "actor_pawn".into(),
                    "faction_npc".into(),
                    "megacorp_vat".into(),
                    "ranged".into(),
                ],
                fallbacks: fb(),
            },
            ElementRegistration {
                element_id: "test:street_ganger".into(),
                tags: vec!["actor_pawn".into(), "faction_npc".into()],
                fallbacks: fb(),
            },
        ]
    }
    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[chromaturm_slice_sdk::CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        TickOutput::new()
    }
}

fn setup_sim() -> Simulation {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(TestFixtureSlice)).unwrap();
    sim.mount_slice(Box::new(PawnIdentitySlice::default()))
        .unwrap();
    sim
}

#[test]
fn player_crew_gets_distinct_palettes_and_megacorp_grunts_are_eerily_identical() {
    let mut sim = setup_sim();
    for (el, x) in [
        ("test:colonist", 1.0),
        ("test:marksman", 2.0),
        ("test:netrunner", 3.0),
        ("test:megacorp_grunt", 4.0),
        ("test:megacorp_grunt", 5.0),
        ("test:street_ganger", 6.0),
    ] {
        sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: el.into(),
            transform: Transform::from_xyz(x, 0.0, 0.0),
            mesh: None,
        }));
    }
    sim.sim_tick();
    sim.sim_tick();

    let ids: Vec<_> = sim.entities().iter().map(|e| e.id).collect();
    let p0 = sim
        .store()
        .get(entity_pawn_identity_key(ids[0]))
        .unwrap()
        .unwrap();
    let p1 = sim
        .store()
        .get(entity_pawn_identity_key(ids[1]))
        .unwrap()
        .unwrap();
    let p2 = sim
        .store()
        .get(entity_pawn_identity_key(ids[2]))
        .unwrap()
        .unwrap();
    let corp_a = sim
        .store()
        .get(entity_pawn_identity_key(ids[3]))
        .unwrap()
        .unwrap();
    let corp_b = sim
        .store()
        .get(entity_pawn_identity_key(ids[4]))
        .unwrap()
        .unwrap();
    let ganger = sim
        .store()
        .get(entity_pawn_identity_key(ids[5]))
        .unwrap()
        .unwrap();

    // Player crew palettes are mutually distinct.
    assert_ne!(p0.palette, p1.palette);
    assert_ne!(p1.palette, p2.palette);
    assert_ne!(p0.palette, p2.palette);
    assert!(p1.silhouette.has_gear(SILHOUETTE_GEAR_SLUNG_RIFLE));
    assert!(p2.silhouette.has_gear(SILHOUETTE_GEAR_NETRUNNER_DECK));
    assert_eq!(p1.role_pip.as_ref().unwrap().role_id, "ranged");
    assert_eq!(p2.role_pip.as_ref().unwrap().role_id, "netrunner");

    // Megacorp factory-vat grunts are eerily identical visually & carry backdoor metadata.
    assert_eq!(corp_a.lineage, FaceplateLineage::MegacorpVat);
    assert_eq!(corp_a.palette, corp_b.palette);
    assert_eq!(corp_a.glyph, corp_b.glyph);
    assert_eq!(corp_a.silhouette, corp_b.silhouette);
    assert_eq!(corp_a.mod_flags, 0);
    assert!(
        corp_a
            .metadata_tags
            .contains(TAG_FACEPLATE_FACTORY_BACKDOOR)
    );
    assert!(!corp_a.is_backdoor_free());

    // Street ganger has ConsumerStreet lineage.
    assert_eq!(ganger.lineage, FaceplateLineage::ConsumerStreet);
    assert_ne!(ganger.mod_flags, 0);
}

#[test]
fn workshop_faceplate_craft_recolor_callsign_and_save_load_round_trip() {
    let mut sim = setup_sim();
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test:colonist".into(),
        transform: Transform::from_xyz(1.0, 0.0, 0.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "test:marksman".into(),
        transform: Transform::from_xyz(2.0, 0.0, 0.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids: Vec<_> = sim.entities().iter().map(|e| e.id).collect();
    let crafter = ids[0];
    let target = ids[1];

    sim.enqueue_command(CoreCommand::dispatch_contract(&SetPawnCallsignCmd {
        entity: crafter,
        callsign: "KESTREL".into(),
    }));
    let custom_pal = PawnPalette::new([200, 40, 80], [30, 30, 40], [40, 255, 210]);
    sim.enqueue_command(CoreCommand::dispatch_contract(&SetPawnPaletteCmd {
        entity: target,
        palette: custom_pal,
    }));
    sim.enqueue_command(CoreCommand::dispatch_contract(&CraftWorkshopFaceplateCmd {
        crafter,
        target,
        glyph: OledGlyph::ColonyCrest,
        mod_flags: FACEPLATE_MOD_ANTENNA_STUB | FACEPLATE_MOD_FARADAY_MESH,
    }));
    sim.enqueue_command(CoreCommand::dispatch_contract(&ToggleCallsignOverlayCmd {
        mode: CalloutDisplayMode::Always,
    }));
    sim.enqueue_command(CoreCommand::dispatch_contract(&RegisterRolePipCmd {
        def: RolePipDef {
            tag: "ranged".into(),
            role_id: "sniper".into(),
            label_key: "identity.role.ranged".into(),
            glyph: "S".into(),
            rgb: [255, 200, 40],
        },
    }));
    sim.sim_tick();

    let snap = sim
        .store()
        .get(entity_pawn_identity_key(target))
        .unwrap()
        .unwrap();
    assert_eq!(snap.palette, custom_pal);
    assert_eq!(snap.lineage, FaceplateLineage::WorkshopDiy);
    assert_eq!(snap.glyph, OledGlyph::ColonyCrest);
    assert_eq!(snap.crafted_by.as_deref(), Some("KESTREL"));
    assert!(snap.is_backdoor_free());
    assert!(snap.metadata_tags.contains(TAG_FACEPLATE_WORKSHOP_DIY));
    assert!(snap.metadata_tags.contains(TAG_FACEPLATE_BACKDOOR_FREE));
    assert_eq!(snap.role_pip.as_ref().unwrap().role_id, "sniper");

    let summary = sim.store().get(PAWN_IDENTITY_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(summary.workshop_faceplates, 2);
    assert_eq!(summary.callout_mode, CalloutDisplayMode::Always);

    // Direct slice save/load round-trip.
    let mut s1 = PawnIdentitySlice::new(99);
    s1.callout_mode = CalloutDisplayMode::Always;
    s1.identities.insert(target, snap.clone());
    let saved = s1.save().unwrap();
    let mut s2 = PawnIdentitySlice::new(0);
    s2.load(saved).unwrap();
    assert_eq!(s2.callout_mode(), CalloutDisplayMode::Always);
    assert_eq!(s2.identity(target), Some(&snap));
}

use super::*;
use chromaturm_core::InMemoryTypedStore;
use lib_transit_contract::DispatchTransitVehicleCmd;
use lib_worldgen_contract::RevealFogCmd;
const RUNNER: EntityId = EntityId::new(1, 1);
const FIRST: EntityId = EntityId::new(2, 1);
const OTHER: EntityId = EntityId::new(3, 1);
const GUARD: EntityId = EntityId::new(4, 1);
const CAM: EntityId = EntityId::new(5, 1);
struct Room {
    deck: bool,
    los: bool,
}
impl WorldQuery for Room {
    fn get_voxel(&self, _: VoxelPos) -> u16 {
        0
    }
    fn column_top_y(&self, _: i32, _: i32) -> Option<i32> {
        None
    }
    fn entity_transform(&self, e: EntityId) -> Option<Transform> {
        Some(Transform::from_xyz(
            match e {
                RUNNER => 1.,
                FIRST => 4.,
                OTHER => 6.,
                CAM => 7.,
                GUARD => 41.,
                _ => return None,
            },
            0.,
            0.,
        ))
    }
    fn entity_has_tag(&self, e: EntityId, t: &str) -> bool {
        match t {
            TAG_ACTOR_PAWN => e != CAM,
            "faction_npc" => matches!(e, FIRST | OTHER | GUARD),
            "cyberdeck" => e == RUNNER && self.deck,
            "security_camera" => e == CAM,
            "team_lead" => e == FIRST,
            _ => false,
        }
    }
    fn entities_with_tag(&self, _: &str) -> Vec<EntityId> {
        panic!("global scan")
    }
    fn entities_in_radius(&self, p: Vec3, r: f32) -> Vec<EntityId> {
        [RUNNER, FIRST, OTHER, CAM, GUARD]
            .into_iter()
            .filter(|&id| self.entity_transform(id).unwrap().position.distance(p) <= r)
            .collect()
    }
    fn is_reserved(&self, _: EntityId) -> Option<EntityId> {
        None
    }
    fn has_line_of_sight(&self, _: Vec3, _: Vec3) -> bool {
        self.los
    }
}
const DECK: Room = Room {
    deck: true,
    los: true,
};
const OPEN: Room = Room {
    deck: false,
    los: true,
};
fn spawn(entity: EntityId) -> CoreEvent {
    CoreEvent::EntitySpawned(EntitySpawnedEvent {
        entity,
        element_id: String::new(),
        transform: OPEN.entity_transform(entity).unwrap(),
        mesh: None,
    })
}
fn capture() -> CoreEvent {
    CoreEvent::contract(&Incapacitated {
        pawn: FIRST,
        lethal: false,
        faction: Some(1),
    })
}
fn cmd(c: IntelCmd) -> CoreEvent {
    CoreEvent::contract_command(&c)
}
fn decoded<T: SliceContractCommand>(out: &TickOutput) -> Option<T> {
    out.commands.iter().find_map(|c| match c {
        CoreCommand::DispatchContract(e) => e.decode::<T>().ok(),
        _ => None,
    })
}
fn store() -> InMemoryTypedStore {
    let mut s = InMemoryTypedStore::new();
    s.begin_tick();
    let entry = VoxelPos::new(41, 0, 0);
    s.set(
        FACTIONS_SUMMARY_KEY,
        &FactionsSummarySnapshot {
            bases: vec![FactionBaseSnapshot {
                id: FactionBaseId(1),
                faction_id: FactionId(1),
                bounds: BasePerimeterBounds::new(entry, entry, entry),
                hydration_state: BaseHydrationState::AbstractDormant,
                garrison_ids: vec![FIRST, GUARD],
                supplies: 4,
                morale: 4,
                raid_readiness: 5,
            }],
            ..Default::default()
        },
    )
    .unwrap();
    s.commit_tick();
    s
}
#[test]
fn one_caller_per_room_and_intercept_survives_restore() {
    let mut i = IntelSlice::default();
    let mut s = store();
    i.on_tick(1, &[spawn(OTHER), spawn(FIRST)], &DECK, &mut s);
    assert_eq!(i.calls.len(), 1);
    assert!(i.calls[&FIRST].jam);
    let snap = i.save().unwrap();
    let mut restored = IntelSlice::default();
    restored.load(snap.clone()).unwrap();
    assert_eq!(snap, restored.save().unwrap());
    let mut bad = snap.clone();
    bad.payload.push(1);
    assert!(restored.load(bad).is_err());
    assert_eq!(snap, restored.save().unwrap());
    let out = restored.on_tick(21, &[spawn(OTHER)], &DECK, &mut s);
    assert!(restored.calls.is_empty());
    assert_eq!(restored.labels[&FIRST].1, "intel.jammed");
    assert!(decoded::<AdjustFactionOpinionCmd>(&out).is_none());
}
#[test]
fn los_and_physical_interruption_gate_hq() {
    let mut i = IntelSlice::default();
    let mut s = store();
    i.on_tick(
        1,
        &[spawn(FIRST)],
        &Room {
            deck: false,
            los: false,
        },
        &mut s,
    );
    assert!(i.calls.is_empty());
    i.on_tick(2, &[spawn(FIRST)], &OPEN, &mut s);
    assert_eq!(i.calls.len(), 1);
    i.on_tick(3, &[CoreEvent::EntityDespawned(FIRST)], &OPEN, &mut s);
    let out = i.on_tick(23, &[], &OPEN, &mut s);
    assert!(decoded::<AdjustFactionOpinionCmd>(&out).is_none());
}
#[test]
fn physical_response_then_disembark_and_extract() {
    let mut i = IntelSlice::default();
    let mut s = store();
    i.on_tick(1, &[spawn(FIRST)], &OPEN, &mut s);
    let out = i.on_tick(21, &[], &OPEN, &mut s);
    assert_eq!(decoded::<AdjustFactionOpinionCmd>(&out).unwrap().delta, -25);
    assert_eq!(i.labels[&FIRST].1, "intel.incoming");
    assert!(decoded::<DispatchTransitVehicleCmd>(&out).is_none());
    let out = i.on_tick(51, &[], &OPEN, &mut s);
    let dispatch = decoded::<DispatchTransitVehicleCmd>(&out).unwrap();
    assert_eq!(dispatch.passenger_ids, [GUARD]);
    let out = i.on_tick(
        70,
        &[
            CoreEvent::contract(&TransitPassengersDisembarkedEvent {
                vehicle_id: lib_transit_contract::VehicleId(7),
                kind: dispatch.kind,
                mission: dispatch.mission,
                passenger_ids: dispatch.passenger_ids,
                disembark_pos: VoxelPos::new(6, 0, 0),
            }),
            cmd(IntelCmd::Extract(FIRST)),
        ],
        &DECK,
        &mut s,
    );
    assert_eq!(
        decoded::<PromoteNpcToFullSimCmd>(&out).unwrap().entity_id,
        GUARD
    );
    assert_eq!(decoded::<RevealFogCmd>(&out).unwrap().center.x, 41);
    assert!(
        !out.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::SpawnEntity(_)))
    );
}
#[test]
fn blocked_intake_blackout_retry_and_job_completion() {
    let mut i = IntelSlice::default();
    let mut s = store();
    let z = sim::room(&DECK, Vec3::ZERO);
    let out = i.on_tick(
        1,
        &[
            cmd(IntelCmd::InstallJammer(z)),
            cmd(IntelCmd::TogglePolicy(z)),
            capture(),
        ],
        &DECK,
        &mut s,
    );
    let job = decoded::<AssignPawnJobCmd>(&out).unwrap();
    assert_eq!(job.pawn, RUNNER);
    assert_eq!(i.labels[&FIRST].1, "intel.blocked");
    i.on_tick(2, &[cmd(IntelCmd::Power(z, false))], &DECK, &mut s);
    assert!(i.calls[&FIRST].captive);
    i.on_tick(
        9,
        &[CoreEvent::contract(&JobCompletedEvent {
            job_id: job.spec.job_id,
            pawn: RUNNER,
            kind: JobKind::Hack,
        })],
        &DECK,
        &mut s,
    );
    assert!(i.muted.contains(&FIRST));
    assert!(i.calls.is_empty());
}
#[test]
fn powered_camera_sees_through_failed_call_only_while_live() {
    let mut i = IntelSlice::default();
    let mut s = store();
    let out = i.on_tick(
        1,
        &[
            spawn(CAM),
            cmd(IntelCmd::Link(CAM, 1)),
            cmd(IntelCmd::Spoof(CAM)),
        ],
        &DECK,
        &mut s,
    );
    assert!(decoded::<AdjustFactionOpinionCmd>(&out).is_none());
    assert!(i.cameras[&CAM].1);
    i.on_tick(3, &[cmd(IntelCmd::Blind(CAM))], &DECK, &mut s);
    assert!(!i.cameras[&CAM].1);
    let out = i.on_tick(123, &[], &DECK, &mut s);
    assert!(decoded::<AdjustFactionOpinionCmd>(&out).is_some());
}

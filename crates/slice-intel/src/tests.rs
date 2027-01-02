use super::*;
use chromaturm_core::InMemoryTypedStore;
use lib_transit_contract::DispatchTransitVehicleCmd;
use lib_worldgen_contract::RevealFogCmd;
const RUNNER: EntityId = EntityId::new(1, 1);
const FIRST: EntityId = EntityId::new(2, 1);
const OTHER: EntityId = EntityId::new(3, 1);
const GUARD: EntityId = EntityId::new(4, 1);
const DRIVER: EntityId = EntityId::new(8, 1);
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
                CAM => 5.,
                DRIVER => 2.,
                GUARD => 41.,
                _ => return None,
            },
            0.,
            0.,
        ))
    }
    fn entity_has_tag(&self, e: EntityId, t: &str) -> bool {
        match t {
            TAG_ACTOR_PAWN => e != CAM && e != DRIVER,
            "faction_npc" => matches!(e, FIRST | OTHER | GUARD),
            "cyberdeck" => e == RUNNER && self.deck,
            "security_camera" => e == CAM,
            "signal_jammer" => e == DRIVER,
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
    assert!(decoded::<PostBountyCmd>(&out).is_none());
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
    assert!(!i.calls.contains_key(&FIRST));
    i.on_tick(2, &[spawn(FIRST)], &OPEN, &mut s);
    assert_eq!(i.calls.len(), 1);
    i.on_tick(3, &[CoreEvent::EntityDespawned(FIRST)], &OPEN, &mut s);
    let out = i.on_tick(23, &[], &OPEN, &mut s);
    assert!(decoded::<PostBountyCmd>(&out).is_none());
}
#[test]
fn physical_response_then_disembark_and_extract() {
    let mut i = IntelSlice::default();
    let mut s = store();
    i.on_tick(1, &[spawn(FIRST)], &OPEN, &mut s);
    let out = i.on_tick(21, &[], &OPEN, &mut s);
    let posted = decoded::<PostBountyCmd>(&out).unwrap();
    assert_eq!(posted.amount_credits, DEFAULT_STARTER_CALLIN_BOUNTY_CREDITS);
    assert_eq!(posted.condition, BountyCondition::Alive);
    assert_eq!(i.labels[&FIRST].1, "intel.incoming");
    assert!(decoded::<DispatchTransitVehicleCmd>(&out).is_none());
    let reservation = decoded::<ReserveGuard>(&out).unwrap();
    i.on_tick(
        22,
        &[CoreEvent::contract(&GuardReserved(reservation))],
        &OPEN,
        &mut s,
    );
    let out = i.on_tick(51, &[], &OPEN, &mut s);
    let dispatch = decoded::<DispatchTransitVehicleCmd>(&out).unwrap();
    assert_eq!(dispatch.passenger_ids, [GUARD]);
    let out = i.on_tick(
        70,
        &[
            CoreEvent::contract(&lib_transit_contract::TransitVehicleDispatchedEvent {
                vehicle_id: lib_transit_contract::VehicleId(7),
                kind: dispatch.kind,
                mission: dispatch.mission,
                passenger_ids: dispatch.passenger_ids.clone(),
                lane_id: lib_transit_contract::TransitLaneId(1),
                spawn_pos: [0.; 3],
            }),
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
        &[spawn(DRIVER), cmd(IntelCmd::TogglePolicy(z)), capture()],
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
    assert!(!i.calls.contains_key(&FIRST));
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
    assert!(decoded::<PostBountyCmd>(&out).is_none());
    assert!(i.cameras[&CAM].1);
    i.on_tick(3, &[cmd(IntelCmd::Blind(CAM))], &DECK, &mut s);
    assert!(!i.cameras[&CAM].1);
    let out = i.on_tick(123, &[], &DECK, &mut s);
    assert!(decoded::<PostBountyCmd>(&out).is_some());
}

#[test]
fn muted_witness_cannot_consume_the_room_attempt() {
    let mut i = IntelSlice::default();
    i.muted.insert(FIRST);
    i.on_tick(1, &[spawn(FIRST), spawn(OTHER)], &OPEN, &mut store());
    assert!(i.calls.contains_key(&OTHER));
}
#[test]
fn ownership_is_required_for_recording_and_survivors_remember() {
    let mut i = IntelSlice::default();
    let mut s = store();
    i.on_tick(1, &[spawn(CAM), spawn(FIRST)], &DECK, &mut s);
    assert!(!i.recorded.contains(&CAM));
    let out = i.on_tick(2, &[cmd(IntelCmd::Link(CAM, 1))], &DECK, &mut s);
    assert!(decoded::<PostBountyCmd>(&out).is_some());
    i.on_tick(
        3,
        &[spawn(FIRST)],
        &Room {
            deck: true,
            los: false,
        },
        &mut s,
    );
    let out = i.on_tick(
        4,
        &[CoreEvent::contract(&NpcBoundaryCrossedEvent {
            entity_id: FIRST,
            direction: BoundaryDirection::DemoteToAbstract,
            previous_tier: NpcSimTier::FullFidelity,
            new_tier: NpcSimTier::AbstractAsync,
            base_id: Some(FactionBaseId(1)),
        })],
        &DECK,
        &mut s,
    );
    assert!(decoded::<PostBountyCmd>(&out).is_some());
}
#[test]
fn pending_group_intake_retries_and_serializes_work() {
    let mut i = IntelSlice::default();
    let mut s = store();
    let z = sim::room(&OPEN, Vec3::ZERO);
    i.on_tick(
        1,
        &[
            cmd(IntelCmd::TogglePolicy(z)),
            cmd(IntelCmd::InstallJammer(z)),
            capture(),
            CoreEvent::contract(&Incapacitated {
                pawn: OTHER,
                lethal: false,
                faction: Some(1),
            }),
        ],
        &OPEN,
        &mut s,
    );
    assert!(!i.zones[&z].blocked());
    assert_eq!(i.pending.len(), 2);
    let out = i.on_tick(2, &[], &DECK, &mut s);
    let job = decoded::<AssignPawnJobCmd>(&out).unwrap();
    assert_eq!(job.spec.target_entity, Some(FIRST));
    assert_eq!(i.pending.len(), 1);
    let out = i.on_tick(
        3,
        &[CoreEvent::contract(&JobCancelledEvent {
            job_id: job.spec.job_id,
            previous_pawn: Some(RUNNER),
        })],
        &DECK,
        &mut s,
    );
    let retry = decoded::<AssignPawnJobCmd>(&out).unwrap();
    assert_eq!(retry.spec.target_entity, Some(FIRST));
    let out = i.on_tick(
        11,
        &[CoreEvent::contract(&JobCompletedEvent {
            job_id: retry.spec.job_id,
            pawn: RUNNER,
            kind: JobKind::Hack,
        })],
        &DECK,
        &mut s,
    );
    assert_eq!(
        decoded::<AssignPawnJobCmd>(&out)
            .unwrap()
            .spec
            .target_entity,
        Some(OTHER)
    );
}
#[test]
fn removing_shielding_restarts_a_captive_call() {
    let mut i = IntelSlice::default();
    let mut s = store();
    let z = sim::room(&DECK, Vec3::ZERO);
    i.zones.entry(z).or_default().mesh = true;
    let gap = VoxelPos::new(1, 1, 1);
    i.lining.insert(gap, z);
    i.on_tick(1, &[capture()], &DECK, &mut s);
    assert!(!i.calls.contains_key(&FIRST));
    i.on_tick(
        2,
        &[CoreEvent::VoxelChanged(VoxelChangedEvent {
            pos: gap,
            old_material: lib_render_desc::slots::MAT_CATWALK_GRATE,
            new_material: 0,
        })],
        &DECK,
        &mut s,
    );
    assert!(i.calls[&FIRST].captive);
}
#[test]
fn lure_releases_reserved_guards_if_transit_unavailable() {
    let mut i = IntelSlice::default();
    let mut s = store();
    i.on_tick(1, &[capture()], &DECK, &mut s);
    let out = i.on_tick(2, &[cmd(IntelCmd::Lure(FIRST))], &DECK, &mut s);
    let request = decoded::<ReserveGuard>(&out).unwrap();
    i.on_tick(
        3,
        &[CoreEvent::contract(&GuardReserved(request))],
        &DECK,
        &mut s,
    );
    i.on_tick(32, &[], &DECK, &mut s);
    let out = i.on_tick(41, &[], &DECK, &mut s);
    assert_eq!(
        decoded::<DemoteNpcToAbstractSimCmd>(&out)
            .unwrap()
            .entity_id,
        GUARD
    );
    assert!(i.travelling.is_empty());
}

use super::*;
use chromaturm_core::InMemoryTypedStore;
use lib_combat_contract::*;
use lib_door_contract::*;
use lib_provenance_contract::RecordProvenanceCmd;
const FRONT: EntityId = EntityId::new(1, 1);
const GUN: EntityId = EntityId::new(2, 1);
const ENEMY: EntityId = EntityId::new(3, 1);
const DOOR: EntityId = EntityId::new(4, 1);
struct Room(bool);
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
                FRONT => 1.5,
                GUN => 0.5,
                ENEMY => 5.5,
                DOOR => 2.5,
                _ => return None,
            },
            0.,
            0.5,
        ))
    }
    fn entity_has_tag(&self, e: EntityId, t: &str) -> bool {
        match t {
            TAG_ACTOR_PAWN => e != DOOR,
            "hostile" | "faction_npc" | "sleeping" => e == ENEMY,
            "ranged" | "skilled" => e == GUN,
            _ => false,
        }
    }
    fn entities_with_tag(&self, t: &str) -> Vec<EntityId> {
        [FRONT, GUN, ENEMY]
            .into_iter()
            .filter(|&e| self.entity_has_tag(e, t))
            .collect()
    }
    fn entities_in_radius(&self, _: Vec3, _: f32) -> Vec<EntityId> {
        vec![FRONT, GUN, ENEMY]
    }
    fn is_reserved(&self, _: EntityId) -> Option<EntityId> {
        None
    }
    fn has_line_of_sight(&self, _: Vec3, _: Vec3) -> bool {
        self.0
    }
}
#[test]
fn selection_toggle_and_atomic_restore() {
    let mut c = CombatSlice::default();
    let mut store = InMemoryTypedStore::new();
    for (ids, toggle) in [(vec![FRONT, ENEMY, GUN], false), (vec![FRONT], true)] {
        c.on_tick(
            1,
            &[CoreEvent::contract_command(&ViewportCmd::Select {
                ids,
                toggle,
            })],
            &Room(false),
            &mut store,
        );
    }
    assert_eq!(c.selected(), &[GUN].into());
    let snap = c.save().unwrap();
    let mut restored = CombatSlice::default();
    restored.load(snap.clone()).unwrap();
    let mut bad = snap.clone();
    bad.payload.push(1);
    assert!(restored.load(bad).is_err());
    assert_eq!(snap, restored.save().unwrap());
}
#[test]
fn opening_event_releases_staged_volley_after_restore() {
    let mut store = InMemoryTypedStore::new();
    let door = DoorRecordSnapshot {
        door_id: DOOR,
        label: "Hatch".into(),
        pos: VoxelPos::new(2, 0, 0),
        height_voxels: 2,
        state: DoorState::Closed,
        occludes_fog: false,
        linked_reveal_zone: None,
        exterior_revealed: false,
        pending_order_pawn: None,
        pending_desired_state: None,
    };
    store.begin_tick();
    store
        .set(
            DOORS_SUMMARY_KEY,
            &DoorsSummarySnapshot {
                doors: vec![door],
                total_doors: 1,
                closed_doors: 1,
                ..Default::default()
            },
        )
        .unwrap();
    store.commit_tick();
    let mut c = CombatSlice::default();
    let order = |order| {
        CoreEvent::contract_command(&CombatCmd::Order {
            pawns: vec![GUN, FRONT],
            target: Target::Entity(DOOR),
            order,
        })
    };
    c.on_tick(1, &[order(Order::TakePosition)], &Room(false), &mut store);
    let out = c.on_tick(2, &[order(Order::Subdue)], &Room(false), &mut store);
    assert!(
        out.commands
            .contains(&CoreCommand::dispatch_contract(&OrderDoorToggleCmd::open(
                FRONT, DOOR
            )))
    );
    assert!(!c.disabled_pawn(ENEMY));
    let mut restored = CombatSlice::default();
    restored.load(c.save().unwrap()).unwrap();
    let event = DoorStateChangedEvent {
        door_id: DOOR,
        pawn_id: Some(FRONT),
        pos: VoxelPos::new(2, 0, 0),
        previous_state: DoorState::Closed,
        new_state: DoorState::Open,
        revealed_fog_zone: false,
    };
    let out = restored.on_tick(3, &[CoreEvent::contract(&event)], &Room(true), &mut store);
    assert!(restored.disabled_pawn(ENEMY));
    assert!(out.commands.iter().any(|cmd|matches!(cmd,CoreCommand::DispatchContract(e) if e.decode::<lib_transport_contract::SetMoveTarget>().is_ok_and(|m|m.entity==FRONT&&m.target.x>2.5))));
    assert!(out.commands.iter().any(|cmd|matches!(cmd,CoreCommand::DispatchContract(e) if e.decode::<RecordProvenanceCmd>().is_ok_and(|r|r.actor_id==Some(GUN)))));
}

#[test]
fn neutral_garrison_does_not_trigger_assist() {
    use lib_factions_contract::*;
    let mut store = InMemoryTypedStore::new();
    let mut c = CombatSlice::default();
    let id = FactionId(7);
    c.faction.insert(ENEMY, id.0);
    store.begin_tick();
    store
        .set(
            FACTIONS_SUMMARY_KEY,
            &FactionsSummarySnapshot {
                factions: vec![FactionRecordSnapshot {
                    id,
                    name: "Allies".into(),
                    kind: FactionKind::Gang,
                    doctrine: RaidDoctrine::Peaceful,
                    active_bounty_count: 0,
                    highest_active_bounty_credits: 0,
                    active_raid_count: 0,
                    base_id: None,
                }],
                ..Default::default()
            },
        )
        .unwrap();
    store.commit_tick();
    c.on_tick(1, &[CoreEvent::TickStarted(1)], &Room(true), &mut store);
    assert!(c.alert.is_none() && c.missions.is_empty());
}

#[test]
fn confirmed_blind_blocks_attacks_until_patch() {
    use lib_firmware_contract::{FirmwareInfectedEvent, FirmwareStrain};
    let mut store = InMemoryTypedStore::new();
    let mut c = CombatSlice::default();
    let infection = FirmwareInfectedEvent {
        target: GUN,
        strain: FirmwareStrain::CorpJammer,
        source_emitter: Some(ENEMY),
        severity: 1,
        via_repeater: false,
    };
    let order = CombatCmd::Order {
        pawns: vec![GUN],
        target: Target::Entity(ENEMY),
        order: Order::Subdue,
    };
    c.on_tick(
        1,
        &[
            CoreEvent::contract(&infection),
            CoreEvent::contract_command(&order),
        ],
        &Room(true),
        &mut store,
    );
    assert!(!c.disabled_pawn(ENEMY));
    assert_eq!(c.signals.len(), 1);
    let patch = FirmwarePatchedEvent {
        target: GUN,
        netrunner: FRONT,
        cleared_strain: infection.strain,
        immunity_until_tick: 20,
    };
    c.on_tick(2, &[CoreEvent::contract(&patch)], &Room(true), &mut store);
    assert!(c.disabled_pawn(ENEMY));
}

#[test]
fn highest_alive_bounty_forces_hunter_nonlethal_leg_strike() {
    use lib_factions_contract::*;
    let mut store = InMemoryTypedStore::new();
    let mut c = CombatSlice::default();
    let corp = FactionId(9);
    store.begin_tick();
    store
        .set(
            FACTIONS_SUMMARY_KEY,
            &FactionsSummarySnapshot {
                bounties: vec![BountyRecord {
                    id: BountyId::new(1),
                    issuer_faction: corp,
                    target_pawn: FRONT,
                    target_faceplate_id: "fp-front".into(),
                    amount_credits: 900,
                    condition: BountyCondition::Alive,
                    reason: "Capture alive".into(),
                    status: BountyStatus::Active,
                    posted_tick: 1,
                }],
                ..Default::default()
            },
        )
        .unwrap();
    store.commit_tick();

    // Even when a raid arrives with lethal doctrine, the highest Alive bounty on FRONT
    // forces the hunter to strike non-lethally (never despawning FRONT).
    let raid = RaidDispatchedEvent {
        raid_id: 1,
        faction_id: corp,
        faction_kind: FactionKind::Gang,
        doctrine: RaidDoctrine::LethalBladesFirearms,
        origin_base_id: None,
        target_pos: VoxelPos::new(1, 0, 0),
        raider_entity_ids: vec![ENEMY],
        is_fallback_ecology: false,
    };
    let out = c.on_tick(1, &[CoreEvent::contract(&raid)], &Room(true), &mut store);
    assert!(
        !out.commands
            .iter()
            .any(|cmd| matches!(cmd, CoreCommand::DespawnEntity(e) if *e == FRONT)),
        "highest Alive bounty must prevent lethal despawn"
    );
}

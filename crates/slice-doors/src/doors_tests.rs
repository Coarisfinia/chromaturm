use std::sync::{Arc, Mutex};

use chromaturm_core::{
    ContractTopic, CoreCommand, CoreEvent, EventTopic, RawTypedStore, Simulation, SimulationConfig,
    Slice, SpawnEntityCmd, TickOutput, Transform, TypedStore, VoxelPos, WorldQuery,
    decode_contract_commands, decode_contract_events,
};
use lib_door_contract::{
    DOORS_SUMMARY_KEY, DoorState, DoorStateChangedEvent, OrderDoorToggleCmd, RegisterDoorCmd,
    RevealZoneBounds,
};
use lib_jobs_contract::{AssignPawnJobCmd, CancelJobCmd, JobCompletedEvent, JobId};
use lib_worldgen_contract::RevealZoneCmd;

use crate::{DoorsSlice, ELEMENT_EXTERIOR_DOOR, MAT_DOOR_BULKHEAD};

#[derive(Debug, Default)]
struct TestHarnessState {
    assigned_jobs: Vec<AssignPawnJobCmd>,
    cancelled_jobs: Vec<JobId>,
    revealed_zones: Vec<RevealZoneCmd>,
    door_events: Vec<DoorStateChangedEvent>,
    auto_complete_jobs: bool,
}

#[derive(Debug)]
struct MockPeerSlice {
    shared: Arc<Mutex<TestHarnessState>>,
}

impl Slice for MockPeerSlice {
    fn id(&self) -> &'static str {
        "test-door-peer"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[ContractTopic::of::<DoorStateChangedEvent>()];
        SUBS
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUBS: &[ContractTopic] = &[ContractTopic::of::<JobCompletedEvent>()];
        PUBS
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const CMDS: &[ContractTopic] = &[
            ContractTopic::of_command::<AssignPawnJobCmd>(),
            ContractTopic::of_command::<CancelJobCmd>(),
            ContractTopic::of_command::<RevealZoneCmd>(),
        ];
        CMDS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut st = self.shared.lock().unwrap();

        for cmd in decode_contract_commands::<AssignPawnJobCmd>(events)
            .into_iter()
            .flatten()
        {
            let job_id = cmd.spec.job_id;
            let pawn = cmd.pawn;
            let kind = cmd.spec.kind;
            st.assigned_jobs.push(cmd);
            if st.auto_complete_jobs {
                out.push_contract_event(&JobCompletedEvent { job_id, pawn, kind });
            }
        }
        for cmd in decode_contract_commands::<CancelJobCmd>(events)
            .into_iter()
            .flatten()
        {
            st.cancelled_jobs.push(cmd.job_id);
        }
        for cmd in decode_contract_commands::<RevealZoneCmd>(events)
            .into_iter()
            .flatten()
        {
            st.revealed_zones.push(cmd);
        }
        for ev in decode_contract_events::<DoorStateChangedEvent>(events)
            .into_iter()
            .flatten()
        {
            st.door_events.push(ev);
        }
        out
    }
}

fn setup_sim(auto_complete_jobs: bool) -> (Simulation, Arc<Mutex<TestHarnessState>>) {
    let mut sim = Simulation::new(SimulationConfig::default());
    let shared = Arc::new(Mutex::new(TestHarnessState {
        auto_complete_jobs,
        ..TestHarnessState::default()
    }));
    sim.mount_slice(Box::new(DoorsSlice::new())).unwrap();
    sim.mount_slice(Box::new(MockPeerSlice {
        shared: Arc::clone(&shared),
    }))
    .unwrap();
    (sim, shared)
}

#[test]
fn closed_door_blocks_voxels_and_opening_reveals_linked_fog_zone() {
    let (mut sim, shared) = setup_sim(true);
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(18.0, 5.0, 2.5),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_EXTERIOR_DOOR.into(),
        transform: Transform::from_xyz(21.5, 5.0, 2.5),
        mesh: None,
    }));
    sim.sim_tick();
    let ids = sim.entity_ids();
    let (pawn, door) = (ids[0], ids[1]);
    let zone = RevealZoneBounds::new(VoxelPos::new(22, 4, 0), VoxelPos::new(35, 12, 5));

    sim.dispatch_contract_command(&RegisterDoorCmd {
        door_id: door,
        label: "Street Exit".into(),
        pos: VoxelPos::new(21, 5, 2),
        height_voxels: 3,
        initial_state: DoorState::Closed,
        occludes_fog: true,
        linked_reveal_zone: Some(zone),
        closed_material: MAT_DOOR_BULKHEAD,
    });
    sim.sim_tick();

    // Closed door writes solid blocking voxels across its 3-tile height.
    for dy in 0..3 {
        assert_eq!(
            sim.voxels().get(VoxelPos::new(21, 5 + dy, 2)),
            MAT_DOOR_BULKHEAD
        );
    }
    let snap = sim.store().get(DOORS_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap.is_door_closed(door));
    assert_eq!(snap.zones_revealed, 0);

    // Order pawn to toggle door -> MockPeerSlice completes job -> door opens & reveals zone!
    sim.dispatch_contract_command(&OrderDoorToggleCmd::toggle(pawn, door));
    sim.sim_tick();
    sim.sim_tick();

    for dy in 0..3 {
        assert_eq!(sim.voxels().get(VoxelPos::new(21, 5 + dy, 2)), 0);
    }
    let snap = sim.store().get(DOORS_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap.is_door_open(door));
    assert_eq!(snap.zones_revealed, 1);
    {
        let st = shared.lock().unwrap();
        assert_eq!(st.revealed_zones.len(), 1);
        assert_eq!(
            st.revealed_zones[0],
            RevealZoneCmd::new(zone.min_pos, zone.max_pos)
        );
        assert_eq!(st.door_events.len(), 1);
        assert!(st.door_events[0].revealed_fog_zone);
    }

    // Order close -> door closes and restores solid passability voxels.
    sim.dispatch_contract_command(&OrderDoorToggleCmd::close(pawn, door));
    sim.sim_tick();
    sim.sim_tick();
    for dy in 0..3 {
        assert_eq!(
            sim.voxels().get(VoxelPos::new(21, 5 + dy, 2)),
            MAT_DOOR_BULKHEAD
        );
    }
    let snap = sim.store().get(DOORS_SUMMARY_KEY).unwrap().unwrap();
    assert!(snap.is_door_closed(door));
}

#[test]
fn double_toggle_spam_is_deduplicated_and_invalid_entities_are_ignored() {
    let (mut sim, shared) = setup_sim(false);
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(19.0, 5.0, 2.5),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_EXTERIOR_DOOR.into(),
        transform: Transform::from_xyz(21.5, 5.0, 2.5),
        mesh: None,
    }));
    sim.sim_tick();
    let ids = sim.entity_ids();
    let (pawn, door) = (ids[0], ids[1]);
    let bogus = chromaturm_core::EntityId::from_u64(0xDEAD_BEEF);

    sim.dispatch_contract_command(&RegisterDoorCmd {
        door_id: door,
        label: "Side Door".into(),
        pos: VoxelPos::new(21, 5, 2),
        height_voxels: 2,
        initial_state: DoorState::Closed,
        occludes_fog: false,
        linked_reveal_zone: None,
        closed_material: MAT_DOOR_BULKHEAD,
    });
    sim.sim_tick();

    // Invalid pawn / invalid door must be ignored cleanly.
    sim.dispatch_contract_command(&OrderDoorToggleCmd::open(bogus, door));
    sim.dispatch_contract_command(&OrderDoorToggleCmd::open(pawn, bogus));
    sim.sim_tick();
    assert!(shared.lock().unwrap().assigned_jobs.is_empty());

    // Duplicate open spam queues exactly one job.
    sim.dispatch_contract_command(&OrderDoorToggleCmd::open(pawn, door));
    sim.dispatch_contract_command(&OrderDoorToggleCmd::open(pawn, door));
    sim.sim_tick();
    assert_eq!(shared.lock().unwrap().assigned_jobs.len(), 1);

    // Despawning the pawn cancels its pending job cleanly.
    sim.enqueue_command(CoreCommand::DespawnEntity(pawn));
    sim.sim_tick();
    assert_eq!(shared.lock().unwrap().cancelled_jobs.len(), 1);
    let snap = sim.store().get(DOORS_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(snap.pending_orders, 0);
}

#[test]
fn save_and_load_roundtrip_is_byte_lossless() {
    let (mut sim, _) = setup_sim(false);
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(19.0, 5.0, 2.5),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_EXTERIOR_DOOR.into(),
        transform: Transform::from_xyz(21.5, 5.0, 2.5),
        mesh: None,
    }));
    sim.sim_tick();
    let ids = sim.entity_ids();
    let (pawn, door) = (ids[0], ids[1]);

    sim.dispatch_contract_command(&RegisterDoorCmd {
        door_id: door,
        label: "Exit Bulkhead".into(),
        pos: VoxelPos::new(21, 5, 2),
        height_voxels: 3,
        initial_state: DoorState::Closed,
        occludes_fog: true,
        linked_reveal_zone: Some(RevealZoneBounds::new(
            VoxelPos::new(22, 4, 0),
            VoxelPos::new(35, 12, 5),
        )),
        closed_material: MAT_DOOR_BULKHEAD,
    });
    sim.dispatch_contract_command(&OrderDoorToggleCmd::open(pawn, door));
    sim.sim_tick();

    let save = sim.capture_save_snapshot();
    let blob = save
        .slice_snapshots
        .get("slice-doors")
        .expect("slice-doors snapshot present")
        .clone();
    let mut restored = DoorsSlice::new();
    restored.load(blob.clone()).expect("load slice-doors");
    assert_eq!(restored.save().expect("re-save slice-doors"), blob);
    assert_eq!(restored.door_count(), 1);
    assert_eq!(restored.summary_snapshot().pending_orders, 1);
}

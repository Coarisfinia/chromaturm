use std::sync::{Arc, Mutex};

use chromaturm_core::{
    CoreCommand, CoreEvent, EventTopic, ExpressionId, RawTypedStore, Simulation, SimulationConfig,
    Slice, SpawnEntityCmd, TickOutput, Transform, TypedStore, WorldQuery,
};
use lib_firmware_contract::{
    ChromeGlitchEvent, ChromeOverclockExpiredEvent, ChromeOverclockedEvent, EmitterSourceKind,
    FIRMWARE_SUMMARY_KEY, FirmwareActionRejectReason, FirmwareActionRejectedEvent,
    FirmwareInfectedEvent, FirmwarePatchedEvent, FirmwareStrain, OverclockChromeCmd,
    PatchFirmwareCmd, RegisterFirmwareEmitterCmd, entity_firmware_state_key,
};
use lib_vending_contract::{MegacorpRetaliationEvent, RetaliationKind};

use crate::{ELEMENT_ROGUE_SIGNAL_BEACON, FirmwareSlice};

/// Minimal observer slice for capturing emitted firmware contract events in headless tests.
#[derive(Debug, Clone, Default)]
struct FirmwareEventProbe {
    pub rejected: Arc<Mutex<Vec<FirmwareActionRejectedEvent>>>,
}

impl Slice for FirmwareEventProbe {
    fn id(&self) -> &'static str {
        "test-firmware-probe"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[]
    }

    fn contract_subscriptions(&self) -> &[chromaturm_core::ContractTopic] {
        const SUBS: &[chromaturm_core::ContractTopic] = &[
            chromaturm_core::ContractTopic::of::<FirmwareInfectedEvent>(),
            chromaturm_core::ContractTopic::of::<ChromeGlitchEvent>(),
            chromaturm_core::ContractTopic::of::<FirmwarePatchedEvent>(),
            chromaturm_core::ContractTopic::of::<ChromeOverclockedEvent>(),
            chromaturm_core::ContractTopic::of::<ChromeOverclockExpiredEvent>(),
            chromaturm_core::ContractTopic::of::<FirmwareActionRejectedEvent>(),
        ];
        SUBS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        for ev in chromaturm_core::decode_contract_events::<FirmwareActionRejectedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.rejected.lock().unwrap().push(ev);
        }
        TickOutput::new()
    }
}

/// Minimal emitter slice to publish a synthetic `MegacorpRetaliationEvent` in tests.
#[derive(Debug)]
struct RetaliationInjector {
    pending: Option<MegacorpRetaliationEvent>,
}

impl Slice for RetaliationInjector {
    fn id(&self) -> &'static str {
        "test-retaliation-injector"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn published_contracts(&self) -> &[chromaturm_core::ContractTopic] {
        const PUB: &[chromaturm_core::ContractTopic] =
            &[chromaturm_core::ContractTopic::of::<MegacorpRetaliationEvent>()];
        PUB
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        _events: &[CoreEvent],
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        if let Some(ev) = self.pending.take() {
            out.push_contract_event(&ev);
        }
        out
    }
}

#[test]
fn wireless_contagion_glitch_patching_immunity_overclock_and_save_roundtrip() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(FirmwareSlice::new())).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_ROGUE_SIGNAL_BEACON.into(),
        transform: Transform::from_xyz(2.0, 1.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(3.0, 1.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(4.0, 1.0, 2.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    let beacon = ids[0];
    let victim = ids[1];
    let netrunner = ids[2];

    // Register strong rogue emitter -> victim catches ViralAdware within radius.
    sim.dispatch_contract_command(&RegisterFirmwareEmitterCmd {
        emitter_id: beacon,
        source_kind: EmitterSourceKind::DarknetVault,
        label: "Darknet Relay".into(),
        strain: FirmwareStrain::ViralAdware,
        radius_tiles: 1.5,
        signal_strength: 100,
        ttl_ticks: Some(80),
    });

    for _ in 0..12 {
        sim.sim_tick();
    }

    let victim_snap = sim
        .store()
        .get(entity_firmware_state_key(victim))
        .unwrap()
        .expect("victim firmware state published");
    assert!(victim_snap.infection.is_some());
    assert!(victim_snap.faceplate_corrupted);
    assert!(victim_snap.total_glitches >= 1);
    assert_eq!(
        sim.entities().get(victim).unwrap().expression,
        ExpressionId::CyberpsychosisTwitch
    );

    // Overclocking an infected pawn is rejected until corruption is patched.
    sim.dispatch_contract_command(&OverclockChromeCmd {
        netrunner,
        target: victim,
        duration_ticks: Some(10),
    });
    sim.sim_tick();
    assert!(
        sim.store()
            .get(entity_firmware_state_key(victim))
            .unwrap()
            .unwrap()
            .overclock
            .is_none()
    );

    // Netrunner live-patches victim: clears infection, restores faceplate, grants immunity.
    sim.dispatch_contract_command(&PatchFirmwareCmd {
        netrunner,
        target: victim,
    });
    sim.sim_tick();

    let patched_snap = sim
        .store()
        .get(entity_firmware_state_key(victim))
        .unwrap()
        .unwrap();
    assert!(patched_snap.infection.is_none());
    assert!(!patched_snap.faceplate_corrupted);
    assert_eq!(patched_snap.total_patches_received, 1);
    assert_eq!(patched_snap.immunities.len(), 1);
    assert_eq!(
        patched_snap.immunities[0].strain,
        FirmwareStrain::ViralAdware
    );

    // Now overclock succeeds for 6 ticks and then expires cleanly.
    sim.dispatch_contract_command(&OverclockChromeCmd {
        netrunner,
        target: victim,
        duration_ticks: Some(6),
    });
    sim.sim_tick();
    let oc_snap = sim
        .store()
        .get(entity_firmware_state_key(victim))
        .unwrap()
        .unwrap();
    assert!(oc_snap.overclock.is_some());

    // Lossless save/load roundtrip preserves active emitters, immunities, and overclocks.
    let saved = sim.capture_save_snapshot();
    let blob = saved.slice_snapshots.get("slice-firmware").unwrap().clone();
    let mut restored = FirmwareSlice::new();
    restored.load(blob.clone()).unwrap();
    assert_eq!(restored.save().unwrap(), blob);

    // Step past overclock expiry.
    for _ in 0..8 {
        sim.sim_tick();
    }
    let expired_snap = sim
        .store()
        .get(entity_firmware_state_key(victim))
        .unwrap()
        .unwrap();
    assert!(expired_snap.overclock.is_none());
    // Still immune to ViralAdware despite standing next to the active beacon!
    assert!(expired_snap.infection.is_none());
}

#[test]
fn megacorp_signal_interference_retaliation_seeds_rogue_emitter() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(FirmwareSlice::new())).unwrap();
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_ROGUE_SIGNAL_BEACON.into(),
        transform: Transform::from_xyz(5.0, 1.0, 2.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(5.5, 1.0, 2.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    let machine = ids[0];
    let offender = ids[1];

    sim.mount_slice(Box::new(RetaliationInjector {
        pending: Some(MegacorpRetaliationEvent {
            machine_id: machine,
            corp_name: "Kuroda-Sato Corp".into(),
            kind: RetaliationKind::SignalInterference,
            severity: 4,
            offender,
        }),
    }))
    .unwrap();
    sim.sim_tick();
    sim.sim_tick();

    let summary = sim.store().get(FIRMWARE_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(summary.megacorp_emitters_seeded, 1);
    assert_eq!(summary.active_emitters, 1);
    assert_eq!(summary.infected_entities, 1);
}

#[test]
fn despawned_emitter_non_pawn_overclock_and_out_of_range_reject_are_handled_cleanly() {
    let mut sim = Simulation::new(SimulationConfig::default());
    let probe = FirmwareEventProbe::default();
    let rejected = probe.rejected.clone();
    sim.mount_slice(Box::new(FirmwareSlice::new())).unwrap();
    sim.mount_slice(Box::new(probe)).unwrap();

    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(0.0, 1.0, 0.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: "core:actor_pawn".into(),
        transform: Transform::from_xyz(25.0, 1.0, 0.0),
        mesh: None,
    }));
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: ELEMENT_ROGUE_SIGNAL_BEACON.into(),
        transform: Transform::from_xyz(1.0, 1.0, 0.0),
        mesh: None,
    }));
    sim.sim_tick();

    let ids = sim.entity_ids();
    let near_pawn = ids[0];
    let far_pawn = ids[1];
    let beacon = ids[2];

    sim.dispatch_contract_command(&OverclockChromeCmd {
        netrunner: near_pawn,
        target: far_pawn,
        duration_ticks: Some(10),
    });
    sim.dispatch_contract_command(&OverclockChromeCmd {
        netrunner: near_pawn,
        target: beacon,
        duration_ticks: Some(10),
    });
    sim.dispatch_contract_command(&RegisterFirmwareEmitterCmd {
        emitter_id: beacon,
        source_kind: EmitterSourceKind::DarknetVault,
        label: "Test Beacon".into(),
        strain: FirmwareStrain::ViralAdware,
        radius_tiles: 2.0,
        signal_strength: 100,
        ttl_ticks: Some(50),
    });
    for _ in 0..5 {
        sim.sim_tick();
    }

    let rej_reasons: Vec<FirmwareActionRejectReason> =
        rejected.lock().unwrap().iter().map(|e| e.reason).collect();
    assert!(rej_reasons.contains(&FirmwareActionRejectReason::OutOfRange));
    assert!(rej_reasons.contains(&FirmwareActionRejectReason::TargetNotFound));
    assert!(
        sim.store()
            .get(entity_firmware_state_key(beacon))
            .unwrap()
            .is_none(),
        "active emitter must never be re-infected by its own repeater"
    );

    sim.enqueue_command(CoreCommand::DespawnEntity(beacon));
    sim.sim_tick();
    let summary = sim.store().get(FIRMWARE_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(summary.active_emitters, 0);
}

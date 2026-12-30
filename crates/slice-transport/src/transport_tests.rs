use chromaturm_core::{Simulation, SimulationConfig, TypedStore};

use crate::{
    RegisterTransportShaftCmd, RemoveTransportShaftCmd, SetShaftPowerCmd, TRANSPORT_NETWORK_KEY,
    TransportShaftKind, TransportSlice,
};

#[test]
fn registers_toggles_power_removes_and_roundtrips_shafts_deterministically() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(TransportSlice::new()))
        .expect("mount slice-transport");

    sim.dispatch_contract_command(&RegisterTransportShaftCmd {
        shaft_id: 1,
        kind: TransportShaftKind::MagRail,
        x: 6,
        z: -1,
        min_y: 1,
        max_y: 16,
        powered: true,
    });
    sim.dispatch_contract_command(&RegisterTransportShaftCmd {
        shaft_id: 2,
        kind: TransportShaftKind::PneumaticTube,
        x: 10,
        z: -1,
        min_y: 1,
        max_y: 16,
        powered: true,
    });
    sim.dispatch_contract_command(&RegisterTransportShaftCmd {
        shaft_id: 3,
        kind: TransportShaftKind::FreightLift,
        x: 16,
        z: -1,
        min_y: 1,
        max_y: 16,
        powered: true,
    });
    sim.sim_tick();

    let net = sim
        .store()
        .get(TRANSPORT_NETWORK_KEY)
        .unwrap()
        .expect("network snapshot published");
    assert_eq!(net.shafts.len(), 3);
    assert!(net.shafts[0].powered);

    // Cut power to Mag-Rail and verify snapshot updates.
    sim.dispatch_contract_command(&SetShaftPowerCmd {
        shaft_id: 1,
        powered: false,
    });
    sim.sim_tick();
    let net2 = sim.store().get(TRANSPORT_NETWORK_KEY).unwrap().unwrap();
    assert!(!net2.shafts[0].powered);

    // Save/load round-trip preserves all 3 shafts and exact power states.
    let save = sim.capture_save_snapshot();
    let mut restored = Simulation::new(SimulationConfig::default());
    restored
        .mount_slice(Box::new(TransportSlice::new()))
        .expect("mount restored slice-transport");
    restored
        .restore_save_snapshot(&save)
        .expect("restore transport save");
    restored.sim_tick();
    let net_restored = restored
        .store()
        .get(TRANSPORT_NETWORK_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(net_restored, net2);

    // Remove PneumaticTube and verify remaining count.
    restored.dispatch_contract_command(&RemoveTransportShaftCmd { shaft_id: 2 });
    restored.sim_tick();
    let net_removed = restored
        .store()
        .get(TRANSPORT_NETWORK_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(net_removed.shafts.len(), 2);
}

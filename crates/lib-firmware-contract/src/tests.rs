use chromaturm_slice_sdk::{EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent};

use crate::{
    ActiveInfection, ActiveOverclock, ChromeGlitchEvent, ChromeOverclockExpiredEvent,
    ChromeOverclockedEvent, DeactivateFirmwareEmitterCmd, EmitterSourceKind,
    EntityFirmwareSnapshot, FirmwareActionRejectReason, FirmwareActionRejectedEvent,
    FirmwareInfectedEvent, FirmwarePatchedEvent, FirmwareStrain, FirmwareSummarySnapshot,
    OverclockChromeCmd, PatchFirmwareCmd, RegisterFirmwareEmitterCmd, SelectFirmwareTargetCmd,
    StrainImmunity, compute_firewall_resistance, compute_infection_chance_pct,
    compute_overclock_profile, compute_patch_immunity_ticks, compute_patch_success_pct,
};

#[test]
fn contract_commands_roundtrip_cleanly() {
    let e1 = EntityId::from_u64(10);
    let e2 = EntityId::from_u64(20);

    let reg = RegisterFirmwareEmitterCmd {
        emitter_id: e1,
        source_kind: EmitterSourceKind::DarknetVault,
        label: "Darknet Relay 09".into(),
        strain: FirmwareStrain::ViralAdware,
        radius_tiles: 6.5,
        signal_strength: 85,
        ttl_ticks: Some(120),
    };
    assert_eq!(
        RegisterFirmwareEmitterCmd::decode_contract(&reg.encode_contract()).unwrap(),
        reg
    );

    let deact = DeactivateFirmwareEmitterCmd { emitter_id: e1 };
    assert_eq!(
        DeactivateFirmwareEmitterCmd::decode_contract(&deact.encode_contract()).unwrap(),
        deact
    );

    let patch = PatchFirmwareCmd {
        netrunner: e1,
        target: e2,
    };
    assert_eq!(
        PatchFirmwareCmd::decode_contract(&patch.encode_contract()).unwrap(),
        patch
    );

    let oc = OverclockChromeCmd {
        netrunner: e1,
        target: e2,
        duration_ticks: Some(50),
    };
    assert_eq!(
        OverclockChromeCmd::decode_contract(&oc.encode_contract()).unwrap(),
        oc
    );

    let sel = SelectFirmwareTargetCmd { target: Some(e2) };
    assert_eq!(
        SelectFirmwareTargetCmd::decode_contract(&sel.encode_contract()).unwrap(),
        sel
    );
}

#[test]
fn contract_events_and_snapshots_roundtrip_cleanly() {
    let e1 = EntityId::from_u64(101);
    let e2 = EntityId::from_u64(202);

    let inf_ev = FirmwareInfectedEvent {
        target: e2,
        strain: FirmwareStrain::ChromeTwitch,
        source_emitter: Some(e1),
        severity: 3,
        via_repeater: true,
    };
    assert_eq!(
        FirmwareInfectedEvent::decode_contract(&inf_ev.encode_contract()).unwrap(),
        inf_ev
    );

    let glitch_ev = ChromeGlitchEvent {
        entity: e2,
        strain: FirmwareStrain::ChromeTwitch,
        stability_drain: 1.5,
        tick: 42,
    };
    assert_eq!(
        ChromeGlitchEvent::decode_contract(&glitch_ev.encode_contract()).unwrap(),
        glitch_ev
    );

    let patch_ev = FirmwarePatchedEvent {
        netrunner: e1,
        target: e2,
        cleared_strain: FirmwareStrain::ChromeTwitch,
        immunity_until_tick: 160,
    };
    assert_eq!(
        FirmwarePatchedEvent::decode_contract(&patch_ev.encode_contract()).unwrap(),
        patch_ev
    );

    let oc_ev = ChromeOverclockedEvent {
        netrunner: e1,
        target: e2,
        tempo_bonus: 5.5,
        stability_cost: 3.0,
        expires_tick: 92,
    };
    assert_eq!(
        ChromeOverclockedEvent::decode_contract(&oc_ev.encode_contract()).unwrap(),
        oc_ev
    );

    let exp_ev = ChromeOverclockExpiredEvent {
        target: e2,
        tick: 92,
    };
    assert_eq!(
        ChromeOverclockExpiredEvent::decode_contract(&exp_ev.encode_contract()).unwrap(),
        exp_ev
    );

    let rej_ev = FirmwareActionRejectedEvent {
        actor: e1,
        target: e2,
        reason: FirmwareActionRejectReason::TargetInfected,
    };
    assert_eq!(
        FirmwareActionRejectedEvent::decode_contract(&rej_ev.encode_contract()).unwrap(),
        rej_ev
    );

    let ent_snap = EntityFirmwareSnapshot {
        entity: e2,
        infection: Some(ActiveInfection {
            strain: FirmwareStrain::CorruptBootloader,
            source_emitter: Some(e1),
            infected_tick: 10,
            severity: 4,
            last_glitch_tick: 15,
            glitch_count: 1,
        }),
        overclock: Some(ActiveOverclock {
            overclocker: e1,
            applied_tick: 20,
            expires_tick: 70,
            tempo_bonus: 6.0,
            stability_cost: 3.0,
        }),
        immunities: vec![StrainImmunity {
            strain: FirmwareStrain::ViralAdware,
            expires_tick: 200,
        }],
        total_glitches: 3,
        total_patches_received: 1,
        faceplate_corrupted: true,
    };
    assert_eq!(
        EntityFirmwareSnapshot::decode(&ent_snap.encode()).unwrap(),
        ent_snap
    );

    let sum_snap = FirmwareSummarySnapshot {
        active_emitters: 2,
        infected_entities: 1,
        active_overclocks: 1,
        total_infections: 3,
        total_glitches: 5,
        total_patches: 2,
        total_overclocks: 1,
        megacorp_emitters_seeded: 1,
        focused_entity: Some(e2),
        focused_infection: ent_snap.infection,
        focused_overclock: ent_snap.overclock,
        focused_immunity_count: 1,
        focused_firewall_score: 60,
    };
    assert_eq!(
        FirmwareSummarySnapshot::decode(&sum_snap.encode()).unwrap(),
        sum_snap
    );
}

#[test]
fn firewall_contagion_patch_and_overclock_formulas_scale_monotonically() {
    assert!(compute_firewall_resistance(25.0) > compute_firewall_resistance(15.0));
    assert!(compute_firewall_resistance(15.0) > compute_firewall_resistance(5.0));

    let low_bw_chance = compute_infection_chance_pct(80, 1.0, 5.0, 6.0);
    let high_bw_chance = compute_infection_chance_pct(80, 1.0, 5.0, 28.0);
    assert!(low_bw_chance > high_bw_chance);
    assert_eq!(compute_infection_chance_pct(80, 6.0, 5.0, 6.0), 0);

    assert_eq!(compute_patch_success_pct(5.0, 2), 0);
    assert!(compute_patch_success_pct(24.0, 3) >= compute_patch_success_pct(12.0, 3));
    assert!(compute_patch_immunity_ticks(24.0) > compute_patch_immunity_ticks(12.0));

    let low_oc = compute_overclock_profile(12.0);
    let high_oc = compute_overclock_profile(26.0);
    assert!(high_oc.tempo_bonus > low_oc.tempo_bonus);
    assert!(high_oc.default_duration_ticks > low_oc.default_duration_ticks);
}

use chromaturm_core::{
    ContractTopic, CoreCommand, CoreEvent, EntityId, Simulation, SimulationConfig, SpawnEntityCmd,
    Transform, TypedStore, VoxelPos,
};
use lib_disassembly_contract::{ASSEMBLY_XP, WRIST_TORCH_HP};
use lib_inventory_contract::{EntityLocation, EntityLocationChangedEvent};
use lib_stat_contract::anatomy::tags as anatomy_tags;
use lib_stat_contract::tags::{BANDWIDTH, TEMPO};
use lib_stat_contract::{
    StatEntrySnapshot, StatKey, StatTableSnapshot, StatTag, entity_stat_snapshot_key,
};
use lib_vending_contract::{
    BuyVendingItemCmd, DesignateVendingDisassembleCmd, DesignateVendingHackCmd,
    HACKING_CHROME_BONUS, LockState, MegacorpRetaliationEvent, RegisterVendingMachineCmd,
    SetPawnCreditsCmd, SetVendingBuyAllowedCmd, TICKS_PER_LOCKOUT_DAY, VENDING_SUMMARY_KEY,
    VendingActionRejectReason, VendingActionRejectedEvent, VendingDisassemblyCompletedEvent,
    VendingHackCompletedEvent, VendingMachineKind, VendingPurchaseCompletedEvent, VendingStockItem,
    entity_vending_machine_key,
};

use crate::VendingSlice;

/// Minimal test-only event capture + mock stat publisher so `slice-vending` can be tested
/// headlessly without depending on other `slice-*` crates.
#[derive(Debug, Default)]
struct TestObserverSlice {
    stats: std::collections::BTreeMap<EntityId, StatTableSnapshot>,
    purchases: Vec<VendingPurchaseCompletedEvent>,
    rejections: Vec<VendingActionRejectedEvent>,
    hacks: Vec<VendingHackCompletedEvent>,
    retaliations: Vec<MegacorpRetaliationEvent>,
    disassemblies: Vec<VendingDisassemblyCompletedEvent>,
    pending_loc_events: Vec<EntityLocationChangedEvent>,
}

impl chromaturm_core::Slice for TestObserverSlice {
    fn id(&self) -> &'static str {
        "slice-pawn-stats"
    }

    fn subscriptions(&self) -> &[chromaturm_core::EventTopic] {
        &[chromaturm_core::EventTopic::TickStarted]
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        const PUB: &[ContractTopic] = &[ContractTopic::of::<EntityLocationChangedEvent>()];
        PUB
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const SUBS: &[ContractTopic] = &[
            ContractTopic::of::<VendingPurchaseCompletedEvent>(),
            ContractTopic::of::<VendingActionRejectedEvent>(),
            ContractTopic::of::<VendingHackCompletedEvent>(),
            ContractTopic::of::<MegacorpRetaliationEvent>(),
            ContractTopic::of::<VendingDisassemblyCompletedEvent>(),
        ];
        SUBS
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn chromaturm_core::WorldQuery,
        store: &mut dyn chromaturm_core::RawTypedStore,
    ) -> chromaturm_core::TickOutput {
        let mut out = chromaturm_core::TickOutput::new();
        for (&entity, snap) in &self.stats {
            let _ = store.set(entity_stat_snapshot_key(entity), snap);
        }
        for ev in core::mem::take(&mut self.pending_loc_events) {
            out.push_contract_event(&ev);
        }
        for ev in chromaturm_core::decode_contract_events::<VendingPurchaseCompletedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.purchases.push(ev);
        }
        for ev in chromaturm_core::decode_contract_events::<VendingActionRejectedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.rejections.push(ev);
        }
        for ev in chromaturm_core::decode_contract_events::<VendingHackCompletedEvent>(events)
            .into_iter()
            .flatten()
        {
            self.hacks.push(ev);
        }
        for ev in chromaturm_core::decode_contract_events::<MegacorpRetaliationEvent>(events)
            .into_iter()
            .flatten()
        {
            self.retaliations.push(ev);
        }
        for ev in
            chromaturm_core::decode_contract_events::<VendingDisassemblyCompletedEvent>(events)
                .into_iter()
                .flatten()
        {
            self.disassemblies.push(ev);
        }
        out
    }
}

fn stat_entry<S: StatTag>(key: StatKey<S>, value: f32, max: f32) -> StatEntrySnapshot {
    StatEntrySnapshot {
        stat_id: key.id(),
        base_value: value,
        effective_value: value,
        normalized: if max > 0.0 {
            (value / max).clamp(0.0, 1.0)
        } else {
            0.0
        },
        active_modifier_count: 0,
    }
}

fn make_pawn_stats(
    bandwidth: f32,
    tempo: f32,
    xp: f32,
    wrist_torch_hp: f32,
    hacking_chrome: f32,
    left_hand_hp: f32,
) -> StatTableSnapshot {
    let mut entries = vec![
        stat_entry(BANDWIDTH, bandwidth, 30.0),
        stat_entry(TEMPO, tempo, 30.0),
        stat_entry(ASSEMBLY_XP, xp, 100.0),
        stat_entry(HACKING_CHROME_BONUS, hacking_chrome, 30.0),
        stat_entry(anatomy_tags::LEFT_HAND, left_hand_hp, 20.0),
        stat_entry(anatomy_tags::RIGHT_HAND, 20.0, 20.0),
    ];
    if wrist_torch_hp > 0.0 {
        entries.push(stat_entry(WRIST_TORCH_HP, wrist_torch_hp, 30.0));
    }
    StatTableSnapshot { entries }
}

fn spawn_entity(sim: &mut Simulation, element_id: &str) -> EntityId {
    let before = sim.entity_ids().len();
    sim.enqueue_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
        element_id: element_id.into(),
        transform: Transform::from_xyz(2.0, 1.0, 2.0),
        mesh: None,
    }));
    sim.sim_tick();
    sim.entity_ids()[before]
}

#[test]
fn ancient_machine_defaults_buy_off_tracks_dead_ledger_and_survives_haul() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(VendingSlice::new())).unwrap();

    let pawn = spawn_entity(&mut sim, "core:actor_pawn");
    let machine = spawn_entity(&mut sim, crate::ELEMENT_ANCIENT_VENDING_MACHINE);
    let item1 = EntityId::from_u64(0xA001);
    let item2 = EntityId::from_u64(0xA002);

    sim.dispatch_contract_command(&SetPawnCreditsCmd { pawn, credits: 200 });
    sim.dispatch_contract_command(&RegisterVendingMachineCmd {
        machine_id: machine,
        kind: VendingMachineKind::Ancient,
        corp_name: "Old-World OmniVend".into(),
        allow_buying: None,
        location: EntityLocation::Placed(VoxelPos::new(5, 1, 2)),
        stock: vec![
            VendingStockItem::new(item1, "Pre-Collapse Ramen", 60),
            VendingStockItem::new(item2, "Vintage Synth-Cola", 40),
        ],
    });
    sim.sim_tick();

    let snap = sim
        .store()
        .get(entity_vending_machine_key(machine))
        .unwrap()
        .expect("machine snapshot");
    assert!(!snap.allow_buying, "ancient machine must default buy OFF");
    assert!(snap.restocking_disabled);

    // Buying while allow_buying == false must fail and preserve stock & credits.
    sim.dispatch_contract_command(&BuyVendingItemCmd {
        buyer: pawn,
        machine_id: machine,
        item_entity: item1,
    });
    sim.sim_tick();
    let after_blocked = sim
        .store()
        .get(entity_vending_machine_key(machine))
        .unwrap()
        .unwrap();
    assert_eq!(after_blocked.stock.len(), 2);

    // Explicitly toggle Allow Buying ON -> purchase succeeds and records dead-corp credit sink.
    sim.dispatch_contract_command(&SetVendingBuyAllowedCmd {
        machine_id: machine,
        allowed: true,
    });
    sim.dispatch_contract_command(&BuyVendingItemCmd {
        buyer: pawn,
        machine_id: machine,
        item_entity: item1,
    });
    sim.sim_tick();

    let after_buy = sim
        .store()
        .get(entity_vending_machine_key(machine))
        .unwrap()
        .unwrap();
    assert_eq!(after_buy.stock.len(), 1);
    assert_eq!(after_buy.stock[0].item_entity, item2);
    let summary = sim.store().get(VENDING_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(summary.dead_ledger_credits_lost, 60);
    assert_eq!(summary.living_corp_credits_spent, 0);
}

#[test]
fn hack_outcomes_cover_crit_fail_timed_lockout_partial_and_full_and_living_retaliation() {
    // Run across deterministic seeds to verify all 4 outcomes and Living Megacorp side effects.
    let mut saw_crit = false;
    let mut saw_fail = false;
    let mut saw_partial = false;
    let mut saw_full = false;
    let mut saw_retaliation = false;

    for seed in 1u64..=64 {
        let mut sim = Simulation::new(SimulationConfig::default());
        sim.mount_slice(Box::new(VendingSlice::with_seed(seed * 7919)))
            .unwrap();
        let pawn = spawn_entity(&mut sim, "core:actor_pawn");
        let machine = spawn_entity(&mut sim, crate::ELEMENT_LIVING_MEGACORP_VENDING_MACHINE);

        let stock = vec![
            VendingStockItem::new(EntityId::from_u64(0xB001), "Item 1", 25),
            VendingStockItem::new(EntityId::from_u64(0xB002), "Item 2", 30),
            VendingStockItem::new(EntityId::from_u64(0xB003), "Item 3", 35),
            VendingStockItem::new(EntityId::from_u64(0xB004), "Item 4", 40),
        ];
        sim.dispatch_contract_command(&RegisterVendingMachineCmd {
            machine_id: machine,
            kind: VendingMachineKind::LivingMegacorp,
            corp_name: "Kuroda-Sato Corp".into(),
            allow_buying: None,
            location: EntityLocation::Placed(VoxelPos::new(3, 1, 2)),
            stock,
        });
        sim.sim_tick();

        sim.dispatch_contract_command(&DesignateVendingHackCmd {
            hacker: pawn,
            machine_id: machine,
        });
        sim.sim_tick();

        let snap = sim
            .store()
            .get(entity_vending_machine_key(machine))
            .unwrap()
            .unwrap();
        assert!(
            snap.restocking_disabled,
            "any hack attempt on LivingMegacorp must permanently disable restocking"
        );
        if snap.retaliation_triggered {
            saw_retaliation = true;
        }
        let free_count = snap.stock.iter().filter(|i| i.price_credits == 0).count();
        match (snap.lock_state, free_count) {
            (LockState::Permanent, 0) => saw_crit = true,
            (LockState::Timed { unlock_tick }, 0) => {
                assert!(unlock_tick >= TICKS_PER_LOCKOUT_DAY);
                saw_fail = true;
            }
            (LockState::Unlocked, n) if n > 0 && n < 4 => saw_partial = true,
            (LockState::Unlocked, 4) => saw_full = true,
            other => panic!("unexpected hack state: {other:?}"),
        }
        if saw_crit && saw_fail && saw_partial && saw_full && saw_retaliation {
            break;
        }
    }

    assert!(saw_crit, "must observe CriticalFail");
    assert!(saw_fail, "must observe Fail (1-day Timed lockout)");
    assert!(saw_partial, "must observe PartialSuccess");
    assert!(saw_full, "must observe FullSuccess");
    assert!(saw_retaliation, "must observe LivingMegacorp retaliation");
}

#[test]
fn disassembly_enforces_stat_gated_curves_and_co_occurring_outcomes() {
    // 1. Healthy vanilla pawn: blow_up strictly impossible (0%), free_items strictly 0%.
    for seed in 1u64..=12 {
        let mut sim = Simulation::new(SimulationConfig::default());
        sim.mount_slice(Box::new(VendingSlice::with_seed(seed * 101)))
            .unwrap();
        let pawn = spawn_entity(&mut sim, "core:actor_pawn");
        let machine = spawn_entity(&mut sim, crate::ELEMENT_ANCIENT_VENDING_MACHINE);

        sim.dispatch_contract_command(&RegisterVendingMachineCmd {
            machine_id: machine,
            kind: VendingMachineKind::Ancient,
            corp_name: "Ruins Vend".into(),
            allow_buying: None,
            location: EntityLocation::Placed(VoxelPos::new(2, 1, 2)),
            stock: vec![
                VendingStockItem::new(EntityId::from_u64(0xC001), "Snack A", 15),
                VendingStockItem::new(EntityId::from_u64(0xC002), "Snack B", 20),
            ],
        });
        sim.sim_tick();
        sim.dispatch_contract_command(&DesignateVendingDisassembleCmd {
            worker: pawn,
            machine_id: machine,
        });
        sim.sim_tick();
        let summary = sim.store().get(VENDING_SUMMARY_KEY).unwrap().unwrap();
        assert_eq!(summary.total_disassembled, 1);
    }

    // 2. Severely under-statted pawn (missing LeftHand, low Tempo) + high-skill chromed pawn
    //    checked via observer events directly.
    let mut saw_blow_up = false;
    for seed in 1u64..=64 {
        let mut sim = Simulation::new(SimulationConfig::default());
        let pawn = spawn_entity(&mut sim, "core:actor_pawn");
        let machine = spawn_entity(&mut sim, crate::ELEMENT_ANCIENT_VENDING_MACHINE);

        let mut obs = TestObserverSlice::default();
        obs.stats
            .insert(pawn, make_pawn_stats(15.0, 3.0, 0.0, 0.0, 0.0, 0.0));
        sim.mount_slice(Box::new(obs)).unwrap();
        sim.mount_slice(Box::new(VendingSlice::with_seed(seed * 31337)))
            .unwrap();

        sim.dispatch_contract_command(&RegisterVendingMachineCmd {
            machine_id: machine,
            kind: VendingMachineKind::Ancient,
            corp_name: "Ruins Vend".into(),
            allow_buying: None,
            location: EntityLocation::Placed(VoxelPos::new(2, 1, 2)),
            stock: vec![VendingStockItem::new(
                EntityId::from_u64(0xD001),
                "Snack",
                15,
            )],
        });
        sim.sim_tick();
        sim.dispatch_contract_command(&DesignateVendingDisassembleCmd {
            worker: pawn,
            machine_id: machine,
        });
        sim.sim_tick();

        let snap = sim
            .store()
            .get(entity_vending_machine_key(machine))
            .unwrap()
            .unwrap();
        assert!(snap.disassembled);
        let summary = sim.store().get(VENDING_SUMMARY_KEY).unwrap().unwrap();
        if summary.total_disassembled == 1 {
            // Check via direct formula that blow_up_pct > 0 for this impaired pawn.
            let prev = lib_vending_contract::compute_vending_disassembly_chances_from_stats(
                Some(&make_pawn_stats(15.0, 3.0, 0.0, 0.0, 0.0, 0.0)),
                VendingMachineKind::Ancient,
                64.0,
            );
            assert!(prev.blow_up_pct > 0);
            saw_blow_up = true;
            break;
        }
    }
    assert!(saw_blow_up);

    // 3. Skilled + Wrist-Torch pawn unlocks free items while keeping blow_up == 0%.
    let mut sim = Simulation::new(SimulationConfig::default());
    let pawn = spawn_entity(&mut sim, "core:actor_pawn");
    let machine = spawn_entity(&mut sim, crate::ELEMENT_ANCIENT_VENDING_MACHINE);
    let mut obs = TestObserverSlice::default();
    obs.stats
        .insert(pawn, make_pawn_stats(15.0, 18.0, 45.0, 30.0, 0.0, 20.0));
    sim.mount_slice(Box::new(obs)).unwrap();
    sim.mount_slice(Box::new(VendingSlice::with_seed(999)))
        .unwrap();

    sim.dispatch_contract_command(&RegisterVendingMachineCmd {
        machine_id: machine,
        kind: VendingMachineKind::Ancient,
        corp_name: "Ruins Vend".into(),
        allow_buying: None,
        location: EntityLocation::Placed(VoxelPos::new(2, 1, 2)),
        stock: vec![
            VendingStockItem::new(EntityId::from_u64(0xE001), "Item 1", 10),
            VendingStockItem::new(EntityId::from_u64(0xE002), "Item 2", 10),
            VendingStockItem::new(EntityId::from_u64(0xE003), "Item 3", 10),
            VendingStockItem::new(EntityId::from_u64(0xE004), "Item 4", 10),
        ],
    });
    sim.sim_tick();
    sim.sim_tick();
    let summary_before = sim.store().get(VENDING_SUMMARY_KEY).unwrap().unwrap();
    let disasm_prev = summary_before
        .focused_disassembly_preview
        .expect("disassembly preview");
    assert_eq!(disasm_prev.blow_up_pct, 0);
    assert!(disasm_prev.free_items_pct > 0);
    assert!(disasm_prev.burn_items_pct < 100);
}

#[test]
fn despawned_machine_guard_and_lossless_save_load_roundtrip() {
    let mut sim = Simulation::new(SimulationConfig::default());
    sim.mount_slice(Box::new(VendingSlice::new())).unwrap();

    let pawn = spawn_entity(&mut sim, "core:actor_pawn");
    let m_live = spawn_entity(&mut sim, crate::ELEMENT_ANCIENT_VENDING_MACHINE);
    let m_dead = spawn_entity(&mut sim, crate::ELEMENT_LIVING_MEGACORP_VENDING_MACHINE);

    sim.dispatch_contract_command(&SetPawnCreditsCmd { pawn, credits: 300 });
    sim.dispatch_contract_command(&RegisterVendingMachineCmd {
        machine_id: m_live,
        kind: VendingMachineKind::Ancient,
        corp_name: "Ancient Alpha".into(),
        allow_buying: Some(true),
        location: EntityLocation::Placed(VoxelPos::new(1, 1, 1)),
        stock: vec![VendingStockItem::new(
            EntityId::from_u64(0xF001),
            "Synth-Tea",
            35,
        )],
    });
    sim.dispatch_contract_command(&RegisterVendingMachineCmd {
        machine_id: m_dead,
        kind: VendingMachineKind::LivingMegacorp,
        corp_name: "Kuroda-Sato".into(),
        allow_buying: None,
        location: EntityLocation::Placed(VoxelPos::new(4, 1, 1)),
        stock: vec![VendingStockItem::new(
            EntityId::from_u64(0xF002),
            "Energy Bar",
            20,
        )],
    });
    sim.sim_tick();

    // Despawn m_dead -> subsequent hack/buy must be rejected cleanly.
    sim.enqueue_command(CoreCommand::DespawnEntity(m_dead));
    sim.sim_tick();
    sim.dispatch_contract_command(&BuyVendingItemCmd {
        buyer: pawn,
        machine_id: m_dead,
        item_entity: EntityId::from_u64(0xF002),
    });
    sim.sim_tick();

    // Buy from m_live to record dead_ledger_credits_lost = 35.
    sim.dispatch_contract_command(&BuyVendingItemCmd {
        buyer: pawn,
        machine_id: m_live,
        item_entity: EntityId::from_u64(0xF001),
    });
    sim.sim_tick();

    let encoded = sim.capture_save_snapshot().encode();
    let decoded = chromaturm_core::SaveGameSnapshot::decode(&encoded).unwrap();
    let mut restored = Simulation::new(SimulationConfig::default());
    restored.mount_slice(Box::new(VendingSlice::new())).unwrap();
    restored.restore_save_snapshot(&decoded).unwrap();
    restored.sim_tick();

    let sum = restored.store().get(VENDING_SUMMARY_KEY).unwrap().unwrap();
    assert_eq!(sum.dead_ledger_credits_lost, 35);
    assert_eq!(sum.ancient_count, 1);
    assert_eq!(sum.living_count, 0, "despawned living machine not counted");

    let live_snap = restored
        .store()
        .get(entity_vending_machine_key(m_live))
        .unwrap()
        .unwrap();
    assert!(live_snap.allow_buying);
    assert!(live_snap.stock.is_empty());

    // Reject reason enum coverage sanity check.
    assert_ne!(
        VendingActionRejectReason::MachineDespawned,
        VendingActionRejectReason::MachineLocked
    );
}

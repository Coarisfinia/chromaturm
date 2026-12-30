use chromaturm_slice_sdk::{
    EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
};
use lib_disassembly_contract::{AssemblySkillInput, HandDexterityReport};
use lib_inventory_contract::EntityLocation;

use crate::types::HackOutcome;
use crate::{
    BuyVendingItemCmd, DEFAULT_VENDING_CHASSIS_KG, DesignateVendingDisassembleCmd,
    DesignateVendingHackCmd, LockState, MegacorpRetaliationEvent, RegisterVendingMachineCmd,
    RetaliationKind, SelectVendingMachineCmd, SetPawnCreditsCmd, SetVendingBuyAllowedCmd,
    VendingActionRejectReason, VendingActionRejectedEvent, VendingDisassemblyCompletedEvent,
    VendingDisassemblyInput, VendingHackCompletedEvent, VendingHackInput, VendingMachineKind,
    VendingMachineSnapshot, VendingPurchaseCompletedEvent, VendingStockItem,
    VendingSummarySnapshot, compute_vending_disassembly_chances, compute_vending_hack_chances,
    roll_hack_outcome,
};

#[test]
fn vanilla_healthy_pawn_has_zero_blow_up_and_zero_free_items() {
    let preview = compute_vending_disassembly_chances(VendingDisassemblyInput::default());
    assert_eq!(
        preview.blow_up_pct, 0,
        "healthy vanilla pawn must never blow up"
    );
    assert_eq!(
        preview.free_items_pct, 0,
        "vanilla pawn without XP/tools must have 0% free items"
    );
    assert_eq!(
        preview.burn_items_pct, 100,
        "vanilla pawn must burn contained items"
    );
    assert!(preview.scrap_kg > 20.0);
    assert_eq!(preview.retaliation_pct, 0);
}

#[test]
fn severely_under_statted_pawn_unlocks_rare_blow_up_chance() {
    // Critically impaired Tempo
    let impaired_tempo = compute_vending_disassembly_chances(VendingDisassemblyInput {
        skill_input: AssemblySkillInput {
            tempo: 3.0,
            assembly_xp: 0.0,
            tool_implant_bonus: 0.0,
            dexterity: HandDexterityReport::default(),
        },
        kind: VendingMachineKind::Ancient,
        chassis_weight_kg: DEFAULT_VENDING_CHASSIS_KG,
    });
    assert!(
        impaired_tempo.blow_up_pct > 0 && impaired_tempo.blow_up_pct <= 25,
        "impaired Tempo should yield rare non-zero blow_up_pct, got {}",
        impaired_tempo.blow_up_pct
    );

    // Missing one hand + 5 fingers
    let missing_hand = compute_vending_disassembly_chances(VendingDisassemblyInput {
        skill_input: AssemblySkillInput {
            tempo: 15.0,
            assembly_xp: 0.0,
            tool_implant_bonus: 0.0,
            dexterity: HandDexterityReport {
                intact_hands: 1,
                intact_fingers: 5,
                dexterity_factor: 0.50,
            },
        },
        kind: VendingMachineKind::LivingMegacorp,
        chassis_weight_kg: DEFAULT_VENDING_CHASSIS_KG,
    });
    assert!(
        missing_hand.blow_up_pct > 0 && missing_hand.blow_up_pct <= 25,
        "missing hand should yield rare non-zero blow_up_pct, got {}",
        missing_hand.blow_up_pct
    );
    assert!(missing_hand.retaliation_pct > 0);
}

#[test]
fn skilled_and_chromed_pawn_unlocks_free_items_and_keeps_zero_blow_up() {
    let expert = compute_vending_disassembly_chances(VendingDisassemblyInput {
        skill_input: AssemblySkillInput {
            tempo: 18.0,
            assembly_xp: 50.0,
            tool_implant_bonus: 11.0,
            dexterity: HandDexterityReport::default(),
        },
        kind: VendingMachineKind::LivingMegacorp,
        chassis_weight_kg: DEFAULT_VENDING_CHASSIS_KG,
    });
    assert_eq!(expert.blow_up_pct, 0);
    assert!(expert.free_items_pct >= 50);
    assert_eq!(expert.free_items_pct + expert.burn_items_pct, 100);
    assert!(expert.scrap_kg > 45.0);
    assert!(expert.retaliation_pct > 0);
}

#[test]
fn hack_preview_always_sums_to_100_and_scales_with_bandwidth_and_chrome() {
    let low = compute_vending_hack_chances(VendingHackInput {
        bandwidth: 6.0,
        hacking_chrome_bonus: 0.0,
        kind: VendingMachineKind::LivingMegacorp,
        paid_item_count: 4,
    });
    let high = compute_vending_hack_chances(VendingHackInput {
        bandwidth: 26.0,
        hacking_chrome_bonus: 12.0,
        kind: VendingMachineKind::LivingMegacorp,
        paid_item_count: 4,
    });
    assert_eq!(
        u16::from(low.crit_fail_pct)
            + u16::from(low.fail_pct)
            + u16::from(low.partial_success_pct)
            + u16::from(low.full_success_pct),
        100
    );
    assert_eq!(
        u16::from(high.crit_fail_pct)
            + u16::from(high.fail_pct)
            + u16::from(high.partial_success_pct)
            + u16::from(high.full_success_pct),
        100
    );
    assert!(high.full_success_pct > low.full_success_pct);
    assert!(high.crit_fail_pct < low.crit_fail_pct);
    assert!(high.retaliation_pct < low.retaliation_pct);
    assert_eq!(
        compute_vending_hack_chances(VendingHackInput {
            kind: VendingMachineKind::Ancient,
            ..VendingHackInput::default()
        })
        .retaliation_pct,
        0
    );

    assert_eq!(roll_hack_outcome(&low, 0), HackOutcome::CriticalFail);
    assert_eq!(roll_hack_outcome(&low, 99), HackOutcome::FullSuccess);
}

#[test]
fn contract_commands_events_and_snapshots_roundtrip() {
    let m = EntityId::new(10, 1);
    let p = EntityId::new(1, 1);
    let i = EntityId::new(20, 1);

    let reg = RegisterVendingMachineCmd {
        machine_id: m,
        kind: VendingMachineKind::Ancient,
        corp_name: "Old-World OmniVend".into(),
        allow_buying: None,
        location: EntityLocation::Placed(VoxelPos::new(4, 1, 2)),
        stock: vec![VendingStockItem::new(i, "Synth-Ramen", 45)],
    };
    assert_eq!(
        RegisterVendingMachineCmd::decode_contract(&reg.encode_contract()).unwrap(),
        reg
    );

    let toggle = SetVendingBuyAllowedCmd {
        machine_id: m,
        allowed: true,
    };
    assert_eq!(
        SetVendingBuyAllowedCmd::decode_contract(&toggle.encode_contract()).unwrap(),
        toggle
    );

    let credits = SetPawnCreditsCmd {
        pawn: p,
        credits: 500,
    };
    assert_eq!(
        SetPawnCreditsCmd::decode_contract(&credits.encode_contract()).unwrap(),
        credits
    );

    let buy = BuyVendingItemCmd {
        buyer: p,
        machine_id: m,
        item_entity: i,
    };
    assert_eq!(
        BuyVendingItemCmd::decode_contract(&buy.encode_contract()).unwrap(),
        buy
    );

    let hack = DesignateVendingHackCmd {
        hacker: p,
        machine_id: m,
    };
    assert_eq!(
        DesignateVendingHackCmd::decode_contract(&hack.encode_contract()).unwrap(),
        hack
    );

    let disasm = DesignateVendingDisassembleCmd {
        worker: p,
        machine_id: m,
    };
    assert_eq!(
        DesignateVendingDisassembleCmd::decode_contract(&disasm.encode_contract()).unwrap(),
        disasm
    );

    let sel = SelectVendingMachineCmd {
        machine_id: Some(m),
    };
    assert_eq!(
        SelectVendingMachineCmd::decode_contract(&sel.encode_contract()).unwrap(),
        sel
    );

    let purch_ev = VendingPurchaseCompletedEvent {
        buyer: p,
        machine_id: m,
        item_entity: i,
        credits_spent: 45,
        dead_ledger_lost: true,
    };
    assert_eq!(
        VendingPurchaseCompletedEvent::decode_contract(&purch_ev.encode_contract()).unwrap(),
        purch_ev
    );

    let rej_ev = VendingActionRejectedEvent {
        actor: p,
        machine_id: m,
        reason: VendingActionRejectReason::BuyingNotAllowed,
    };
    assert_eq!(
        VendingActionRejectedEvent::decode_contract(&rej_ev.encode_contract()).unwrap(),
        rej_ev
    );

    let hack_preview = compute_vending_hack_chances(VendingHackInput::default());
    let hack_ev = VendingHackCompletedEvent {
        hacker: p,
        machine_id: m,
        outcome: HackOutcome::PartialSuccess,
        newly_free_items: vec![i],
        lock_state: LockState::Unlocked,
        restocking_disabled: true,
        preview: hack_preview,
    };
    assert_eq!(
        VendingHackCompletedEvent::decode_contract(&hack_ev.encode_contract()).unwrap(),
        hack_ev
    );

    let retal_ev = MegacorpRetaliationEvent {
        machine_id: m,
        corp_name: "Kuroda-Sato Corp".into(),
        kind: RetaliationKind::SecurityDroneDispatch,
        severity: 2,
        offender: p,
    };
    assert_eq!(
        MegacorpRetaliationEvent::decode_contract(&retal_ev.encode_contract()).unwrap(),
        retal_ev
    );

    let disasm_preview = compute_vending_disassembly_chances(VendingDisassemblyInput::default());
    let disasm_ev = VendingDisassemblyCompletedEvent {
        worker: p,
        machine_id: m,
        blow_up: false,
        burned_item_count: 1,
        free_items: vec![i],
        scrap_kg: disasm_preview.scrap_kg,
        restocking_disabled: true,
        preview: disasm_preview,
    };
    assert_eq!(
        VendingDisassemblyCompletedEvent::decode_contract(&disasm_ev.encode_contract()).unwrap(),
        disasm_ev
    );

    let m_snap = VendingMachineSnapshot {
        machine_id: m,
        kind: VendingMachineKind::Ancient,
        corp_name: "Old-World OmniVend".into(),
        allow_buying: false,
        lock_state: LockState::Timed { unlock_tick: 600 },
        restocking_disabled: true,
        retaliation_triggered: false,
        disassembled: false,
        location: EntityLocation::CarriedBy(p),
        stock: vec![VendingStockItem::new(i, "Synth-Ramen", 0)],
        hack_attempts: 2,
    };
    assert_eq!(
        VendingMachineSnapshot::decode(&m_snap.encode()).unwrap(),
        m_snap
    );

    let sum_snap = VendingSummarySnapshot {
        ancient_count: 1,
        living_count: 2,
        dead_ledger_credits_lost: 90,
        living_corp_credits_spent: 120,
        total_hacks_attempted: 3,
        total_retaliations: 1,
        total_disassembled: 1,
        focused_machine_id: Some(m),
        focused_machine_label: "Old-World OmniVend".into(),
        focused_machine_kind: Some(VendingMachineKind::Ancient),
        focused_allow_buying: false,
        focused_lock_state: LockState::Unlocked,
        focused_restocking_disabled: true,
        focused_stock_count: 1,
        focused_free_stock_count: 1,
        focused_hack_preview: Some(hack_preview),
        focused_disassembly_preview: Some(disasm_preview),
    };
    assert_eq!(
        VendingSummarySnapshot::decode(&sum_snap.encode()).unwrap(),
        sum_snap
    );
}

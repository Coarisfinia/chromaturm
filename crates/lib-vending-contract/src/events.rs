//! Tier 4 typed contract events emitted by `slice-vending` (GitHub Issue #35).

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractEvent, fnv1a_64_str};

use crate::codec::{ByteReader, MAX_VEC_LEN, write_entity, write_f32, write_str};
use crate::formulas::{VendingDisassemblyPreview, VendingHackPreview};
use crate::types::{HackOutcome, LockState, RetaliationKind, VendingActionRejectReason};

/// Emitted when an item is purchased (or claimed free) from a vending machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VendingPurchaseCompletedEvent {
    pub buyer: EntityId,
    pub machine_id: EntityId,
    pub item_entity: EntityId,
    pub credits_spent: u32,
    pub dead_ledger_lost: bool,
}

impl SliceContractEvent for VendingPurchaseCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:vending/purchase-completed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:vending/purchase-completed@0.1.0|buyer,machine,item,credits,dead_ledger",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(29);
        write_entity(&mut out, self.buyer);
        write_entity(&mut out, self.machine_id);
        write_entity(&mut out, self.item_entity);
        out.extend_from_slice(&self.credits_spent.to_le_bytes());
        out.push(u8::from(self.dead_ledger_lost));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let buyer = r.read_entity()?;
        let machine_id = r.read_entity()?;
        let item_entity = r.read_entity()?;
        let credits_spent = r.read_u32()?;
        let dead_ledger_lost = r.read_bool()?;
        r.finish()?;
        Ok(Self {
            buyer,
            machine_id,
            item_entity,
            credits_spent,
            dead_ledger_lost,
        })
    }
}

/// Emitted when a vending action is safely rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VendingActionRejectedEvent {
    pub actor: EntityId,
    pub machine_id: EntityId,
    pub reason: VendingActionRejectReason,
}

impl SliceContractEvent for VendingActionRejectedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:vending/action-rejected@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:vending/action-rejected@0.1.0|actor,machine,reason");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17);
        write_entity(&mut out, self.actor);
        write_entity(&mut out, self.machine_id);
        out.push(self.reason.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let actor = r.read_entity()?;
        let machine_id = r.read_entity()?;
        let reason = VendingActionRejectReason::from_u8(r.read_u8()?)?;
        r.finish()?;
        Ok(Self {
            actor,
            machine_id,
            reason,
        })
    }
}

/// Emitted when a vending machine hack attempt resolves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendingHackCompletedEvent {
    pub hacker: EntityId,
    pub machine_id: EntityId,
    pub outcome: HackOutcome,
    pub newly_free_items: Vec<EntityId>,
    pub lock_state: LockState,
    pub restocking_disabled: bool,
    pub preview: VendingHackPreview,
}

impl SliceContractEvent for VendingHackCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:vending/hack-completed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:vending/hack-completed@0.1.0|hacker,machine,outcome,free_items,lock,restock,preview",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48 + self.newly_free_items.len() * 8);
        write_entity(&mut out, self.hacker);
        write_entity(&mut out, self.machine_id);
        out.push(self.outcome.as_u8());
        let len = u32::try_from(self.newly_free_items.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for &id in self.newly_free_items.iter().take(MAX_VEC_LEN) {
            write_entity(&mut out, id);
        }
        self.lock_state.encode_into(&mut out);
        out.push(u8::from(self.restocking_disabled));
        self.preview.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let hacker = r.read_entity()?;
        let machine_id = r.read_entity()?;
        let outcome = HackOutcome::from_u8(r.read_u8()?)?;
        let len = r.read_len(MAX_VEC_LEN)?;
        let mut newly_free_items = Vec::with_capacity(len);
        for _ in 0..len {
            newly_free_items.push(r.read_entity()?);
        }
        let lock_state = LockState::decode_from(&mut r)?;
        let restocking_disabled = r.read_bool()?;
        let preview = VendingHackPreview::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self {
            hacker,
            machine_id,
            outcome,
            newly_free_items,
            lock_state,
            restocking_disabled,
            preview,
        })
    }
}

/// Emitted when a Living Megacorp retaliates against tampering with its vending machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MegacorpRetaliationEvent {
    pub machine_id: EntityId,
    pub corp_name: String,
    pub kind: RetaliationKind,
    pub severity: u8,
    pub offender: EntityId,
}

impl SliceContractEvent for MegacorpRetaliationEvent {
    const INTERFACE_ID: &'static str = "chromaturm:vending/megacorp-retaliation@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:vending/megacorp-retaliation@0.1.0|machine,corp,kind,severity,offender",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.corp_name.len());
        write_entity(&mut out, self.machine_id);
        write_str(&mut out, &self.corp_name);
        out.push(self.kind.as_u8());
        out.push(self.severity);
        write_entity(&mut out, self.offender);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let machine_id = r.read_entity()?;
        let corp_name = r.read_str()?;
        let kind = RetaliationKind::from_u8(r.read_u8()?)?;
        let severity = r.read_u8()?;
        let offender = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            machine_id,
            corp_name,
            kind,
            severity,
            offender,
        })
    }
}

/// Emitted when field disassembly of a vending machine completes (co-occurring outcomes).
#[derive(Debug, Clone, PartialEq)]
pub struct VendingDisassemblyCompletedEvent {
    pub worker: EntityId,
    pub machine_id: EntityId,
    pub blow_up: bool,
    pub burned_item_count: u32,
    pub free_items: Vec<EntityId>,
    pub scrap_kg: f32,
    pub restocking_disabled: bool,
    pub preview: VendingDisassemblyPreview,
}

impl SliceContractEvent for VendingDisassemblyCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:vending/disassembly-completed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:vending/disassembly-completed@0.1.0|worker,machine,blow,burned,free,scrap,restock,preview",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48 + self.free_items.len() * 8);
        write_entity(&mut out, self.worker);
        write_entity(&mut out, self.machine_id);
        out.push(u8::from(self.blow_up));
        out.extend_from_slice(&self.burned_item_count.to_le_bytes());
        let len = u32::try_from(self.free_items.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for &id in self.free_items.iter().take(MAX_VEC_LEN) {
            write_entity(&mut out, id);
        }
        write_f32(&mut out, self.scrap_kg);
        out.push(u8::from(self.restocking_disabled));
        self.preview.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let worker = r.read_entity()?;
        let machine_id = r.read_entity()?;
        let blow_up = r.read_bool()?;
        let burned_item_count = r.read_u32()?;
        let len = r.read_len(MAX_VEC_LEN)?;
        let mut free_items = Vec::with_capacity(len);
        for _ in 0..len {
            free_items.push(r.read_entity()?);
        }
        let scrap_kg = r.read_finite_f32()?;
        if scrap_kg < 0.0 {
            return Err(CodecError::InvalidValue("scrap_kg must be non-negative"));
        }
        let restocking_disabled = r.read_bool()?;
        let preview = VendingDisassemblyPreview::decode_from(&mut r)?;
        r.finish()?;
        Ok(Self {
            worker,
            machine_id,
            blow_up,
            burned_item_count,
            free_items,
            scrap_kg,
            restocking_disabled,
            preview,
        })
    }
}

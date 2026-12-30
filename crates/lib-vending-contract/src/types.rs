//! Core vending machine state enums, stock items, and Tier 3 `TypedStore` snapshots.

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, fnv1a_64_str};
use lib_inventory_contract::EntityLocation;

use crate::codec::{
    ByteReader, MAX_VEC_LEN, write_entity, write_f32, write_location, write_opt_entity, write_str,
};
use crate::formulas::{VendingDisassemblyPreview, VendingHackPreview};

/// Classification of a vending machine (Ancient derelict vs Living Megacorp).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum VendingMachineKind {
    /// Derelict pre-megablock ruin: dead-corp credit sink, `allow_buying` defaults to `false`,
    /// never restocked, zero megacorp retaliation.
    #[default]
    Ancient = 0,
    /// Active megacorp asset: `allow_buying` defaults to `true`, restocking permanently
    /// disabled on any hack or disassembly, may trigger megacorp retaliation.
    LivingMegacorp = 1,
}

impl VendingMachineKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::Ancient),
            1 => Ok(Self::LivingMegacorp),
            _ => Err(CodecError::InvalidValue("unknown VendingMachineKind")),
        }
    }

    pub const fn default_allow_buying(self) -> bool {
        match self {
            Self::Ancient => false,
            Self::LivingMegacorp => true,
        }
    }

    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Ancient => "ANCIENT",
            Self::LivingMegacorp => "CORP",
        }
    }
}

/// Access/security lockout state of a vending machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LockState {
    #[default]
    Unlocked,
    /// Locked out until simulation reaches `unlock_tick` (1 in-game day on hack `Fail`).
    Timed { unlock_tick: u64 },
    /// Permanently bricked/locked (on hack `CriticalFail`).
    Permanent,
}

impl LockState {
    pub const fn is_locked_at(self, tick: u64) -> bool {
        match self {
            Self::Unlocked => false,
            Self::Timed { unlock_tick } => tick < unlock_tick,
            Self::Permanent => true,
        }
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        match *self {
            Self::Unlocked => out.push(0),
            Self::Timed { unlock_tick } => {
                out.push(1);
                out.extend_from_slice(&unlock_tick.to_le_bytes());
            }
            Self::Permanent => out.push(2),
        }
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        match r.read_u8()? {
            0 => Ok(Self::Unlocked),
            1 => Ok(Self::Timed {
                unlock_tick: r.read_u64()?,
            }),
            2 => Ok(Self::Permanent),
            _ => Err(CodecError::InvalidValue("unknown LockState discriminant")),
        }
    }
}

/// Deterministic outcome tier of a vending machine hack attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HackOutcome {
    CriticalFail = 0,
    Fail = 1,
    PartialSuccess = 2,
    FullSuccess = 3,
}

impl HackOutcome {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::CriticalFail),
            1 => Ok(Self::Fail),
            2 => Ok(Self::PartialSuccess),
            3 => Ok(Self::FullSuccess),
            _ => Err(CodecError::InvalidValue("unknown HackOutcome")),
        }
    }
}

/// Category of retaliation dispatched by a Living Megacorp when its vending machine
/// is tampered with (hacked or disassembled).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum RetaliationKind {
    SecurityDroneDispatch = 0,
    SignalInterference = 1,
}

impl RetaliationKind {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::SecurityDroneDispatch),
            1 => Ok(Self::SignalInterference),
            _ => Err(CodecError::InvalidValue("unknown RetaliationKind")),
        }
    }
}

/// Structured reason a vending machine command was safely rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum VendingActionRejectReason {
    MachineNotFound = 0,
    BuyingNotAllowed = 1,
    MachineLocked = 2,
    ItemNotFound = 3,
    InsufficientCredits = 4,
    MachineDespawned = 5,
    AlreadyDisassembled = 6,
    AlreadyPermanentlyLocked = 7,
    TimedLockedOut = 8,
    NoPaidItems = 9,
}

impl VendingActionRejectReason {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(raw: u8) -> Result<Self, CodecError> {
        match raw {
            0 => Ok(Self::MachineNotFound),
            1 => Ok(Self::BuyingNotAllowed),
            2 => Ok(Self::MachineLocked),
            3 => Ok(Self::ItemNotFound),
            4 => Ok(Self::InsufficientCredits),
            5 => Ok(Self::MachineDespawned),
            6 => Ok(Self::AlreadyDisassembled),
            7 => Ok(Self::AlreadyPermanentlyLocked),
            8 => Ok(Self::TimedLockedOut),
            9 => Ok(Self::NoPaidItems),
            _ => Err(CodecError::InvalidValue(
                "unknown VendingActionRejectReason",
            )),
        }
    }
}

/// One physical item stocked inside a vending machine (zero-clone `EntityId`).
#[derive(Debug, Clone, PartialEq)]
pub struct VendingStockItem {
    pub item_entity: EntityId,
    pub name: String,
    pub price_credits: u32,
    pub original_price_credits: u32,
    pub weight_kg: f32,
    pub volume_l: f32,
}

impl VendingStockItem {
    pub fn new(item_entity: EntityId, name: impl Into<String>, price_credits: u32) -> Self {
        Self {
            item_entity,
            name: name.into(),
            price_credits,
            original_price_credits: price_credits,
            weight_kg: 0.4,
            volume_l: 0.5,
        }
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.item_entity);
        write_str(out, &self.name);
        out.extend_from_slice(&self.price_credits.to_le_bytes());
        out.extend_from_slice(&self.original_price_credits.to_le_bytes());
        write_f32(out, self.weight_kg);
        write_f32(out, self.volume_l);
    }

    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let item_entity = r.read_entity()?;
        let name = r.read_str()?;
        let price_credits = r.read_u32()?;
        let original_price_credits = r.read_u32()?;
        let weight_kg = r.read_finite_f32()?;
        let volume_l = r.read_finite_f32()?;
        if weight_kg < 0.0 || volume_l < 0.0 {
            return Err(CodecError::InvalidValue(
                "stock item weight and volume must be non-negative",
            ));
        }
        Ok(Self {
            item_entity,
            name,
            price_credits,
            original_price_credits,
            weight_kg,
            volume_l,
        })
    }
}

/// Per-machine Tier 3 read-only snapshot published at [`crate::entity_vending_machine_key`].
#[derive(Debug, Clone, PartialEq)]
pub struct VendingMachineSnapshot {
    pub machine_id: EntityId,
    pub kind: VendingMachineKind,
    pub corp_name: String,
    pub allow_buying: bool,
    pub lock_state: LockState,
    pub restocking_disabled: bool,
    pub retaliation_triggered: bool,
    pub disassembled: bool,
    pub location: EntityLocation,
    pub stock: Vec<VendingStockItem>,
    pub hack_attempts: u32,
}

impl SchemaTyped for VendingMachineSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:vending/machine-snapshot@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:vending/machine-snapshot@0.1.0|id,kind,corp,buy,lock,restock,retal,disasm,loc,stock,hacks",
    );

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96 + self.stock.len() * 32);
        write_entity(&mut out, self.machine_id);
        out.push(self.kind.as_u8());
        write_str(&mut out, &self.corp_name);
        out.push(u8::from(self.allow_buying));
        self.lock_state.encode_into(&mut out);
        out.push(u8::from(self.restocking_disabled));
        out.push(u8::from(self.retaliation_triggered));
        out.push(u8::from(self.disassembled));
        write_location(&mut out, self.location);
        let len = u32::try_from(self.stock.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for item in self.stock.iter().take(MAX_VEC_LEN) {
            item.encode_into(&mut out);
        }
        out.extend_from_slice(&self.hack_attempts.to_le_bytes());
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let machine_id = r.read_entity()?;
        let kind = VendingMachineKind::from_u8(r.read_u8()?)?;
        let corp_name = r.read_str()?;
        let allow_buying = r.read_bool()?;
        let lock_state = LockState::decode_from(&mut r)?;
        let restocking_disabled = r.read_bool()?;
        let retaliation_triggered = r.read_bool()?;
        let disassembled = r.read_bool()?;
        let location = r.read_location()?;
        let len = r.read_len(MAX_VEC_LEN)?;
        let mut stock = Vec::with_capacity(len);
        for _ in 0..len {
            stock.push(VendingStockItem::decode_from(&mut r)?);
        }
        let hack_attempts = r.read_u32()?;
        r.finish()?;
        Ok(Self {
            machine_id,
            kind,
            corp_name,
            allow_buying,
            lock_state,
            restocking_disabled,
            retaliation_triggered,
            disassembled,
            location,
            stock,
            hack_attempts,
        })
    }
}

/// Compact global Tier 3 summary snapshot published at [`crate::VENDING_SUMMARY_KEY`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VendingSummarySnapshot {
    pub ancient_count: u32,
    pub living_count: u32,
    pub dead_ledger_credits_lost: u64,
    pub living_corp_credits_spent: u64,
    pub total_hacks_attempted: u32,
    pub total_retaliations: u32,
    pub total_disassembled: u32,
    pub focused_machine_id: Option<EntityId>,
    pub focused_machine_label: String,
    pub focused_machine_kind: Option<VendingMachineKind>,
    pub focused_allow_buying: bool,
    pub focused_lock_state: LockState,
    pub focused_restocking_disabled: bool,
    pub focused_stock_count: u32,
    pub focused_free_stock_count: u32,
    pub focused_hack_preview: Option<VendingHackPreview>,
    pub focused_disassembly_preview: Option<VendingDisassemblyPreview>,
}

impl SchemaTyped for VendingSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:vending/summary-snapshot@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:vending/summary-snapshot@0.1.0|counts,ledgers,hacks,retal,disasm,focus,previews",
    );

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(128);
        out.extend_from_slice(&self.ancient_count.to_le_bytes());
        out.extend_from_slice(&self.living_count.to_le_bytes());
        out.extend_from_slice(&self.dead_ledger_credits_lost.to_le_bytes());
        out.extend_from_slice(&self.living_corp_credits_spent.to_le_bytes());
        out.extend_from_slice(&self.total_hacks_attempted.to_le_bytes());
        out.extend_from_slice(&self.total_retaliations.to_le_bytes());
        out.extend_from_slice(&self.total_disassembled.to_le_bytes());
        write_opt_entity(&mut out, self.focused_machine_id);
        write_str(&mut out, &self.focused_machine_label);
        match self.focused_machine_kind {
            Some(k) => {
                out.push(1);
                out.push(k.as_u8());
            }
            None => out.push(0),
        }
        out.push(u8::from(self.focused_allow_buying));
        self.focused_lock_state.encode_into(&mut out);
        out.push(u8::from(self.focused_restocking_disabled));
        out.extend_from_slice(&self.focused_stock_count.to_le_bytes());
        out.extend_from_slice(&self.focused_free_stock_count.to_le_bytes());
        match self.focused_hack_preview {
            Some(p) => {
                out.push(1);
                p.encode_into(&mut out);
            }
            None => out.push(0),
        }
        match self.focused_disassembly_preview {
            Some(p) => {
                out.push(1);
                p.encode_into(&mut out);
            }
            None => out.push(0),
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let ancient_count = r.read_u32()?;
        let living_count = r.read_u32()?;
        let dead_ledger_credits_lost = r.read_u64()?;
        let living_corp_credits_spent = r.read_u64()?;
        let total_hacks_attempted = r.read_u32()?;
        let total_retaliations = r.read_u32()?;
        let total_disassembled = r.read_u32()?;
        let focused_machine_id = r.read_opt_entity()?;
        let focused_machine_label = r.read_str()?;
        let focused_machine_kind = match r.read_u8()? {
            0 => None,
            1 => Some(VendingMachineKind::from_u8(r.read_u8()?)?),
            _ => {
                return Err(CodecError::InvalidValue(
                    "invalid Option<VendingMachineKind>",
                ));
            }
        };
        let focused_allow_buying = r.read_bool()?;
        let focused_lock_state = LockState::decode_from(&mut r)?;
        let focused_restocking_disabled = r.read_bool()?;
        let focused_stock_count = r.read_u32()?;
        let focused_free_stock_count = r.read_u32()?;
        let focused_hack_preview = match r.read_u8()? {
            0 => None,
            1 => Some(VendingHackPreview::decode_from(&mut r)?),
            _ => {
                return Err(CodecError::InvalidValue(
                    "invalid Option<VendingHackPreview>",
                ));
            }
        };
        let focused_disassembly_preview = match r.read_u8()? {
            0 => None,
            1 => Some(VendingDisassemblyPreview::decode_from(&mut r)?),
            _ => {
                return Err(CodecError::InvalidValue(
                    "invalid Option<VendingDisassemblyPreview>",
                ));
            }
        };
        r.finish()?;
        Ok(Self {
            ancient_count,
            living_count,
            dead_ledger_credits_lost,
            living_corp_credits_spent,
            total_hacks_attempted,
            total_retaliations,
            total_disassembled,
            focused_machine_id,
            focused_machine_label,
            focused_machine_kind,
            focused_allow_buying,
            focused_lock_state,
            focused_restocking_disabled,
            focused_stock_count,
            focused_free_stock_count,
            focused_hack_preview,
            focused_disassembly_preview,
        })
    }
}

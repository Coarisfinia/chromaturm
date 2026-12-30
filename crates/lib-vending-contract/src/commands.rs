//! Tier 4 typed contract commands handled by `slice-vending` (GitHub Issue #35).

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, fnv1a_64_str};
use lib_inventory_contract::EntityLocation;

use crate::codec::{
    ByteReader, MAX_VEC_LEN, write_entity, write_location, write_opt_entity, write_str,
};
use crate::types::{VendingMachineKind, VendingStockItem};

/// Registers an Ancient or Living Megacorp vending machine with its initial stock and location.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterVendingMachineCmd {
    pub machine_id: EntityId,
    pub kind: VendingMachineKind,
    pub corp_name: String,
    /// Optional explicit buy toggle override (`None` -> `false` for Ancient, `true` for Living).
    pub allow_buying: Option<bool>,
    pub location: EntityLocation,
    pub stock: Vec<VendingStockItem>,
}

impl SliceContractCommand for RegisterVendingMachineCmd {
    const INTERFACE_ID: &'static str = "chromaturm:vending/register-machine@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:vending/register-machine@0.1.0|id,kind,corp,allow_buy,loc,stock");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96 + self.stock.len() * 32);
        write_entity(&mut out, self.machine_id);
        out.push(self.kind.as_u8());
        write_str(&mut out, &self.corp_name);
        match self.allow_buying {
            None => out.push(0),
            Some(false) => out.push(1),
            Some(true) => out.push(2),
        }
        write_location(&mut out, self.location);
        let len = u32::try_from(self.stock.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for item in self.stock.iter().take(MAX_VEC_LEN) {
            item.encode_into(&mut out);
        }
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let machine_id = r.read_entity()?;
        let kind = VendingMachineKind::from_u8(r.read_u8()?)?;
        let corp_name = r.read_str()?;
        let allow_buying = match r.read_u8()? {
            0 => None,
            1 => Some(false),
            2 => Some(true),
            _ => return Err(CodecError::InvalidValue("invalid allow_buying option tag")),
        };
        let location = r.read_location()?;
        let len = r.read_len(MAX_VEC_LEN)?;
        let mut stock = Vec::with_capacity(len);
        for _ in 0..len {
            stock.push(VendingStockItem::decode_from(&mut r)?);
        }
        r.finish()?;
        Ok(Self {
            machine_id,
            kind,
            corp_name,
            allow_buying,
            location,
            stock,
        })
    }
}

/// Toggles whether pawns are permitted to spend credits at `machine_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetVendingBuyAllowedCmd {
    pub machine_id: EntityId,
    pub allowed: bool,
}

impl SliceContractCommand for SetVendingBuyAllowedCmd {
    const INTERFACE_ID: &'static str = "chromaturm:vending/set-buy-allowed@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:vending/set-buy-allowed@0.1.0|machine_id:u64,allowed:bool");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9);
        write_entity(&mut out, self.machine_id);
        out.push(u8::from(self.allowed));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let machine_id = r.read_entity()?;
        let allowed = r.read_bool()?;
        r.finish()?;
        Ok(Self {
            machine_id,
            allowed,
        })
    }
}

/// Sets a pawn's credit balance in the vending ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetPawnCreditsCmd {
    pub pawn: EntityId,
    pub credits: u64,
}

impl SliceContractCommand for SetPawnCreditsCmd {
    const INTERFACE_ID: &'static str = "chromaturm:vending/set-pawn-credits@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:vending/set-pawn-credits@0.1.0|pawn:u64,credits:u64");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.pawn);
        out.extend_from_slice(&self.credits.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let pawn = r.read_entity()?;
        let credits = r.read_u64()?;
        r.finish()?;
        Ok(Self { pawn, credits })
    }
}

/// Purchases (or claims if hacked to price `0`) an item from a vending machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuyVendingItemCmd {
    pub buyer: EntityId,
    pub machine_id: EntityId,
    pub item_entity: EntityId,
}

impl SliceContractCommand for BuyVendingItemCmd {
    const INTERFACE_ID: &'static str = "chromaturm:vending/buy-item@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:vending/buy-item@0.1.0|buyer:u64,machine:u64,item:u64");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        write_entity(&mut out, self.buyer);
        write_entity(&mut out, self.machine_id);
        write_entity(&mut out, self.item_entity);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let buyer = r.read_entity()?;
        let machine_id = r.read_entity()?;
        let item_entity = r.read_entity()?;
        r.finish()?;
        Ok(Self {
            buyer,
            machine_id,
            item_entity,
        })
    }
}

/// Designates `hacker` to hack `machine_id` (scaled by `Bandwidth` + `HACKING_CHROME_BONUS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesignateVendingHackCmd {
    pub hacker: EntityId,
    pub machine_id: EntityId,
}

impl SliceContractCommand for DesignateVendingHackCmd {
    const INTERFACE_ID: &'static str = "chromaturm:vending/designate-hack@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:vending/designate-hack@0.1.0|hacker:u64,machine:u64");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.hacker);
        write_entity(&mut out, self.machine_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let hacker = r.read_entity()?;
        let machine_id = r.read_entity()?;
        r.finish()?;
        Ok(Self { hacker, machine_id })
    }
}

/// Designates `worker` to field-disassemble `machine_id` (`#28` integration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesignateVendingDisassembleCmd {
    pub worker: EntityId,
    pub machine_id: EntityId,
}

impl SliceContractCommand for DesignateVendingDisassembleCmd {
    const INTERFACE_ID: &'static str = "chromaturm:vending/designate-disassemble@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:vending/designate-disassemble@0.1.0|worker:u64,machine:u64");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.worker);
        write_entity(&mut out, self.machine_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let worker = r.read_entity()?;
        let machine_id = r.read_entity()?;
        r.finish()?;
        Ok(Self { worker, machine_id })
    }
}

/// Selects a vending machine for HUD hover/designation preview focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectVendingMachineCmd {
    pub machine_id: Option<EntityId>,
}

impl SliceContractCommand for SelectVendingMachineCmd {
    const INTERFACE_ID: &'static str = "chromaturm:vending/select-machine@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:vending/select-machine@0.1.0|machine:opt_u64");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9);
        write_opt_entity(&mut out, self.machine_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let machine_id = r.read_opt_entity()?;
        r.finish()?;
        Ok(Self { machine_id })
    }
}

//! Tier 2 authoritative state and lossless versioned binary persistence for `slice-vending`.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{CodecError, EntityId, SliceError, Snapshot};
use lib_inventory_contract::EntityLocation;
use lib_vending_contract::codec::{
    ByteReader, MAX_VEC_LEN, write_entity, write_location, write_opt_entity, write_str,
};
use lib_vending_contract::{
    LockState, VendingMachineKind, VendingMachineSnapshot, VendingStockItem,
};

/// Current binary snapshot schema version for `slice-vending`.
pub const VENDING_SNAPSHOT_VERSION: u32 = 1;

/// Default deterministic PRNG seed for `slice-vending`.
pub const DEFAULT_VENDING_SEED: u64 = 0x5645_4E44_2077_0035;

/// Internal authoritative state of one registered vending machine.
#[derive(Debug, Clone, PartialEq)]
pub struct VendingMachineState {
    pub machine_id: EntityId,
    pub kind: VendingMachineKind,
    pub corp_name: String,
    pub allow_buying: bool,
    pub lock_state: LockState,
    pub restocking_disabled: bool,
    pub retaliation_triggered: bool,
    pub disassembled: bool,
    pub despawned: bool,
    pub location: EntityLocation,
    pub stock: Vec<VendingStockItem>,
    pub hack_attempts: u32,
}

impl VendingMachineState {
    pub fn to_snapshot(&self) -> VendingMachineSnapshot {
        VendingMachineSnapshot {
            machine_id: self.machine_id,
            kind: self.kind,
            corp_name: self.corp_name.clone(),
            allow_buying: self.allow_buying,
            lock_state: self.lock_state,
            restocking_disabled: self.restocking_disabled,
            retaliation_triggered: self.retaliation_triggered,
            disassembled: self.disassembled,
            location: self.location,
            stock: self.stock.clone(),
            hack_attempts: self.hack_attempts,
        }
    }

    pub fn paid_item_count(&self) -> u32 {
        let count = self
            .stock
            .iter()
            .filter(|item| item.price_credits > 0)
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    pub fn free_item_count(&self) -> u32 {
        let count = self
            .stock
            .iter()
            .filter(|item| item.price_credits == 0)
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.machine_id);
        out.push(self.kind.as_u8());
        write_str(out, &self.corp_name);
        out.push(u8::from(self.allow_buying));
        self.lock_state.encode_into(out);
        out.push(u8::from(self.restocking_disabled));
        out.push(u8::from(self.retaliation_triggered));
        out.push(u8::from(self.disassembled));
        out.push(u8::from(self.despawned));
        write_location(out, self.location);
        let len = u32::try_from(self.stock.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for item in self.stock.iter().take(MAX_VEC_LEN) {
            item.encode_into(out);
        }
        out.extend_from_slice(&self.hack_attempts.to_le_bytes());
    }

    fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let machine_id = r.read_entity()?;
        let kind = VendingMachineKind::from_u8(r.read_u8()?)?;
        let corp_name = r.read_str()?;
        let allow_buying = r.read_bool()?;
        let lock_state = LockState::decode_from(r)?;
        let restocking_disabled = r.read_bool()?;
        let retaliation_triggered = r.read_bool()?;
        let disassembled = r.read_bool()?;
        let despawned = r.read_bool()?;
        let location = r.read_location()?;
        let len = r.read_len(MAX_VEC_LEN)?;
        let mut stock = Vec::with_capacity(len);
        for _ in 0..len {
            stock.push(VendingStockItem::decode_from(r)?);
        }
        let hack_attempts = r.read_u32()?;
        Ok(Self {
            machine_id,
            kind,
            corp_name,
            allow_buying,
            lock_state,
            restocking_disabled,
            retaliation_triggered,
            disassembled,
            despawned,
            location,
            stock,
            hack_attempts,
        })
    }
}

/// Authoritative Tier 2 state for `slice-vending`.
#[derive(Debug, Clone)]
pub struct VendingSlice {
    pub(crate) rng_state: u64,
    pub(crate) machines: BTreeMap<EntityId, VendingMachineState>,
    pub(crate) pawn_credits: BTreeMap<EntityId, u64>,
    pub(crate) dead_ledger_credits_lost: u64,
    pub(crate) living_corp_credits_spent: u64,
    pub(crate) total_hacks_attempted: u32,
    pub(crate) total_retaliations: u32,
    pub(crate) total_disassembled: u32,
    pub(crate) selected_machine: Option<EntityId>,
    pub(crate) dirty_machines: BTreeSet<EntityId>,
    pub(crate) last_focused_pawn: Option<EntityId>,
    pub(crate) last_summary_hash: Option<u64>,
    pub(crate) last_emitted_ui_hash: Option<u64>,
}

impl Default for VendingSlice {
    fn default() -> Self {
        Self::new()
    }
}

impl VendingSlice {
    pub fn new() -> Self {
        Self::with_seed(DEFAULT_VENDING_SEED)
    }

    pub fn with_seed(seed: u64) -> Self {
        Self {
            rng_state: seed.max(1),
            machines: BTreeMap::new(),
            pawn_credits: BTreeMap::new(),
            dead_ledger_credits_lost: 0,
            living_corp_credits_spent: 0,
            total_hacks_attempted: 0,
            total_retaliations: 0,
            total_disassembled: 0,
            selected_machine: None,
            dirty_machines: BTreeSet::new(),
            last_focused_pawn: None,
            last_summary_hash: None,
            last_emitted_ui_hash: None,
        }
    }

    /// Advances the deterministic xorshift64* PRNG and returns a uniform `u64`.
    pub(crate) fn next_u64(&mut self) -> u64 {
        let mut x = self.rng_state.max(1);
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x.max(1);
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Returns a deterministic uniform roll in `0..100`.
    pub(crate) fn next_roll_percent(&mut self) -> u8 {
        (self.next_u64() % 100) as u8
    }

    /// Returns the current credit balance for `pawn`.
    pub fn pawn_credits(&self, pawn: EntityId) -> u64 {
        self.pawn_credits.get(&pawn).copied().unwrap_or(0)
    }

    /// Encodes all authoritative vending machine state into a lossless versioned snapshot.
    pub(crate) fn save_snapshot(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(256 + self.machines.len() * 128);
        out.extend_from_slice(&self.rng_state.to_le_bytes());
        out.extend_from_slice(&self.dead_ledger_credits_lost.to_le_bytes());
        out.extend_from_slice(&self.living_corp_credits_spent.to_le_bytes());
        out.extend_from_slice(&self.total_hacks_attempted.to_le_bytes());
        out.extend_from_slice(&self.total_retaliations.to_le_bytes());
        out.extend_from_slice(&self.total_disassembled.to_le_bytes());
        write_opt_entity(&mut out, self.selected_machine);

        let m_len = u32::try_from(self.machines.len())
            .map_err(|_| SliceError::new("slice-vending machine count overflow"))?;
        out.extend_from_slice(&m_len.to_le_bytes());
        for machine in self.machines.values() {
            machine.encode_into(&mut out);
        }

        let c_len = u32::try_from(self.pawn_credits.len())
            .map_err(|_| SliceError::new("slice-vending pawn credit count overflow"))?;
        out.extend_from_slice(&c_len.to_le_bytes());
        for (&pawn, &credits) in &self.pawn_credits {
            write_entity(&mut out, pawn);
            out.extend_from_slice(&credits.to_le_bytes());
        }

        Ok(Snapshot::new(VENDING_SNAPSHOT_VERSION, out))
    }

    /// Restores authoritative vending state losslessly from a versioned snapshot.
    pub(crate) fn load_snapshot(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != VENDING_SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-vending snapshot version {}",
                snapshot.schema_version
            )));
        }
        let mut r = ByteReader::new(&snapshot.payload);
        let rng_state = r
            .read_u64()
            .map_err(|e| SliceError::new(format!("vending rng_state decode: {e}")))?
            .max(1);
        let dead_ledger_credits_lost = r
            .read_u64()
            .map_err(|e| SliceError::new(format!("vending dead_ledger decode: {e}")))?;
        let living_corp_credits_spent = r
            .read_u64()
            .map_err(|e| SliceError::new(format!("vending living_corp decode: {e}")))?;
        let total_hacks_attempted = r
            .read_u32()
            .map_err(|e| SliceError::new(format!("vending hacks decode: {e}")))?;
        let total_retaliations = r
            .read_u32()
            .map_err(|e| SliceError::new(format!("vending retaliations decode: {e}")))?;
        let total_disassembled = r
            .read_u32()
            .map_err(|e| SliceError::new(format!("vending disassembled decode: {e}")))?;
        let selected_machine = r
            .read_opt_entity()
            .map_err(|e| SliceError::new(format!("vending selected_machine decode: {e}")))?;

        let m_len = r
            .read_len(MAX_VEC_LEN * 16)
            .map_err(|e| SliceError::new(format!("vending machine len decode: {e}")))?;
        let mut machines = BTreeMap::new();
        for _ in 0..m_len {
            let m = VendingMachineState::decode_from(&mut r)
                .map_err(|e| SliceError::new(format!("vending machine decode: {e}")))?;
            machines.insert(m.machine_id, m);
        }

        let c_len = r
            .read_len(MAX_VEC_LEN * 16)
            .map_err(|e| SliceError::new(format!("vending credit len decode: {e}")))?;
        let mut pawn_credits = BTreeMap::new();
        for _ in 0..c_len {
            let pawn = r
                .read_entity()
                .map_err(|e| SliceError::new(format!("vending credit pawn decode: {e}")))?;
            let credits = r
                .read_u64()
                .map_err(|e| SliceError::new(format!("vending credit amount decode: {e}")))?;
            pawn_credits.insert(pawn, credits);
        }

        r.finish()
            .map_err(|e| SliceError::new(format!("vending snapshot trailing bytes: {e}")))?;

        self.rng_state = rng_state;
        self.dead_ledger_credits_lost = dead_ledger_credits_lost;
        self.living_corp_credits_spent = living_corp_credits_spent;
        self.total_hacks_attempted = total_hacks_attempted;
        self.total_retaliations = total_retaliations;
        self.total_disassembled = total_disassembled;
        self.selected_machine = selected_machine;
        self.machines = machines;
        self.pawn_credits = pawn_credits;
        self.dirty_machines = self.machines.keys().copied().collect();
        self.last_summary_hash = None;
        self.last_emitted_ui_hash = None;
        Ok(())
    }
}

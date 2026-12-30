//! Tier 2 authoritative state and lossless versioned binary persistence for `slice-firmware`.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{CodecError, EntityId, SliceError, Snapshot};
use lib_firmware_contract::codec::{ByteReader, MAX_VEC_LEN, write_entity, write_opt_entity};
use lib_firmware_contract::{
    ActiveInfection, ActiveOverclock, EntityFirmwareSnapshot, FirmwareEmitterSnapshot,
    StrainImmunity,
};

/// Current binary snapshot schema version for `slice-firmware`.
pub const FIRMWARE_SNAPSHOT_VERSION: u32 = 1;

/// Default deterministic PRNG seed for `slice-firmware`.
pub const DEFAULT_FIRMWARE_SEED: u64 = 0x4649_524D_2077_0032;

/// Authoritative Tier 2 state for `slice-firmware` (100% deterministic `BTreeMap`/`BTreeSet`).
#[derive(Debug, Clone)]
pub struct FirmwareSlice {
    pub(crate) rng_state: u64,
    pub(crate) emitters: BTreeMap<EntityId, FirmwareEmitterSnapshot>,
    pub(crate) infections: BTreeMap<EntityId, ActiveInfection>,
    pub(crate) overclocks: BTreeMap<EntityId, ActiveOverclock>,
    pub(crate) immunities: BTreeMap<EntityId, Vec<StrainImmunity>>,
    pub(crate) entity_glitch_totals: BTreeMap<EntityId, u32>,
    pub(crate) entity_patch_totals: BTreeMap<EntityId, u32>,
    pub(crate) faceplate_corrupted: BTreeSet<EntityId>,
    pub(crate) total_infections: u32,
    pub(crate) total_glitches: u32,
    pub(crate) total_patches: u32,
    pub(crate) total_overclocks: u32,
    pub(crate) megacorp_emitters_seeded: u32,
    pub(crate) selected_target: Option<EntityId>,
    pub(crate) dirty_entities: BTreeSet<EntityId>,
    pub(crate) last_focused_pawn: Option<EntityId>,
    pub(crate) last_summary_hash: Option<u64>,
    pub(crate) last_emitted_ui_hash: Option<u64>,
}

impl Default for FirmwareSlice {
    fn default() -> Self {
        Self::new()
    }
}

impl FirmwareSlice {
    pub fn new() -> Self {
        Self::with_seed(DEFAULT_FIRMWARE_SEED)
    }

    pub fn with_seed(seed: u64) -> Self {
        Self {
            rng_state: seed.max(1),
            emitters: BTreeMap::new(),
            infections: BTreeMap::new(),
            overclocks: BTreeMap::new(),
            immunities: BTreeMap::new(),
            entity_glitch_totals: BTreeMap::new(),
            entity_patch_totals: BTreeMap::new(),
            faceplate_corrupted: BTreeSet::new(),
            total_infections: 0,
            total_glitches: 0,
            total_patches: 0,
            total_overclocks: 0,
            megacorp_emitters_seeded: 0,
            selected_target: None,
            dirty_entities: BTreeSet::new(),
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

    /// Builds the per-entity Tier 3 snapshot for `entity`.
    pub(crate) fn entity_snapshot(&self, entity: EntityId) -> EntityFirmwareSnapshot {
        EntityFirmwareSnapshot {
            entity,
            infection: self.infections.get(&entity).copied(),
            overclock: self.overclocks.get(&entity).copied(),
            immunities: self.immunities.get(&entity).cloned().unwrap_or_default(),
            total_glitches: self.entity_glitch_totals.get(&entity).copied().unwrap_or(0),
            total_patches_received: self.entity_patch_totals.get(&entity).copied().unwrap_or(0),
            faceplate_corrupted: self.faceplate_corrupted.contains(&entity),
        }
    }

    /// Returns `true` if `entity` currently holds active immunity to `strain` at `tick`.
    pub(crate) fn is_immune(
        &self,
        entity: EntityId,
        strain: lib_firmware_contract::FirmwareStrain,
        tick: u64,
    ) -> bool {
        self.immunities.get(&entity).is_some_and(|list| {
            list.iter()
                .any(|i| i.strain == strain && tick < i.expires_tick)
        })
    }

    /// Encodes all authoritative firmware & signal ecology state into a lossless versioned snapshot.
    pub(crate) fn save_snapshot(&self) -> Result<Snapshot, SliceError> {
        let mut out =
            Vec::with_capacity(256 + self.emitters.len() * 64 + self.infections.len() * 48);
        out.extend_from_slice(&self.rng_state.to_le_bytes());
        out.extend_from_slice(&self.total_infections.to_le_bytes());
        out.extend_from_slice(&self.total_glitches.to_le_bytes());
        out.extend_from_slice(&self.total_patches.to_le_bytes());
        out.extend_from_slice(&self.total_overclocks.to_le_bytes());
        out.extend_from_slice(&self.megacorp_emitters_seeded.to_le_bytes());
        write_opt_entity(&mut out, self.selected_target);

        write_len(&mut out, self.emitters.len(), "emitters")?;
        for emitter in self.emitters.values() {
            emitter.encode_into(&mut out);
        }

        write_len(&mut out, self.infections.len(), "infections")?;
        for (&entity, inf) in &self.infections {
            write_entity(&mut out, entity);
            inf.encode_into(&mut out);
        }

        write_len(&mut out, self.overclocks.len(), "overclocks")?;
        for (&entity, oc) in &self.overclocks {
            write_entity(&mut out, entity);
            oc.encode_into(&mut out);
        }

        write_len(&mut out, self.immunities.len(), "immunities")?;
        for (&entity, list) in &self.immunities {
            write_entity(&mut out, entity);
            write_len(&mut out, list.len(), "entity immunities")?;
            for imm in list {
                imm.encode_into(&mut out);
            }
        }

        write_len(&mut out, self.entity_glitch_totals.len(), "glitch totals")?;
        for (&entity, &count) in &self.entity_glitch_totals {
            write_entity(&mut out, entity);
            out.extend_from_slice(&count.to_le_bytes());
        }

        write_len(&mut out, self.entity_patch_totals.len(), "patch totals")?;
        for (&entity, &count) in &self.entity_patch_totals {
            write_entity(&mut out, entity);
            out.extend_from_slice(&count.to_le_bytes());
        }

        write_len(
            &mut out,
            self.faceplate_corrupted.len(),
            "faceplate corrupted",
        )?;
        for &entity in &self.faceplate_corrupted {
            write_entity(&mut out, entity);
        }

        Ok(Snapshot::new(FIRMWARE_SNAPSHOT_VERSION, out))
    }

    /// Restores authoritative firmware & signal ecology state losslessly from a versioned snapshot.
    pub(crate) fn load_snapshot(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != FIRMWARE_SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-firmware snapshot version {}",
                snapshot.schema_version
            )));
        }
        let mut r = ByteReader::new(&snapshot.payload);
        let map_err =
            |label: &str, e: CodecError| SliceError::new(format!("firmware {label}: {e}"));

        let rng_state = r.read_u64().map_err(|e| map_err("rng_state", e))?.max(1);
        let total_infections = r.read_u32().map_err(|e| map_err("total_infections", e))?;
        let total_glitches = r.read_u32().map_err(|e| map_err("total_glitches", e))?;
        let total_patches = r.read_u32().map_err(|e| map_err("total_patches", e))?;
        let total_overclocks = r.read_u32().map_err(|e| map_err("total_overclocks", e))?;
        let megacorp_emitters_seeded = r
            .read_u32()
            .map_err(|e| map_err("megacorp_emitters_seeded", e))?;
        let selected_target = r
            .read_opt_entity()
            .map_err(|e| map_err("selected_target", e))?;

        let max_map = MAX_VEC_LEN * 16;

        let e_len = r
            .read_len(max_map)
            .map_err(|e| map_err("emitters len", e))?;
        let mut emitters = BTreeMap::new();
        for _ in 0..e_len {
            let em =
                FirmwareEmitterSnapshot::decode_from(&mut r).map_err(|e| map_err("emitter", e))?;
            emitters.insert(em.emitter_id, em);
        }

        let i_len = r
            .read_len(max_map)
            .map_err(|e| map_err("infections len", e))?;
        let mut infections = BTreeMap::new();
        for _ in 0..i_len {
            let entity = r.read_entity().map_err(|e| map_err("inf entity", e))?;
            let inf = ActiveInfection::decode_from(&mut r).map_err(|e| map_err("inf", e))?;
            infections.insert(entity, inf);
        }

        let o_len = r
            .read_len(max_map)
            .map_err(|e| map_err("overclocks len", e))?;
        let mut overclocks = BTreeMap::new();
        for _ in 0..o_len {
            let entity = r.read_entity().map_err(|e| map_err("oc entity", e))?;
            let oc = ActiveOverclock::decode_from(&mut r).map_err(|e| map_err("oc", e))?;
            overclocks.insert(entity, oc);
        }

        let im_len = r
            .read_len(max_map)
            .map_err(|e| map_err("immunities len", e))?;
        let mut immunities = BTreeMap::new();
        for _ in 0..im_len {
            let entity = r.read_entity().map_err(|e| map_err("imm entity", e))?;
            let inner_len = r
                .read_len(MAX_VEC_LEN)
                .map_err(|e| map_err("imm list len", e))?;
            let mut list = Vec::with_capacity(inner_len);
            for _ in 0..inner_len {
                list.push(StrainImmunity::decode_from(&mut r).map_err(|e| map_err("imm", e))?);
            }
            immunities.insert(entity, list);
        }

        let g_len = r
            .read_len(max_map)
            .map_err(|e| map_err("glitch totals len", e))?;
        let mut entity_glitch_totals = BTreeMap::new();
        for _ in 0..g_len {
            let entity = r.read_entity().map_err(|e| map_err("glitch entity", e))?;
            let count = r.read_u32().map_err(|e| map_err("glitch count", e))?;
            entity_glitch_totals.insert(entity, count);
        }

        let p_len = r
            .read_len(max_map)
            .map_err(|e| map_err("patch totals len", e))?;
        let mut entity_patch_totals = BTreeMap::new();
        for _ in 0..p_len {
            let entity = r.read_entity().map_err(|e| map_err("patch entity", e))?;
            let count = r.read_u32().map_err(|e| map_err("patch count", e))?;
            entity_patch_totals.insert(entity, count);
        }

        let fp_len = r
            .read_len(max_map)
            .map_err(|e| map_err("faceplate len", e))?;
        let mut faceplate_corrupted = BTreeSet::new();
        for _ in 0..fp_len {
            faceplate_corrupted.insert(r.read_entity().map_err(|e| map_err("fp entity", e))?);
        }

        r.finish().map_err(|e| map_err("trailing bytes", e))?;

        let mut dirty = BTreeSet::new();
        dirty.extend(infections.keys().copied());
        dirty.extend(overclocks.keys().copied());
        dirty.extend(immunities.keys().copied());
        dirty.extend(entity_glitch_totals.keys().copied());
        dirty.extend(entity_patch_totals.keys().copied());
        dirty.extend(faceplate_corrupted.iter().copied());

        self.rng_state = rng_state;
        self.emitters = emitters;
        self.infections = infections;
        self.overclocks = overclocks;
        self.immunities = immunities;
        self.entity_glitch_totals = entity_glitch_totals;
        self.entity_patch_totals = entity_patch_totals;
        self.faceplate_corrupted = faceplate_corrupted;
        self.total_infections = total_infections;
        self.total_glitches = total_glitches;
        self.total_patches = total_patches;
        self.total_overclocks = total_overclocks;
        self.megacorp_emitters_seeded = megacorp_emitters_seeded;
        self.selected_target = selected_target;
        self.dirty_entities = dirty;
        self.last_focused_pawn = None;
        self.last_summary_hash = None;
        self.last_emitted_ui_hash = None;
        Ok(())
    }
}

fn write_len(out: &mut Vec<u8>, len: usize, label: &str) -> Result<(), SliceError> {
    let raw = u32::try_from(len)
        .map_err(|_| SliceError::new(format!("slice-firmware {label} count overflow")))?;
    out.extend_from_slice(&raw.to_le_bytes());
    Ok(())
}

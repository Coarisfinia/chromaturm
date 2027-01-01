//! Tier 4 typed contract commands handled by `slice-firmware`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractCommand, fnv1a_64_str};

use crate::codec::{
    ByteReader, write_entity, write_f32, write_opt_entity, write_opt_u32, write_str,
};
use crate::types::{EmitterSourceKind, FirmwareStrain};

/// Registers or updates a wireless rogue firmware emitter on `emitter_id`.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterFirmwareEmitterCmd {
    pub emitter_id: EntityId,
    pub source_kind: EmitterSourceKind,
    pub label: String,
    pub strain: FirmwareStrain,
    pub radius_tiles: f32,
    pub signal_strength: u8,
    pub ttl_ticks: Option<u32>,
}

impl SliceContractCommand for RegisterFirmwareEmitterCmd {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/register-emitter@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:firmware/register-emitter@0.1.0|id,kind,label,strain,radius,strength,ttl",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(40 + self.label.len());
        write_entity(&mut out, self.emitter_id);
        out.push(self.source_kind.as_u8());
        write_str(&mut out, &self.label);
        out.push(self.strain.as_u8());
        write_f32(&mut out, self.radius_tiles);
        out.push(self.signal_strength);
        write_opt_u32(&mut out, self.ttl_ticks);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let emitter_id = r.read_entity()?;
        let source_kind = EmitterSourceKind::from_u8(r.read_u8()?)?;
        let label = r.read_str()?;
        let strain = FirmwareStrain::from_u8(r.read_u8()?)?;
        let radius_tiles = r.read_finite_f32()?;
        if radius_tiles < 0.0 {
            return Err(CodecError::InvalidValue("radius_tiles must be >= 0"));
        }
        let signal_strength = r.read_u8()?;
        let ttl_ticks = r.read_opt_u32()?;
        r.finish()?;
        Ok(Self {
            emitter_id,
            source_kind,
            label,
            strain,
            radius_tiles,
            signal_strength,
            ttl_ticks,
        })
    }
}

/// Deactivates a wireless rogue firmware emitter on `emitter_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeactivateFirmwareEmitterCmd {
    pub emitter_id: EntityId,
}

impl SliceContractCommand for DeactivateFirmwareEmitterCmd {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/deactivate-emitter@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:firmware/deactivate-emitter@0.1.0|id");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8);
        write_entity(&mut out, self.emitter_id);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let emitter_id = r.read_entity()?;
        r.finish()?;
        Ok(Self { emitter_id })
    }
}

/// Commands a high-`Bandwidth` Netrunner to live-patch an infected ally or rogue emitter machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchFirmwareCmd {
    pub netrunner: EntityId,
    pub target: EntityId,
}

impl SliceContractCommand for PatchFirmwareCmd {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/patch-firmware@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:firmware/patch-firmware@0.1.0|netrunner,target");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.netrunner);
        write_entity(&mut out, self.target);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let netrunner = r.read_entity()?;
        let target = r.read_entity()?;
        r.finish()?;
        Ok(Self { netrunner, target })
    }
}

/// Commands a high-`Bandwidth` Netrunner to temporarily overclock a friendly pawn's chrome
/// (`+Tempo` at a timed `-Stability` heat cost).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverclockChromeCmd {
    pub netrunner: EntityId,
    pub target: EntityId,
    pub duration_ticks: Option<u32>,
}

impl SliceContractCommand for OverclockChromeCmd {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/overclock-chrome@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:firmware/overclock-chrome@0.1.0|netrunner,target,duration");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        write_entity(&mut out, self.netrunner);
        write_entity(&mut out, self.target);
        write_opt_u32(&mut out, self.duration_ticks);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let netrunner = r.read_entity()?;
        let target = r.read_entity()?;
        let duration_ticks = r.read_opt_u32()?;
        r.finish()?;
        Ok(Self {
            netrunner,
            target,
            duration_ticks,
        })
    }
}

/// Selects a specific entity to highlight in the `SIGNAL / FIRMWARE` HUD summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectFirmwareTargetCmd {
    pub target: Option<EntityId>,
}

impl SliceContractCommand for SelectFirmwareTargetCmd {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/select-target@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:firmware/select-target@0.1.0|target");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9);
        write_opt_entity(&mut out, self.target);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let target = r.read_opt_entity()?;
        r.finish()?;
        Ok(Self { target })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlindCmd {
    pub netrunner: EntityId,
    pub target: EntityId,
}
impl SliceContractCommand for BlindCmd {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/blind@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:firmware/blind@0.1.0|netrunner,target");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.netrunner);
        write_entity(&mut out, self.target);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let netrunner = r.read_entity()?;
        let target = r.read_entity()?;
        r.finish()?;
        Ok(Self { netrunner, target })
    }
}

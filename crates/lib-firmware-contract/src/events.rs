//! Tier 4 typed contract events emitted by `slice-firmware`.

use chromaturm_slice_sdk::{CodecError, EntityId, SliceContractEvent, fnv1a_64_str};

use crate::codec::{ByteReader, write_entity, write_f32, write_opt_entity};
use crate::types::{FirmwareActionRejectReason, FirmwareStrain};

/// Emitted when an entity catches a rogue firmware strain from an emitter or secondary repeater.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareInfectedEvent {
    pub target: EntityId,
    pub strain: FirmwareStrain,
    pub source_emitter: Option<EntityId>,
    pub severity: u8,
    pub via_repeater: bool,
}

impl SliceContractEvent for FirmwareInfectedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/infected@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:firmware/infected@0.1.0|target,strain,source,severity,repeater");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20);
        write_entity(&mut out, self.target);
        out.push(self.strain.as_u8());
        write_opt_entity(&mut out, self.source_emitter);
        out.push(self.severity);
        out.push(u8::from(self.via_repeater));
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let target = r.read_entity()?;
        let strain = FirmwareStrain::from_u8(r.read_u8()?)?;
        let source_emitter = r.read_opt_entity()?;
        let severity = r.read_u8()?;
        let via_repeater = r.read_bool()?;
        r.finish()?;
        Ok(Self {
            target,
            strain,
            source_emitter,
            severity,
            via_repeater,
        })
    }
}

/// Emitted periodically when an infected entity suffers an involuntary chrome twitch / glitch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChromeGlitchEvent {
    pub entity: EntityId,
    pub strain: FirmwareStrain,
    pub stability_drain: f32,
    pub tick: u64,
}

impl SliceContractEvent for ChromeGlitchEvent {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/chrome-glitch@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:firmware/chrome-glitch@0.1.0|entity,strain,drain,tick");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        write_entity(&mut out, self.entity);
        out.push(self.strain.as_u8());
        write_f32(&mut out, self.stability_drain);
        out.extend_from_slice(&self.tick.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let entity = r.read_entity()?;
        let strain = FirmwareStrain::from_u8(r.read_u8()?)?;
        let stability_drain = r.read_finite_f32()?;
        let tick = r.read_u64()?;
        r.finish()?;
        Ok(Self {
            entity,
            strain,
            stability_drain,
            tick,
        })
    }
}

/// Emitted when a Netrunner successfully live-patches an infected entity or rogue emitter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwarePatchedEvent {
    pub netrunner: EntityId,
    pub target: EntityId,
    pub cleared_strain: FirmwareStrain,
    pub immunity_until_tick: u64,
}

impl SliceContractEvent for FirmwarePatchedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/patched@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:firmware/patched@0.1.0|netrunner,target,strain,immunity_until");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(25);
        write_entity(&mut out, self.netrunner);
        write_entity(&mut out, self.target);
        out.push(self.cleared_strain.as_u8());
        out.extend_from_slice(&self.immunity_until_tick.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let netrunner = r.read_entity()?;
        let target = r.read_entity()?;
        let cleared_strain = FirmwareStrain::from_u8(r.read_u8()?)?;
        let immunity_until_tick = r.read_u64()?;
        r.finish()?;
        Ok(Self {
            netrunner,
            target,
            cleared_strain,
            immunity_until_tick,
        })
    }
}

/// Emitted when a Netrunner applies a timed friendly chrome overclock (`+Tempo` / `-Stability`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChromeOverclockedEvent {
    pub netrunner: EntityId,
    pub target: EntityId,
    pub tempo_bonus: f32,
    pub stability_cost: f32,
    pub expires_tick: u64,
}

impl SliceContractEvent for ChromeOverclockedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/chrome-overclocked@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:firmware/chrome-overclocked@0.1.0|netrunner,target,tempo,stab,expires",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        write_entity(&mut out, self.netrunner);
        write_entity(&mut out, self.target);
        write_f32(&mut out, self.tempo_bonus);
        write_f32(&mut out, self.stability_cost);
        out.extend_from_slice(&self.expires_tick.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let netrunner = r.read_entity()?;
        let target = r.read_entity()?;
        let tempo_bonus = r.read_finite_f32()?;
        let stability_cost = r.read_finite_f32()?;
        let expires_tick = r.read_u64()?;
        r.finish()?;
        Ok(Self {
            netrunner,
            target,
            tempo_bonus,
            stability_cost,
            expires_tick,
        })
    }
}

/// Emitted when a timed friendly chrome overclock expires and its stat modifiers are cleaned up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChromeOverclockExpiredEvent {
    pub target: EntityId,
    pub tick: u64,
}

impl SliceContractEvent for ChromeOverclockExpiredEvent {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/chrome-overclock-expired@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:firmware/chrome-overclock-expired@0.1.0|target,tick");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        write_entity(&mut out, self.target);
        out.extend_from_slice(&self.tick.to_le_bytes());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let target = r.read_entity()?;
        let tick = r.read_u64()?;
        r.finish()?;
        Ok(Self { target, tick })
    }
}

/// Emitted when a firmware command is safely rejected by validation guards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareActionRejectedEvent {
    pub actor: EntityId,
    pub target: EntityId,
    pub reason: FirmwareActionRejectReason,
}

impl SliceContractEvent for FirmwareActionRejectedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:firmware/action-rejected@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:firmware/action-rejected@0.1.0|actor,target,reason");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(17);
        write_entity(&mut out, self.actor);
        write_entity(&mut out, self.target);
        out.push(self.reason.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let actor = r.read_entity()?;
        let target = r.read_entity()?;
        let reason = FirmwareActionRejectReason::from_u8(r.read_u8()?)?;
        r.finish()?;
        Ok(Self {
            actor,
            target,
            reason,
        })
    }
}

//! Tier 3 read-only `TypedStore` snapshots for `lib-firmware-contract`.

use chromaturm_slice_sdk::{CodecError, EntityId, SchemaTyped, fnv1a_64_str};

use crate::codec::{ByteReader, MAX_VEC_LEN, write_entity, write_opt_entity};
use crate::types::{ActiveInfection, ActiveOverclock, StrainImmunity};

/// Per-entity Tier 3 read-only firmware state published at [`crate::entity_firmware_state_key`].
#[derive(Debug, Clone, PartialEq)]
pub struct EntityFirmwareSnapshot {
    pub entity: EntityId,
    pub infection: Option<ActiveInfection>,
    pub overclock: Option<ActiveOverclock>,
    pub immunities: Vec<StrainImmunity>,
    pub total_glitches: u32,
    pub total_patches_received: u32,
    pub faceplate_corrupted: bool,
}

impl SchemaTyped for EntityFirmwareSnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:firmware/entity-snapshot@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:firmware/entity-snapshot@0.1.0|entity,inf,oc,imm,glitches,patches,fp",
    );

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96);
        write_entity(&mut out, self.entity);
        match self.infection {
            Some(inf) => {
                out.push(1);
                inf.encode_into(&mut out);
            }
            None => out.push(0),
        }
        match self.overclock {
            Some(oc) => {
                out.push(1);
                oc.encode_into(&mut out);
            }
            None => out.push(0),
        }
        let len = u32::try_from(self.immunities.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for imm in self.immunities.iter().take(MAX_VEC_LEN) {
            imm.encode_into(&mut out);
        }
        out.extend_from_slice(&self.total_glitches.to_le_bytes());
        out.extend_from_slice(&self.total_patches_received.to_le_bytes());
        out.push(u8::from(self.faceplate_corrupted));
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let entity = r.read_entity()?;
        let infection = if r.read_bool()? {
            Some(ActiveInfection::decode_from(&mut r)?)
        } else {
            None
        };
        let overclock = if r.read_bool()? {
            Some(ActiveOverclock::decode_from(&mut r)?)
        } else {
            None
        };
        let len = r.read_len(MAX_VEC_LEN)?;
        let mut immunities = Vec::with_capacity(len);
        for _ in 0..len {
            immunities.push(StrainImmunity::decode_from(&mut r)?);
        }
        let total_glitches = r.read_u32()?;
        let total_patches_received = r.read_u32()?;
        let faceplate_corrupted = r.read_bool()?;
        r.finish()?;
        Ok(Self {
            entity,
            infection,
            overclock,
            immunities,
            total_glitches,
            total_patches_received,
            faceplate_corrupted,
        })
    }
}

/// Global Tier 3 summary snapshot published at [`crate::FIRMWARE_SUMMARY_KEY`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FirmwareSummarySnapshot {
    pub active_emitters: u32,
    pub infected_entities: u32,
    pub active_overclocks: u32,
    pub total_infections: u32,
    pub total_glitches: u32,
    pub total_patches: u32,
    pub total_overclocks: u32,
    pub megacorp_emitters_seeded: u32,
    pub focused_entity: Option<EntityId>,
    pub focused_infection: Option<ActiveInfection>,
    pub focused_overclock: Option<ActiveOverclock>,
    pub focused_immunity_count: u32,
    pub focused_firewall_score: u8,
}

impl SchemaTyped for FirmwareSummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:firmware/summary-snapshot@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:firmware/summary-snapshot@0.1.0|counts,totals,corp,focus,inf,oc,imm,fw",
    );

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(128);
        out.extend_from_slice(&self.active_emitters.to_le_bytes());
        out.extend_from_slice(&self.infected_entities.to_le_bytes());
        out.extend_from_slice(&self.active_overclocks.to_le_bytes());
        out.extend_from_slice(&self.total_infections.to_le_bytes());
        out.extend_from_slice(&self.total_glitches.to_le_bytes());
        out.extend_from_slice(&self.total_patches.to_le_bytes());
        out.extend_from_slice(&self.total_overclocks.to_le_bytes());
        out.extend_from_slice(&self.megacorp_emitters_seeded.to_le_bytes());
        write_opt_entity(&mut out, self.focused_entity);
        match self.focused_infection {
            Some(inf) => {
                out.push(1);
                inf.encode_into(&mut out);
            }
            None => out.push(0),
        }
        match self.focused_overclock {
            Some(oc) => {
                out.push(1);
                oc.encode_into(&mut out);
            }
            None => out.push(0),
        }
        out.extend_from_slice(&self.focused_immunity_count.to_le_bytes());
        out.push(self.focused_firewall_score);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let active_emitters = r.read_u32()?;
        let infected_entities = r.read_u32()?;
        let active_overclocks = r.read_u32()?;
        let total_infections = r.read_u32()?;
        let total_glitches = r.read_u32()?;
        let total_patches = r.read_u32()?;
        let total_overclocks = r.read_u32()?;
        let megacorp_emitters_seeded = r.read_u32()?;
        let focused_entity = r.read_opt_entity()?;
        let focused_infection = if r.read_bool()? {
            Some(ActiveInfection::decode_from(&mut r)?)
        } else {
            None
        };
        let focused_overclock = if r.read_bool()? {
            Some(ActiveOverclock::decode_from(&mut r)?)
        } else {
            None
        };
        let focused_immunity_count = r.read_u32()?;
        let focused_firewall_score = r.read_u8()?;
        r.finish()?;
        Ok(Self {
            active_emitters,
            infected_entities,
            active_overclocks,
            total_infections,
            total_glitches,
            total_patches,
            total_overclocks,
            megacorp_emitters_seeded,
            focused_entity,
            focused_infection,
            focused_overclock,
            focused_immunity_count,
            focused_firewall_score,
        })
    }
}

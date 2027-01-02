//! Tier 3 `TypedStore` summary snapshot published by `slice-story`.

use chromaturm_slice_sdk::{CodecError, SchemaTyped};

use crate::codec::{ByteReader, write_u32};
use crate::shuttle::ShuttleRecordSnapshot;
use crate::types::{
    FabricationVatSnapshot, FactionEcologySnapshot, MAX_ECOLOGY_RECORDS_IN_SNAPSHOT,
    MAX_SHUTTLES_IN_SNAPSHOT, MAX_VATS_IN_SNAPSHOT, RecallProtocolSnapshot, StoryAct,
    StoryResolution,
};

/// Tier 3 `TypedStore` summary snapshot published by `slice-story` at [`crate::STORY_SUMMARY_KEY`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StorySummarySnapshot {
    pub act: StoryAct,
    pub resolution: StoryResolution,
    pub world_generation_index: u32,
    pub root_keys_extracted: u32,
    pub broadcast_spire_built: bool,
    pub root_patch_transmitted: bool,
    pub synthetic_printing_extinct: bool,
    pub total_fabricated: u32,
    pub total_deserters: u32,
    pub total_proxy_wars: u32,
    pub total_excess_burned: u32,
    pub recall: RecallProtocolSnapshot,
    pub vats: Vec<FabricationVatSnapshot>,
    pub factions: Vec<FactionEcologySnapshot>,
    pub shuttles: Vec<ShuttleRecordSnapshot>,
}

impl StorySummarySnapshot {
    pub fn discovered_vat_count(&self) -> usize {
        self.vats.iter().filter(|v| v.discovered).count()
    }

    pub fn active_megacorp_vat_count(&self) -> usize {
        self.vats
            .iter()
            .filter(|v| v.owner == crate::VatOwnerKind::Megacorp && !v.destroyed)
            .count()
    }

    pub fn active_player_vat_count(&self) -> usize {
        self.vats
            .iter()
            .filter(|v| v.owner == crate::VatOwnerKind::PlayerEnclave && !v.destroyed)
            .count()
    }
}

impl SchemaTyped for StorySummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:story/StorySummarySnapshot@0.1.0";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(self.act.as_u8());
        out.push(self.resolution.as_u8());
        write_u32(&mut out, self.world_generation_index);
        write_u32(&mut out, self.root_keys_extracted);
        out.push(u8::from(self.broadcast_spire_built));
        out.push(u8::from(self.root_patch_transmitted));
        out.push(u8::from(self.synthetic_printing_extinct));
        write_u32(&mut out, self.total_fabricated);
        write_u32(&mut out, self.total_deserters);
        write_u32(&mut out, self.total_proxy_wars);
        write_u32(&mut out, self.total_excess_burned);
        self.recall.encode_into(&mut out);

        let v_len = self.vats.len().min(MAX_VATS_IN_SNAPSHOT);
        write_u32(&mut out, v_len as u32);
        for v in self.vats.iter().take(v_len) {
            v.encode_into(&mut out);
        }

        let f_len = self.factions.len().min(MAX_ECOLOGY_RECORDS_IN_SNAPSHOT);
        write_u32(&mut out, f_len as u32);
        for f in self.factions.iter().take(f_len) {
            f.encode_into(&mut out);
        }

        let s_len = self.shuttles.len().min(MAX_SHUTTLES_IN_SNAPSHOT);
        write_u32(&mut out, s_len as u32);
        for s in self.shuttles.iter().take(s_len) {
            s.encode_into(&mut out);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let act = StoryAct::from_u8(r.read_u8()?)?;
        let resolution = StoryResolution::from_u8(r.read_u8()?)?;
        let world_generation_index = r.read_u32()?;
        let root_keys_extracted = r.read_u32()?;
        let broadcast_spire_built = r.read_bool()?;
        let root_patch_transmitted = r.read_bool()?;
        let synthetic_printing_extinct = r.read_bool()?;
        let total_fabricated = r.read_u32()?;
        let total_deserters = r.read_u32()?;
        let total_proxy_wars = r.read_u32()?;
        let total_excess_burned = r.read_u32()?;
        let recall = RecallProtocolSnapshot::decode_from(&mut r)?;

        let v_len = r.read_u32()? as usize;
        if v_len > MAX_VATS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue("vats exceed snapshot cap"));
        }
        let mut vats = Vec::with_capacity(v_len);
        for _ in 0..v_len {
            vats.push(FabricationVatSnapshot::decode_from(&mut r)?);
        }

        let f_len = r.read_u32()? as usize;
        if f_len > MAX_ECOLOGY_RECORDS_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue("factions exceed snapshot cap"));
        }
        let mut factions = Vec::with_capacity(f_len);
        for _ in 0..f_len {
            factions.push(FactionEcologySnapshot::decode_from(&mut r)?);
        }

        let s_len = r.read_u32()? as usize;
        if s_len > MAX_SHUTTLES_IN_SNAPSHOT {
            return Err(CodecError::InvalidValue("shuttles exceed snapshot cap"));
        }
        let mut shuttles = Vec::with_capacity(s_len);
        for _ in 0..s_len {
            shuttles.push(ShuttleRecordSnapshot::decode_from(&mut r)?);
        }

        r.finish()?;
        Ok(Self {
            act,
            resolution,
            world_generation_index,
            root_keys_extracted,
            broadcast_spire_built,
            root_patch_transmitted,
            synthetic_printing_extinct,
            total_fabricated,
            total_deserters,
            total_proxy_wars,
            total_excess_burned,
            recall,
            vats,
            factions,
            shuttles,
        })
    }
}

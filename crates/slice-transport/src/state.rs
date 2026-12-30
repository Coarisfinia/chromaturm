use std::collections::BTreeMap;

use chromaturm_slice_sdk::{SliceError, Snapshot};
use lib_transport_contract::{MAX_TRANSPORT_SHAFTS, TransportNetworkSnapshot, TransportShaftDesc};

pub(crate) const SNAPSHOT_VERSION: u32 = 1;

/// Tier 2 slice-owned state for `slice-transport`.
#[derive(Debug, Default)]
pub struct TransportSlice {
    pub(crate) shafts: BTreeMap<u32, TransportShaftDesc>,
    pub(crate) dirty: bool,
}

impl TransportSlice {
    pub fn new() -> Self {
        Self {
            shafts: BTreeMap::new(),
            dirty: true,
        }
    }

    pub fn shaft(&self, shaft_id: u32) -> Option<&TransportShaftDesc> {
        self.shafts.get(&shaft_id)
    }

    pub fn shaft_count(&self) -> usize {
        self.shafts.len()
    }

    pub fn network_snapshot(&self) -> TransportNetworkSnapshot {
        TransportNetworkSnapshot {
            shafts: self.shafts.values().copied().collect(),
        }
    }

    pub(crate) fn save_state(&self) -> Result<Snapshot, SliceError> {
        let count = u32::try_from(self.shafts.len())
            .map_err(|_| SliceError::new("too many transport shafts for snapshot"))?;
        let mut bytes = Vec::with_capacity(4 + self.shafts.len() * TransportShaftDesc::ENCODED_LEN);
        bytes.extend_from_slice(&count.to_le_bytes());
        for shaft in self.shafts.values() {
            shaft.encode_into(&mut bytes);
        }
        Ok(Snapshot::new(SNAPSHOT_VERSION, bytes))
    }

    pub(crate) fn load_state(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-transport snapshot version {}",
                snapshot.schema_version
            )));
        }
        let buf = snapshot.payload.as_slice();
        if buf.len() < 4 {
            return Err(SliceError::new("truncated slice-transport snapshot"));
        }
        let count = u32::from_le_bytes(buf[0..4].try_into().expect("4")) as usize;
        if count > MAX_TRANSPORT_SHAFTS {
            return Err(SliceError::new(
                "slice-transport snapshot shaft count exceeds MAX_TRANSPORT_SHAFTS",
            ));
        }
        let expected = count
            .checked_mul(TransportShaftDesc::ENCODED_LEN)
            .and_then(|n| n.checked_add(4))
            .ok_or_else(|| SliceError::new("slice-transport snapshot length overflow"))?;
        if buf.len() != expected {
            return Err(SliceError::new("corrupt slice-transport snapshot length"));
        }
        let mut shafts = BTreeMap::new();
        for i in 0..count {
            let offset = 4 + i * TransportShaftDesc::ENCODED_LEN;
            let shaft = TransportShaftDesc::decode_from(
                &buf[offset..offset + TransportShaftDesc::ENCODED_LEN],
            )
            .map_err(|err| SliceError::new(format!("corrupt shaft in snapshot: {err}")))?;
            shafts.insert(shaft.shaft_id, shaft);
        }
        self.shafts = shafts;
        self.dirty = true;
        Ok(())
    }
}

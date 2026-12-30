//! Authoritative slice state and deterministic binary snapshot codec for `slice-anatomy`.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot};
use lib_stat_contract::ByteReader;

const SNAPSHOT_VERSION: u32 = 1;
const MAX_SNAPSHOT_ENTITIES: usize = 65_536;

/// Last-applied aggregate anatomy bonuses on a single pawn (used to avoid redundant bus commands).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AppliedAnatomyBonuses {
    pub tempo: f32,
    pub bandwidth: f32,
    pub stability: f32,
}

impl AppliedAnatomyBonuses {
    pub fn approx_eq(self, other: Self) -> bool {
        (self.tempo - other.tempo).abs() <= 1e-4
            && (self.bandwidth - other.bandwidth).abs() <= 1e-4
            && (self.stability - other.stability).abs() <= 1e-4
    }
}

/// Hierarchical pawn anatomy vertical slice (`slice-anatomy`).
#[derive(Debug, Default)]
pub struct AnatomySlice {
    pub(crate) registered: bool,
    pub(crate) pending_unregister: bool,
    pub(crate) applied: BTreeMap<EntityId, AppliedAnatomyBonuses>,
    pub(crate) last_emitted_ui_hash: Option<u64>,
    pub(crate) last_focused_pawn: Option<EntityId>,
}

impl AnatomySlice {
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests clean stat & modifier unregistration on the next simulation tick.
    pub fn request_unregister(&mut self) {
        self.pending_unregister = true;
    }

    /// Returns the last-applied aggregate anatomy bonuses for `pawn`, if tracked.
    pub fn applied_bonuses(&self, pawn: EntityId) -> Option<AppliedAnatomyBonuses> {
        self.applied.get(&pawn).copied()
    }

    pub(crate) fn save_snapshot(&self) -> Result<Snapshot, SliceError> {
        let count = u32::try_from(self.applied.len())
            .map_err(|_| SliceError::new("slice-anatomy entity count overflow"))?;
        let mut out = Vec::with_capacity(6 + self.applied.len() * 20);
        out.push(u8::from(self.registered));
        out.push(u8::from(self.pending_unregister));
        out.extend_from_slice(&count.to_le_bytes());
        for (&entity, bonuses) in &self.applied {
            out.extend_from_slice(&entity.to_u64().to_le_bytes());
            out.extend_from_slice(&bonuses.tempo.to_le_bytes());
            out.extend_from_slice(&bonuses.bandwidth.to_le_bytes());
            out.extend_from_slice(&bonuses.stability.to_le_bytes());
        }
        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    pub(crate) fn load_snapshot(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-anatomy snapshot version {}",
                snapshot.schema_version
            )));
        }
        let mut reader = ByteReader::new(&snapshot.payload);
        let _registered = reader
            .read_u8()
            .map_err(|e| SliceError::new(format!("corrupt registered flag: {e}")))?;
        let pending_unregister = reader
            .read_u8()
            .map_err(|e| SliceError::new(format!("corrupt pending_unregister flag: {e}")))?
            != 0;
        let count = reader
            .read_u32()
            .map_err(|e| SliceError::new(format!("corrupt applied entity count: {e}")))?
            as usize;
        if count > MAX_SNAPSHOT_ENTITIES {
            return Err(SliceError::new(
                "slice-anatomy snapshot count exceeds limit",
            ));
        }
        let mut applied = BTreeMap::new();
        for _ in 0..count {
            let entity = reader
                .read_entity()
                .map_err(|e| SliceError::new(format!("corrupt entity id: {e}")))?;
            let tempo = reader
                .read_finite_f32()
                .map_err(|e| SliceError::new(format!("corrupt tempo bonus: {e}")))?;
            let bandwidth = reader
                .read_finite_f32()
                .map_err(|e| SliceError::new(format!("corrupt bandwidth bonus: {e}")))?;
            let stability = reader
                .read_finite_f32()
                .map_err(|e| SliceError::new(format!("corrupt stability bonus: {e}")))?;
            applied.insert(
                entity,
                AppliedAnatomyBonuses {
                    tempo,
                    bandwidth,
                    stability,
                },
            );
        }
        reader
            .finish()
            .map_err(|e| SliceError::new(format!("trailing bytes in snapshot: {e}")))?;

        // Re-register definitions & re-emit UI cleanly after load.
        self.registered = false;
        self.pending_unregister = pending_unregister;
        self.applied = applied;
        self.last_emitted_ui_hash = None;
        self.last_focused_pawn = None;
        Ok(())
    }
}

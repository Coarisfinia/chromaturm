//! Deterministic slice-owned state and lossless `save()`/`load()` snapshot codec
//! for `slice-pawn-identity`.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot};
use lib_identity_contract::{
    CalloutDisplayMode, PawnIdentitySnapshot, PawnIdentitySummarySnapshot, RolePipDef,
    default_role_pips,
};
use lib_render_desc::FaceplateLineage;
use serde::{Deserialize, Serialize};

const SAVE_VERSION: u32 = 1;

/// Slice-owned state for `slice-pawn-identity`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PawnIdentitySlice {
    pub(crate) seed: u64,
    pub(crate) next_crew_slot: usize,
    pub(crate) callout_mode: CalloutDisplayMode,
    pub(crate) identities: BTreeMap<EntityId, PawnIdentitySnapshot>,
    pub(crate) role_pips: Vec<RolePipDef>,
    pub(crate) recipe_registered: bool,
    #[serde(skip)]
    pub(crate) bootstrapped: bool,
    #[serde(skip)]
    pub(crate) initial_flush: BTreeSet<EntityId>,
    #[serde(skip)]
    pub(crate) dirty_entities: BTreeSet<EntityId>,
    #[serde(skip)]
    pub(crate) last_focused_pawn: Option<EntityId>,
    #[serde(skip)]
    pub(crate) last_panel_hash: u64,
    #[serde(skip)]
    pub(crate) last_callout_hash: u64,
    #[serde(skip)]
    pub(crate) last_summary_hash: u64,
}

impl Default for PawnIdentitySlice {
    fn default() -> Self {
        Self::new(0xC0DE_0068)
    }
}

impl PawnIdentitySlice {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            next_crew_slot: 0,
            callout_mode: CalloutDisplayMode::Auto,
            identities: BTreeMap::new(),
            role_pips: default_role_pips(),
            recipe_registered: false,
            bootstrapped: false,
            initial_flush: BTreeSet::new(),
            dirty_entities: BTreeSet::new(),
            last_focused_pawn: None,
            last_panel_hash: 0,
            last_callout_hash: 0,
            last_summary_hash: 0,
        }
    }

    pub fn identity(&self, entity: EntityId) -> Option<&PawnIdentitySnapshot> {
        self.identities.get(&entity)
    }

    pub fn callout_mode(&self) -> CalloutDisplayMode {
        self.callout_mode
    }

    pub(crate) fn build_summary(&self) -> PawnIdentitySummarySnapshot {
        let mut megacorp = 0u32;
        let mut consumer = 0u32;
        let mut workshop = 0u32;
        for id in self.identities.values() {
            match id.lineage {
                FaceplateLineage::MegacorpVat => megacorp += 1,
                FaceplateLineage::ConsumerStreet => consumer += 1,
                FaceplateLineage::WorkshopDiy => workshop += 1,
            }
        }
        PawnIdentitySummarySnapshot {
            tracked_pawns: self.identities.len() as u32,
            megacorp_vat_faceplates: megacorp,
            consumer_street_faceplates: consumer,
            workshop_faceplates: workshop,
            callout_mode: self.callout_mode,
        }
    }

    pub(crate) fn save_snapshot(&self) -> Result<Snapshot, SliceError> {
        let payload = postcard::to_allocvec(self)
            .map_err(|e| SliceError::new(format!("identity save: {e}")))?;
        Ok(Snapshot::new(SAVE_VERSION, payload))
    }

    pub(crate) fn load_snapshot(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SAVE_VERSION {
            return Err(SliceError::new(format!(
                "unsupported identity snapshot version {}",
                snapshot.schema_version
            )));
        }
        let (mut loaded, tail) = postcard::take_from_bytes::<Self>(&snapshot.payload)
            .map_err(|e| SliceError::new(format!("identity load: {e}")))?;
        if !tail.is_empty() {
            return Err(SliceError::new("trailing bytes in identity snapshot"));
        }
        loaded.dirty_entities = loaded.identities.keys().copied().collect();
        loaded.last_panel_hash = 0;
        loaded.last_callout_hash = 0;
        loaded.last_summary_hash = 0;
        *self = loaded;
        Ok(())
    }
}

use chromaturm_slice_sdk::{EntityId, Vec3};
use lib_combat_contract::{Order, Stance, Target};
use lib_ui_contract::viewport::SignalArc;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Mission {
    pub squad: BTreeSet<EntityId>,
    pub target: Target,
    pub order: Order,
    pub raid: bool,
    pub requested: Option<EntityId>,
    pub posts: BTreeMap<EntityId, Vec3>,
    pub versions: BTreeMap<EntityId, u64>,
    pub next: u64,
}
#[derive(Default, Debug, Serialize, Deserialize)]
pub struct CombatSlice {
    pub(crate) selected: BTreeSet<EntityId>,
    pub(crate) stance: BTreeMap<EntityId, Stance>,
    pub(crate) context: Option<(Target, Vec3)>,
    pub(crate) missions: Vec<Mission>,
    pub(crate) disabled: BTreeSet<EntityId>,
    pub(crate) blind: BTreeMap<EntityId, u64>,
    pub(crate) faction: BTreeMap<EntityId, u64>,
    pub(crate) signals: Vec<(u64, SignalArc)>,
    pub(crate) alert: Option<(EntityId, usize, String)>,
    pub(crate) seed: u64,
    pub(crate) hashes: [u64; 2],
    pub(crate) initialized: bool,
    pub(crate) contacts: BTreeSet<EntityId>,
}
impl CombatSlice {
    pub fn selected(&self) -> &BTreeSet<EntityId> {
        &self.selected
    }
    pub fn stance(&self, id: EntityId) -> Stance {
        self.stance.get(&id).copied().unwrap_or_default()
    }
    pub fn disabled_pawn(&self, id: EntityId) -> bool {
        self.disabled.contains(&id)
    }
}

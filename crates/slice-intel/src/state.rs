use chromaturm_slice_sdk::*;
use lib_ui_contract::viewport::SignalArc;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap as Map, BTreeSet as Set};

#[derive(Default, Debug, Serialize, Deserialize)]
pub(crate) struct Zone {
    pub mesh: bool,
    pub jammer: bool,
    pub blackout: bool,
    pub policy: bool,
}
impl Zone {
    pub fn blocked(&self) -> bool {
        self.mesh || self.jammer && !self.blackout
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Call {
    pub started: u64,
    pub runner: Option<EntityId>,
    pub jam: bool,
    pub captive: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Response {
    pub ready: u64,
    pub squad: Vec<EntityId>,
    pub faction: u64,
    pub goal: Vec3,
    pub base: Option<u64>,
    pub ticket: u64,
    pub air: bool,
}
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct IntelSlice {
    pub(crate) faction: Map<EntityId, u64>,
    pub(crate) memory: Map<EntityId, u64>,
    pub(crate) observers: Set<EntityId>,
    pub(crate) positions: Map<EntityId, Vec3>,
    pub(crate) decks: Set<EntityId>,
    pub(crate) players: Set<EntityId>,
    pub(crate) witnesses: Map<EntityId, VoxelPos>,
    pub(crate) encounters: Map<VoxelPos, u64>,
    pub(crate) calls: Map<EntityId, Call>,
    pub(crate) contacts: Set<EntityId>,
    pub(crate) captive: Map<EntityId, VoxelPos>,
    pub(crate) muted: Set<EntityId>,
    pub(crate) devices: Map<EntityId, VoxelPos>,
    pub(crate) zones: Map<VoxelPos, Zone>,
    pub(crate) cameras: Map<EntityId, (u64, bool)>,
    pub(crate) wake: Set<(u64, EntityId)>,
    pub(crate) unpowered: Set<EntityId>,
    pub(crate) recorded: Set<EntityId>,
    pub(crate) jobs: Map<u64, EntityId>,
    pub(crate) responses: Vec<Response>,
    pub(crate) travelling: Map<EntityId, Journey>,
    pub(crate) reserved: Map<EntityId, u64>,
    pub(crate) pending: Set<EntityId>,
    pub(crate) tapped: Set<EntityId>,
    pub(crate) cleared: Set<EntityId>,
    pub(crate) lining: Map<VoxelPos, VoxelPos>,
    pub(crate) arcs: Vec<(u64, SignalArc)>,
    pub(crate) labels: Map<EntityId, (u64, String)>,
    pub(crate) context: Option<(Option<EntityId>, Vec3)>,
    pub(crate) seed: u64,
    pub(crate) serial: u64,
    pub(crate) revision: u64,
    pub(crate) hash: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Journey {
    pub faction: u64,
    pub target: Vec3,
    pub base: u64,
    pub vehicle: Option<u64>,
    pub expires: u64,
}

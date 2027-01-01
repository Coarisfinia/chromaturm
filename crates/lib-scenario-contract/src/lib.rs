//! Typed command scripts for the bundled scenarios.
use chromaturm_slice_sdk::{CoreCommand, EntityId, SliceContractCommand};
pub mod city;
pub mod hooks;
mod rooftop;
mod stress_200;
mod stress_200_voxels;
mod tower_25d;
mod tower_25d_street;
mod tower_25d_voxels;
pub use rooftop::roof;
pub use stress_200::stress;
pub use tower_25d::tower;
pub use tower_25d_street::{STREET_REVEAL_MAX, STREET_REVEAL_MIN, TOWER_EXIT_DOOR_POS};

/// Minimal interface for deterministic setup commands and ticking the scene.
pub trait ScenarioHost {
    fn enqueue_command(&mut self, command: CoreCommand);
    fn advance(&mut self);
    fn entity_ids(&self) -> Vec<EntityId>;
    fn dispatch_contract_command<C: SliceContractCommand>(&mut self, command: &C) {
        self.enqueue_command(CoreCommand::dispatch_contract(command));
    }
}

#[derive(Debug)]
pub struct Actors {
    pub vender: EntityId,
    pub runner_vending: EntityId,
    pub runner_rooftop: EntityId,
    pub neon_bed: EntityId,
    pub rooftop_kiosk: Option<EntityId>,
    pub exit_door: Option<EntityId>,
    pub selected_pawn: Option<EntityId>,
}

//! Deterministic witness, surveillance, and detention simulation.
use chromaturm_slice_sdk::*;
use lib_factions_contract::*;
use lib_intel_contract::*;
use lib_jobs_contract::*;
use lib_transit_contract::TransitPassengersDisembarkedEvent;
use lib_ui_contract::viewport::ViewportCmd;
mod sim;
mod state;
mod ui;
pub use state::IntelSlice;
pub const SLICE_ID: &str = "slice-intel";
impl Slice for IntelSlice {
    fn id(&self) -> &'static str {
        SLICE_ID
    }
    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_intel:salvaged_mesh",
                FallbackChain::builder().floor(CorePrimitive::ItemGeneric),
            )
            .with_tag("copper_mesh")
            .with_tag("salvage"),
            ElementRegistration::new(
                "slice_intel:jammer",
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            )
            .with_tag("signal_jammer")
            .with_tag("powered_electronic"),
            ElementRegistration::new(
                "slice_intel:camera",
                FallbackChain::builder().floor(CorePrimitive::PropStatic),
            )
            .with_tag("security_camera")
            .with_tag("megacorp"),
            ElementRegistration::new(
                "slice_intel:officer",
                FallbackChain::builder()
                    .prefer_tag("faction_npc")
                    .floor(CorePrimitive::ActorPawn),
            )
            .with_tag(TAG_ACTOR_PAWN)
            .with_tag("faction_npc")
            .with_tag("team_lead")
            .with_tag("humanoid")
            .with_tag("syndicate"),
        ]
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::EntityMoved,
            EventTopic::VoxelChanged,
        ]
    }
    fn contract_subscriptions(&self) -> &[ContractTopic] {
        const S: &[ContractTopic] = &[
            ContractTopic::of::<Incapacitated>(),
            ContractTopic::of::<lib_firmware_contract::FirmwarePatchedEvent>(),
            ContractTopic::of::<lib_inventory_contract::EntityLocationChangedEvent>(),
            ContractTopic::of::<GuardReserved>(),
            ContractTopic::of::<lib_transit_contract::TransitVehicleDispatchedEvent>(),
            ContractTopic::of::<lib_door_contract::DoorStateChangedEvent>(),
            ContractTopic::of::<RaidDispatchedEvent>(),
            ContractTopic::of::<NpcBoundaryCrossedEvent>(),
            ContractTopic::of::<TransitPassengersDisembarkedEvent>(),
            ContractTopic::of::<JobCompletedEvent>(),
            ContractTopic::of::<JobCancelledEvent>(),
            ContractTopic::of::<lib_firmware_contract::FirmwareInfectedEvent>(),
            ContractTopic::of::<lib_vending_contract::VendingHackCompletedEvent>(),
        ];
        S
    }
    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const C: &[ContractTopic] = &[
            ContractTopic::of_command::<IntelCmd>(),
            ContractTopic::of_command::<ViewportCmd>(),
        ];
        C
    }
    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        q: &dyn WorldQuery,
        s: &mut dyn RawTypedStore,
    ) -> TickOutput {
        self.run(tick, events, q, s)
    }
    fn save(&self) -> Result<Snapshot, SliceError> {
        postcard::to_allocvec(self)
            .map(|p| Snapshot::new(1, p))
            .map_err(|e| SliceError::new(e.to_string()))
    }
    fn load(&mut self, s: Snapshot) -> Result<(), SliceError> {
        let (next, tail) =
            postcard::take_from_bytes(&s.payload).map_err(|e| SliceError::new(e.to_string()))?;
        if s.schema_version != 1 || !tail.is_empty() {
            return Err(SliceError::new("invalid intel snapshot"));
        }
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests;

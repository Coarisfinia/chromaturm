//! Uniform [`Slice`] trait mirroring `slice-lifecycle` and `slice-tick` in `wit/core-protocol.wit`.

use core::fmt;

use crate::bus::{CoreEvent, EventTopic, TickOutput};
use crate::contract::ContractTopic;
use crate::fallback::ElementRegistration;
use crate::typed_key::RawTypedStore;
use crate::types::Snapshot;
use crate::world_query::WorldQuery;

/// Error returned by slice lifecycle hooks (`on_load`, `save`, `load`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceError(pub String);

impl SliceError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

impl fmt::Display for SliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SliceError {}

/// Uniform contract implemented by every Chromaturm vertical slice.
///
/// Whether executed in-process during Step 1 unit/integration tests or wrapped
/// behind a `wasm32-wasip3` WIT component adapter via Wasmtime, every slice
/// uses this exact tick-batched, strongly typed boundary.
pub trait Slice: Send + fmt::Debug {
    fn visuals(&self) -> lib_render_desc::Visuals {
        Default::default()
    }

    /// Canonical slice identifier (e.g. `"slice-needs"`, `"slice-faulty-vending"`).
    fn id(&self) -> &'static str;

    /// Typed event topics this slice subscribes to.
    /// The Thin Core filters each tick's events to only these topics before invoking `on_tick`.
    fn subscriptions(&self) -> &[EventTopic];

    /// Native hooks retain legacy polling. WASI guests opt in by subscribing
    /// to TickStarted, which gives them a nonempty initial batch every tick.
    fn poll_empty_tick(&self) -> bool {
        true
    }

    /// Trapped guests remain mounted for checkpoint recovery.
    fn disabled(&self) -> bool {
        false
    }

    /// Only isolated guest instances may run concurrently in a wave.
    fn independent_guest(&self) -> bool {
        false
    }

    /// Tier 4 slice-to-slice typed contract interfaces published by this slice.
    ///
    /// Declaring published contracts lets the Thin Core register and enforce each
    /// interface's canonical `schema_hash` at mount time.
    fn published_contracts(&self) -> &[ContractTopic] {
        &[]
    }

    /// Tier 4 slice-to-slice typed contract interfaces this slice subscribes to.
    ///
    /// The Thin Core routes matching `CoreEvent::Contract` envelopes only when both
    /// `interface_id` and `schema_hash` match exactly.
    fn contract_subscriptions(&self) -> &[ContractTopic] {
        &[]
    }

    /// Tier 4 typed slice command interfaces handled by this slice.
    ///
    /// When Shell UI or another slice emits [`crate::CoreCommand::DispatchContract`],
    /// the Thin Core validates `schema_hash` and routes matching
    /// [`crate::CoreEvent::ContractCommand`] envelopes to this slice.
    fn handled_contract_commands(&self) -> &[ContractTopic] {
        &[]
    }

    /// Manifest naming contributions installed alongside element registrations.
    fn naming_catalog(&self) -> crate::NamingCatalog {
        crate::NamingCatalog::default()
    }

    /// Content elements and fallback chains declared by this slice.
    fn registered_elements(&self) -> Vec<ElementRegistration> {
        Vec::new()
    }

    /// Invoked once when the slice is mounted at an atomic tick barrier.
    fn on_load(&mut self, _store: &mut dyn RawTypedStore) -> Result<(), SliceError> {
        Ok(())
    }

    /// Invoked when the slice is unmounted at an atomic tick barrier.
    fn on_unload(&mut self) {}

    /// Processes the entire filtered event batch for `tick` (or an intra-tick reactive sub-pass)
    /// in a single boundary crossing, with read-only [`WorldQuery`] access and a
    /// namespace-isolated, double-buffered [`RawTypedStore`].
    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput;

    /// Serializes slice-owned internal state (Tier 2) into a versioned [`Snapshot`].
    fn save(&self) -> Result<Snapshot, SliceError> {
        Ok(Snapshot::empty(1))
    }

    /// Restores slice-owned internal state (Tier 2) from a previously saved [`Snapshot`].
    fn load(&mut self, _snapshot: Snapshot) -> Result<(), SliceError> {
        Ok(())
    }

    /// Linear memory reported by the runtime limiter.
    fn linear_memory_bytes(&self) -> Option<u64> {
        None
    }

    /// Wasmtime fuel consumed by the most recent `on_tick` invocation.
    ///
    /// Returns `0` for native in-process slices; live WASI slices override this to
    /// report deterministic host-independent fuel consumption into `core-sim`'s
    /// [`TickWorkCounters`](https://docs.rs/).
    fn last_tick_fuel_consumed(&self) -> u64 {
        0
    }
}

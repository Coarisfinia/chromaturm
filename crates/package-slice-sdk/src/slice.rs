//! Uniform [`Slice`] trait mirroring `slice-lifecycle` and `slice-tick` in `wit/core-protocol.wit`.

use core::fmt;

use crate::bus::{CoreEvent, EventTopic, TickOutput};
use crate::fallback::ElementRegistration;
use crate::typed_key::RawTypedStore;
use crate::types::Snapshot;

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
    /// Canonical slice identifier (e.g. `"slice-needs"`, `"slice-faulty-vending"`).
    fn id(&self) -> &'static str;

    /// Typed event topics this slice subscribes to.
    /// The Thin Core filters each tick's events to only these topics before invoking `on_tick`.
    fn subscriptions(&self) -> &[EventTopic];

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

    /// Processes the entire filtered event batch for `tick` in a single boundary crossing.
    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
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
}

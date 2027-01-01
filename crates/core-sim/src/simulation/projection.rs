//! Display-only guests reuse the existing typed ABI in an isolated store.
//! They never join tick waves, produce gameplay commands, or enter saves.
use super::Simulation;
use chromaturm_slice_sdk::{
    ContractCommandEnvelope, CoreEvent, EmptyWorldQuery, SchemaTyped, StoreError, TypedKey,
    TypedStore, wasi_protocol::MOUNTED_ASSETS,
};
use std::collections::BTreeMap;

impl Simulation {
    pub(super) fn replace_assets(&mut self, id: &str, assets: BTreeMap<String, String>) {
        if let Some(mut old) = self.projectors.remove(id) {
            old.on_unload();
            self.active_scopes.remove(id);
            self.display.clear_owner(id);
        }
        self.assets.0.retain(|(owner, _), _| owner != id);
        for (path, text) in assets {
            self.assets.0.insert((id.into(), path), text);
        }
    }

    /// Projected summaries live separately from gameplay state.
    pub fn display_store(&self) -> &crate::InMemoryTypedStore {
        &self.display
    }

    /// Each projector reads the current value and can replace it by publishing
    /// the same type at the same slot number in its own namespace.
    pub fn project<V: SchemaTyped>(
        &mut self,
        key: TypedKey<V>,
        command: Option<&ContractCommandEnvelope>,
    ) -> Result<Option<V>, StoreError> {
        let Some(mut value) = self.store.get(key)? else {
            return Ok(None);
        };
        // Give each display pass its own WASI fuel and time ledger, even while paused.
        self.projection_frame = self.projection_frame.wrapping_add(1);
        self.display.set(MOUNTED_ASSETS, &self.assets)?;
        for guest in self.projectors.values_mut() {
            let id = guest.id();
            let output = TypedKey::<V>::new(id, key.id);
            self.display.remove(output)?;
            self.display.set(key, &value)?;
            let events = command
                .filter(|cmd| {
                    guest
                        .handled_contract_commands()
                        .iter()
                        .any(|topic| topic.matches_command_envelope(cmd))
                })
                .map(|cmd| CoreEvent::ContractCommand(cmd.clone()));
            guest.on_tick(
                self.projection_frame,
                events.as_slice(),
                &EmptyWorldQuery,
                &mut self.display.scoped(id),
            );
            if let Some(next) = self.display.get(output)? {
                value = next;
            }
        }
        Ok(Some(value))
    }
}

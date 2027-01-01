use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chromaturm_slice_sdk::wasi_protocol::{
    GuestToHost, HostToGuest, OwnedContractTopic, SliceWireMetadata, WIRE_PROTOCOL_VERSION,
};
use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, ElementRegistration, EventTopic, RawTypedStore, Slice, SliceError,
    Snapshot, TickOutput, WorldQuery,
};

use super::engine::WasmSliceEngineCtx;
use super::streams::intern_static_str;
use super::{DEFAULT_SOFT_TICK_WARNING_US, HostError};

/// Live WASI 0.3 (`wasm32-wasip3`) slice instance executing inside Wasmtime 52+.
///
/// Implements [`Slice`] uniformly so `Simulation::sim_tick()` runs real `.wasm`
/// components identically to native slices while enforcing fuel, epoch, memory,
/// and capability limits on every call.
pub struct WasmtimeSlice {
    id: &'static str,
    subscriptions: Vec<EventTopic>,
    published_contracts: Vec<ContractTopic>,
    contract_subscriptions: Vec<ContractTopic>,
    handled_contract_commands: Vec<ContractTopic>,
    registered_elements: Vec<ElementRegistration>,
    naming: chromaturm_slice_sdk::NamingCatalog,
    visuals: lib_render_desc::Visuals,
    ctx: Arc<WasmSliceEngineCtx>,
    pub(super) state: Mutex<WasmSliceRuntimeState>,
}

#[derive(Debug)]
pub(super) struct WasmSliceRuntimeState {
    snapshot: Snapshot,
    pub(super) last_fuel_consumed: u64,
    pub(super) total_fuel_consumed: u64,
    last_tick_duration: Duration,
    soft_overrun_warnings: u64,
    last_error: Option<HostError>,
    disabled: bool,
}

impl fmt::Debug for WasmtimeSlice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.state.lock().ok();
        f.debug_struct("WasmtimeSlice")
            .field("id", &self.id)
            .field("subscriptions", &self.subscriptions)
            .field("limits", &self.ctx.limits)
            .field("disabled", &state.as_ref().is_some_and(|s| s.disabled))
            .field(
                "last_fuel_consumed",
                &state.as_ref().map_or(0, |s| s.last_fuel_consumed),
            )
            .finish()
    }
}

impl WasmtimeSlice {
    pub(super) fn from_metadata(
        ctx: Arc<WasmSliceEngineCtx>,
        expected_slice_id: &str,
        mut meta: SliceWireMetadata,
        manifest: &crate::permissions::SliceManifest,
    ) -> Result<Self, HostError> {
        if meta.protocol_version != WIRE_PROTOCOL_VERSION {
            return Err(HostError::InstantiationFailed {
                slice_id: expected_slice_id.to_string(),
                reason: format!(
                    "unsupported WASI slice wire protocol version {} (expected {})",
                    meta.protocol_version, WIRE_PROTOCOL_VERSION
                ),
            });
        }
        if meta.id != expected_slice_id {
            return Err(HostError::InstantiationFailed {
                slice_id: expected_slice_id.to_string(),
                reason: format!(
                    "WASI guest reported mismatched slice id '{}' (expected '{}')",
                    meta.id, expected_slice_id
                ),
            });
        }
        let intern_topics = |list: Vec<OwnedContractTopic>| -> Vec<ContractTopic> {
            list.into_iter()
                .map(|c| ContractTopic::new(intern_static_str(&c.interface_id), c.schema_hash))
                .collect()
        };

        // Manifest tags take precedence in declaration order. Preserve guest-only elements.
        for element in &manifest.elements {
            let reg = element.to_element_registration();
            if let Some(old) = meta
                .registered_elements
                .iter_mut()
                .find(|e| e.element_id == reg.element_id)
            {
                old.tags = reg.tags;
            } else {
                meta.registered_elements.push(reg);
            }
        }
        Ok(Self {
            naming: manifest.naming_catalog(),
            id: intern_static_str(expected_slice_id),
            subscriptions: meta.subscriptions,
            published_contracts: intern_topics(meta.published_contracts),
            contract_subscriptions: intern_topics(meta.contract_subscriptions),
            handled_contract_commands: intern_topics(meta.handled_contract_commands),
            registered_elements: meta.registered_elements,
            visuals: lib_render_desc::Visuals::decode(&meta.visuals).map_err(|e| {
                HostError::InstantiationFailed {
                    slice_id: expected_slice_id.into(),
                    reason: format!("invalid visual descriptors: {e}"),
                }
            })?,
            ctx,
            state: Mutex::new(WasmSliceRuntimeState {
                snapshot: meta.initial_snapshot,
                last_fuel_consumed: 0,
                total_fuel_consumed: 0,
                last_tick_duration: Duration::ZERO,
                soft_overrun_warnings: 0,
                last_error: None,
                disabled: false,
            }),
        })
    }

    /// Fuel consumed by the most recent WASI invocation.
    pub fn last_fuel_consumed(&self) -> u64 {
        self.state.lock().map_or(0, |s| s.last_fuel_consumed)
    }

    /// Cumulative fuel consumed across all WASI invocations for this slice.
    pub fn total_fuel_consumed(&self) -> u64 {
        self.state.lock().map_or(0, |s| s.total_fuel_consumed)
    }

    /// Wall-clock duration of the most recent `on_tick` execution.
    pub fn last_tick_duration(&self) -> Duration {
        self.state
            .lock()
            .map_or(Duration::ZERO, |s| s.last_tick_duration)
    }

    /// Number of ticks that exceeded the Section 7.A `1.5 ms` soft-overrun warning threshold.
    pub fn soft_overrun_warnings(&self) -> u64 {
        self.state.lock().map_or(0, |s| s.soft_overrun_warnings)
    }

    /// Returns the most recent host trap/limit error if the slice tripped a guardrail.
    pub fn last_error(&self) -> Option<HostError> {
        self.state.lock().ok().and_then(|s| s.last_error.clone())
    }

    /// Returns `true` if the slice was auto-disabled after tripping a guardrail or execution fault.
    pub fn is_disabled(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.disabled)
    }

    /// Explicitly re-enables a previously auto-disabled slice and clears `last_error`.
    pub fn re_enable(&mut self) {
        let snapshot = match self.state.lock() {
            Ok(guard) if guard.disabled => guard.snapshot.clone(),
            _ => return,
        };
        // A trapped component cannot resume. Recreate its store before loading
        // the last completed checkpoint and keep it disabled on recovery failure.
        if let Ok(mut session) = self.ctx.session.lock() {
            *session = None;
        } else {
            return;
        }
        let restored = self.load(snapshot);
        if let Ok(mut guard) = self.state.lock() {
            match restored {
                Ok(()) => {
                    guard.disabled = false;
                    guard.last_error = None;
                }
                Err(e) => {
                    guard.last_error = Some(HostError::ExecutionFailed {
                        slice_id: self.id.into(),
                        reason: e.to_string(),
                    })
                }
            }
        }
    }

    /// Invokes the guest `on_tick` inside Wasmtime and returns a typed [`HostError`]
    /// on fuel exhaustion, epoch timeout, or memory limit violation.
    pub fn invoke_tick_checked(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> Result<TickOutput, HostError> {
        {
            let mut guard = self.state.lock().map_err(|_| HostError::ExecutionFailed {
                slice_id: self.id.to_string(),
                reason: "WasmtimeSlice state lock poisoned".to_string(),
            })?;
            if guard.disabled {
                guard.last_fuel_consumed = 0;
                return Err(guard.last_error.clone().unwrap_or_else(|| {
                    HostError::ExecutionFailed {
                        slice_id: self.id.to_string(),
                        reason: "slice is disabled after a previous resource trap".to_string(),
                    }
                }));
            }
        }

        let req = HostToGuest::OnTick {
            state_snapshot: Snapshot::empty(0),
            tick,
            events: events.to_vec(),
        };

        let rpc_res = self.ctx.execute_rpc(&req, Some(query), Some(store));

        match rpc_res {
            Ok((
                GuestToHost::OnTickResult {
                    output,
                    state_snapshot,
                },
                fuel,
                elapsed,
            )) => {
                if let Ok(mut guard) = self.state.lock() {
                    guard.snapshot = state_snapshot;
                    guard.last_fuel_consumed = fuel;
                    guard.total_fuel_consumed = guard.total_fuel_consumed.saturating_add(fuel);
                    guard.last_tick_duration = elapsed;
                    if elapsed > Duration::from_micros(DEFAULT_SOFT_TICK_WARNING_US) {
                        guard.soft_overrun_warnings = guard.soft_overrun_warnings.saturating_add(1);
                        eprintln!(
                            "[chromaturm:wasm-host] WARN slice '{}' tick {} exceeded 1.5 ms soft budget ({:.2} ms, fuel={})",
                            self.id,
                            tick,
                            elapsed.as_secs_f64() * 1_000.0,
                            fuel
                        );
                    }
                }
                Ok(output)
            }
            Ok((other, _, elapsed)) => {
                let err = HostError::ExecutionFailed {
                    slice_id: self.id.to_string(),
                    reason: format!("unexpected guest RPC response for OnTick: {other:?}"),
                };
                if let Ok(mut guard) = self.state.lock() {
                    guard.last_tick_duration = elapsed;
                    guard.last_error = Some(err.clone());
                    guard.disabled = true;
                }
                Err(err)
            }
            Err(err) => {
                if let Ok(mut guard) = self.state.lock() {
                    guard.last_error = Some(err.clone());
                    guard.disabled = true;
                }
                Err(err)
            }
        }
    }
}

impl Slice for WasmtimeSlice {
    fn visuals(&self) -> lib_render_desc::Visuals {
        self.visuals.clone()
    }

    fn id(&self) -> &'static str {
        self.id
    }

    fn disabled(&self) -> bool {
        self.is_disabled()
    }
    fn poll_empty_tick(&self) -> bool {
        false
    }
    fn independent_guest(&self) -> bool {
        let s = &self.ctx.scope;
        s.host_read_paths.is_empty()
            && s.host_write_paths.is_empty()
            && !s.allow_network_full
            && s.allowed_domains.is_empty()
    }
    fn subscriptions(&self) -> &[EventTopic] {
        &self.subscriptions
    }

    fn published_contracts(&self) -> &[ContractTopic] {
        &self.published_contracts
    }

    fn contract_subscriptions(&self) -> &[ContractTopic] {
        &self.contract_subscriptions
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        &self.handled_contract_commands
    }

    fn naming_catalog(&self) -> chromaturm_slice_sdk::NamingCatalog {
        self.naming.clone()
    }
    fn registered_elements(&self) -> Vec<ElementRegistration> {
        self.registered_elements.clone()
    }

    fn on_load(&mut self, store: &mut dyn RawTypedStore) -> Result<(), SliceError> {
        let req = HostToGuest::OnLoad {
            state_snapshot: Snapshot::empty(0),
        };
        let (resp, fuel, _) = self
            .ctx
            .execute_rpc(&req, None, Some(store))
            .map_err(|e| SliceError::new(e.to_string()))?;
        match resp {
            GuestToHost::OnLoadResult {
                result,
                state_snapshot,
            } => {
                if let Ok(mut guard) = self.state.lock() {
                    if result.is_ok() {
                        guard.snapshot = state_snapshot;
                    }
                    guard.last_fuel_consumed = fuel;
                    guard.total_fuel_consumed = guard.total_fuel_consumed.saturating_add(fuel);
                }
                result.map_err(SliceError::new)
            }
            other => Err(SliceError::new(format!(
                "unexpected guest response to OnLoad: {other:?}"
            ))),
        }
    }

    fn on_unload(&mut self) {
        if let Ok(guard) = self.state.lock() {
            let req = HostToGuest::OnUnload {
                state_snapshot: Snapshot::empty(0),
            };
            drop(guard);
            let _ = self.ctx.execute_rpc(&req, None, None);
        }
    }

    fn on_tick(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        // Section 7.A: hard trap + auto-disable on overrun or execution fault so a
        // misbehaving slice can never panic or hang the simulation tick loop.
        let was_disabled = self.is_disabled();
        match self.invoke_tick_checked(tick, events, query, store) {
            Ok(out) => out,
            Err(err) => {
                if !was_disabled {
                    eprintln!(
                        "[chromaturm:wasm-host] ERROR disabling slice '{}' after tick {} failure: {err}",
                        self.id, tick
                    );
                }
                TickOutput::new()
            }
        }
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let snapshot = self
            .state
            .lock()
            .map_err(|_| SliceError::new("WasmtimeSlice state lock poisoned"))?
            .snapshot
            .clone();
        Ok(snapshot)
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        let result = self.restore_checkpoint(snapshot);
        if let Err(err) = &result {
            // A rejected load may already have mutated guest memory. Never
            // continue from that state, even when the previous payload was empty.
            if let Ok(mut state) = self.state.lock() {
                state.disabled = true;
                state.last_error = Some(HostError::ExecutionFailed {
                    slice_id: self.id.into(),
                    reason: err.to_string(),
                });
            }
        }
        result
    }

    fn linear_memory_bytes(&self) -> Option<u64> {
        Some(self.ctx.linear_memory_bytes())
    }

    fn last_tick_fuel_consumed(&self) -> u64 {
        self.last_fuel_consumed()
    }
}

impl WasmtimeSlice {
    fn restore_checkpoint(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        let req = HostToGuest::Load {
            state_snapshot: Snapshot::empty(0),
            incoming: snapshot,
        };
        let (resp, fuel, _) = self
            .ctx
            .execute_rpc(&req, None, None)
            .map_err(|e| SliceError::new(e.to_string()))?;
        match resp {
            GuestToHost::LoadResult {
                result,
                state_snapshot,
            } => {
                if let Ok(mut guard) = self.state.lock() {
                    if result.is_ok() {
                        guard.snapshot = state_snapshot;
                    }
                    guard.last_fuel_consumed = fuel;
                    guard.total_fuel_consumed = guard.total_fuel_consumed.saturating_add(fuel);
                }
                result.map_err(SliceError::new)
            }
            other => Err(SliceError::new(format!(
                "unexpected guest response to Load: {other:?}"
            ))),
        }
    }
}

use std::sync::Arc;
use std::time::{Duration, Instant};

use chromaturm_slice_sdk::wasi_protocol::{
    GuestToHost, HostToGuest, StoreWireError, StoreWireResponse,
};
use chromaturm_slice_sdk::{EmptyWorldQuery, RawTypedStore, WorldQuery};
use wasmtime::component::ResourceTable;
use wasmtime::{Engine, Store};
use wasmtime_wasi::p3::bindings::CommandPre;

use super::bridge::{
    build_scoped_wasi_ctx, classify_wasmtime_error, dispatch_typed_store, dispatch_world_query,
    read_async_frame, write_async_frame,
};
use super::streams::{DuplexStdin, DuplexStdout, EpochTicker, WasmSliceStoreData};
use super::{
    HostError, RPC_PIPE_CAPACITY_BYTES, SliceResourceLimiter, SliceResourceLimits,
    WasiCapabilityScope,
};

/// Shared execution context for a compiled WASI 0.3 component.
pub(super) struct WasmSliceEngineCtx {
    pub(super) setup: Option<(std::sync::Weak<()>, SliceResourceLimits)>,
    pub(super) session: std::sync::Mutex<Option<Session>>,
    pub(super) engine: Engine,
    pub(super) runtime: Arc<tokio::runtime::Runtime>,
    pub(super) epoch_ticker: Arc<EpochTicker>,
    pub(super) command_pre: CommandPre<WasmSliceStoreData>,
    pub(super) scope: WasiCapabilityScope,
    pub(super) limits: SliceResourceLimits,
}

pub(super) struct Session {
    store: Store<WasmSliceStoreData>,
    usage: Option<(u64, u64, Duration)>,
    tx: tokio::io::DuplexStream,
    rx: tokio::io::DuplexStream,
}

impl WasmSliceEngineCtx {
    pub(super) fn linear_memory_bytes(&self) -> u64 {
        self.session
            .lock()
            .ok()
            .and_then(|s| {
                s.as_ref()
                    .map(|session| session.store.data().limiter.current_memory_bytes() as u64)
            })
            .unwrap_or_default()
    }
    pub(super) fn active_limits(&self) -> SliceResourceLimits {
        self.setup
            .as_ref()
            .filter(|(token, _)| token.strong_count() > 0)
            .map_or(self.limits, |(_, limits)| *limits)
    }

    pub(super) fn execute_rpc(
        &self,
        request: &HostToGuest,
        query: Option<&dyn WorldQuery>,
        mut typed_store: Option<&mut dyn RawTypedStore>,
    ) -> Result<(GuestToHost, u64, Duration), HostError> {
        let slice_id = self.scope.slice_id.clone();
        let limits = self.active_limits();

        let mut session = self
            .session
            .lock()
            .map_err(|_| HostError::ExecutionFailed {
                slice_id: slice_id.clone(),
                reason: "guest session poisoned".into(),
            })?;
        if session.is_none() {
            *session = Some(self.start_session()?);
        }
        let tick = match request {
            HostToGuest::OnTick { tick, .. } => Some(*tick),
            _ => None,
        };
        let Session {
            usage,
            store,
            tx: host_to_guest_tx,
            rx: guest_to_host_rx,
        } = session.as_mut().unwrap();
        // Charge only time spent in this component, excluding other guests
        // between reactive bus passes. Lifecycle calls cannot reset this ledger.
        let (_, spent, elapsed) = usage
            .filter(|(t, _, _)| Some(*t) == tick)
            .unwrap_or_default();
        let fuel = limits.fuel_per_tick.saturating_sub(spent);
        let remaining =
            Duration::from_millis(limits.epoch_timeout_ms.max(1)).saturating_sub(elapsed);
        if fuel == 0 {
            return Err(HostError::FuelExhausted {
                slice_id,
                fuel_limit: limits.fuel_per_tick,
            });
        }
        let timeout = HostError::EpochTimeout {
            slice_id: slice_id.clone(),
            timeout_ms: limits.epoch_timeout_ms,
        };
        if remaining.is_zero() {
            return Err(timeout);
        }
        store
            .set_fuel(fuel)
            .map_err(|e| HostError::ExecutionFailed {
                slice_id: slice_id.clone(),
                reason: e.to_string(),
            })?;
        let exec_start = Instant::now();
        let initial_payload = request.encode();
        let result = self.runtime.block_on(async move {
            store.set_epoch_deadline(remaining.as_nanos().div_ceil(1_000_000) as u64);
            let _epoch_guard = self.epoch_ticker.begin_call();
            let host_rpc_fut = async {
                // Stream the initial request frame concurrently with guest execution so
                // payloads larger than the 256 KiB duplex buffer (up to 16 MiB) never deadlock.
                if let Err(err) = write_async_frame(host_to_guest_tx, &initial_payload).await {
                    if err.kind() == std::io::ErrorKind::BrokenPipe {
                        return Ok(None);
                    }
                    return Err(HostError::ExecutionFailed {
                        slice_id: slice_id.clone(),
                        reason: format!("failed to write initial RPC frame: {err}"),
                    });
                }

                let mut terminal: Option<GuestToHost> = None;
                let fallback_query = EmptyWorldQuery;
                while let Some(frame) = read_async_frame(guest_to_host_rx).await.map_err(|e| {
                    HostError::ExecutionFailed {
                        slice_id: slice_id.clone(),
                        reason: format!("failed to read guest RPC frame: {e}"),
                    }
                })? {
                    let msg =
                        GuestToHost::decode(&frame).map_err(|e| HostError::ExecutionFailed {
                            slice_id: slice_id.clone(),
                            reason: format!("corrupt guest RPC frame: {e}"),
                        })?;
                    match msg {
                        GuestToHost::QueryRequest(req) => {
                            let active_query: &dyn WorldQuery = query.unwrap_or(&fallback_query);
                            let resp = dispatch_world_query(active_query, req);
                            let encoded = HostToGuest::QueryResponse(resp).encode();
                            if let Err(e) = write_async_frame(host_to_guest_tx, &encoded).await {
                                if e.kind() == std::io::ErrorKind::BrokenPipe {
                                    break;
                                }
                                return Err(HostError::ExecutionFailed {
                                    slice_id: slice_id.clone(),
                                    reason: format!("failed to write query response: {e}"),
                                });
                            }
                        }
                        GuestToHost::StoreRequest(req) => {
                            let resp = match typed_store.as_deref_mut() {
                                Some(st) => dispatch_typed_store(st, req),
                                None => {
                                    StoreWireResponse::Unit(Err(StoreWireError::PermissionDenied))
                                }
                            };
                            let encoded = HostToGuest::StoreResponse(resp).encode();
                            if let Err(e) = write_async_frame(host_to_guest_tx, &encoded).await {
                                if e.kind() == std::io::ErrorKind::BrokenPipe {
                                    break;
                                }
                                return Err(HostError::ExecutionFailed {
                                    slice_id: slice_id.clone(),
                                    reason: format!("failed to write store response: {e}"),
                                });
                            }
                        }
                        other => {
                            terminal = Some(other);
                            break;
                        }
                    }
                }

                Ok::<Option<GuestToHost>, HostError>(terminal)
            };

            let host_res = tokio::time::timeout_at(
                (exec_start + remaining).into(),
                store.run_concurrent(async |_| host_rpc_fut.await),
            )
            .await
            .map_err(|_| timeout.clone())?
            .map_err(|err| {
                classify_wasmtime_error(&slice_id, limits, &store.data().limiter, &err)
            })?;
            let exec_elapsed = exec_start.elapsed();
            if exec_elapsed >= remaining {
                return Err(timeout);
            }
            let fuel_consumed = fuel.saturating_sub(store.get_fuel().unwrap_or(0));
            let terminal = host_res?.ok_or_else(|| HostError::ExecutionFailed {
                slice_id: slice_id.clone(),
                reason: "WASI 0.3 guest exited without returning an RPC response".to_string(),
            })?;

            if let GuestToHost::CheckpointFailed(reason) = terminal {
                return Err(HostError::ExecutionFailed {
                    slice_id,
                    reason: format!("checkpoint failed: {reason}"),
                });
            }
            Ok((terminal, fuel_consumed, exec_elapsed))
        });
        match &result {
            Ok((_, burned, duration)) => {
                if let Some(tick) = tick {
                    *usage = Some((tick, spent + burned, elapsed + *duration));
                }
            }
            Err(_) => *session = None,
        }
        result
    }

    fn start_session(&self) -> Result<Session, HostError> {
        let slice_id = self.scope.slice_id.clone();
        let limits = self.active_limits();
        let (host_to_guest_tx, guest_stdin_rx) = tokio::io::duplex(RPC_PIPE_CAPACITY_BYTES);
        let (guest_stdout_tx, guest_to_host_rx) = tokio::io::duplex(RPC_PIPE_CAPACITY_BYTES);

        let (stdin, stdin_closer) = DuplexStdin::new(guest_stdin_rx);
        let (stdout, stdout_closer) = DuplexStdout::new(guest_stdout_tx);
        let wasi = build_scoped_wasi_ctx(&self.scope, Some(stdin), Some(stdout))?;

        let mut store = Store::new(
            &self.engine,
            WasmSliceStoreData {
                wasi,
                table: ResourceTable::new(),
                limiter: SliceResourceLimiter::new(limits),
            },
        );
        store.limiter(|data| &mut data.limiter);
        store
            .set_fuel(limits.fuel_per_tick)
            .map_err(|err| HostError::InstantiationFailed {
                slice_id: slice_id.clone(),
                reason: format!("failed to set fuel: {err}"),
            })?;
        store.epoch_deadline_trap();
        store.set_epoch_deadline(limits.epoch_timeout_ms.max(1));

        let command = self
            .runtime
            .block_on(self.command_pre.instantiate_async(&mut store))
            .map_err(|err| {
                classify_wasmtime_error(&slice_id, limits, &store.data().limiter, &err)
            })?;
        store
            .spawn(async move |accessor| {
                let result = command.wasi_cli_run().call_run(accessor).await;
                stdout_closer.close();
                stdin_closer.close();
                result?.map_err(|_| wasmtime::Error::msg("guest command failed"))
            })
            .map_err(|e| HostError::InstantiationFailed {
                slice_id,
                reason: e.to_string(),
            })?;
        Ok(Session {
            store,
            tx: host_to_guest_tx,
            rx: guest_to_host_rx,
            usage: None,
        })
    }
}

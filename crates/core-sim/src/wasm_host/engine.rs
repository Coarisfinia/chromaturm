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
    join2, read_async_frame, write_async_frame,
};
use super::streams::{DuplexStdin, DuplexStdout, EpochTicker, WasmSliceStoreData};
use super::{
    HostError, RPC_PIPE_CAPACITY_BYTES, SliceResourceLimiter, SliceResourceLimits,
    WasiCapabilityScope,
};

/// Shared execution context for a compiled WASI 0.3 component.
pub(super) struct WasmSliceEngineCtx {
    pub(super) engine: Engine,
    pub(super) runtime: Arc<tokio::runtime::Runtime>,
    pub(super) epoch_ticker: Arc<EpochTicker>,
    pub(super) command_pre: CommandPre<WasmSliceStoreData>,
    pub(super) scope: WasiCapabilityScope,
    pub(super) limits: SliceResourceLimits,
}

impl WasmSliceEngineCtx {
    pub(super) fn execute_rpc(
        &self,
        request: &HostToGuest,
        query: Option<&dyn WorldQuery>,
        mut typed_store: Option<&mut dyn RawTypedStore>,
    ) -> Result<(GuestToHost, u64, Duration), HostError> {
        let slice_id = self.scope.slice_id.clone();
        let limits = self.limits;

        let (mut host_to_guest_tx, guest_stdin_rx) = tokio::io::duplex(RPC_PIPE_CAPACITY_BYTES);
        let (guest_stdout_tx, mut guest_to_host_rx) = tokio::io::duplex(RPC_PIPE_CAPACITY_BYTES);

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

        let initial_payload = request.encode();
        let command_pre = &self.command_pre;
        let epoch_ticker = &self.epoch_ticker;

        self.runtime.block_on(async move {
            // Instantiate pre-linked component under ResourceLimiter + fuel + epoch guardrails.
            let command = match command_pre.instantiate_async(&mut store).await {
                Ok(cmd) => cmd,
                Err(err) => {
                    return Err(classify_wasmtime_error(
                        &slice_id,
                        limits,
                        &store.data().limiter,
                        &err,
                    ));
                }
            };

            // Refresh epoch deadline immediately before executing guest code and start ticker.
            store.set_epoch_deadline(limits.epoch_timeout_ms.max(1));
            let exec_start = Instant::now();
            let _epoch_guard = epoch_ticker.begin_call();

            let guest_fut = async {
                let res = store
                    .run_concurrent(async move |accessor| {
                        command.wasi_cli_run().call_run(accessor).await
                    })
                    .await;
                // Close both guest pipe ends as soon as the guest finishes or traps so neither
                // pending host reads nor pending host writes can ever stall `join2`.
                stdout_closer.close();
                stdin_closer.close();
                res
            };

            let host_rpc_fut = async {
                // Stream the initial request frame concurrently with guest execution so
                // payloads larger than the 256 KiB duplex buffer (up to 16 MiB) never deadlock.
                if let Err(err) = write_async_frame(&mut host_to_guest_tx, &initial_payload).await {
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
                while let Some(frame) =
                    read_async_frame(&mut guest_to_host_rx).await.map_err(|e| {
                        HostError::ExecutionFailed {
                            slice_id: slice_id.clone(),
                            reason: format!("failed to read guest RPC frame: {e}"),
                        }
                    })?
                {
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
                            if let Err(e) = write_async_frame(&mut host_to_guest_tx, &encoded).await
                            {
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
                            if let Err(e) = write_async_frame(&mut host_to_guest_tx, &encoded).await
                            {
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
                drop(host_to_guest_tx);
                Ok::<Option<GuestToHost>, HostError>(terminal)
            };

            let (guest_res, host_res) = join2(guest_fut, host_rpc_fut).await;
            let exec_elapsed = exec_start.elapsed();

            let remaining_fuel = store.get_fuel().unwrap_or(0);
            let fuel_consumed = limits.fuel_per_tick.saturating_sub(remaining_fuel);

            match guest_res {
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(()))) => {
                    if let Some(attempted) = store.data().limiter.memory_denied_bytes() {
                        return Err(HostError::MemoryLimitExceeded {
                            slice_id,
                            limit_bytes: limits.effective_memory_limit_bytes(),
                            attempted_bytes: attempted,
                        });
                    }
                    return Err(HostError::ExecutionFailed {
                        slice_id,
                        reason: "WASI 0.3 guest exited with non-zero status".to_string(),
                    });
                }
                Ok(Err(err)) | Err(err) => {
                    return Err(classify_wasmtime_error(
                        &slice_id,
                        limits,
                        &store.data().limiter,
                        &err,
                    ));
                }
            }

            let terminal = host_res?.ok_or_else(|| HostError::ExecutionFailed {
                slice_id: slice_id.clone(),
                reason: "WASI 0.3 guest exited without returning an RPC response".to_string(),
            })?;

            Ok((terminal, fuel_consumed, exec_elapsed))
        })
    }
}

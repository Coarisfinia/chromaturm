use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use chromaturm_slice_sdk::Slice;
use chromaturm_slice_sdk::wasi_protocol::{GuestToHost, HostToGuest};
use wasmtime::component::{Component as WasmComponent, InstancePre, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store};
use wasmtime_wasi::p3::bindings::CommandPre;

use crate::permissions::SliceManifest;

use super::bridge::{build_scoped_wasi_ctx, classify_wasmtime_error};
use super::engine::WasmSliceEngineCtx;
use super::slice::WasmtimeSlice;
use super::streams::{EpochTicker, WasmSliceStoreData};
use super::{
    CompiledSliceArtifact, HostError, SliceResourceLimiter, SliceResourceLimits, SliceRuntimeHost,
    WasiCapabilityScope, validate_wasm_header,
};

#[derive(Debug)]
pub struct SetupGuard {
    _token: Arc<()>,
}

struct CompiledComponentEntry {
    instance_pre: InstancePre<WasmSliceStoreData>,
}

/// Real Wasmtime 52+ Cranelift JIT [`SliceRuntimeHost`] executing `wasm32-wasip3`
/// WASI 0.3 components with fuel budgets, epoch interruption, [`SliceResourceLimiter`],
/// and scoped [`WasiCtx`] sandboxing.
pub struct WasmtimeSliceHost {
    engine: Engine,
    linker: Linker<WasmSliceStoreData>,
    runtime: Arc<tokio::runtime::Runtime>,
    epoch_ticker: Arc<EpochTicker>,
    limits: SliceResourceLimits,
    setup: Option<(std::sync::Weak<()>, SliceResourceLimits)>,
    by_content: Mutex<BTreeMap<Vec<u8>, std::sync::Weak<CompiledComponentEntry>>>,
    compiled: Mutex<BTreeMap<(String, String), Arc<CompiledComponentEntry>>>,
    instantiated_scopes: Mutex<Vec<WasiCapabilityScope>>,
}

impl fmt::Debug for WasmtimeSliceHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let compiled_count = self.compiled.lock().map_or(0, |g| g.len());
        f.debug_struct("WasmtimeSliceHost")
            .field("limits", &self.limits)
            .field("compiled_components", &compiled_count)
            .finish()
    }
}

impl WasmtimeSliceHost {
    /// Creates a new Wasmtime WASI 0.3 host with Section 7.A default [`SliceResourceLimits`].
    pub fn new() -> Result<Self, HostError> {
        Self::with_limits(SliceResourceLimits::default())
    }

    /// Creates a new Wasmtime WASI 0.3 host with custom [`SliceResourceLimits`].
    pub fn with_limits(limits: SliceResourceLimits) -> Result<Self, HostError> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.wasm_component_model_async(true);
        config.consume_fuel(true);
        config.cache(wasmtime::Cache::from_file(None).ok());
        if cfg!(debug_assertions) {
            config.cranelift_opt_level(wasmtime::OptLevel::None);
        }
        config.epoch_interruption(true);

        let engine = Engine::new(&config).map_err(|err| HostError::InstantiationFailed {
            slice_id: "<engine>".to_string(),
            reason: format!("failed to initialize Wasmtime engine: {err}"),
        })?;

        let mut linker = Linker::<WasmSliceStoreData>::new(&engine);
        wasmtime_wasi::p3::add_to_linker(&mut linker).map_err(|err| {
            HostError::InstantiationFailed {
                slice_id: "<linker>".to_string(),
                reason: format!("failed to register WASI 0.3 host bindings: {err}"),
            }
        })?;

        // Give timers and I/O a dedicated driver. Parallel block_on callers
        // otherwise contend for the single current-thread runtime driver.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|err| HostError::InstantiationFailed {
                slice_id: "<runtime>".to_string(),
                reason: format!("failed to initialize Tokio runtime for WASI 0.3: {err}"),
            })?;

        let epoch_ticker = EpochTicker::start(engine.clone())?;

        Ok(Self {
            engine,
            linker,
            runtime: Arc::new(runtime),
            epoch_ticker,
            limits,
            setup: None,
            by_content: Default::default(),
            compiled: Mutex::new(BTreeMap::new()),
            instantiated_scopes: Mutex::new(Vec::new()),
        })
    }

    /// Temporarily allow bulk initialization. Dropping the only guard restores
    /// gameplay limits for all instances, including already running guests.
    pub fn begin_setup(&mut self, limits: SliceResourceLimits) -> SetupGuard {
        let guard = SetupGuard {
            _token: Arc::new(()),
        };
        self.setup = Some((Arc::downgrade(&guard._token), limits));
        guard
    }

    /// Returns the configured [`SliceResourceLimits`].
    pub const fn limits(&self) -> SliceResourceLimits {
        self.limits
    }

    /// Returns a snapshot of all capability scopes instantiated through this host.
    pub fn instantiated_scopes(&self) -> Vec<WasiCapabilityScope> {
        self.instantiated_scopes
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Instantiates a compiled WASI 0.3 slice binary as a concrete [`WasmtimeSlice`]
    /// (allowing direct inspection of fuel consumption and guardrail errors in addition
    /// to mounting into `Simulation`).
    pub fn instantiate_wasm_slice(
        &self,
        artifact: &CompiledSliceArtifact,
        scope: WasiCapabilityScope,
    ) -> Result<WasmtimeSlice, HostError> {
        self.instantiate_wasm_slice_with_limits(artifact, scope, self.limits)
    }

    /// Instantiates a compiled WASI 0.3 slice with explicit per-slice [`SliceResourceLimits`]
    /// (for example, opting a trusted heavy slice into up to `256 MiB` linear memory).
    pub fn instantiate_wasm_slice_with_limits(
        &self,
        artifact: &CompiledSliceArtifact,
        scope: WasiCapabilityScope,
        limits: SliceResourceLimits,
    ) -> Result<WasmtimeSlice, HostError> {
        let entry = self.lookup_compiled(artifact)?;
        let command_pre = CommandPre::new(entry.instance_pre.clone()).map_err(|err| {
            HostError::InstantiationFailed {
                slice_id: artifact.slice_id.clone(),
                reason: format!("component does not implement WASI 0.3 command world: {err}"),
            }
        })?;
        let ctx = Arc::new(WasmSliceEngineCtx {
            engine: self.engine.clone(),
            runtime: Arc::clone(&self.runtime),
            epoch_ticker: Arc::clone(&self.epoch_ticker),
            command_pre,
            session: Default::default(),
            setup: self.setup.clone(),
            scope: scope.clone(),
            limits,
        });

        let (resp, fuel, _) = ctx.execute_rpc(&HostToGuest::Describe, None, None)?;
        let meta = match resp {
            GuestToHost::Metadata(meta) => meta,
            other => {
                return Err(HostError::InstantiationFailed {
                    slice_id: artifact.slice_id.clone(),
                    reason: format!("expected Metadata handshake response, got {other:?}"),
                });
            }
        };

        let slice =
            WasmtimeSlice::from_metadata(ctx, &artifact.slice_id, meta, &artifact.manifest)?;
        if let Ok(mut guard) = slice.state.lock() {
            guard.last_fuel_consumed = fuel;
            guard.total_fuel_consumed = fuel;
        }
        if let Ok(mut scopes) = self.instantiated_scopes.lock() {
            scopes.push(scope);
        }
        Ok(slice)
    }

    /// Invokes a zero-argument exported component function (e.g. `"run"` on a minimal
    /// WAT/WASM component) under the host's full fuel, epoch, [`SliceResourceLimiter`],
    /// and scoped [`WasiCtx`] guardrails.
    ///
    /// Useful for testing and validating arbitrary component binaries against fuel
    /// exhaustion and linear memory caps without requiring a full RPC handshake.
    pub fn execute_component_export(
        &self,
        artifact: &CompiledSliceArtifact,
        scope: &WasiCapabilityScope,
        export_name: &str,
        limits: SliceResourceLimits,
    ) -> Result<u64, HostError> {
        let entry = self.lookup_compiled(artifact)?;
        let slice_id = artifact.slice_id.clone();
        let wasi = build_scoped_wasi_ctx(scope, None, None)?;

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

        let instance_pre = &entry.instance_pre;
        let epoch_ticker = &self.epoch_ticker;

        self.runtime.block_on(async move {
            let instance = match instance_pre.instantiate_async(&mut store).await {
                Ok(inst) => inst,
                Err(err) => {
                    return Err(classify_wasmtime_error(
                        &slice_id,
                        limits,
                        &store.data().limiter,
                        &err,
                    ));
                }
            };

            let func = instance.get_func(&mut store, export_name).ok_or_else(|| {
                HostError::InstantiationFailed {
                    slice_id: slice_id.clone(),
                    reason: format!("component does not export function '{export_name}'"),
                }
            })?;

            store.set_epoch_deadline(limits.epoch_timeout_ms.max(1));
            let _epoch_guard = epoch_ticker.begin_call();

            let mut results = Vec::new();
            let call_res = func.call_async(&mut store, &[], &mut results).await;
            if let Err(err) = call_res {
                return Err(classify_wasmtime_error(
                    &slice_id,
                    limits,
                    &store.data().limiter,
                    &err,
                ));
            }
            if let Some(attempted) = store.data().limiter.memory_denied_bytes() {
                return Err(HostError::MemoryLimitExceeded {
                    slice_id,
                    limit_bytes: limits.effective_memory_limit_bytes(),
                    attempted_bytes: attempted,
                });
            }
            let remaining = store.get_fuel().unwrap_or(0);
            Ok(limits.fuel_per_tick.saturating_sub(remaining))
        })
    }

    fn lookup_compiled(
        &self,
        artifact: &CompiledSliceArtifact,
    ) -> Result<Arc<CompiledComponentEntry>, HostError> {
        let guard = self
            .compiled
            .lock()
            .map_err(|_| HostError::InstantiationFailed {
                slice_id: artifact.slice_id.clone(),
                reason: "compiled component cache lock poisoned".to_string(),
            })?;
        guard
            .get(&(artifact.slice_id.clone(), artifact.sha256.clone()))
            .cloned()
            .ok_or_else(|| HostError::SliceNotRegistered(artifact.slice_id.clone()))
    }
}

impl SliceRuntimeHost for WasmtimeSliceHost {
    fn backend_name(&self) -> &'static str {
        "wasmtime-wasip3-cranelift"
    }

    fn compile_slice(
        &self,
        manifest: &SliceManifest,
        wasm_bytes: Option<&[u8]>,
        sha256: &str,
    ) -> Result<CompiledSliceArtifact, HostError> {
        let bytes = wasm_bytes.ok_or_else(|| HostError::InvalidWasmBinary {
            slice_id: manifest.id.clone(),
            reason: "data-only slices do not require Wasmtime compilation".to_string(),
        })?;
        validate_wasm_header(&manifest.id, bytes)?;

        // Compare actual bytes, never a caller-provided digest. Share only the
        // immutable pre-link, keeping stores, capabilities and budgets private.
        let entry = {
            let mut cache = self
                .by_content
                .lock()
                .map_err(|_| HostError::InstantiationFailed {
                    slice_id: manifest.id.clone(),
                    reason: "component content cache poisoned".into(),
                })?;
            if let Some(entry) = cache.get(bytes).and_then(std::sync::Weak::upgrade) {
                entry
            } else {
                let component = WasmComponent::new(&self.engine, bytes).map_err(|err| {
                    HostError::InvalidWasmBinary {
                        slice_id: manifest.id.clone(),
                        reason: format!("Wasmtime Cranelift component compilation failed: {err}"),
                    }
                })?;
                let instance_pre = self.linker.instantiate_pre(&component).map_err(|err| {
                    HostError::InstantiationFailed {
                        slice_id: manifest.id.clone(),
                        reason: format!("WASI 0.3 import pre-linking failed: {err}"),
                    }
                })?;

                let entry = Arc::new(CompiledComponentEntry { instance_pre });
                cache.retain(|_, value| value.strong_count() > 0);
                cache.insert(bytes.to_vec(), Arc::downgrade(&entry));
                entry
            }
        };
        let mut guard = self
            .compiled
            .lock()
            .map_err(|_| HostError::InstantiationFailed {
                slice_id: manifest.id.clone(),
                reason: "compiled component cache lock poisoned".to_string(),
            })?;
        guard.insert((manifest.id.clone(), sha256.to_string()), entry);

        Ok(CompiledSliceArtifact {
            manifest: manifest.clone(),
            slice_id: manifest.id.clone(),
            sha256: sha256.to_string(),
            is_data_only: false,
            wasm_byte_len: bytes.len(),
        })
    }

    fn instantiate_slice(
        &self,
        artifact: &CompiledSliceArtifact,
        scope: WasiCapabilityScope,
    ) -> Result<Box<dyn Slice>, HostError> {
        let slice = self.instantiate_wasm_slice(artifact, scope)?;
        Ok(Box::new(slice))
    }
}

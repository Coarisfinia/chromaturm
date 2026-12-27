//! WASI 0.3 (`wasm32-wasip3`) / Wasmtime 52+ Runtime Host, Resource Guardrails,
//! and Capability Broker (Architecture Sections 6 & 7.A).
//!
//! Provides:
//! - [`SliceResourceLimits`] & [`SliceResourceLimiter`] enforcing Section 7.A defaults
//!   (`10_000_000` fuel / `4 ms` epoch timeout, `64 MiB` default / `256 MiB` opt-in max
//!   linear memory via `wasmtime::ResourceLimiter`, `10_000` table elements, `16` instances).
//! - [`WasiCapabilityScope`] zero-trust capability policy translated into real Wasmtime
//!   `WasiCtx` (`preopened_dir` for `fs:isolated` / approved `fs:read` / `fs:write`,
//!   network deny-by-default with `inherit_network` / `socket_addr_check` allowlist).
//! - [`WasmtimeSliceHost`]: real Cranelift JIT [`SliceRuntimeHost`] compiling and executing
//!   `wasm32-wasip3` WASI 0.3 components with zero `unsafe` code (`unsafe_code = "forbid"`).
//! - [`InProcessSliceHost`] & [`WasmtimeHostScaffold`]: retained for fast unit tests and
//!   backwards compatibility.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::task::{Context, Poll};
use std::thread;
use std::time::{Duration, Instant};

use chromaturm_slice_sdk::wasi_protocol::{
    GuestToHost, HostToGuest, MAX_WIRE_FRAME_BYTES, OwnedContractTopic, SliceWireMetadata,
    StoreWireError, StoreWireRequest, StoreWireResponse, WIRE_PROTOCOL_VERSION, WorldQueryRequest,
    WorldQueryResponse,
};
use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, ElementRegistration, EmptyWorldQuery, EventTopic, RawTypedStore,
    Slice, SliceError, Snapshot, TickOutput, WorldQuery,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use wasmtime::component::{Component as WasmComponent, InstancePre, Linker, ResourceTable};
use wasmtime::{Config, Engine, ResourceLimiter, Store, Trap};
use wasmtime_wasi::cli::{IsTerminal, StdinStream, StdoutStream};
use wasmtime_wasi::p3::bindings::CommandPre;
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

use crate::permissions::{Capability, SliceManifest};

/// Standard WebAssembly binary magic header (`\0asm`).
pub const WASM_MAGIC: [u8; 4] = *b"\0asm";

/// Section 7.A default per-tick CPU fuel budget per slice (`10_000_000` instructions).
pub const DEFAULT_FUEL_PER_TICK: u64 = 10_000_000;
/// Section 7.A soft per-tick warning threshold in microseconds (`1.5 ms`).
pub const DEFAULT_SOFT_TICK_WARNING_US: u64 = 1_500;
/// Section 7.A default per-tick epoch timeout per slice (`4 ms`).
pub const DEFAULT_EPOCH_TIMEOUT_MS: u64 = 4;
/// Section 7.A default linear memory cap per slice (`64 MiB`).
pub const DEFAULT_MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;
/// Section 7.A maximum linear memory cap when explicitly opted in via host policy (`256 MiB`).
pub const DEFAULT_MAX_MEMORY_OPT_IN_BYTES: usize = 256 * 1024 * 1024;
/// Section 7.A default table element cap per slice (`10_000`).
pub const DEFAULT_MAX_TABLE_ELEMENTS: usize = 10_000;
/// Section 7.A default component instance cap per slice (`16`).
pub const DEFAULT_MAX_INSTANCES: usize = 16;

/// Size of in-memory duplex pipes used for WASI 0.3 host<->guest RPC frames.
const RPC_PIPE_CAPACITY_BYTES: usize = 256 * 1024;

/// Sensible default Wasmtime resource guardrails per slice (Architecture Section 7.A).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliceResourceLimits {
    /// Deterministic per-tick fuel budget (`10_000_000` default).
    pub fuel_per_tick: u64,
    /// Wall-clock epoch timeout per tick in milliseconds (`4 ms` default).
    pub epoch_timeout_ms: u64,
    /// Default linear memory cap (`64 MiB`).
    pub max_memory_bytes: usize,
    /// Hard upper ceiling when a slice explicitly opts into extra memory (`256 MiB`).
    pub max_memory_opt_in_bytes: usize,
    /// Maximum table elements per slice (`10_000`).
    pub max_table_elements: usize,
    /// Maximum component instances per slice (`16`).
    pub max_instances: usize,
}

impl Default for SliceResourceLimits {
    fn default() -> Self {
        Self {
            fuel_per_tick: DEFAULT_FUEL_PER_TICK,
            epoch_timeout_ms: DEFAULT_EPOCH_TIMEOUT_MS,
            max_memory_bytes: DEFAULT_MAX_MEMORY_BYTES,
            max_memory_opt_in_bytes: DEFAULT_MAX_MEMORY_OPT_IN_BYTES,
            max_table_elements: DEFAULT_MAX_TABLE_ELEMENTS,
            max_instances: DEFAULT_MAX_INSTANCES,
        }
    }
}

impl SliceResourceLimits {
    /// Returns the effective linear memory cap (never exceeding `max_memory_opt_in_bytes`).
    pub const fn effective_memory_limit_bytes(&self) -> usize {
        if self.max_memory_bytes <= self.max_memory_opt_in_bytes {
            self.max_memory_bytes
        } else {
            self.max_memory_opt_in_bytes
        }
    }

    pub const fn with_fuel_per_tick(mut self, fuel: u64) -> Self {
        self.fuel_per_tick = fuel;
        self
    }

    pub const fn with_epoch_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.epoch_timeout_ms = timeout_ms;
        self
    }

    pub const fn with_max_memory_bytes(mut self, bytes: usize) -> Self {
        self.max_memory_bytes = bytes;
        self
    }

    /// Raises `max_memory_bytes` up to `max_memory_opt_in_bytes` (`256 MiB`) for opted-in slices.
    pub const fn with_opt_in_memory(mut self, requested_bytes: usize) -> Self {
        self.max_memory_bytes = if requested_bytes <= self.max_memory_opt_in_bytes {
            requested_bytes
        } else {
            self.max_memory_opt_in_bytes
        };
        self
    }
}

/// Real `wasmtime::ResourceLimiter` implementation enforcing [`SliceResourceLimits`]
/// and recording any denied memory/table growth for typed host error reporting.
#[derive(Debug, Clone)]
pub struct SliceResourceLimiter {
    limits: SliceResourceLimits,
    current_memory_bytes: usize,
    memory_denied_bytes: Option<usize>,
    table_denied_elements: Option<usize>,
}

impl SliceResourceLimiter {
    pub const fn new(limits: SliceResourceLimits) -> Self {
        Self {
            limits,
            current_memory_bytes: 0,
            memory_denied_bytes: None,
            table_denied_elements: None,
        }
    }

    pub const fn limits(&self) -> SliceResourceLimits {
        self.limits
    }

    pub const fn current_memory_bytes(&self) -> usize {
        self.current_memory_bytes
    }

    pub const fn memory_denied_bytes(&self) -> Option<usize> {
        self.memory_denied_bytes
    }

    pub const fn table_denied_elements(&self) -> Option<usize> {
        self.table_denied_elements
    }
}

impl ResourceLimiter for SliceResourceLimiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let cap = self.limits.effective_memory_limit_bytes();
        if desired > cap {
            self.current_memory_bytes = current;
            self.memory_denied_bytes = Some(desired);
            return Ok(false);
        }
        if let Some(max) = maximum
            && desired > max
        {
            self.current_memory_bytes = current;
            self.memory_denied_bytes = Some(desired);
            return Ok(false);
        }
        self.current_memory_bytes = desired;
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.limits.max_table_elements {
            self.table_denied_elements = Some(desired);
            return Ok(false);
        }
        if let Some(max) = maximum
            && desired > max
        {
            self.table_denied_elements = Some(desired);
            return Ok(false);
        }
        Ok(true)
    }

    fn instances(&self) -> usize {
        self.limits.max_instances
    }

    fn tables(&self) -> usize {
        self.limits.max_instances.saturating_mul(8).max(16)
    }

    fn memories(&self) -> usize {
        self.limits.max_instances.max(1)
    }
}

/// Error returned when a slice requests or attempts an unapproved host capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityDeniedError {
    pub slice_id: String,
    pub capability: String,
    pub reason: String,
}

impl fmt::Display for CapabilityDeniedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "capability '{}' denied for slice '{}': {}",
            self.capability, self.slice_id, self.reason
        )
    }
}

impl std::error::Error for CapabilityDeniedError {}

/// Error returned by a [`SliceRuntimeHost`] during compilation, instantiation, or execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    CapabilityDenied(CapabilityDeniedError),
    InvalidWasmBinary {
        slice_id: String,
        reason: String,
    },
    SliceNotRegistered(String),
    InstantiationFailed {
        slice_id: String,
        reason: String,
    },
    FuelExhausted {
        slice_id: String,
        fuel_limit: u64,
    },
    EpochTimeout {
        slice_id: String,
        timeout_ms: u64,
    },
    MemoryLimitExceeded {
        slice_id: String,
        limit_bytes: usize,
        attempted_bytes: usize,
    },
    ExecutionFailed {
        slice_id: String,
        reason: String,
    },
    RuntimeUnavailable {
        target: &'static str,
        instructions: &'static str,
    },
}

/// Typed alias for [`HostError`] matching Architecture Section 7.A terminology.
pub type WasmHostError = HostError;

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CapabilityDenied(err) => write!(f, "{err}"),
            Self::InvalidWasmBinary { slice_id, reason } => {
                write!(f, "invalid WASM binary for slice '{slice_id}': {reason}")
            }
            Self::SliceNotRegistered(id) => {
                write!(
                    f,
                    "no slice factory or compiled binary registered for '{id}'"
                )
            }
            Self::InstantiationFailed { slice_id, reason } => {
                write!(f, "failed to instantiate slice '{slice_id}': {reason}")
            }
            Self::FuelExhausted {
                slice_id,
                fuel_limit,
            } => write!(
                f,
                "slice '{slice_id}' exhausted per-tick CPU fuel budget ({fuel_limit} instructions)"
            ),
            Self::EpochTimeout {
                slice_id,
                timeout_ms,
            } => write!(
                f,
                "slice '{slice_id}' exceeded per-tick epoch timeout ({timeout_ms} ms)"
            ),
            Self::MemoryLimitExceeded {
                slice_id,
                limit_bytes,
                attempted_bytes,
            } => write!(
                f,
                "slice '{slice_id}' exceeded linear memory limit ({attempted_bytes} bytes > {limit_bytes} bytes)"
            ),
            Self::ExecutionFailed { slice_id, reason } => {
                write!(f, "WASI execution error in slice '{slice_id}': {reason}")
            }
            Self::RuntimeUnavailable {
                target,
                instructions,
            } => write!(
                f,
                "WASI runtime for target '{target}' is not enabled in this offline build; {instructions}"
            ),
        }
    }
}

impl std::error::Error for HostError {}

impl From<CapabilityDeniedError> for HostError {
    fn from(value: CapabilityDeniedError) -> Self {
        Self::CapabilityDenied(value)
    }
}

/// Host-enforced WASI 0.3 capability policy constructed from approved `slices_lock.toml` entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasiCapabilityScope {
    pub slice_id: String,
    /// Implicit sandboxed directory always granted (`fs:isolated`).
    pub isolated_dir: PathBuf,
    pub allowed_domains: BTreeSet<String>,
    pub allow_network_full: bool,
    pub host_read_paths: Vec<PathBuf>,
    pub host_write_paths: Vec<PathBuf>,
    pub allow_privileged_events: bool,
}

impl WasiCapabilityScope {
    /// Builds a strict zero-trust capability scope from approved capabilities.
    pub fn from_approved(
        slice_id: impl Into<String>,
        isolated_dir: PathBuf,
        approved: &BTreeSet<Capability>,
    ) -> Self {
        let mut scope = Self {
            slice_id: slice_id.into(),
            isolated_dir: sanitize_capability_root(&isolated_dir).unwrap_or_default(),
            allowed_domains: BTreeSet::new(),
            allow_network_full: false,
            host_read_paths: Vec::new(),
            host_write_paths: Vec::new(),
            allow_privileged_events: false,
        };

        for cap in approved {
            match cap {
                Capability::FsIsolated => {}
                Capability::NetworkDomains(domains) => {
                    scope.allowed_domains.extend(domains.iter().cloned());
                }
                Capability::NetworkFull => {
                    scope.allow_network_full = true;
                }
                Capability::FsRead(path) => {
                    if let Some(root) = sanitize_capability_root(Path::new(path)) {
                        scope.host_read_paths.push(root);
                    }
                }
                Capability::FsWrite(path) => {
                    if let Some(root) = sanitize_capability_root(Path::new(path)) {
                        scope.host_write_paths.push(root);
                    }
                }
                Capability::HostPrivilegedEvents => {
                    scope.allow_privileged_events = true;
                }
            }
        }
        scope
    }

    /// Validates that every capability requested in `manifest` is satisfied by `approved`,
    /// returning the resulting [`WasiCapabilityScope`] or a [`CapabilityDeniedError`].
    pub fn validate_manifest_request(
        manifest: &SliceManifest,
        isolated_dir: PathBuf,
        approved: &BTreeSet<Capability>,
    ) -> Result<Self, CapabilityDeniedError> {
        let valid_isolated =
            sanitize_capability_root(&isolated_dir).ok_or_else(|| CapabilityDeniedError {
                slice_id: manifest.id.clone(),
                capability: "fs:isolated".to_string(),
                reason: "isolated sandbox root path is empty or contains traversal".to_string(),
            })?;
        let scope = Self::from_approved(manifest.id.clone(), valid_isolated, approved);

        for cap in &manifest.capabilities {
            match cap {
                Capability::FsIsolated => {}
                Capability::NetworkDomains(domains) => {
                    for domain in domains {
                        if !scope.permits_domain(domain) {
                            return Err(CapabilityDeniedError {
                                slice_id: manifest.id.clone(),
                                capability: format!("network:domains({domain})"),
                                reason: "domain is not in approved allowlist".to_string(),
                            });
                        }
                    }
                }
                Capability::NetworkFull => {
                    if !scope.allow_network_full {
                        return Err(CapabilityDeniedError {
                            slice_id: manifest.id.clone(),
                            capability: "network:full".to_string(),
                            reason: "unrestricted network access was not approved".to_string(),
                        });
                    }
                }
                Capability::FsRead(path) => {
                    if sanitize_capability_root(Path::new(path)).is_none()
                        || !scope.permits_host_read(Path::new(path))
                    {
                        return Err(CapabilityDeniedError {
                            slice_id: manifest.id.clone(),
                            capability: format!("fs:read({path})"),
                            reason: "host read directory was not approved or is unsafe".to_string(),
                        });
                    }
                }
                Capability::FsWrite(path) => {
                    if sanitize_capability_root(Path::new(path)).is_none()
                        || !scope.permits_host_write(Path::new(path))
                    {
                        return Err(CapabilityDeniedError {
                            slice_id: manifest.id.clone(),
                            capability: format!("fs:write({path})"),
                            reason: "host write directory was not approved or is unsafe"
                                .to_string(),
                        });
                    }
                }
                Capability::HostPrivilegedEvents => {
                    if !scope.allow_privileged_events {
                        return Err(CapabilityDeniedError {
                            slice_id: manifest.id.clone(),
                            capability: "host:privileged_events".to_string(),
                            reason: "privileged host lifecycle events were not approved"
                                .to_string(),
                        });
                    }
                }
            }
        }

        Ok(scope)
    }

    /// Resolves a relative path inside the slice's implicit `fs:isolated` sandbox,
    /// rejecting absolute paths or `..` traversal attempts.
    pub fn resolve_isolated_path(&self, relative: &Path) -> Result<PathBuf, CapabilityDeniedError> {
        if self.isolated_dir.as_os_str().is_empty() || has_parent_traversal(&self.isolated_dir) {
            return Err(CapabilityDeniedError {
                slice_id: self.slice_id.clone(),
                capability: "fs:isolated".to_string(),
                reason: "isolated sandbox root is unconfigured or unsafe".to_string(),
            });
        }
        if relative.is_absolute()
            || relative.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(CapabilityDeniedError {
                slice_id: self.slice_id.clone(),
                capability: "fs:isolated".to_string(),
                reason: format!("path '{}' escapes isolated sandbox", relative.display()),
            });
        }
        Ok(self.isolated_dir.join(relative))
    }

    /// Returns `true` if `network:full` or `network:domains(...)` authorizes `domain`.
    pub fn permits_domain(&self, domain: &str) -> bool {
        self.allow_network_full || self.allowed_domains.contains(domain)
    }

    /// Enforces outbound network policy (`network:domains` / `network:full`).
    pub fn check_network(&self, domain: &str) -> Result<(), CapabilityDeniedError> {
        if self.permits_domain(domain) {
            Ok(())
        } else {
            Err(CapabilityDeniedError {
                slice_id: self.slice_id.clone(),
                capability: format!("network:domains({domain})"),
                reason: "outbound connection denied by WASI capability broker".to_string(),
            })
        }
    }

    /// Returns `true` if `path` lies inside `isolated_dir` or an approved `fs:read(...)` root.
    pub fn permits_host_read(&self, path: &Path) -> bool {
        let Some(norm) = sanitize_capability_root(path) else {
            return false;
        };
        let allowed_by_root = |root: &Path| {
            !root.as_os_str().is_empty() && !has_parent_traversal(root) && norm.starts_with(root)
        };
        allowed_by_root(&self.isolated_dir)
            || self
                .host_read_paths
                .iter()
                .any(|root| allowed_by_root(root))
            || self
                .host_write_paths
                .iter()
                .any(|root| allowed_by_root(root))
    }

    /// Enforces host filesystem read policy (`fs:read` or `fs:isolated`).
    pub fn check_host_read(&self, path: &Path) -> Result<(), CapabilityDeniedError> {
        if self.permits_host_read(path) {
            Ok(())
        } else {
            Err(CapabilityDeniedError {
                slice_id: self.slice_id.clone(),
                capability: format!("fs:read({})", path.display()),
                reason: "read path is outside approved host directories".to_string(),
            })
        }
    }

    /// Returns `true` if `path` lies inside `isolated_dir` or an approved `fs:write(...)` root.
    pub fn permits_host_write(&self, path: &Path) -> bool {
        let Some(norm) = sanitize_capability_root(path) else {
            return false;
        };
        let allowed_by_root = |root: &Path| {
            !root.as_os_str().is_empty() && !has_parent_traversal(root) && norm.starts_with(root)
        };
        allowed_by_root(&self.isolated_dir)
            || self
                .host_write_paths
                .iter()
                .any(|root| allowed_by_root(root))
    }

    /// Enforces host filesystem write policy (`fs:write` or `fs:isolated`).
    pub fn check_host_write(&self, path: &Path) -> Result<(), CapabilityDeniedError> {
        if self.permits_host_write(path) {
            Ok(())
        } else {
            Err(CapabilityDeniedError {
                slice_id: self.slice_id.clone(),
                capability: format!("fs:write({})", path.display()),
                reason: "write path is outside approved host directories".to_string(),
            })
        }
    }

    /// Returns `true` if `host:privileged_events` was explicitly approved.
    pub const fn permits_privileged_events(&self) -> bool {
        self.allow_privileged_events
    }

    /// Enforces privileged host lifecycle event policy (`host:privileged_events`).
    pub fn check_privileged_events(&self) -> Result<(), CapabilityDeniedError> {
        if self.allow_privileged_events {
            Ok(())
        } else {
            Err(CapabilityDeniedError {
                slice_id: self.slice_id.clone(),
                capability: "host:privileged_events".to_string(),
                reason: "privileged lifecycle events were not approved".to_string(),
            })
        }
    }
}

/// Validates that `bytes` is at least 8 bytes long and begins with the 4-byte
/// WebAssembly binary magic header (`\0asm`).
pub fn validate_wasm_header(slice_id: &str, bytes: &[u8]) -> Result<(), HostError> {
    if bytes.len() < 8 {
        return Err(HostError::InvalidWasmBinary {
            slice_id: slice_id.to_string(),
            reason: format!("binary too short ({} bytes; expected >= 8)", bytes.len()),
        });
    }
    if bytes[..4] != WASM_MAGIC {
        return Err(HostError::InvalidWasmBinary {
            slice_id: slice_id.to_string(),
            reason: "missing WebAssembly magic header '\\0asm'".to_string(),
        });
    }
    Ok(())
}

/// Prepared/compiled slice artifact produced off the main tick thread before tick-barrier mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledSliceArtifact {
    pub slice_id: String,
    pub sha256: String,
    pub is_data_only: bool,
    pub wasm_byte_len: usize,
}

/// Uniform runtime host trait bridging offline native slice execution and live
/// Wasmtime 52+ WASI 0.3 (`wasm32-wasip3`) component instantiation.
pub trait SliceRuntimeHost: Send + Sync + fmt::Debug {
    /// Human-readable runtime backend identifier.
    fn backend_name(&self) -> &'static str;

    /// Validates and compiles a slice binary off the main tick thread.
    fn compile_slice(
        &self,
        manifest: &SliceManifest,
        wasm_bytes: Option<&[u8]>,
        sha256: &str,
    ) -> Result<CompiledSliceArtifact, HostError>;

    /// Instantiates a compiled slice under a strictly enforced [`WasiCapabilityScope`].
    fn instantiate_slice(
        &self,
        artifact: &CompiledSliceArtifact,
        scope: WasiCapabilityScope,
    ) -> Result<Box<dyn Slice>, HostError>;
}

// ============================================================================
// Live Wasmtime 52+ WASI 0.3 (`wasm32-wasip3`) Runtime Host
// ============================================================================

/// Deduplicating, 100%-safe string interner for dynamic WASM slice IDs and
/// Tier 4 contract interface IDs required as `&'static str` by the [`Slice`] trait.
fn intern_static_str(s: &str) -> &'static str {
    static INTERNER: OnceLock<Mutex<BTreeSet<&'static str>>> = OnceLock::new();
    let set = INTERNER.get_or_init(|| Mutex::new(BTreeSet::new()));
    let mut guard = set.lock().expect("string interner lock");
    if let Some(&existing) = guard.get(s) {
        return existing;
    }
    let leaked: &'static str = Box::leak(s.to_owned().into_boxed_str());
    guard.insert(leaked);
    leaked
}

/// Background on-demand 1 ms epoch ticker for a Wasmtime [`Engine`].
///
/// Parks cleanly on a [`Condvar`] whenever zero guest calls are active (0% idle CPU)
/// and shuts down deterministically when dropped.
struct EpochTicker {
    state: Arc<(Mutex<EpochTickerState>, Condvar)>,
    shutdown: Arc<AtomicBool>,
    handle: Mutex<Option<thread::JoinHandle<()>>>,
}

struct EpochTickerState {
    active_calls: usize,
}

impl EpochTicker {
    fn start(engine: Engine) -> Result<Arc<Self>, HostError> {
        let state = Arc::new((
            Mutex::new(EpochTickerState { active_calls: 0 }),
            Condvar::new(),
        ));
        let shutdown = Arc::new(AtomicBool::new(false));
        let state_bg = Arc::clone(&state);
        let shutdown_bg = Arc::clone(&shutdown);

        let handle = thread::Builder::new()
            .name("chromaturm-wasm-epoch".to_string())
            .spawn(move || {
                let (lock, cvar) = &*state_bg;
                let mut guard = match lock.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                while !shutdown_bg.load(Ordering::Relaxed) {
                    if guard.active_calls == 0 {
                        guard = match cvar.wait(guard) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                        continue;
                    }
                    let (next_guard, _) = match cvar.wait_timeout(guard, Duration::from_millis(1)) {
                        Ok(res) => res,
                        Err(_) => return,
                    };
                    guard = next_guard;
                    if !shutdown_bg.load(Ordering::Relaxed) && guard.active_calls > 0 {
                        engine.increment_epoch();
                    }
                }
            })
            .map_err(|err| HostError::InstantiationFailed {
                slice_id: "<epoch-ticker>".to_string(),
                reason: format!("failed to spawn Wasmtime epoch ticker thread: {err}"),
            })?;

        Ok(Arc::new(Self {
            state,
            shutdown,
            handle: Mutex::new(Some(handle)),
        }))
    }

    fn begin_call(self: &Arc<Self>) -> EpochCallGuard {
        let (lock, cvar) = &*self.state;
        if let Ok(mut guard) = lock.lock() {
            guard.active_calls += 1;
            if guard.active_calls == 1 {
                cvar.notify_one();
            }
        }
        EpochCallGuard {
            ticker: Arc::clone(self),
        }
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.state.1.notify_all();
        if let Ok(mut guard) = self.handle.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

struct EpochCallGuard {
    ticker: Arc<EpochTicker>,
}

impl Drop for EpochCallGuard {
    fn drop(&mut self) {
        let (lock, _) = &*self.ticker.state;
        if let Ok(mut guard) = lock.lock() {
            guard.active_calls = guard.active_calls.saturating_sub(1);
        }
    }
}

/// Shared in-memory duplex stream adapter implementing WASI `StdinStream` with
/// an explicit close handle so trapped guests immediately unblock pending host writes.
#[derive(Clone)]
struct DuplexStdin {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl DuplexStdin {
    fn new(stream: DuplexStream) -> (Self, DuplexCloser) {
        let inner = Arc::new(Mutex::new(Some(stream)));
        (
            Self {
                inner: Arc::clone(&inner),
            },
            DuplexCloser { inner },
        )
    }
}

impl IsTerminal for DuplexStdin {
    fn is_terminal(&self) -> bool {
        false
    }
}

struct SharedDuplexReader {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl AsyncRead for SharedDuplexReader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let Ok(mut guard) = self.inner.lock() else {
            return Poll::Ready(Ok(()));
        };
        let Some(stream) = guard.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        Pin::new(stream).poll_read(cx, buf)
    }
}

impl StdinStream for DuplexStdin {
    fn async_stream(&self) -> Box<dyn AsyncRead + Send + Sync> {
        Box::new(SharedDuplexReader {
            inner: Arc::clone(&self.inner),
        })
    }
}

/// Shared in-memory duplex stream adapter implementing WASI `StdoutStream` with
/// explicit host-side close handle so trapped guests never stall the RPC reader.
#[derive(Clone)]
struct DuplexStdout {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl DuplexStdout {
    fn new(stream: DuplexStream) -> (Self, DuplexCloser) {
        let inner = Arc::new(Mutex::new(Some(stream)));
        (
            Self {
                inner: Arc::clone(&inner),
            },
            DuplexCloser { inner },
        )
    }
}

struct DuplexCloser {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl DuplexCloser {
    fn close(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }
}

impl IsTerminal for DuplexStdout {
    fn is_terminal(&self) -> bool {
        false
    }
}

struct SharedDuplexWriter {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl AsyncWrite for SharedDuplexWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let Ok(mut guard) = self.inner.lock() else {
            return Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "stdout pipe closed",
            )));
        };
        let Some(stream) = guard.as_mut() else {
            return Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "stdout pipe closed",
            )));
        };
        Pin::new(stream).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let Ok(mut guard) = self.inner.lock() else {
            return Poll::Ready(Ok(()));
        };
        let Some(stream) = guard.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        Pin::new(stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let Ok(mut guard) = self.inner.lock() else {
            return Poll::Ready(Ok(()));
        };
        let Some(stream) = guard.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        Pin::new(stream).poll_shutdown(cx)
    }
}

impl StdoutStream for DuplexStdout {
    fn async_stream(&self) -> Box<dyn AsyncWrite + Send + Sync> {
        Box::new(SharedDuplexWriter {
            inner: Arc::clone(&self.inner),
        })
    }
}

/// Per-store host state attaching [`WasiCtx`], [`ResourceTable`], and [`SliceResourceLimiter`].
struct WasmSliceStoreData {
    wasi: WasiCtx,
    table: ResourceTable,
    limiter: SliceResourceLimiter,
}

impl WasiView for WasmSliceStoreData {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Constructs a scoped WASI 0.3 [`WasiCtx`] strictly enforcing [`WasiCapabilityScope`]:
/// - `fs:isolated` -> preopened read-write at `/isolated`
/// - `fs:read(p)` -> preopened read-only at `/host_read/<idx>`
/// - `fs:write(p)` -> preopened read-write at `/host_write/<idx>`
/// - `network:full` -> `inherit_network()` + `allow_ip_name_lookup(true)`
/// - `network:domains(...)` -> `socket_addr_check` restricting connections to approved literal addresses
/// - default -> all outbound network denied, zero unapproved host filesystem mounts.
fn build_scoped_wasi_ctx(
    scope: &WasiCapabilityScope,
    stdin: Option<DuplexStdin>,
    stdout: Option<DuplexStdout>,
) -> Result<WasiCtx, HostError> {
    let mut builder = WasiCtxBuilder::new();

    if let Some(stdin_stream) = stdin {
        builder.stdin(stdin_stream);
    }
    if let Some(stdout_stream) = stdout {
        builder.stdout(stdout_stream);
    }

    // 1. Implicit fs:isolated sandbox directory
    if !scope.isolated_dir.as_os_str().is_empty() && !has_parent_traversal(&scope.isolated_dir) {
        if !scope.isolated_dir.is_dir() {
            fs::create_dir_all(&scope.isolated_dir).map_err(|err| {
                HostError::InstantiationFailed {
                    slice_id: scope.slice_id.clone(),
                    reason: format!(
                        "failed to create fs:isolated directory '{}': {err}",
                        scope.isolated_dir.display()
                    ),
                }
            })?;
        }
        builder
            .preopened_dir(&scope.isolated_dir, "/isolated", FsPerms::ReadWrite)
            .map_err(|err| HostError::InstantiationFailed {
                slice_id: scope.slice_id.clone(),
                reason: format!("failed to preopen fs:isolated dir: {err}"),
            })?;
    }

    // 2. Approved host read-only directories
    for (idx, host_path) in scope.host_read_paths.iter().enumerate() {
        if host_path.is_dir() {
            builder
                .preopened_dir(host_path, format!("/host_read/{idx}"), FsPerms::ReadOnly)
                .map_err(|err| HostError::InstantiationFailed {
                    slice_id: scope.slice_id.clone(),
                    reason: format!("failed to preopen fs:read '{}': {err}", host_path.display()),
                })?;
        }
    }

    // 3. Approved host read-write directories
    for (idx, host_path) in scope.host_write_paths.iter().enumerate() {
        if host_path.is_dir() {
            builder
                .preopened_dir(host_path, format!("/host_write/{idx}"), FsPerms::ReadWrite)
                .map_err(|err| HostError::InstantiationFailed {
                    slice_id: scope.slice_id.clone(),
                    reason: format!(
                        "failed to preopen fs:write '{}': {err}",
                        host_path.display()
                    ),
                })?;
        }
    }

    // 4. Outbound network policy (deny-by-default unless approved).
    // Literal `ip:port` entries in `network:domains` are enforced via `socket_addr_check`;
    // unpinned hostnames fail closed and DNS lookup stays disabled unless `network:full`
    // is explicitly approved so guests have no covert DNS exfiltration channel.
    if scope.allow_network_full {
        builder.inherit_network();
        builder.allow_ip_name_lookup(true);
    } else if !scope.allowed_domains.is_empty() {
        let allowed_addrs: BTreeSet<SocketAddr> = scope
            .allowed_domains
            .iter()
            .filter_map(|entry| entry.parse::<SocketAddr>().ok())
            .collect();
        builder.allow_ip_name_lookup(false);
        builder.socket_addr_check(move |addr, _use| {
            let permitted = allowed_addrs.contains(&addr);
            Box::pin(async move { permitted })
        });
    } else {
        builder.allow_ip_name_lookup(false);
    }

    Ok(builder.build())
}

fn classify_wasmtime_error(
    slice_id: &str,
    limits: SliceResourceLimits,
    limiter: &SliceResourceLimiter,
    err: &wasmtime::Error,
) -> HostError {
    if let Some(attempted_bytes) = limiter.memory_denied_bytes() {
        return HostError::MemoryLimitExceeded {
            slice_id: slice_id.to_string(),
            limit_bytes: limits.effective_memory_limit_bytes(),
            attempted_bytes,
        };
    }
    if let Some(trap) = err.downcast_ref::<Trap>() {
        match trap {
            Trap::OutOfFuel => {
                return HostError::FuelExhausted {
                    slice_id: slice_id.to_string(),
                    fuel_limit: limits.fuel_per_tick,
                };
            }
            Trap::Interrupt => {
                return HostError::EpochTimeout {
                    slice_id: slice_id.to_string(),
                    timeout_ms: limits.epoch_timeout_ms,
                };
            }
            Trap::AllocationTooLarge => {
                return HostError::MemoryLimitExceeded {
                    slice_id: slice_id.to_string(),
                    limit_bytes: limits.effective_memory_limit_bytes(),
                    attempted_bytes: limits.effective_memory_limit_bytes().saturating_add(1),
                };
            }
            _ => {}
        }
    }
    for cause in err.chain() {
        if let Some(trap) = cause.downcast_ref::<Trap>() {
            match trap {
                Trap::OutOfFuel => {
                    return HostError::FuelExhausted {
                        slice_id: slice_id.to_string(),
                        fuel_limit: limits.fuel_per_tick,
                    };
                }
                Trap::Interrupt => {
                    return HostError::EpochTimeout {
                        slice_id: slice_id.to_string(),
                        timeout_ms: limits.epoch_timeout_ms,
                    };
                }
                Trap::AllocationTooLarge => {
                    return HostError::MemoryLimitExceeded {
                        slice_id: slice_id.to_string(),
                        limit_bytes: limits.effective_memory_limit_bytes(),
                        attempted_bytes: limits.effective_memory_limit_bytes().saturating_add(1),
                    };
                }
                _ => {}
            }
        }
    }
    let msg = format!("{err:#}");
    if msg.contains("all fuel consumed") || msg.contains("OutOfFuel") {
        return HostError::FuelExhausted {
            slice_id: slice_id.to_string(),
            fuel_limit: limits.fuel_per_tick,
        };
    }
    if msg.contains("wasm trap: interrupt") {
        return HostError::EpochTimeout {
            slice_id: slice_id.to_string(),
            timeout_ms: limits.epoch_timeout_ms,
        };
    }
    HostError::ExecutionFailed {
        slice_id: slice_id.to_string(),
        reason: msg,
    }
}

async fn write_async_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
) -> std::io::Result<()> {
    if payload.len() > MAX_WIRE_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "wire frame exceeds maximum size",
        ));
    }
    let len = payload.len() as u32;
    writer.write_all(&len.to_le_bytes()).await?;
    writer.write_all(payload).await?;
    writer.flush().await
}

async fn read_async_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> std::io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    let mut read_total = 0usize;
    while read_total < 4 {
        let n = reader.read(&mut len_buf[read_total..]).await?;
        if n == 0 {
            if read_total == 0 {
                return Ok(None);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated wire frame length prefix",
            ));
        }
        read_total += n;
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_WIRE_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("wire frame length {len} exceeds limit {MAX_WIRE_FRAME_BYTES}"),
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(Some(buf))
}

fn dispatch_world_query(query: &dyn WorldQuery, req: WorldQueryRequest) -> WorldQueryResponse {
    match req {
        WorldQueryRequest::GetVoxel(pos) => WorldQueryResponse::Voxel(query.get_voxel(pos)),
        WorldQueryRequest::ColumnTopY { x, z } => {
            WorldQueryResponse::OptI32(query.column_top_y(x, z))
        }
        WorldQueryRequest::EntityTransform(entity) => {
            WorldQueryResponse::OptTransform(query.entity_transform(entity))
        }
        WorldQueryRequest::EntityHasTag { entity, tag } => {
            WorldQueryResponse::Bool(query.entity_has_tag(entity, &tag))
        }
        WorldQueryRequest::EntitiesWithTag(tag) => {
            WorldQueryResponse::Entities(query.entities_with_tag(&tag))
        }
        WorldQueryRequest::EntitiesInRadius { center, radius } => {
            WorldQueryResponse::Entities(query.entities_in_radius(center, radius))
        }
        WorldQueryRequest::IsReserved(target) => {
            WorldQueryResponse::OptEntity(query.is_reserved(target))
        }
    }
}

fn dispatch_typed_store(store: &mut dyn RawTypedStore, req: StoreWireRequest) -> StoreWireResponse {
    match req {
        StoreWireRequest::GetRaw(key) => {
            StoreWireResponse::OptBytes(store.get_raw(&key).map_err(StoreWireError::from))
        }
        StoreWireRequest::SetRaw { key, value } => {
            StoreWireResponse::Unit(store.set_raw(&key, value).map_err(StoreWireError::from))
        }
        StoreWireRequest::RemoveRaw(key) => {
            StoreWireResponse::Bool(store.remove_raw(&key).map_err(StoreWireError::from))
        }
        StoreWireRequest::GetRawAnySchema { namespace, id } => StoreWireResponse::OptRawSchema(
            store
                .get_raw_any_schema(&namespace, id)
                .map_err(StoreWireError::from),
        ),
        StoreWireRequest::RemoveAnySchema { namespace, id } => StoreWireResponse::Bool(
            store
                .remove_any_schema(&namespace, id)
                .map_err(StoreWireError::from),
        ),
    }
}

async fn join2<A, B, FA, FB>(fa: FA, fb: FB) -> (A, B)
where
    FA: std::future::Future<Output = A>,
    FB: std::future::Future<Output = B>,
{
    let mut fa = std::pin::pin!(fa);
    let mut fb = std::pin::pin!(fb);
    let mut out_a: Option<A> = None;
    let mut out_b: Option<B> = None;
    std::future::poll_fn(|cx| {
        if out_a.is_none()
            && let Poll::Ready(a) = fa.as_mut().poll(cx)
        {
            out_a = Some(a);
        }
        if out_b.is_none()
            && let Poll::Ready(b) = fb.as_mut().poll(cx)
        {
            out_b = Some(b);
        }
        if out_a.is_some() && out_b.is_some() {
            Poll::Ready((
                out_a.take().expect("ready a"),
                out_b.take().expect("ready b"),
            ))
        } else {
            Poll::Pending
        }
    })
    .await
}

/// Shared execution context for a compiled WASI 0.3 component.
struct WasmSliceEngineCtx {
    engine: Engine,
    runtime: Arc<tokio::runtime::Runtime>,
    epoch_ticker: Arc<EpochTicker>,
    command_pre: CommandPre<WasmSliceStoreData>,
    scope: WasiCapabilityScope,
    limits: SliceResourceLimits,
}

impl WasmSliceEngineCtx {
    fn execute_rpc(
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
    ctx: Arc<WasmSliceEngineCtx>,
    state: Mutex<WasmSliceRuntimeState>,
}

#[derive(Debug)]
struct WasmSliceRuntimeState {
    snapshot: Snapshot,
    last_fuel_consumed: u64,
    total_fuel_consumed: u64,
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
    fn from_metadata(
        ctx: Arc<WasmSliceEngineCtx>,
        expected_slice_id: &str,
        meta: SliceWireMetadata,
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

        Ok(Self {
            id: intern_static_str(expected_slice_id),
            subscriptions: meta.subscriptions,
            published_contracts: intern_topics(meta.published_contracts),
            contract_subscriptions: intern_topics(meta.contract_subscriptions),
            handled_contract_commands: intern_topics(meta.handled_contract_commands),
            registered_elements: meta.registered_elements,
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
        if let Ok(mut guard) = self.state.lock() {
            guard.disabled = false;
            guard.last_error = None;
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
        let current_snapshot = {
            let guard = self.state.lock().map_err(|_| HostError::ExecutionFailed {
                slice_id: self.id.to_string(),
                reason: "WasmtimeSlice state lock poisoned".to_string(),
            })?;
            if guard.disabled {
                return Err(guard.last_error.clone().unwrap_or_else(|| {
                    HostError::ExecutionFailed {
                        slice_id: self.id.to_string(),
                        reason: "slice is disabled after a previous resource trap".to_string(),
                    }
                }));
            }
            guard.snapshot.clone()
        };

        let req = HostToGuest::OnTick {
            state_snapshot: current_snapshot,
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
    fn id(&self) -> &'static str {
        self.id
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

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        self.registered_elements.clone()
    }

    fn on_load(&mut self, store: &mut dyn RawTypedStore) -> Result<(), SliceError> {
        let current_snapshot = self
            .state
            .lock()
            .map_err(|_| SliceError::new("WasmtimeSlice state lock poisoned"))?
            .snapshot
            .clone();
        let req = HostToGuest::OnLoad {
            state_snapshot: current_snapshot,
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
                    guard.snapshot = state_snapshot;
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
                state_snapshot: guard.snapshot.clone(),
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
        let current_snapshot = self
            .state
            .lock()
            .map_err(|_| SliceError::new("WasmtimeSlice state lock poisoned"))?
            .snapshot
            .clone();
        let req = HostToGuest::Save {
            state_snapshot: current_snapshot,
        };
        let (resp, fuel, _) = self
            .ctx
            .execute_rpc(&req, None, None)
            .map_err(|e| SliceError::new(e.to_string()))?;
        if let Ok(mut guard) = self.state.lock() {
            guard.last_fuel_consumed = fuel;
            guard.total_fuel_consumed = guard.total_fuel_consumed.saturating_add(fuel);
        }
        match resp {
            GuestToHost::SaveResult(res) => res.map_err(SliceError::new),
            other => Err(SliceError::new(format!(
                "unexpected guest response to Save: {other:?}"
            ))),
        }
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        let current_snapshot = self
            .state
            .lock()
            .map_err(|_| SliceError::new("WasmtimeSlice state lock poisoned"))?
            .snapshot
            .clone();
        let req = HostToGuest::Load {
            state_snapshot: current_snapshot,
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
                    guard.snapshot = state_snapshot;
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

        let runtime = tokio::runtime::Builder::new_current_thread()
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
            compiled: Mutex::new(BTreeMap::new()),
            instantiated_scopes: Mutex::new(Vec::new()),
        })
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

        let slice = WasmtimeSlice::from_metadata(ctx, &artifact.slice_id, meta)?;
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

        let mut guard = self
            .compiled
            .lock()
            .map_err(|_| HostError::InstantiationFailed {
                slice_id: manifest.id.clone(),
                reason: "compiled component cache lock poisoned".to_string(),
            })?;
        guard.insert(
            (manifest.id.clone(), sha256.to_string()),
            Arc::new(CompiledComponentEntry { instance_pre }),
        );

        Ok(CompiledSliceArtifact {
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

// ============================================================================
// In-process host & legacy scaffold (retained for offline/unit tests)
// ============================================================================

type SliceFactoryFn =
    Box<dyn Fn(WasiCapabilityScope) -> Result<Box<dyn Slice>, HostError> + Send + Sync>;

/// Offline-compilable [`SliceRuntimeHost`] executing registered Rust slice factories
/// behind the exact same validation and [`WasiCapabilityScope`] enforcement pipeline.
pub struct InProcessSliceHost {
    factories: Mutex<BTreeMap<String, SliceFactoryFn>>,
    instantiated_scopes: Mutex<Vec<WasiCapabilityScope>>,
}

impl Default for InProcessSliceHost {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for InProcessSliceHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.factories.lock().map(|g| g.len()).unwrap_or(0);
        f.debug_struct("InProcessSliceHost")
            .field("registered_factories", &count)
            .finish()
    }
}

impl InProcessSliceHost {
    pub fn new() -> Self {
        Self {
            factories: Mutex::new(BTreeMap::new()),
            instantiated_scopes: Mutex::new(Vec::new()),
        }
    }

    /// Registers a slice factory invoked when `slice_id` is instantiated with its approved scope.
    pub fn register_factory<F>(&self, slice_id: impl Into<String>, factory: F)
    where
        F: Fn(WasiCapabilityScope) -> Result<Box<dyn Slice>, HostError> + Send + Sync + 'static,
    {
        if let Ok(mut guard) = self.factories.lock() {
            guard.insert(slice_id.into(), Box::new(factory));
        }
    }

    /// Returns a snapshot of all capability scopes instantiated through this host.
    pub fn instantiated_scopes(&self) -> Vec<WasiCapabilityScope> {
        self.instantiated_scopes
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl SliceRuntimeHost for InProcessSliceHost {
    fn backend_name(&self) -> &'static str {
        "in-process-offline-host"
    }

    fn compile_slice(
        &self,
        manifest: &SliceManifest,
        wasm_bytes: Option<&[u8]>,
        sha256: &str,
    ) -> Result<CompiledSliceArtifact, HostError> {
        if let Some(bytes) = wasm_bytes {
            validate_wasm_header(&manifest.id, bytes)?;
            Ok(CompiledSliceArtifact {
                slice_id: manifest.id.clone(),
                sha256: sha256.to_string(),
                is_data_only: false,
                wasm_byte_len: bytes.len(),
            })
        } else {
            Ok(CompiledSliceArtifact {
                slice_id: manifest.id.clone(),
                sha256: sha256.to_string(),
                is_data_only: true,
                wasm_byte_len: 0,
            })
        }
    }

    fn instantiate_slice(
        &self,
        artifact: &CompiledSliceArtifact,
        scope: WasiCapabilityScope,
    ) -> Result<Box<dyn Slice>, HostError> {
        let slice = {
            let guard = self
                .factories
                .lock()
                .map_err(|_| HostError::InstantiationFailed {
                    slice_id: artifact.slice_id.clone(),
                    reason: "in-process factory lock poisoned".to_string(),
                })?;
            let factory = guard
                .get(&artifact.slice_id)
                .ok_or_else(|| HostError::SliceNotRegistered(artifact.slice_id.clone()))?;
            factory(scope.clone())?
        };
        if let Ok(mut scopes) = self.instantiated_scopes.lock() {
            scopes.push(scope);
        }
        Ok(slice)
    }
}

/// Legacy lightweight header-only scaffold retained for backwards-compatible tests.
/// Use [`WasmtimeSliceHost`] for live WASI 0.3 component compilation and execution.
#[derive(Debug, Default)]
pub struct WasmtimeHostScaffold {
    scopes: Mutex<Vec<WasiCapabilityScope>>,
}

impl WasmtimeHostScaffold {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_scope(&mut self, scope: WasiCapabilityScope) {
        if let Ok(mut guard) = self.scopes.lock() {
            guard.push(scope);
        }
    }

    pub fn scopes(&self) -> Vec<WasiCapabilityScope> {
        self.scopes.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl SliceRuntimeHost for WasmtimeHostScaffold {
    fn backend_name(&self) -> &'static str {
        "wasmtime-wasip3-scaffold"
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
        Ok(CompiledSliceArtifact {
            slice_id: manifest.id.clone(),
            sha256: sha256.to_string(),
            is_data_only: false,
            wasm_byte_len: bytes.len(),
        })
    }

    fn instantiate_slice(
        &self,
        _artifact: &CompiledSliceArtifact,
        scope: WasiCapabilityScope,
    ) -> Result<Box<dyn Slice>, HostError> {
        if let Ok(mut guard) = self.scopes.lock() {
            guard.push(scope);
        }
        Err(HostError::RuntimeUnavailable {
            target: "wasm32-wasip3",
            instructions: "use `WasmtimeSliceHost::new()` to instantiate compiled `wasm32-wasip3` components built with `./scripts/build-slices-wasi.sh`",
        })
    }
}

/// Backwards-compatible alias for [`WasmtimeHostScaffold`].
pub type WasmHostPlaceholder = WasmtimeHostScaffold;

fn has_parent_traversal(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::ParentDir))
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

/// Normalizes a capability root path while rejecting `..` traversal or empty/`.` roots
/// (whose empty normalized form would otherwise match every path via `starts_with("")`).
fn sanitize_capability_root(path: &Path) -> Option<PathBuf> {
    if has_parent_traversal(path) {
        return None;
    }
    let normalized = normalize_lexical_path(path);
    if normalized.as_os_str().is_empty() {
        return None;
    }
    Some(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_limits_match_architecture_section_7a_defaults() {
        let limits = SliceResourceLimits::default();
        assert_eq!(limits.fuel_per_tick, 10_000_000);
        assert_eq!(limits.epoch_timeout_ms, 4);
        assert_eq!(limits.max_memory_bytes, 64 * 1024 * 1024);
        assert_eq!(limits.max_memory_opt_in_bytes, 256 * 1024 * 1024);
        assert_eq!(limits.max_table_elements, 10_000);
        assert_eq!(limits.max_instances, 16);
        assert_eq!(limits.effective_memory_limit_bytes(), 64 * 1024 * 1024);

        // Opt-in memory is clamped to 256 MiB ceiling.
        let opted = limits.with_opt_in_memory(512 * 1024 * 1024);
        assert_eq!(opted.effective_memory_limit_bytes(), 256 * 1024 * 1024);

        // ResourceLimiter directly enforces memory, table, and instance bounds.
        let mut limiter = SliceResourceLimiter::new(limits);
        assert!(limiter.memory_growing(0, 64 * 1024 * 1024, None).unwrap());
        assert!(
            !limiter
                .memory_growing(64 * 1024 * 1024, 65 * 1024 * 1024, None)
                .unwrap()
        );
        assert_eq!(limiter.memory_denied_bytes(), Some(65 * 1024 * 1024));
        assert!(limiter.table_growing(0, 10_000, None).unwrap());
        assert!(!limiter.table_growing(10_000, 10_001, None).unwrap());
        assert_eq!(limiter.table_denied_elements(), Some(10_001));
        assert_eq!(limiter.instances(), 16);
    }

    #[test]
    fn capability_scope_enforces_all_six_wasi_capabilities() {
        let mut approved = BTreeSet::new();
        approved.insert(Capability::FsIsolated);
        approved.insert(Capability::NetworkDomains(vec![
            "telemetry.local:443".into(),
        ]));
        approved.insert(Capability::FsRead("/srv/chromaturm/audio".into()));
        approved.insert(Capability::FsWrite("/srv/chromaturm/exports".into()));

        let scope = WasiCapabilityScope::from_approved(
            "slice-telemetry",
            PathBuf::from("/tmp/isolated/slice-telemetry"),
            &approved,
        );

        // 1. fs:isolated
        assert!(
            scope
                .resolve_isolated_path(Path::new("cache/state.bin"))
                .is_ok()
        );
        assert!(scope.resolve_isolated_path(Path::new("../escape")).is_err());
        assert!(
            scope
                .resolve_isolated_path(Path::new("/etc/passwd"))
                .is_err()
        );

        // 2 & 3. network:domains vs network:full
        assert!(scope.permits_domain("telemetry.local:443"));
        assert!(scope.check_network("telemetry.local:443").is_ok());
        assert!(!scope.permits_domain("evil.example:443"));
        assert!(scope.check_network("evil.example:443").is_err());

        // 4. fs:read
        assert!(
            scope
                .check_host_read(Path::new("/srv/chromaturm/audio/rain.ogg"))
                .is_ok()
        );
        assert!(
            scope
                .check_host_read(Path::new("/srv/chromaturm/audio/../secret"))
                .is_err()
        );
        assert!(scope.check_host_read(Path::new("/etc/shadow")).is_err());

        // 5. fs:write
        assert!(
            scope
                .check_host_write(Path::new("/srv/chromaturm/exports/shot.png"))
                .is_ok()
        );
        assert!(
            scope
                .check_host_write(Path::new("/srv/chromaturm/audio/overwrite.ogg"))
                .is_err()
        );

        // 6. host:privileged_events
        assert!(!scope.permits_privileged_events());
        assert!(scope.check_privileged_events().is_err());
    }

    #[test]
    fn validate_manifest_request_rejects_unapproved_elevated_capabilities() {
        let manifest = SliceManifest {
            id: "slice-net".into(),
            version: "0.1.0".into(),
            description: String::new(),
            wasm_entry: Some("slice.wasm".into()),
            capabilities: vec![
                Capability::FsIsolated,
                Capability::NetworkFull,
                Capability::HostPrivilegedEvents,
            ],
            elements: Vec::new(),
        };

        let mut approved = BTreeSet::new();
        approved.insert(Capability::FsIsolated);

        let err = WasiCapabilityScope::validate_manifest_request(
            &manifest,
            PathBuf::from("/tmp/iso"),
            &approved,
        )
        .unwrap_err();
        assert_eq!(err.capability, "network:full");

        approved.insert(Capability::NetworkFull);
        approved.insert(Capability::HostPrivilegedEvents);
        let scope = WasiCapabilityScope::validate_manifest_request(
            &manifest,
            PathBuf::from("/tmp/iso"),
            &approved,
        )
        .unwrap();
        assert!(scope.permits_domain("any.example:443"));
        assert!(scope.check_privileged_events().is_ok());
    }

    #[test]
    fn wasmtime_scaffold_validates_wasm_magic_and_reports_activation_instructions() {
        let host = WasmtimeHostScaffold::new();
        let manifest = SliceManifest {
            id: "slice-demo".into(),
            version: "0.1.0".into(),
            description: String::new(),
            wasm_entry: Some("slice.wasm".into()),
            capabilities: vec![Capability::FsIsolated],
            elements: Vec::new(),
        };

        // Invalid header rejected.
        assert!(matches!(
            host.compile_slice(&manifest, Some(b"not-wasm-bytes"), "abc"),
            Err(HostError::InvalidWasmBinary { .. })
        ));

        // Valid WASM header compiles cleanly, instantiation yields explicit online steps.
        let artifact = host
            .compile_slice(&manifest, Some(b"\0asm\x0d\x00\x01\x00"), "abc")
            .unwrap();
        let scope = WasiCapabilityScope::from_approved(
            "slice-demo",
            PathBuf::from("/tmp/iso/slice-demo"),
            &BTreeSet::new(),
        );
        let err = host.instantiate_slice(&artifact, scope).unwrap_err();
        assert!(matches!(
            err,
            HostError::RuntimeUnavailable {
                target: "wasm32-wasip3",
                ..
            }
        ));
    }

    #[test]
    fn rejects_dot_and_empty_capability_roots_preventing_wildcard_host_fs_bypass() {
        let mut approved = BTreeSet::new();
        approved.insert(Capability::FsRead(".".into()));
        approved.insert(Capability::FsWrite("./.".into()));

        // Even if constructed directly via `from_approved` with empty or `.` roots,
        // arbitrary host paths like `/etc/shadow` must NEVER be permitted.
        let scope_dot =
            WasiCapabilityScope::from_approved("slice-dot", PathBuf::from("."), &approved);
        assert!(!scope_dot.permits_host_read(Path::new("/etc/shadow")));
        assert!(!scope_dot.permits_host_write(Path::new("/etc/shadow")));
        assert!(!scope_dot.permits_host_read(Path::new("relative/file.txt")));
        assert!(
            scope_dot
                .resolve_isolated_path(Path::new("cache.bin"))
                .is_err()
        );

        let scope_empty =
            WasiCapabilityScope::from_approved("slice-empty", PathBuf::new(), &approved);
        assert!(!scope_empty.permits_host_read(Path::new("/etc/shadow")));
        assert!(!scope_empty.permits_host_write(Path::new("/etc/shadow")));
        assert!(
            scope_empty
                .resolve_isolated_path(Path::new("cache.bin"))
                .is_err()
        );

        // `validate_manifest_request` explicitly rejects `.` in fs:read / fs:write and empty isolated_dir.
        let manifest_dot_read = SliceManifest {
            id: "slice-dot".into(),
            version: "0.1.0".into(),
            description: String::new(),
            wasm_entry: Some("slice.wasm".into()),
            capabilities: vec![Capability::FsRead(".".into())],
            elements: Vec::new(),
        };
        assert!(
            WasiCapabilityScope::validate_manifest_request(
                &manifest_dot_read,
                PathBuf::from("/tmp/iso/slice-dot"),
                &approved,
            )
            .is_err()
        );

        let manifest_dot_write = SliceManifest {
            capabilities: vec![Capability::FsWrite(".".into())],
            ..manifest_dot_read.clone()
        };
        assert!(
            WasiCapabilityScope::validate_manifest_request(
                &manifest_dot_write,
                PathBuf::from("/tmp/iso/slice-dot"),
                &approved,
            )
            .is_err()
        );

        let manifest_safe = SliceManifest {
            capabilities: vec![Capability::FsIsolated],
            ..manifest_dot_read
        };
        assert!(
            WasiCapabilityScope::validate_manifest_request(
                &manifest_safe,
                PathBuf::new(),
                &BTreeSet::new(),
            )
            .is_err()
        );
    }
}

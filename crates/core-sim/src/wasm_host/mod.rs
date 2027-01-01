//! WASI 0.3 (`wasm32-wasip3`) / Wasmtime 52+ Runtime Host, Resource Guardrails,
//! and Capability Broker (Architecture Sections 6 & 7.A).

use std::fmt;

use chromaturm_slice_sdk::Slice;
use wasmtime::ResourceLimiter;

use crate::permissions::SliceManifest;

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
    last_growth: usize,
    memory_denied_bytes: Option<usize>,
    table_denied_elements: Option<usize>,
}

impl SliceResourceLimiter {
    pub const fn new(limits: SliceResourceLimits) -> Self {
        Self {
            limits,
            current_memory_bytes: 0,
            last_growth: 0,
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
        self.last_growth = 0;
        let cap = self.limits.effective_memory_limit_bytes();
        if desired > cap {
            self.memory_denied_bytes = Some(desired);
            return Ok(false);
        }
        if let Some(max) = maximum
            && desired > max
        {
            self.memory_denied_bytes = Some(desired);
            return Ok(false);
        }
        // Wasmtime reports current/desired for one memory, not the whole store.
        self.last_growth = desired.saturating_sub(current);
        self.current_memory_bytes = self.current_memory_bytes.saturating_add(self.last_growth);
        Ok(true)
    }

    fn memory_grow_failed(&mut self, _error: wasmtime::Error) -> wasmtime::Result<()> {
        self.current_memory_bytes = self
            .current_memory_bytes
            .saturating_sub(std::mem::take(&mut self.last_growth));
        Ok(())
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
    pub manifest: SliceManifest,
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

mod bridge;
mod capability;
mod engine;
mod host;
mod in_process;
mod slice;
mod streams;

pub use capability::WasiCapabilityScope;
pub use host::{SetupGuard, WasmtimeSliceHost};
pub use in_process::{InProcessSliceHost, WasmHostPlaceholder, WasmtimeHostScaffold};
pub use slice::WasmtimeSlice;

#[cfg(test)]
mod tests;

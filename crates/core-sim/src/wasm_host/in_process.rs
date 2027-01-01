use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;

use crate::permissions::SliceManifest;

use chromaturm_slice_sdk::Slice;

use super::{
    CompiledSliceArtifact, HostError, SliceRuntimeHost, WasiCapabilityScope, validate_wasm_header,
};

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
                manifest: manifest.clone(),
                slice_id: manifest.id.clone(),
                sha256: sha256.to_string(),
                is_data_only: false,
                wasm_byte_len: bytes.len(),
            })
        } else {
            Ok(CompiledSliceArtifact {
                manifest: manifest.clone(),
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
            manifest: manifest.clone(),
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
            instructions: "use `WasmtimeSliceHost::new()` to instantiate compiled `wasm32-wasip3` components built with `cargo run -p app-cli -- build-slices-wasi`",
        })
    }
}

/// Backwards-compatible alias for [`WasmtimeHostScaffold`].
pub type WasmHostPlaceholder = WasmtimeHostScaffold;

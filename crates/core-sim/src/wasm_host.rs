//! WASI 0.3 (`wasm32-wasip3`) / Wasmtime 46+ Runtime Host & Capability Broker
//! (Architecture Sections 6 & 7.A).
//!
//! # Online Activation Guide (`wasmtime` 46+ & `wasm32-wasip3`)
//!
//! All Chromaturm crates compile 100% offline with zero external dependencies by default.
//! Once online, activate full WASI 0.3 component execution in three steps:
//!
//! 1. **Install the WASI 0.3 Rust target:**
//!    ```bash
//!    rustup target add wasm32-wasip3
//!    ```
//! 2. **Enable Wasmtime dependencies** in workspace `Cargo.toml` and `crates/core-sim/Cargo.toml`:
//!    ```toml
//!    [features]
//!    wasmtime-runtime = ["dep:wasmtime", "dep:wasmtime-wasi"]
//!
//!    [dependencies]
//!    wasmtime = { version = "46", optional = true, features = ["component-model", "async"] }
//!    wasmtime-wasi = { version = "46", optional = true }
//!    ```
//! 3. **Implement `WasmtimeSliceHost: SliceRuntimeHost`** behind `#[cfg(feature = "wasmtime-runtime")]`:
//!    - Generate typed host bindings via `wasmtime::component::bindgen!({ path: "../lib-slice-sdk/wit", world: "slice" });`
//!    - In `compile_slice`: compile `wasm_bytes` off the main tick thread with `wasmtime::component::Component::new(&engine, wasm_bytes)` (Cranelift JIT).
//!    - In `instantiate_slice`: build a scoped `wasmtime_wasi::WasiCtxBuilder` strictly from `WasiCapabilityScope`:
//!      * `fs:isolated` -> `preopened_dir(&scope.isolated_dir, "/isolated", DirPerms::all(), FilePerms::all())`
//!      * `fs:read(p)` -> `preopened_dir(p, ..., DirPerms::READ, FilePerms::READ)`
//!      * `fs:write(p)` -> `preopened_dir(p, ..., DirPerms::all(), FilePerms::all())`
//!      * `network:full` -> `inherit_network()`
//!      * `network:domains(list)` -> `socket_addr_check(|addr, _| scope.permits_domain(...))`
//!      * `host:privileged_events` -> gate privileged event subscriptions inside the host `TypedStore` / bus shim.
//!    - Build every slice with `./scripts/build-slices-wasi.sh` to stage `<out>/slices/<id>/{manifest.toml, slice.wasm, assets/}`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use chromaturm_slice_sdk::Slice;

use crate::permissions::{Capability, SliceManifest};

/// Standard WebAssembly binary magic header (`\0asm`).
pub const WASM_MAGIC: [u8; 4] = *b"\0asm";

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

/// Error returned by a [`SliceRuntimeHost`] during compilation or instantiation.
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
    RuntimeUnavailable {
        target: &'static str,
        instructions: &'static str,
    },
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CapabilityDenied(err) => write!(f, "{err}"),
            Self::InvalidWasmBinary { slice_id, reason } => {
                write!(f, "invalid WASM binary for slice '{slice_id}': {reason}")
            }
            Self::SliceNotRegistered(id) => {
                write!(f, "no in-process slice factory registered for '{id}'")
            }
            Self::InstantiationFailed { slice_id, reason } => {
                write!(f, "failed to instantiate slice '{slice_id}': {reason}")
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

/// Validates the 8-byte WebAssembly binary magic + version header (`\0asm` + 4-byte version).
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

/// Uniform runtime host trait bridging offline native slice execution and online
/// Wasmtime 46+ WASI 0.3 (`wasm32-wasip3`) component instantiation.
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

/// Online Wasmtime 46+ (`wasm32-wasip3`) activation seam.
///
/// Validates WASM binary headers and tracks approved [`WasiCapabilityScope`] policies offline;
/// returns [`HostError::RuntimeUnavailable`] with exact activation instructions on instantiation
/// until the online `wasmtime-runtime` Cargo feature is enabled.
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
            instructions: "run `rustup target add wasm32-wasip3`, enable `wasmtime = \"46\"` + `wasmtime-wasi = \"46\"` under feature `wasmtime-runtime`, and build slices with `./scripts/build-slices-wasi.sh`",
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

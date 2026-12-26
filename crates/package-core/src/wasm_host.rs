//! WASI 0.3 (`wasm32-wasip3`) / Wasmtime 46+ Capability Broker seam.
//!
//! Once online with `wasmtime` + `wasmtime-wasi` + `rustup target add wasm32-wasip3`,
//! this module compiles each `/slices/<id>/slice.wasm` on background threads via Cranelift,
//! binds `wit/core-protocol.wit`, and constructs a scoped `WasiCtx` strictly enforcing
//! the approved [`WasiCapabilityScope`].

use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::permissions::Capability;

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
            isolated_dir,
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
                    scope.host_read_paths.push(PathBuf::from(path));
                }
                Capability::FsWrite(path) => {
                    scope.host_write_paths.push(PathBuf::from(path));
                }
                Capability::HostPrivilegedEvents => {
                    scope.allow_privileged_events = true;
                }
            }
        }
        scope
    }

    pub fn permits_domain(&self, domain: &str) -> bool {
        self.allow_network_full || self.allowed_domains.contains(domain)
    }
}

/// Placeholder host handle documenting the Wasmtime 46+ integration boundary.
///
/// In Step 1b (online), this owns `wasmtime::Engine`, compiled `Component` instances,
/// and per-slice `Store<WasiHostState>` implementing `chromaturm_slice_sdk::Slice`.
#[derive(Debug, Default)]
pub struct WasmHostPlaceholder {
    scopes: Vec<WasiCapabilityScope>,
}

impl WasmHostPlaceholder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_scope(&mut self, scope: WasiCapabilityScope) {
        self.scopes.push(scope);
    }

    pub fn scopes(&self) -> &[WasiCapabilityScope] {
        &self.scopes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_scope_enforces_domain_allowlist() {
        let mut approved = BTreeSet::new();
        approved.insert(Capability::NetworkDomains(vec![
            "telemetry.local:443".into(),
        ]));
        let scope = WasiCapabilityScope::from_approved(
            "slice-telemetry",
            PathBuf::from("/tmp/isolated/slice-telemetry"),
            &approved,
        );
        assert!(scope.permits_domain("telemetry.local:443"));
        assert!(!scope.permits_domain("evil.example:443"));
        assert!(!scope.allow_privileged_events);
    }
}

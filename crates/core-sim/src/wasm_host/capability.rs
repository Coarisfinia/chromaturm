use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use crate::permissions::{Capability, SliceManifest};

use super::CapabilityDeniedError;

/// Host-enforced WASI 0.3 capability policy constructed from approved `slices_lock.toml` entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasiCapabilityScope {
    pub slice_id: String,
    pub scenario: Option<String>,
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
            scenario: None,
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

pub(super) fn has_parent_traversal(path: &Path) -> bool {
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

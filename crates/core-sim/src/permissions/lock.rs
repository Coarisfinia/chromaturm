use std::collections::{BTreeMap, BTreeSet};

use super::toml_util::{
    escape_toml, parse_toml_string, parse_toml_string_array, strip_toml_comment,
};
use super::{Capability, SliceManifest};

/// Persisted approval record for one slice in `slices_lock.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedSliceEntry {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub enabled: bool,
    pub approved_capabilities: BTreeSet<Capability>,
}

/// Persisted `slices_lock.toml` storing approved slice hashes and capabilities.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlicesLock {
    pub entries: BTreeMap<String, LockedSliceEntry>,
}

impl SlicesLock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&mut self, entry: LockedSliceEntry) {
        self.entries.insert(entry.id.clone(), entry);
    }

    pub fn get(&self, slice_id: &str) -> Option<&LockedSliceEntry> {
        self.entries.get(slice_id)
    }

    /// Serializes `slices_lock.toml` deterministically.
    pub fn to_toml_string(&self) -> String {
        let mut out = String::from("# Chromaturm persisted slice approvals (slices_lock.toml)\n");
        for entry in self.entries.values() {
            out.push_str("\n[[slice]]\n");
            out.push_str(&format!("id = \"{}\"\n", escape_toml(&entry.id)));
            out.push_str(&format!("version = \"{}\"\n", escape_toml(&entry.version)));
            out.push_str(&format!("sha256 = \"{}\"\n", escape_toml(&entry.sha256)));
            out.push_str(&format!("enabled = {}\n", entry.enabled));
            let caps: Vec<String> = entry
                .approved_capabilities
                .iter()
                .map(|c| format!("\"{}\"", escape_toml(&c.to_canonical_string())))
                .collect();
            out.push_str(&format!("capabilities = [{}]\n", caps.join(", ")));
        }
        out
    }

    /// Parses a `slices_lock.toml` document.
    pub fn parse_toml(input: &str) -> Result<Self, String> {
        let mut lock = Self::new();
        let mut current: Option<LockedSliceEntry> = None;

        for (line_no, raw_line) in input.lines().enumerate() {
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line == "[[slice]]" {
                if let Some(entry) = current.take() {
                    if entry.id.is_empty() {
                        return Err("[[slice]] entry missing 'id'".to_string());
                    }
                    lock.upsert(entry);
                }
                current = Some(LockedSliceEntry {
                    id: String::new(),
                    version: String::new(),
                    sha256: String::new(),
                    enabled: false,
                    approved_capabilities: BTreeSet::new(),
                });
                continue;
            }

            let entry = current.as_mut().ok_or_else(|| {
                format!(
                    "line {}: key-value pair before [[slice]] header",
                    line_no + 1
                )
            })?;
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("line {}: expected key = value", line_no + 1))?;
            let key = key.trim();
            let value = value.trim();

            match key {
                "id" => entry.id = parse_toml_string(value)?,
                "version" => entry.version = parse_toml_string(value)?,
                "sha256" => entry.sha256 = parse_toml_string(value)?,
                "enabled" => {
                    entry.enabled = match value {
                        "true" => true,
                        "false" => false,
                        _ => return Err(format!("line {}: invalid bool '{value}'", line_no + 1)),
                    };
                }
                "capabilities" => {
                    for raw in parse_toml_string_array(value)? {
                        entry.approved_capabilities.insert(Capability::parse(&raw)?);
                    }
                }
                _ => {}
            }
        }

        if let Some(entry) = current {
            if entry.id.is_empty() {
                return Err("[[slice]] entry missing 'id'".to_string());
            }
            lock.upsert(entry);
        }

        Ok(lock)
    }
}

/// Risk-tiered UI toggle default in the Slice Changes Modal (Architecture Section 7.B).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleDefault {
    /// Pre-checked: new slice with zero extra permissions (one-click OK, zero friction).
    On,
    /// Preserves prior enabled/disabled toggle (updated binary with identical permissions).
    PreservePrior(bool),
    /// Unchecked: new or updated slice requesting elevated capabilities (explicit opt-in required).
    Off,
}

impl ToggleDefault {
    pub const fn initial_checked(self) -> bool {
        match self {
            Self::On => true,
            Self::PreservePrior(prior) => prior,
            Self::Off => false,
        }
    }
}

/// Classification of a detected slice change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceChangeKind {
    Unchanged,
    NewZeroExtraPermissions,
    UpdatedIdenticalPermissions,
    NewWithElevatedCapabilities,
    UpdatedWithElevatedCapabilities,
    Removed,
}

/// Diff between previously approved elevated capabilities and currently requested ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermissionDiff {
    pub added: BTreeSet<Capability>,
    pub removed: BTreeSet<Capability>,
    pub unchanged: BTreeSet<Capability>,
}

/// Full risk-tiered evaluation for the Slice Changes Modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskAssessment {
    pub slice_id: String,
    pub change_kind: SliceChangeKind,
    pub toggle_default: ToggleDefault,
    pub badge: Option<&'static str>,
    pub permission_diff: PermissionDiff,
}

/// Evaluates a slice against its previous lockfile entry using the exact Section 7.B matrix:
///
/// 1. New, zero extra permissions -> `ToggleDefault::On`
/// 2. Updated binary, identical permissions -> `ToggleDefault::PreservePrior(prior.enabled)`
///    with badge `"Updated (no new permissions)"`
/// 3. New or updated WITH new/elevated capabilities -> `ToggleDefault::Off` + permission diff
pub fn assess_slice_change(
    manifest: &SliceManifest,
    current_sha256: &str,
    prior: Option<&LockedSliceEntry>,
) -> RiskAssessment {
    let requested = manifest.elevated_capabilities();

    match prior {
        None => {
            if requested.is_empty() {
                RiskAssessment {
                    slice_id: manifest.id.clone(),
                    change_kind: SliceChangeKind::NewZeroExtraPermissions,
                    toggle_default: ToggleDefault::On,
                    badge: Some("New (sandboxed)"),
                    permission_diff: PermissionDiff::default(),
                }
            } else {
                RiskAssessment {
                    slice_id: manifest.id.clone(),
                    change_kind: SliceChangeKind::NewWithElevatedCapabilities,
                    toggle_default: ToggleDefault::Off,
                    badge: Some("New (requires permissions)"),
                    permission_diff: PermissionDiff {
                        added: requested,
                        removed: BTreeSet::new(),
                        unchanged: BTreeSet::new(),
                    },
                }
            }
        }
        Some(prev) => {
            let prev_elevated: BTreeSet<Capability> = prev
                .approved_capabilities
                .iter()
                .filter(|c| c.is_elevated())
                .cloned()
                .collect();

            let added: BTreeSet<Capability> =
                requested.difference(&prev_elevated).cloned().collect();
            let removed: BTreeSet<Capability> =
                prev_elevated.difference(&requested).cloned().collect();
            let unchanged: BTreeSet<Capability> =
                requested.intersection(&prev_elevated).cloned().collect();

            let diff = PermissionDiff {
                added,
                removed,
                unchanged,
            };

            let binary_changed = prev.sha256 != current_sha256;

            if !diff.added.is_empty() {
                RiskAssessment {
                    slice_id: manifest.id.clone(),
                    change_kind: SliceChangeKind::UpdatedWithElevatedCapabilities,
                    toggle_default: ToggleDefault::Off,
                    badge: Some("Updated (new permissions requested)"),
                    permission_diff: diff,
                }
            } else if binary_changed {
                // Updated binary with identical (or fewer) permissions preserves prior state.
                RiskAssessment {
                    slice_id: manifest.id.clone(),
                    change_kind: SliceChangeKind::UpdatedIdenticalPermissions,
                    toggle_default: ToggleDefault::PreservePrior(prev.enabled),
                    badge: Some("Updated (no new permissions)"),
                    permission_diff: diff,
                }
            } else {
                RiskAssessment {
                    slice_id: manifest.id.clone(),
                    change_kind: SliceChangeKind::Unchanged,
                    toggle_default: ToggleDefault::PreservePrior(prev.enabled),
                    badge: None,
                    permission_diff: diff,
                }
            }
        }
    }
}

/// Evaluates a slice present in `slices_lock.toml` that was removed from `/slices/`.
pub fn assess_removed_slice(prior: &LockedSliceEntry) -> RiskAssessment {
    let removed: BTreeSet<Capability> = prior
        .approved_capabilities
        .iter()
        .filter(|c| c.is_elevated())
        .cloned()
        .collect();
    RiskAssessment {
        slice_id: prior.id.clone(),
        change_kind: SliceChangeKind::Removed,
        toggle_default: ToggleDefault::Off,
        badge: Some("Removed (tombstones preserve entities)"),
        permission_diff: PermissionDiff {
            added: BTreeSet::new(),
            removed,
            unchanged: BTreeSet::new(),
        },
    }
}

// --- Minimal zero-dependency TOML helpers for manifest.toml & slices_lock.toml ---

//! Slice manifests, WASI 0.3 Capability model, `slices_lock.toml` persistence,
//! and Risk-Tiered Confirmation defaults (Architecture Section 7.A–7.C).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use chromaturm_slice_sdk::{ElementRegistration, FallbackChain};

/// Validates that a slice identifier is non-empty ASCII `[a-zA-Z0-9_-]`.
///
/// Prevents empty IDs, `.`/`..` traversal, or path separators (`/`, `\`) from
/// escaping sandbox or staging directories when joined onto a base path.
pub fn is_valid_slice_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Host capability declared in `manifest.toml` and brokered by the Thin Core.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// Implicit / auto-granted isolated sandbox directory (`fs:isolated`).
    FsIsolated,
    /// Host-side allowlist permitting outbound connections only to specific domains/ports.
    NetworkDomains(Vec<String>),
    /// Unrestricted outbound sockets (`network:full`).
    NetworkFull,
    /// Explicit host directory read access (`fs:read(path)`).
    FsRead(String),
    /// Explicit host directory write access (`fs:write(path)`).
    FsWrite(String),
    /// Sensitive lifecycle hooks (`host:privileged_events`).
    HostPrivilegedEvents,
}

impl Capability {
    /// Returns `true` if this capability requires explicit user opt-in (risk-tiered OFF default).
    pub fn is_elevated(&self) -> bool {
        !matches!(self, Self::FsIsolated)
    }

    /// Parses a capability token from `manifest.toml` or `slices_lock.toml`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s == "fs:isolated" {
            return Ok(Self::FsIsolated);
        }
        if s == "network:full" {
            return Ok(Self::NetworkFull);
        }
        if s == "host:privileged_events" {
            return Ok(Self::HostPrivilegedEvents);
        }
        if let Some(inner) = s.strip_prefix("fs:read(").and_then(|v| v.strip_suffix(')')) {
            if inner.is_empty() {
                return Err("fs:read(...) requires a non-empty path".to_string());
            }
            return Ok(Self::FsRead(inner.to_string()));
        }
        if let Some(inner) = s
            .strip_prefix("fs:write(")
            .and_then(|v| v.strip_suffix(')'))
        {
            if inner.is_empty() {
                return Err("fs:write(...) requires a non-empty path".to_string());
            }
            return Ok(Self::FsWrite(inner.to_string()));
        }
        if let Some(inner) = s
            .strip_prefix("network:domains(")
            .and_then(|v| v.strip_suffix(')'))
        {
            let mut domains: Vec<String> = inner
                .split(',')
                .map(|d| d.trim().to_string())
                .filter(|d| !d.is_empty())
                .collect();
            if domains.is_empty() {
                return Err("network:domains(...) requires at least one domain".to_string());
            }
            domains.sort();
            domains.dedup();
            return Ok(Self::NetworkDomains(domains));
        }
        Err(format!("unknown capability '{raw}'"))
    }

    pub fn to_canonical_string(&self) -> String {
        match self {
            Self::FsIsolated => "fs:isolated".to_string(),
            Self::NetworkDomains(domains) => format!("network:domains({})", domains.join(",")),
            Self::NetworkFull => "network:full".to_string(),
            Self::FsRead(path) => format!("fs:read({path})"),
            Self::FsWrite(path) => format!("fs:write({path})"),
            Self::HostPrivilegedEvents => "host:privileged_events".to_string(),
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_canonical_string())
    }
}

/// Element fallback declaration parsed from a slice's `manifest.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestElement {
    pub id: String,
    pub tags: Vec<String>,
    pub fallbacks: FallbackChain,
}

impl ManifestElement {
    /// Converts a parsed manifest element into an SDK [`ElementRegistration`].
    pub fn to_element_registration(&self) -> ElementRegistration {
        let mut reg = ElementRegistration::new(self.id.clone(), self.fallbacks.clone());
        for tag in &self.tags {
            reg = reg.with_tag(tag.clone());
        }
        reg
    }
}

/// Parsed `manifest.toml` describing a uniform Chromaturm slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceManifest {
    pub id: String,
    pub version: String,
    pub description: String,
    pub wasm_entry: Option<String>,
    pub capabilities: Vec<Capability>,
    pub elements: Vec<ManifestElement>,
}

impl SliceManifest {
    /// Returns the sorted set of elevated (non-implicit) capabilities requested by this slice.
    pub fn elevated_capabilities(&self) -> BTreeSet<Capability> {
        self.capabilities
            .iter()
            .filter(|c| c.is_elevated())
            .cloned()
            .collect()
    }

    /// Parses a slice `manifest.toml` document (minimal, zero-dependency TOML subset).
    pub fn parse_toml(input: &str) -> Result<Self, String> {
        let mut id = None;
        let mut version = None;
        let mut description = String::new();
        let mut wasm_entry = None;
        let mut capabilities = Vec::new();
        let mut elements: Vec<ManifestElement> = Vec::new();

        enum Section {
            Root,
            Element {
                id: Option<String>,
                tags: Vec<String>,
                fallbacks: Vec<String>,
            },
        }

        let finalize_element =
            |section: Section, elements: &mut Vec<ManifestElement>| -> Result<(), String> {
                if let Section::Element {
                    id,
                    tags,
                    fallbacks,
                } = section
                {
                    let elem_id = id.ok_or("[[elements]] entry is missing 'id'")?;
                    let chain = FallbackChain::from_entries(&fallbacks)?;
                    elements.push(ManifestElement {
                        id: elem_id,
                        tags,
                        fallbacks: chain,
                    });
                }
                Ok(())
            };

        let mut section = Section::Root;

        for (line_no, raw_line) in input.lines().enumerate() {
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line == "[[elements]]" {
                finalize_element(section, &mut elements)?;
                section = Section::Element {
                    id: None,
                    tags: Vec::new(),
                    fallbacks: Vec::new(),
                };
                continue;
            }
            if line.starts_with('[') {
                finalize_element(section, &mut elements)?;
                section = Section::Root;
                continue;
            }

            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("line {}: expected key = value", line_no + 1))?;
            let key = key.trim();
            let value = value.trim();

            match &mut section {
                Section::Root => match key {
                    "id" => id = Some(parse_toml_string(value)?),
                    "version" => version = Some(parse_toml_string(value)?),
                    "description" => description = parse_toml_string(value)?,
                    "wasm" => wasm_entry = Some(parse_toml_string(value)?),
                    "capabilities" => {
                        let raw_caps = parse_toml_string_array(value)?;
                        for raw in raw_caps {
                            capabilities.push(Capability::parse(&raw)?);
                        }
                    }
                    _ => {}
                },
                Section::Element {
                    id: elem_id,
                    tags,
                    fallbacks,
                } => match key {
                    "id" => *elem_id = Some(parse_toml_string(value)?),
                    "tags" => *tags = parse_toml_string_array(value)?,
                    "fallbacks" => *fallbacks = parse_toml_string_array(value)?,
                    _ => {}
                },
            }
        }

        finalize_element(section, &mut elements)?;

        let id = id.ok_or("manifest.toml missing required field 'id'")?;
        if !is_valid_slice_id(&id) {
            return Err(format!(
                "manifest.toml has invalid slice id '{id}': must be non-empty ASCII [a-zA-Z0-9_-]"
            ));
        }
        let version = version.ok_or("manifest.toml missing required field 'version'")?;

        Ok(Self {
            id,
            version,
            description,
            wasm_entry,
            capabilities,
            elements,
        })
    }
}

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

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == '#' && !in_quotes {
            return &line[..idx];
        }
    }
    line
}

fn parse_toml_string(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if !(s.starts_with('"') && s.ends_with('"') && s.len() >= 2) {
        return Err(format!("expected quoted string, found '{raw}'"));
    }
    let inner = &s[1..s.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => return Err("unterminated escape in TOML string".to_string()),
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn parse_toml_string_array(raw: &str) -> Result<Vec<String>, String> {
    let s = raw.trim();
    if !(s.starts_with('[') && s.ends_with(']')) {
        return Err(format!("expected array '[...]', found '{raw}'"));
    }
    let inner = s[1..s.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }

    let mut items = Vec::new();
    let mut start = 0usize;
    let mut in_quotes = false;
    let mut escaped = false;

    for (idx, ch) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == ',' && !in_quotes {
            let segment = inner[start..idx].trim();
            if !segment.is_empty() {
                items.push(parse_toml_string(segment)?);
            }
            start = idx + 1;
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        items.push(parse_toml_string(tail)?);
    }
    Ok(items)
}

fn escape_toml(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest(caps: Vec<Capability>) -> SliceManifest {
        SliceManifest {
            id: "slice-weather".into(),
            version: "0.1.0".into(),
            description: "Acid rain".into(),
            wasm_entry: Some("slice.wasm".into()),
            capabilities: caps,
            elements: Vec::new(),
        }
    }

    #[test]
    fn risk_tiered_defaults_match_section_7_matrix() {
        // 1. New, zero extra permissions -> ON
        let m_safe = sample_manifest(vec![Capability::FsIsolated]);
        let a1 = assess_slice_change(&m_safe, "sha_v1", None);
        assert_eq!(a1.toggle_default, ToggleDefault::On);
        assert!(a1.toggle_default.initial_checked());

        // 2. Updated binary, identical permissions -> PreservePrior
        let prior_enabled = LockedSliceEntry {
            id: "slice-weather".into(),
            version: "0.1.0".into(),
            sha256: "sha_v1".into(),
            enabled: true,
            approved_capabilities: BTreeSet::new(),
        };
        let a2 = assess_slice_change(&m_safe, "sha_v2", Some(&prior_enabled));
        assert_eq!(a2.toggle_default, ToggleDefault::PreservePrior(true));
        assert_eq!(a2.badge, Some("Updated (no new permissions)"));

        // 3a. New with elevated capabilities -> OFF
        let m_net = sample_manifest(vec![Capability::NetworkDomains(vec![
            "api.chromaturm.example:443".into(),
        ])]);
        let a3 = assess_slice_change(&m_net, "sha_v1", None);
        assert_eq!(a3.toggle_default, ToggleDefault::Off);
        assert!(!a3.toggle_default.initial_checked());
        assert_eq!(a3.permission_diff.added.len(), 1);

        // 3b. Updated with newly added elevated capability -> OFF
        let a4 = assess_slice_change(&m_net, "sha_v2", Some(&prior_enabled));
        assert_eq!(a4.toggle_default, ToggleDefault::Off);
        assert_eq!(
            a4.change_kind,
            SliceChangeKind::UpdatedWithElevatedCapabilities
        );
        assert_eq!(a4.permission_diff.added.len(), 1);
    }

    #[test]
    fn slices_lock_toml_roundtrip() {
        let mut lock = SlicesLock::new();
        let mut caps = BTreeSet::new();
        caps.insert(Capability::FsIsolated);
        caps.insert(Capability::NetworkDomains(vec!["cdn.local:443".into()]));

        lock.upsert(LockedSliceEntry {
            id: "slice-needs".into(),
            version: "0.1.0".into(),
            sha256: "deadbeef".into(),
            enabled: true,
            approved_capabilities: caps,
        });

        let encoded = lock.to_toml_string();
        let decoded = SlicesLock::parse_toml(&encoded).expect("valid slices_lock.toml");
        assert_eq!(decoded, lock);
    }

    #[test]
    fn manifest_rejects_unsafe_or_path_traversal_slice_ids() {
        for bad_id in ["", "/", ".", "..", "../escape", "a/b", r"a\b", "bad id"] {
            let toml = format!("id = \"{bad_id}\"\nversion = \"0.1.0\"\n");
            let err = SliceManifest::parse_toml(&toml).unwrap_err();
            assert!(
                err.contains("invalid slice id"),
                "expected invalid slice id error for '{bad_id}', got: {err}"
            );
        }

        let valid = SliceManifest::parse_toml("id = \"slice_ok-01\"\nversion = \"0.1.0\"\n");
        assert!(valid.is_ok());
    }
}

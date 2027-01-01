//! Slice manifests, WASI 0.3 Capability model, `slices_lock.toml` persistence,
//! and Risk-Tiered Confirmation defaults (Architecture Section 7.A–7.C).

use std::collections::BTreeSet;
use std::fmt;

use toml_util::{parse_toml_string, parse_toml_string_array, strip_toml_comment};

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
    pub naming_pool: Option<String>,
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
    pub naming_pools: std::collections::BTreeMap<String, chromaturm_slice_sdk::NamingPool>,
    pub projection_only: bool,
    pub text_assets: std::collections::BTreeMap<String, String>,
}

impl SliceManifest {
    /// Prefer manifest order and retain supplemental tags supplied by the guest.
    pub(crate) fn apply_elements(&self, elements: &mut Vec<ElementRegistration>) {
        for element in &self.elements {
            let mut reg = element.to_element_registration();
            if let Some(old) = elements.iter_mut().find(|e| e.element_id == reg.element_id) {
                for tag in &old.tags {
                    if !reg.tags.contains(tag) {
                        reg.tags.push(tag.clone());
                    }
                }
                old.tags = reg.tags;
            } else {
                elements.push(reg);
            }
        }
    }

    pub fn naming_catalog(&self) -> chromaturm_slice_sdk::NamingCatalog {
        chromaturm_slice_sdk::NamingCatalog {
            bindings: self
                .elements
                .iter()
                .filter_map(|e| Some((e.id.clone(), e.naming_pool.clone()?)))
                .collect(),
            pools: self.naming_pools.clone(),
        }
    }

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
        let mut projection_only = false;
        let mut capabilities = Vec::new();
        let mut elements: Vec<ManifestElement> = Vec::new();

        let mut naming_pools = std::collections::BTreeMap::new();
        enum Section {
            Pool(String),
            Root,
            Element {
                id: Option<String>,
                tags: Vec<String>,
                naming_pool: Option<String>,
                fallbacks: Vec<String>,
            },
        }

        let finalize_element =
            |section: Section, elements: &mut Vec<ManifestElement>| -> Result<(), String> {
                if let Section::Element {
                    id,
                    tags,
                    naming_pool,
                    fallbacks,
                } = section
                {
                    let elem_id = id.ok_or("[[elements]] entry is missing 'id'")?;
                    let chain = FallbackChain::from_entries(&fallbacks)?;
                    elements.push(ManifestElement {
                        id: elem_id,
                        tags,
                        naming_pool,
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
                    naming_pool: None,
                    fallbacks: Vec::new(),
                };
                continue;
            }
            if line.starts_with('[') {
                finalize_element(section, &mut elements)?;
                section = if let Some(name) = line
                    .strip_prefix("[naming.pools.")
                    .and_then(|s| s.strip_suffix(']'))
                {
                    if name.is_empty()
                        || name.len() > 192
                        || naming_pools
                            .insert(name.to_owned(), chromaturm_slice_sdk::NamingPool::default())
                            .is_some()
                    {
                        return Err(format!("invalid or duplicate naming pool '{name}'"));
                    }
                    Section::Pool(name.to_owned())
                } else {
                    Section::Root
                };
                continue;
            }

            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("line {}: expected key = value", line_no + 1))?;
            let key = key.trim();
            let value = value.trim();

            match &mut section {
                Section::Pool(name) => {
                    let pool = naming_pools.get_mut(name).expect("pool created at header");
                    match key {
                        "prefixes" => pool.prefixes = parse_toml_string_array(value)?,
                        "roots" => pool.roots = parse_toml_string_array(value)?,
                        "suffixes" => pool.suffixes = parse_toml_string_array(value)?,
                        _ => {}
                    }
                }
                Section::Root => match key {
                    "id" => id = Some(parse_toml_string(value)?),
                    "version" => version = Some(parse_toml_string(value)?),
                    "description" => description = parse_toml_string(value)?,
                    "wasm" => wasm_entry = Some(parse_toml_string(value)?),
                    "projection_only" => {
                        projection_only = value.parse().map_err(|_| "invalid projection_only")?
                    }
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
                    naming_pool,
                    fallbacks,
                } => match key {
                    "id" => *elem_id = Some(parse_toml_string(value)?),
                    "tags" => *tags = parse_toml_string_array(value)?,
                    "naming_pool" => *naming_pool = Some(parse_toml_string(value)?),
                    "fallback" | "fallbacks" => *fallbacks = parse_toml_string_array(value)?,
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
            naming_pools,
            projection_only,
            text_assets: Default::default(),
            elements,
        })
    }
}

mod lock;
mod toml_util;

pub use lock::{
    LockedSliceEntry, PermissionDiff, RiskAssessment, SliceChangeKind, SlicesLock, ToggleDefault,
    assess_removed_slice, assess_slice_change,
};

#[cfg(test)]
mod tests;

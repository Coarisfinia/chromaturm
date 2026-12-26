//! Core Primitive Floor and compile-time-enforced Ordered Fallback Chains
//! (Architecture Section 7.D).

use core::fmt;

/// Canonical semantic tag identifying colonist/actor pawn entities across slices.
pub const TAG_ACTOR_PAWN: &str = "actor_pawn";

/// Canonical semantic tag identifying powered electronic props (vending kiosks, terminals, etc.).
pub const TAG_POWERED_ELECTRONIC: &str = "powered_electronic";

/// The immutable Core Primitive Floor owned by the Thin Core.
///
/// Guarantees the world remains valid and renderable even if *zero* content
/// slices are loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CorePrimitive {
    /// `core:voxel_solid` — generic collision block
    VoxelSolid,
    /// `core:prop_static` — generic 1x1x1 placeholder object
    PropStatic,
    /// `core:item_generic` — generic scrap item
    ItemGeneric,
    /// `core:actor_pawn` — generic unarmed humanoid
    ActorPawn,
}

impl CorePrimitive {
    pub const fn canonical_id(self) -> &'static str {
        match self {
            Self::VoxelSolid => "core:voxel_solid",
            Self::PropStatic => "core:prop_static",
            Self::ItemGeneric => "core:item_generic",
            Self::ActorPawn => "core:actor_pawn",
        }
    }

    pub const fn inherent_tag(self) -> &'static str {
        match self {
            Self::VoxelSolid => "voxel_solid",
            Self::PropStatic => "prop_static",
            Self::ItemGeneric => "item_generic",
            Self::ActorPawn => TAG_ACTOR_PAWN,
        }
    }

    pub fn from_canonical_id(id: &str) -> Option<Self> {
        match id {
            "core:voxel_solid" => Some(Self::VoxelSolid),
            "core:prop_static" => Some(Self::PropStatic),
            "core:item_generic" => Some(Self::ItemGeneric),
            "core:actor_pawn" => Some(Self::ActorPawn),
            _ => None,
        }
    }
}

impl fmt::Display for CorePrimitive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical_id())
    }
}

/// Ordered entry inside an element's fallback chain.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FallbackEntry {
    /// Specific canonical element ID from another slice (e.g. `"slice_raiders:raider"`).
    SliceElement(String),
    /// Typed semantic tag implemented by any loaded slice (e.g. `"tag:hostile_humanoid"`).
    Tag(String),
    /// Guaranteed Core Primitive Floor.
    CoreFloor(CorePrimitive),
}

impl FallbackEntry {
    /// Parses a manifest fallback string into a strongly typed [`FallbackEntry`].
    pub fn parse(raw: &str) -> Option<Self> {
        if let Some(core) = CorePrimitive::from_canonical_id(raw) {
            return Some(Self::CoreFloor(core));
        }
        if let Some(tag) = raw.strip_prefix("tag:") {
            if !tag.is_empty() {
                return Some(Self::Tag(tag.to_string()));
            }
            return None;
        }
        if raw.contains(':') && !raw.starts_with("core:") {
            return Some(Self::SliceElement(raw.to_string()));
        }
        None
    }

    pub fn canonical_string(&self) -> String {
        match self {
            Self::SliceElement(id) => id.clone(),
            Self::Tag(tag) => format!("tag:{tag}"),
            Self::CoreFloor(primitive) => primitive.canonical_id().to_string(),
        }
    }
}

/// Validated ordered fallback chain that is guaranteed by construction to end
/// with a [`CorePrimitive`] floor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackChain {
    /// Preceding preferred fallbacks (`SliceElement` or `Tag`) in priority order.
    preferences: Vec<FallbackEntry>,
    /// Guaranteed terminal Core Primitive Floor.
    floor: CorePrimitive,
}

impl FallbackChain {
    pub fn builder() -> FallbackChainBuilder {
        FallbackChainBuilder {
            preferences: Vec::new(),
        }
    }

    /// Builds a validated `FallbackChain` from parsed manifest entries.
    /// Rejects chains that do not terminate with a [`CorePrimitive`] floor.
    pub fn from_entries(entries: &[String]) -> Result<Self, String> {
        if entries.is_empty() {
            return Err("fallback chain must not be empty".to_string());
        }
        let mut parsed = Vec::with_capacity(entries.len());
        for raw in entries {
            let entry = FallbackEntry::parse(raw)
                .ok_or_else(|| format!("invalid fallback entry: '{raw}'"))?;
            parsed.push(entry);
        }
        let last = parsed.pop().expect("checked non-empty");
        let floor = match last {
            FallbackEntry::CoreFloor(p) => p,
            other => {
                return Err(format!(
                    "fallback chain must terminate with a core primitive floor, found '{}'",
                    other.canonical_string()
                ));
            }
        };
        if parsed
            .iter()
            .any(|e| matches!(e, FallbackEntry::CoreFloor(_)))
        {
            return Err("core primitive floor may only appear as the final entry".to_string());
        }
        Ok(Self {
            preferences: parsed,
            floor,
        })
    }

    pub fn preferences(&self) -> &[FallbackEntry] {
        &self.preferences
    }

    pub const fn floor(&self) -> CorePrimitive {
        self.floor
    }

    /// Iterates through all entries in resolution order, ending with the Core floor.
    pub fn iter(&self) -> impl Iterator<Item = FallbackEntry> + '_ {
        self.preferences
            .iter()
            .cloned()
            .chain(core::iter::once(FallbackEntry::CoreFloor(self.floor)))
    }
}

/// Type-safe builder requiring an explicit `.floor(CorePrimitive)` call to yield a [`FallbackChain`].
#[derive(Debug, Default)]
pub struct FallbackChainBuilder {
    preferences: Vec<FallbackEntry>,
}

impl FallbackChainBuilder {
    pub fn prefer_element(mut self, element_id: impl Into<String>) -> Self {
        self.preferences
            .push(FallbackEntry::SliceElement(element_id.into()));
        self
    }

    pub fn prefer_tag(mut self, tag: impl Into<String>) -> Self {
        let raw = tag.into();
        let stripped = raw.strip_prefix("tag:").unwrap_or(&raw).to_string();
        self.preferences.push(FallbackEntry::Tag(stripped));
        self
    }

    /// Finalizes the chain with the guaranteed Core Primitive Floor.
    pub fn floor(self, floor: CorePrimitive) -> FallbackChain {
        FallbackChain {
            preferences: self.preferences,
            floor,
        }
    }
}

/// Declaration of a content element registered by a slice along with its tags
/// and guaranteed fallback chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementRegistration {
    pub element_id: String,
    pub tags: Vec<String>,
    pub fallbacks: FallbackChain,
}

impl ElementRegistration {
    pub fn new(element_id: impl Into<String>, fallbacks: FallbackChain) -> Self {
        Self {
            element_id: element_id.into(),
            tags: Vec::new(),
            fallbacks,
        }
    }

    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        let raw = tag.into();
        let normalized = raw.strip_prefix("tag:").unwrap_or(&raw).to_string();
        self.tags.push(normalized);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_enforces_core_floor_and_preserves_order() {
        let chain = FallbackChain::builder()
            .prefer_element("slice_raiders:raider")
            .prefer_tag("tag:hostile_humanoid")
            .floor(CorePrimitive::ActorPawn);

        let all: Vec<FallbackEntry> = chain.iter().collect();
        assert_eq!(
            all,
            vec![
                FallbackEntry::SliceElement("slice_raiders:raider".into()),
                FallbackEntry::Tag("hostile_humanoid".into()),
                FallbackEntry::CoreFloor(CorePrimitive::ActorPawn),
            ]
        );
    }

    #[test]
    fn from_entries_rejects_missing_core_floor() {
        let err = FallbackChain::from_entries(&[
            "slice_raiders:raider".into(),
            "tag:hostile_humanoid".into(),
        ])
        .unwrap_err();
        assert!(err.contains("core primitive floor"));
    }

    #[test]
    fn from_entries_parses_valid_chain() {
        let chain = FallbackChain::from_entries(&[
            "slice_furniture:armchair".into(),
            "tag:seat_1x1".into(),
            "core:prop_static".into(),
        ])
        .unwrap();
        assert_eq!(chain.floor(), CorePrimitive::PropStatic);
        assert_eq!(chain.preferences().len(), 2);
    }
}

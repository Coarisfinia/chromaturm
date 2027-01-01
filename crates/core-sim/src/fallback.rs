//! Core Primitive Floor, Ordered Fallback Chain resolver, and Non-Destructive Tombstone model
//! (Architecture Section 7.D).

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{CorePrimitive, ElementRegistration, FallbackChain, FallbackEntry};

/// Resolution outcome for any canonical element ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedElement {
    /// Provided directly by a currently loaded slice.
    Live(String),
    /// Resolved through the ordered fallback chain to a live element in another slice.
    Fallback {
        original_id: String,
        resolved_id: String,
    },
    /// Fell all the way down to the immutable Core Primitive Floor.
    CoreFloor {
        original_id: String,
        primitive: CorePrimitive,
    },
}

impl ResolvedElement {
    pub fn active_id(&self) -> String {
        match self {
            Self::Live(id) => id.clone(),
            Self::Fallback { resolved_id, .. } => resolved_id.clone(),
            Self::CoreFloor { primitive, .. } => primitive.canonical_id().to_string(),
        }
    }

    pub fn is_live(&self) -> bool {
        matches!(self, Self::Live(_))
    }
}

/// Non-destructive dormant tombstone attached to an entity when its owning slice is removed.
///
/// Preserves the original element ID and opaque slice-private blob so restoring the slice
/// later brings entities back intact unless the player explicitly purges tombstones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityTombstone {
    pub original_element_id: String,
    pub owner_slice_id: String,
    pub serialized_blob: Vec<u8>,
    pub resolved_fallback: String,
}

/// User-facing warning displayed in the Slice Changes Modal when removing a slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalWarning {
    pub original_element_id: String,
    pub resolved_fallback: String,
    pub affected_entities: usize,
}

/// Central registry tracking live slice elements, semantic tags, and known fallback chains.
#[derive(Debug, Default, Clone)]
pub struct FallbackRegistry {
    naming: BTreeMap<String, chromaturm_slice_sdk::NamingCatalog>,
    /// Currently mounted slice -> registered elements.
    slice_elements: BTreeMap<String, Vec<ElementRegistration>>,
    /// Live canonical element ID -> owning slice ID.
    live_elements: BTreeMap<String, String>,
    /// Live semantic tag -> sorted set of live element IDs implementing that tag.
    live_tags: BTreeMap<String, BTreeSet<String>>,
    /// Historical map of known element IDs -> their validated fallback chains
    /// (retained across slice removal so entities can resolve gracefully).
    known_chains: BTreeMap<String, FallbackChain>,
    /// Historical element -> owning slice ID.
    known_owners: BTreeMap<String, String>,
}

impl FallbackRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn install_naming(
        &mut self,
        id: &str,
        catalog: chromaturm_slice_sdk::NamingCatalog,
    ) {
        if !catalog.pools.is_empty() || !catalog.bindings.is_empty() {
            self.naming.insert(id.to_owned(), catalog);
        }
    }
    pub fn element_metadata(&self, id: &str) -> chromaturm_slice_sdk::ElementMetadata {
        let naming_pool = self
            .live_owner(id)
            .and_then(|owner| self.naming.get(owner)?.bindings.get(id))
            .cloned();
        chromaturm_slice_sdk::ElementMetadata {
            naming_pool,
            tags: self.tags_for(id),
        }
    }
    /// Combine contributions in slice ID order regardless of mount order.
    pub fn naming_pool(&self, name: &str) -> Option<chromaturm_slice_sdk::NamingPool> {
        let mut merged = chromaturm_slice_sdk::NamingPool::default();
        for pool in self.naming.values().filter_map(|c| c.pools.get(name)) {
            merged.prefixes.extend_from_slice(&pool.prefixes);
            merged.roots.extend_from_slice(&pool.roots);
            merged.suffixes.extend_from_slice(&pool.suffixes);
        }
        (!merged.roots.is_empty()).then_some(merged)
    }

    /// Registers all elements provided by `slice_id`.
    pub fn register_slice(&mut self, slice_id: &str, elements: Vec<ElementRegistration>) {
        // Clear prior registrations for this slice if hot-reloading.
        self.unregister_slice(slice_id);

        for reg in &elements {
            self.live_elements
                .insert(reg.element_id.clone(), slice_id.to_string());
            self.known_chains
                .insert(reg.element_id.clone(), reg.fallbacks.clone());
            self.known_owners
                .insert(reg.element_id.clone(), slice_id.to_string());

            for tag in &reg.tags {
                self.live_tags
                    .entry(tag.clone())
                    .or_default()
                    .insert(reg.element_id.clone());
            }
        }
        self.slice_elements.insert(slice_id.to_string(), elements);
    }

    /// Unregisters all elements currently provided by `slice_id`, keeping their
    /// fallback chains in `known_chains` for graceful degradation.
    pub fn unregister_slice(&mut self, slice_id: &str) -> Vec<String> {
        self.naming.remove(slice_id);
        let Some(removed) = self.slice_elements.remove(slice_id) else {
            return Vec::new();
        };

        let mut removed_ids = Vec::with_capacity(removed.len());
        for reg in removed {
            removed_ids.push(reg.element_id.clone());
            self.live_elements.remove(&reg.element_id);
            for tag in &reg.tags {
                if let Some(set) = self.live_tags.get_mut(tag) {
                    set.remove(&reg.element_id);
                    if set.is_empty() {
                        self.live_tags.remove(tag);
                    }
                }
            }
        }
        removed_ids
    }

    /// Returns the currently owning live slice for `element_id`, if mounted.
    pub fn live_owner(&self, element_id: &str) -> Option<&str> {
        self.live_elements.get(element_id).map(String::as_str)
    }

    /// Returns the last known owner slice for `element_id` (even if unmounted).
    pub fn known_owner(&self, element_id: &str) -> Option<&str> {
        self.known_owners.get(element_id).map(String::as_str)
    }

    /// Returns the registered semantic tags for a currently live `element_id`
    /// (or the inherent tag for a [`CorePrimitive`] floor element).
    pub fn tags_for(&self, element_id: &str) -> Vec<String> {
        if let Some(core) = CorePrimitive::from_canonical_id(element_id) {
            return vec![core.inherent_tag().to_string()];
        }
        let Some(slice_id) = self.live_elements.get(element_id) else {
            return Vec::new();
        };
        let Some(elements) = self.slice_elements.get(slice_id) else {
            return Vec::new();
        };
        elements
            .iter()
            .find(|reg| reg.element_id == element_id)
            .map(|reg| reg.tags.clone())
            .unwrap_or_default()
    }

    /// Returns `true` if `element_id` currently carries semantic `tag`
    /// (normalizing optional `"tag:"` prefix and honoring [`CorePrimitive`] inherent tags).
    pub fn has_tag(&self, element_id: &str, tag: &str) -> bool {
        let normalized = tag.strip_prefix("tag:").unwrap_or(tag);
        if let Some(core) = CorePrimitive::from_canonical_id(element_id) {
            return core.inherent_tag() == normalized;
        }
        self.live_tags
            .get(normalized)
            .is_some_and(|set| set.contains(element_id))
    }

    /// Resolves `element_id` against live elements, ordered fallbacks, and the Core floor.
    pub fn resolve(&self, element_id: &str) -> ResolvedElement {
        if let Some(core) = CorePrimitive::from_canonical_id(element_id) {
            return ResolvedElement::CoreFloor {
                original_id: element_id.to_string(),
                primitive: core,
            };
        }

        if self.live_elements.contains_key(element_id) {
            return ResolvedElement::Live(element_id.to_string());
        }

        if let Some(chain) = self.known_chains.get(element_id) {
            for entry in chain.iter() {
                match entry {
                    FallbackEntry::SliceElement(target) => {
                        if self.live_elements.contains_key(&target) {
                            return ResolvedElement::Fallback {
                                original_id: element_id.to_string(),
                                resolved_id: target,
                            };
                        }
                    }
                    FallbackEntry::Tag(tag) => {
                        if let Some(first_match) =
                            self.live_tags.get(&tag).and_then(|set| set.iter().next())
                        {
                            return ResolvedElement::Fallback {
                                original_id: element_id.to_string(),
                                resolved_id: first_match.clone(),
                            };
                        }
                    }
                    FallbackEntry::CoreFloor(primitive) => {
                        return ResolvedElement::CoreFloor {
                            original_id: element_id.to_string(),
                            primitive,
                        };
                    }
                }
            }
        }

        // Unregistered element falls back safely to the generic static prop floor.
        ResolvedElement::CoreFloor {
            original_id: element_id.to_string(),
            primitive: CorePrimitive::PropStatic,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_live_then_specific_element_then_tag_then_core_floor() {
        let mut reg = FallbackRegistry::new();

        let zombie = ElementRegistration::new(
            "slice_zombies:zombie",
            FallbackChain::builder()
                .prefer_element("slice_raiders:raider")
                .prefer_tag("tag:hostile_humanoid")
                .floor(CorePrimitive::ActorPawn),
        )
        .with_tag("hostile_humanoid");

        let raider = ElementRegistration::new(
            "slice_raiders:raider",
            FallbackChain::builder()
                .prefer_tag("tag:hostile_humanoid")
                .floor(CorePrimitive::ActorPawn),
        )
        .with_tag("hostile_humanoid");

        let drone_thug = ElementRegistration::new(
            "slice_gangs:thug",
            FallbackChain::builder().floor(CorePrimitive::ActorPawn),
        )
        .with_tag("hostile_humanoid");

        reg.register_slice("slice-zombies", vec![zombie]);
        reg.register_slice("slice-raiders", vec![raider]);
        reg.register_slice("slice-gangs", vec![drone_thug]);

        // 1. Live
        assert_eq!(
            reg.resolve("slice_zombies:zombie"),
            ResolvedElement::Live("slice_zombies:zombie".into())
        );

        // 2. Remove zombies -> falls back to specific slice_raiders:raider
        reg.unregister_slice("slice-zombies");
        assert_eq!(
            reg.resolve("slice_zombies:zombie"),
            ResolvedElement::Fallback {
                original_id: "slice_zombies:zombie".into(),
                resolved_id: "slice_raiders:raider".into(),
            }
        );

        // 3. Remove raiders -> falls back to tag:hostile_humanoid (slice_gangs:thug)
        reg.unregister_slice("slice-raiders");
        assert_eq!(
            reg.resolve("slice_zombies:zombie"),
            ResolvedElement::Fallback {
                original_id: "slice_zombies:zombie".into(),
                resolved_id: "slice_gangs:thug".into(),
            }
        );

        // 4. Remove gangs -> falls back to guaranteed Core Primitive Floor (core:actor_pawn)
        reg.unregister_slice("slice-gangs");
        assert_eq!(
            reg.resolve("slice_zombies:zombie"),
            ResolvedElement::CoreFloor {
                original_id: "slice_zombies:zombie".into(),
                primitive: CorePrimitive::ActorPawn,
            }
        );
    }
}

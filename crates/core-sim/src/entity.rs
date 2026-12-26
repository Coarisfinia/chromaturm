//! Generational [`EntityId`] allocator and Core entity table.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{EntityId, ExpressionId, NeedKind, RenderMeshId, Transform};

use crate::fallback::EntityTombstone;

/// Core-owned metadata for a live entity.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityRecord {
    pub id: EntityId,
    /// Original canonical element ID requested when spawned (e.g. `"slice_zombies:zombie"`).
    pub element_id: String,
    /// Currently projected element ID (matches `element_id` when live, or a resolved fallback).
    pub active_element_id: String,
    pub transform: Transform,
    pub prev_transform: Transform,
    pub mesh: Option<RenderMeshId>,
    pub expression: ExpressionId,
    pub needs: BTreeMap<NeedKind, f32>,
    /// Non-destructive tombstone preserved while the entity's owning slice is absent.
    pub tombstone: Option<EntityTombstone>,
}

#[derive(Debug)]
struct Slot {
    generation: u32,
    record: Option<EntityRecord>,
}

/// Generational entity registry preventing ABA stale-handle bugs.
#[derive(Debug, Default)]
pub struct EntityRegistry {
    slots: Vec<Slot>,
    free_indices: Vec<u32>,
    live_count: usize,
}

impl EntityRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn(
        &mut self,
        element_id: impl Into<String>,
        active_element_id: impl Into<String>,
        transform: Transform,
        mesh: Option<RenderMeshId>,
    ) -> EntityId {
        let element_id = element_id.into();
        let active_element_id = active_element_id.into();

        let (index, generation) = if let Some(free_idx) = self.free_indices.pop() {
            let slot = &mut self.slots[free_idx as usize];
            debug_assert!(slot.record.is_none());
            (free_idx, slot.generation)
        } else {
            let idx = u32::try_from(self.slots.len()).expect("entity index overflow");
            self.slots.push(Slot {
                generation: 1,
                record: None,
            });
            (idx, 1)
        };

        let id = EntityId::new(index, generation);
        let record = EntityRecord {
            id,
            element_id,
            active_element_id,
            transform,
            prev_transform: transform,
            mesh,
            expression: ExpressionId::Neutral,
            needs: BTreeMap::new(),
            tombstone: None,
        };
        self.slots[index as usize].record = Some(record);
        self.live_count += 1;
        id
    }

    pub fn despawn(&mut self, id: EntityId) -> Option<EntityRecord> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        let removed = slot.record.take()?;
        slot.generation = slot.generation.wrapping_add(1).max(1);
        self.free_indices.push(id.index);
        self.live_count -= 1;
        Some(removed)
    }

    pub fn is_alive(&self, id: EntityId) -> bool {
        self.slots
            .get(id.index as usize)
            .is_some_and(|slot| slot.generation == id.generation && slot.record.is_some())
    }

    pub fn get(&self, id: EntityId) -> Option<&EntityRecord> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation == id.generation {
            slot.record.as_ref()
        } else {
            None
        }
    }

    pub fn get_mut(&mut self, id: EntityId) -> Option<&mut EntityRecord> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation == id.generation {
            slot.record.as_mut()
        } else {
            None
        }
    }

    pub fn len(&self) -> usize {
        self.live_count
    }

    pub fn is_empty(&self) -> bool {
        self.live_count == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &EntityRecord> {
        self.slots.iter().filter_map(|slot| slot.record.as_ref())
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut EntityRecord> {
        self.slots
            .iter_mut()
            .filter_map(|slot| slot.record.as_mut())
    }

    /// Permanently converts tombstoned entities to their resolved fallback and strips tombstones.
    pub fn purge_tombstones(&mut self) -> usize {
        let mut purged = 0;
        for record in self.iter_mut() {
            if let Some(tombstone) = record.tombstone.take() {
                record.element_id = tombstone.resolved_fallback;
                purged += 1;
            }
        }
        purged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generational_ids_prevent_stale_access() {
        let mut reg = EntityRegistry::new();
        let e1 = reg.spawn(
            "slice_needs:pawn",
            "slice_needs:pawn",
            Transform::IDENTITY,
            None,
        );
        assert!(reg.is_alive(e1));
        assert_eq!(reg.len(), 1);

        let removed = reg.despawn(e1).expect("should despawn live entity");
        assert_eq!(removed.id, e1);
        assert!(!reg.is_alive(e1));
        assert!(reg.despawn(e1).is_none());

        let e2 = reg.spawn(
            "slice_needs:pawn",
            "slice_needs:pawn",
            Transform::IDENTITY,
            None,
        );
        assert_eq!(e2.index, e1.index);
        assert_ne!(e2.generation, e1.generation);
        assert!(!reg.is_alive(e1));
        assert!(reg.is_alive(e2));
    }
}

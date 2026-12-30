//! Generational [`EntityId`] allocator, domain-agnostic Core entity table,
//! and prioritized expression stack (Architecture Section 3, Tier 1).

use std::cmp::Ordering;
use std::collections::BTreeMap;

use chromaturm_slice_sdk::{EntityId, ExpressionId, RenderMeshId, Transform};

use crate::fallback::EntityTombstone;

/// One slice-owned expression entry on an entity's prioritized expression stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionSlot {
    pub source_slice: String,
    pub expression: ExpressionId,
    pub priority: u8,
    /// Tick at which this slot automatically expires (`None` = persistent until replaced).
    pub expires_at_tick: Option<u64>,
    /// Tick when this slot was last written (deterministic recency tie-breaker).
    pub updated_tick: u64,
}

/// Core-owned domain-agnostic metadata for a live entity.
///
/// Gameplay-specific stats (such as colonist needs) are owned exclusively by
/// their vertical slices (`slice-needs`) in Tier 2/3 rather than mirrored here.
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
    /// Effective resolved expression projected to the renderer.
    pub expression: ExpressionId,
    /// Per-`source_slice` prioritized expression stack slots.
    pub expression_slots: BTreeMap<String, ExpressionSlot>,
    /// Non-destructive tombstone preserved while the entity's owning slice is absent.
    pub tombstone: Option<EntityTombstone>,
}

impl EntityRecord {
    /// Inserts or updates `source_slice`'s expression slot on this entity.
    ///
    /// - `ttl_ticks == 0` creates a persistent slot (`expires_at_tick = None`).
    /// - `ttl_ticks > 0` sets `expires_at_tick = Some(current_tick + ttl_ticks)` so it
    ///   remains active for `ttl_ticks` ticks (including `current_tick`) and expires on
    ///   `current_tick + ttl_ticks`.
    pub fn set_expression_slot(
        &mut self,
        source_slice: String,
        expression: ExpressionId,
        priority: u8,
        ttl_ticks: u32,
        current_tick: u64,
    ) {
        let expires_at_tick = if ttl_ticks == 0 {
            None
        } else {
            Some(current_tick.saturating_add(u64::from(ttl_ticks)))
        };
        self.expression_slots.insert(
            source_slice.clone(),
            ExpressionSlot {
                source_slice,
                expression,
                priority,
                expires_at_tick,
                updated_tick: current_tick,
            },
        );
    }

    /// Prunes expired expression slots (`expires_at_tick <= current_tick`) and resolves
    /// the highest-priority remaining slot deterministically regardless of slice mount order.
    ///
    /// Returns `Some(new_expression)` if the effective expression changed, or `None` if unchanged.
    pub fn resolve_expression(&mut self, current_tick: u64) -> Option<ExpressionId> {
        self.expression_slots
            .retain(|_, slot| slot.expires_at_tick.is_none_or(|exp| exp > current_tick));

        let winner = self.expression_slots.values().max_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| a.updated_tick.cmp(&b.updated_tick))
                // Deterministic tie-breaker: lexicographically earlier slice ID wins regardless of mount order.
                .then_with(|| match a.source_slice.cmp(&b.source_slice) {
                    Ordering::Less => Ordering::Greater,
                    Ordering::Greater => Ordering::Less,
                    Ordering::Equal => Ordering::Equal,
                })
        });

        let effective = winner.map_or(ExpressionId::Neutral, |slot| slot.expression);
        if effective != self.expression {
            self.expression = effective;
            Some(effective)
        } else {
            None
        }
    }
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
            expression_slots: BTreeMap::new(),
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
        self.purge_tombstones_for_slice(None)
    }

    /// Permanently strips dormant tombstones for `slice_id` (or all slices when `None`),
    /// committing each affected entity's `element_id` to its resolved fallback.
    pub fn purge_tombstones_for_slice(&mut self, slice_id: Option<&str>) -> usize {
        let mut purged = 0;
        for record in self.iter_mut() {
            let matches = record
                .tombstone
                .as_ref()
                .is_some_and(|t| slice_id.is_none_or(|target| t.owner_slice_id == target));
            if matches && let Some(tombstone) = record.tombstone.take() {
                record.element_id = tombstone.resolved_fallback.clone();
                record.active_element_id = tombstone.resolved_fallback;
                purged += 1;
            }
        }
        purged
    }

    pub(crate) fn slot_generations(&self) -> Vec<u32> {
        self.slots.iter().map(|slot| slot.generation).collect()
    }

    pub(crate) fn free_indices(&self) -> Vec<u32> {
        self.free_indices.clone()
    }

    pub(crate) fn restore_from_raw(
        &mut self,
        slot_generations: &[u32],
        free_indices: &[u32],
        records: &BTreeMap<EntityId, EntityRecord>,
    ) {
        self.slots = slot_generations
            .iter()
            .map(|&generation| Slot {
                generation: generation.max(1),
                record: None,
            })
            .collect();
        self.free_indices = free_indices.to_vec();
        self.live_count = 0;
        for (&id, record) in records {
            if let Some(slot) = self.slots.get_mut(id.index as usize) {
                slot.generation = id.generation.max(1);
                slot.record = Some(record.clone());
                self.live_count += 1;
            }
        }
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

    #[test]
    fn prioritized_expression_stack_overrides_and_expires_cleanly() {
        let mut reg = EntityRegistry::new();
        let id = reg.spawn(
            "slice_movement:runner_pawn",
            "slice_movement:runner_pawn",
            Transform::IDENTITY,
            None,
        );
        let rec = reg.get_mut(id).unwrap();

        // Persistent low-priority Happy baseline from slice-needs.
        rec.set_expression_slot("slice-needs".into(), ExpressionId::Happy, 10, 0, 0);
        assert_eq!(rec.resolve_expression(0), Some(ExpressionId::Happy));

        // Short high-priority Annoyed burst from faulty-vending (TTL = 2 ticks: active ticks 1, 2).
        rec.set_expression_slot(
            "slice-faulty-vending".into(),
            ExpressionId::Annoyed,
            80,
            2,
            1,
        );
        // Even if slice-needs refreshes baseline Happy later in the same tick, Annoyed wins!
        rec.set_expression_slot("slice-needs".into(), ExpressionId::Happy, 10, 0, 1);
        assert_eq!(rec.resolve_expression(1), Some(ExpressionId::Annoyed));
        assert_eq!(rec.resolve_expression(2), None);
        assert_eq!(rec.expression, ExpressionId::Annoyed);

        // Tick 3: TTL expired -> cleanly reverts back to baseline Happy!
        assert_eq!(rec.resolve_expression(3), Some(ExpressionId::Happy));
        assert_eq!(rec.expression, ExpressionId::Happy);
    }
}

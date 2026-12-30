//! Deterministic opportunistic planning for `slice-common-sense`:
//! - Visibility (fog-of-war) and safety (active hazard) gating
//! - Opportunistic pocket-fill before heavy hauls within `radius N`
//! - Automatic Shrink Ray prep queuing ahead of bulky furniture hauls
//! - Slice-extensible custom opportunity rule evaluation

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CoreCommand, EntityId, RawTypedStore, TAG_POWERED_ELECTRONIC, TickOutput, TryReserveCmd,
    TypedStore, Vec3, VoxelPos, WorldQuery,
};
use lib_common_sense_contract::{
    JOB_KIND_POCKET_FILL, JOB_KIND_SHRINK_PREP, OpportunityRuleTriggeredEvent,
};
use lib_inventory_contract::{
    ContainerKind, PawnInventorySnapshot, WORLD_ITEMS_SNAPSHOT_KEY, WorldItemsSnapshot,
    entity_inventory_snapshot_key,
};
use lib_jobs_contract::{JobKind, JobPriority, JobSpec, PreTaskOpportunityEvent, PrependSubJobCmd};
use lib_worldgen_contract::{FogVisibilitySnapshot, WORLDGEN_FOG_VISIBILITY_KEY};

use crate::content::SHRINK_RAY_ITEM_NAME;
use crate::state::{CommonSenseSlice, PendingCustomRule, PendingPocketFill, PendingShrinkPrep};

const CAPACITY_EPSILON: f32 = 1e-4;
const POCKET_RESERVATION_TTL_TICKS: u32 = 40;

#[derive(Debug, Clone, Copy)]
struct ContainerBudget {
    container_entity: EntityId,
    kind_rank: u8,
    remaining_weight_kg: f32,
    remaining_volume_l: f32,
}

impl CommonSenseSlice {
    pub(super) fn evaluate_pre_task_opportunity(
        &mut self,
        ev: &PreTaskOpportunityEvent,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let Some(pawn_tf) = query.entity_transform(ev.pawn) else {
            return;
        };
        let search_center = ev
            .target_entity
            .and_then(|e| query.entity_transform(e))
            .map(|tf| tf.position)
            .or_else(|| ev.target_voxel.map(voxel_center))
            .unwrap_or(pawn_tf.position);

        let fog_snap = store.get(WORLDGEN_FOG_VISIBILITY_KEY).ok().flatten();

        if ev.kind == JobKind::Haul {
            let world_items = store
                .get(WORLD_ITEMS_SNAPSHOT_KEY)
                .ok()
                .flatten()
                .unwrap_or_default();
            let pawn_inv = store
                .get(entity_inventory_snapshot_key(ev.pawn))
                .ok()
                .flatten();

            if self.is_haul_target_bulky(ev.target_entity, &world_items, query)
                && let Some(ref inv) = pawn_inv
            {
                // Queue Shrink Ray prep first (if applicable) and Pocket-Fill alongside it.
                // `slice-jobs` chains multiple `PrependSubJobCmd` calls deterministically.
                if let Some(target_entity) = ev.target_entity {
                    self.try_queue_shrink_prep(
                        ev,
                        target_entity,
                        inv,
                        &world_items,
                        fog_snap.as_ref(),
                        query,
                        out,
                    );
                }
                self.try_queue_pocket_fill(
                    ev,
                    search_center,
                    inv,
                    &world_items,
                    fog_snap.as_ref(),
                    query,
                    out,
                );
            }
        }

        self.evaluate_custom_rules(ev, search_center, fog_snap.as_ref(), query, out);
    }

    fn is_tile_visible(
        &self,
        pos: VoxelPos,
        fog_snap: Option<&FogVisibilitySnapshot>,
        require_visible: bool,
    ) -> bool {
        if !require_visible {
            return true;
        }
        match fog_snap {
            Some(fog) => fog.is_voxel_revealed(pos),
            None => true,
        }
    }

    fn is_tile_safe(&self, pos: VoxelPos, require_safe: bool) -> bool {
        if !require_safe {
            return true;
        }
        !self.hazard_tiles.contains_key(&pos) && !self.hazard_entities.values().any(|&hp| hp == pos)
    }

    fn is_haul_target_bulky(
        &self,
        target_entity: Option<EntityId>,
        world_items: &WorldItemsSnapshot,
        query: &dyn WorldQuery,
    ) -> bool {
        let Some(target) = target_entity else {
            return false;
        };
        if let Some(entry) = world_items.items.iter().find(|i| i.entity == target) {
            return entry.effective_weight_kg >= self.config.bulky_weight_threshold_kg
                || entry.effective_volume_l >= self.config.bulky_volume_threshold_l;
        }
        query.entity_has_tag(target, TAG_POWERED_ELECTRONIC)
    }

    fn find_pawn_shrink_tool(&self, inv: &PawnInventorySnapshot) -> Option<(EntityId, f32)> {
        let all_items = inv
            .equipped
            .iter()
            .chain(inv.carried_in_hands.iter())
            .chain(inv.contained_items.iter());

        let mut best: Option<(EntityId, f32)> = None;
        for item in all_items {
            let scale = if let Some(&s) = self.prep_tools.get(&item.entity) {
                Some(s)
            } else if item.name == SHRINK_RAY_ITEM_NAME {
                Some(self.config.shrink_ray_target_scale)
            } else {
                None
            };
            if let Some(s) = scale {
                match best {
                    None => best = Some((item.entity, s)),
                    Some((prev_id, _)) if item.entity < prev_id => best = Some((item.entity, s)),
                    _ => {}
                }
            }
        }
        best
    }

    // allow-reason: internal helper receives explicit read-only tick context
    #[allow(clippy::too_many_arguments)]
    fn try_queue_shrink_prep(
        &mut self,
        ev: &PreTaskOpportunityEvent,
        target_entity: EntityId,
        inv: &PawnInventorySnapshot,
        world_items: &WorldItemsSnapshot,
        fog_snap: Option<&FogVisibilitySnapshot>,
        query: &dyn WorldQuery,
        out: &mut TickOutput,
    ) {
        let Some((tool_entity, target_scale)) = self.find_pawn_shrink_tool(inv) else {
            return;
        };
        let Some(target_tf) = query.entity_transform(target_entity) else {
            return;
        };

        // Guard against double-shrinking via local ledger, in-flight preps, and live scale.
        if self.shrunk_entities.contains(&target_entity)
            || self
                .pending_shrinks
                .values()
                .any(|p| p.target_entity == target_entity)
        {
            return;
        }
        if let Some(entry) = world_items.items.iter().find(|i| i.entity == target_entity)
            && entry.shrink_scale <= target_scale + 0.01
        {
            return;
        }

        let target_voxel = ev
            .target_voxel
            .unwrap_or_else(|| pos_to_voxel(target_tf.position));
        if !self.is_tile_visible(target_voxel, fog_snap, self.config.require_revealed_fog) {
            self.fog_blocked_candidates = self.fog_blocked_candidates.saturating_add(1);
            return;
        }
        if !self.is_tile_safe(target_voxel, self.config.require_safe_tiles) {
            self.hazard_blocked_candidates = self.hazard_blocked_candidates.saturating_add(1);
            return;
        }

        let sub_job_id = self.allocate_sub_job_id();
        self.pending_shrinks.insert(
            sub_job_id,
            PendingShrinkPrep {
                sub_job_id,
                parent_job_id: ev.job_id,
                pawn: ev.pawn,
                target_entity,
                tool_entity,
                target_shrink_scale: target_scale,
            },
        );
        self.shrink_preps_queued = self.shrink_preps_queued.saturating_add(1);

        // Intentionally leave `target_entity: None` so the parent haul job retains its
        // exclusive Core reservation on the bulky target while this shrink prep runs.
        out.push_contract_command(&PrependSubJobCmd {
            parent_job_id: ev.job_id,
            sub_job: JobSpec {
                job_id: sub_job_id,
                kind: JobKind::Custom(JOB_KIND_SHRINK_PREP),
                title: "Shrink Ray Prep".into(),
                target_entity: None,
                target_voxel: Some(target_voxel),
                required_work_ticks: 1,
                priority: JobPriority::URGENT,
                pre_task_hook_tag: None,
            },
        });
    }

    // allow-reason: internal helper receives explicit read-only tick context
    #[allow(clippy::too_many_arguments)]
    fn try_queue_pocket_fill(
        &mut self,
        ev: &PreTaskOpportunityEvent,
        search_center: Vec3,
        inv: &PawnInventorySnapshot,
        world_items: &WorldItemsSnapshot,
        fog_snap: Option<&FogVisibilitySnapshot>,
        query: &dyn WorldQuery,
        out: &mut TickOutput,
    ) {
        if self.config.max_pocket_items_per_haul == 0 {
            return;
        }

        let mut budgets: Vec<ContainerBudget> = inv
            .containers
            .iter()
            .filter(|c| {
                matches!(
                    c.kind,
                    ContainerKind::DefaultPockets
                        | ContainerKind::WornPack
                        | ContainerKind::ChromeImplant
                )
            })
            .map(|c| ContainerBudget {
                container_entity: c.container_entity,
                kind_rank: c.kind.as_u8(),
                remaining_weight_kg: (c.max_weight_kg - c.used_weight_kg).max(0.0),
                remaining_volume_l: (c.max_volume_l - c.used_volume_l).max(0.0),
            })
            .collect();
        budgets.sort_by_key(|b| (b.kind_rank, b.container_entity.to_u64()));
        if budgets.is_empty() {
            return;
        }

        let claimed_items: BTreeSet<EntityId> =
            self.pending_pocket_fills.values().map(|p| p.item).collect();

        // Collect eligible candidates within `radius N`, gated strictly by liveness,
        // reservation, visibility (fog-of-war), and tile safety (hazards).
        let mut candidates: Vec<(u32, EntityId, VoxelPos, f32, f32)> = Vec::new();
        for item in &world_items.items {
            if item.entity == ev.pawn
                || Some(item.entity) == ev.target_entity
                || item.is_container
                || claimed_items.contains(&item.entity)
            {
                continue;
            }
            if item.effective_weight_kg >= self.config.bulky_weight_threshold_kg
                || item.effective_volume_l >= self.config.bulky_volume_threshold_l
            {
                continue;
            }
            let Some(item_tf) = query.entity_transform(item.entity) else {
                continue;
            };
            if query.is_reserved(item.entity).is_some() {
                continue;
            }

            let dist = search_center.distance(item_tf.position);
            if dist > self.config.search_radius {
                continue;
            }
            let item_voxel = pos_to_voxel(item_tf.position);
            if !self.is_tile_visible(item_voxel, fog_snap, self.config.require_revealed_fog) {
                self.fog_blocked_candidates = self.fog_blocked_candidates.saturating_add(1);
                continue;
            }
            if !self.is_tile_safe(item_voxel, self.config.require_safe_tiles) {
                self.hazard_blocked_candidates = self.hazard_blocked_candidates.saturating_add(1);
                continue;
            }

            let dist_mm = (dist.max(0.0) * 1000.0).round() as u32;
            candidates.push((
                dist_mm,
                item.entity,
                item_voxel,
                item.effective_weight_kg,
                item.effective_volume_l,
            ));
        }

        // Deterministic sort: nearest first, tie-broken strictly by `EntityId`.
        candidates.sort_by_key(|&(dist_mm, entity, _, _, _)| (dist_mm, entity.to_u64()));

        let mut picked = 0u8;
        for (_, item_entity, item_voxel, weight_kg, volume_l) in candidates {
            if picked >= self.config.max_pocket_items_per_haul {
                break;
            }
            let chosen = budgets.iter_mut().find(|b| {
                weight_kg <= b.remaining_weight_kg + CAPACITY_EPSILON
                    && volume_l <= b.remaining_volume_l + CAPACITY_EPSILON
            });
            let Some(budget) = chosen else {
                self.capacity_blocked_candidates =
                    self.capacity_blocked_candidates.saturating_add(1);
                continue;
            };

            budget.remaining_weight_kg = (budget.remaining_weight_kg - weight_kg).max(0.0);
            budget.remaining_volume_l = (budget.remaining_volume_l - volume_l).max(0.0);
            let container = budget.container_entity;
            let sub_job_id = self.allocate_sub_job_id();

            self.pending_pocket_fills.insert(
                sub_job_id,
                PendingPocketFill {
                    sub_job_id,
                    parent_job_id: ev.job_id,
                    pawn: ev.pawn,
                    item: item_entity,
                    container,
                    weight_kg,
                    volume_l,
                },
            );
            self.pocket_fills_queued = self.pocket_fills_queued.saturating_add(1);
            picked = picked.saturating_add(1);

            out.push_command(CoreCommand::TryReserve(TryReserveCmd {
                target: item_entity,
                claimant: ev.pawn,
                ttl_ticks: POCKET_RESERVATION_TTL_TICKS,
            }));
            out.push_contract_command(&PrependSubJobCmd {
                parent_job_id: ev.job_id,
                sub_job: JobSpec {
                    job_id: sub_job_id,
                    kind: JobKind::Custom(JOB_KIND_POCKET_FILL),
                    title: "Pocket-Fill Loot".into(),
                    target_entity: Some(item_entity),
                    target_voxel: Some(item_voxel),
                    required_work_ticks: 1,
                    priority: JobPriority::URGENT,
                    pre_task_hook_tag: None,
                },
            });
        }
    }

    fn evaluate_custom_rules(
        &mut self,
        ev: &PreTaskOpportunityEvent,
        search_center: Vec3,
        fog_snap: Option<&FogVisibilitySnapshot>,
        query: &dyn WorldQuery,
        out: &mut TickOutput,
    ) {
        let matching_rules: Vec<_> = self
            .rules
            .values()
            .filter(|r| r.match_job_kind == ev.kind)
            .cloned()
            .collect();

        for rule in matching_rules {
            let (chosen_entity, chosen_voxel) = if let Some(ref tag) = rule.required_target_tag {
                let mut nearby: Vec<(u32, EntityId, VoxelPos)> = Vec::new();
                for ent in query.entities_in_radius(search_center, rule.search_radius) {
                    if ent == ev.pawn || Some(ent) == ev.target_entity {
                        continue;
                    }
                    if !query.entity_has_tag(ent, tag) || query.is_reserved(ent).is_some() {
                        continue;
                    }
                    let Some(tf) = query.entity_transform(ent) else {
                        continue;
                    };
                    let vox = pos_to_voxel(tf.position);
                    if !self.is_tile_visible(vox, fog_snap, rule.require_visible) {
                        self.fog_blocked_candidates = self.fog_blocked_candidates.saturating_add(1);
                        continue;
                    }
                    if !self.is_tile_safe(vox, rule.require_safe) {
                        self.hazard_blocked_candidates =
                            self.hazard_blocked_candidates.saturating_add(1);
                        continue;
                    }
                    let dist_mm = (search_center.distance(tf.position).max(0.0) * 1000.0) as u32;
                    nearby.push((dist_mm, ent, vox));
                }
                nearby.sort_by_key(|&(d, e, _)| (d, e.to_u64()));
                match nearby.first() {
                    Some(&(_, ent, vox)) => (Some(ent), Some(vox)),
                    None => continue,
                }
            } else {
                let vox = ev
                    .target_voxel
                    .unwrap_or_else(|| pos_to_voxel(search_center));
                if !self.is_tile_visible(vox, fog_snap, rule.require_visible) {
                    self.fog_blocked_candidates = self.fog_blocked_candidates.saturating_add(1);
                    continue;
                }
                if !self.is_tile_safe(vox, rule.require_safe) {
                    self.hazard_blocked_candidates =
                        self.hazard_blocked_candidates.saturating_add(1);
                    continue;
                }
                (None, Some(vox))
            };

            let sub_job_id = self.allocate_sub_job_id();
            self.pending_custom_rules.insert(
                sub_job_id,
                PendingCustomRule {
                    sub_job_id,
                    parent_job_id: ev.job_id,
                    pawn: ev.pawn,
                    rule_id: rule.rule_id.clone(),
                    target_entity: chosen_entity,
                    target_voxel: chosen_voxel,
                },
            );
            self.custom_rules_triggered = self.custom_rules_triggered.saturating_add(1);

            out.push_contract_command(&PrependSubJobCmd {
                parent_job_id: ev.job_id,
                sub_job: JobSpec {
                    job_id: sub_job_id,
                    kind: rule.sub_job_kind,
                    title: rule.sub_job_title.clone(),
                    target_entity: chosen_entity,
                    target_voxel: chosen_voxel,
                    required_work_ticks: rule.work_ticks.max(1),
                    priority: JobPriority::URGENT,
                    pre_task_hook_tag: None,
                },
            });
            out.push_contract_event(&OpportunityRuleTriggeredEvent {
                rule_id: rule.rule_id,
                pawn: ev.pawn,
                parent_job_id: ev.job_id,
                sub_job_id,
                target_entity: chosen_entity,
                target_voxel: chosen_voxel,
            });
        }
    }
}

fn voxel_center(pos: VoxelPos) -> Vec3 {
    Vec3::new(pos.x as f32 + 0.5, pos.y as f32, pos.z as f32 + 0.5)
}

fn pos_to_voxel(pos: Vec3) -> VoxelPos {
    VoxelPos::new(
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    )
}

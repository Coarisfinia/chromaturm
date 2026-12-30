//! Slice-extensible custom opportunity rule evaluation for `slice-common-sense`.

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CoreCommand, EntityId, TickOutput, TryReserveCmd, Vec3, VoxelPos, WorldQuery,
};
use lib_common_sense_contract::OpportunityRuleTriggeredEvent;
use lib_jobs_contract::{JobPriority, JobSpec, PreTaskOpportunityEvent, PrependSubJobCmd};
use lib_worldgen_contract::FogVisibilitySnapshot;

use crate::state::{CommonSenseSlice, PendingCustomRule};

use super::opportunistic::{POCKET_RESERVATION_TTL_TICKS, pos_to_voxel};

impl CommonSenseSlice {
    pub(super) fn evaluate_custom_rules(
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

        let mut claimed_targets: BTreeSet<EntityId> = self
            .pending_custom_rules
            .values()
            .filter_map(|p| p.target_entity)
            .collect();

        for rule in matching_rules {
            let (chosen_entity, chosen_voxel) = if let Some(ref tag) = rule.required_target_tag {
                let mut nearby: Vec<(u32, EntityId, VoxelPos)> = Vec::new();
                for ent in query.entities_in_radius(search_center, rule.search_radius) {
                    if ent == ev.pawn
                        || Some(ent) == ev.target_entity
                        || claimed_targets.contains(&ent)
                    {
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
                    if !self.is_tile_safe(vox, rule.require_safe, query) {
                        self.hazard_blocked_candidates =
                            self.hazard_blocked_candidates.saturating_add(1);
                        continue;
                    }
                    let dist_mm =
                        (search_center.distance(tf.position).max(0.0) * 1000.0).round() as u32;
                    nearby.push((dist_mm, ent, vox));
                }
                nearby.sort_by_key(|&(d, e, _)| (d, e.to_u64()));
                match nearby.first() {
                    Some(&(_, ent, vox)) => {
                        claimed_targets.insert(ent);
                        (Some(ent), Some(vox))
                    }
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
                if !self.is_tile_safe(vox, rule.require_safe, query) {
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

            if let Some(ent) = chosen_entity {
                out.push_command(CoreCommand::TryReserve(TryReserveCmd {
                    target: ent,
                    claimant: ev.pawn,
                    ttl_ticks: POCKET_RESERVATION_TTL_TICKS,
                }));
            }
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

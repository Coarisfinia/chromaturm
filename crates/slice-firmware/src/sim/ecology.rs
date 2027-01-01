//! Periodic firmware ecology stepping: emitter TTLs, immunity pruning, overclock expiry,
//! active infection glitches/expressions, wireless proximity propagation, and cleanup.

use chromaturm_slice_sdk::{
    CoreCommand, EntityId, ExpressionId, RawTypedStore, SetExpressionCmd, TAG_ACTOR_PAWN,
    TAG_POWERED_ELECTRONIC, TickOutput, TypedStore, Vec3, WorldQuery,
};
use lib_firmware_contract::{
    ActiveInfection, ChromeGlitchEvent, ChromeOverclockExpiredEvent, FirmwareInfectedEvent,
    FirmwareStrain, REPEATER_RADIUS_TILES, REPEATER_SIGNAL_STRENGTH, compute_infection_chance_pct,
    effective_bandwidth,
};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};
use lib_stat_contract::tags::{BANDWIDTH, STABILITY, TEMPO};
use lib_stat_contract::{
    ApplyStatModifierCmd, ModifyStatCmd, RemoveRigAttachmentCmd, RemoveStatModifierCmd,
    SetRigAttachmentCmd, entity_stat_snapshot_key,
};

use crate::SLICE_ID;
use crate::content::{
    ATTACHMENT_CHROME_OVERCLOCK_GLOW, ATTACHMENT_FACEPLATE_POPUP_AD, MODIFIER_FIRMWARE_BANDWIDTH,
    MODIFIER_FIRMWARE_STABILITY, MODIFIER_OVERCLOCK_STABILITY, MODIFIER_OVERCLOCK_TEMPO,
    faceplate_corruption_attachment,
};
use crate::state::FirmwareSlice;

impl FirmwareSlice {
    /// Runs periodic tick maintenance: emitter TTL expiry, immunity pruning, overclock expiry,
    /// active infection glitches/expressions, and wireless proximity contagion propagation.
    pub(crate) fn step_ecology(
        &mut self,
        tick: u64,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        for emitter in self.emitters.values_mut() {
            if !emitter.active {
                continue;
            }
            if let Some(ttl) = emitter.remaining_ttl_ticks.as_mut() {
                if *ttl <= 1 {
                    emitter.active = false;
                    emitter.remaining_ttl_ticks = None;
                } else {
                    *ttl -= 1;
                }
            }
        }

        let mut empty_imm_entities = Vec::new();
        for (&entity, list) in &mut self.immunities {
            let before = list.len();
            list.retain(|i| tick < i.expires_tick);
            if list.len() != before {
                self.dirty_entities.insert(entity);
            }
            if list.is_empty() {
                empty_imm_entities.push(entity);
            }
        }
        for entity in empty_imm_entities {
            self.immunities.remove(&entity);
        }

        let expired_overclocks: Vec<EntityId> = self
            .overclocks
            .iter()
            .filter(|(_, oc)| tick >= oc.expires_tick)
            .map(|(&entity, _)| entity)
            .collect();
        for entity in expired_overclocks {
            self.overclocks.remove(&entity);
            self.clear_overclock_effects(entity, out);
            self.dirty_entities.insert(entity);
            out.push_contract_event(&ChromeOverclockExpiredEvent {
                target: entity,
                tick,
            });
        }

        let infected_ids: Vec<EntityId> = self.infections.keys().copied().collect();
        for entity in infected_ids {
            if query.entity_transform(entity).is_none() {
                continue;
            }
            let is_pawn = query.entity_has_tag(entity, TAG_ACTOR_PAWN);
            let Some(inf) = self.infections.get_mut(&entity) else {
                continue;
            };
            if is_pawn {
                out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                    entity,
                    ExpressionId::CyberpsychosisTwitch,
                    65,
                    2,
                    SLICE_ID,
                )));
            }
            let interval = inf.strain.glitch_interval_ticks();
            if tick.saturating_sub(inf.last_glitch_tick) >= interval {
                inf.last_glitch_tick = tick;
                inf.glitch_count = inf.glitch_count.saturating_add(1);
                let drain = inf.strain.glitch_stability_drain();
                let strain = inf.strain;
                self.total_glitches = self.total_glitches.saturating_add(1);
                *self.entity_glitch_totals.entry(entity).or_insert(0) += 1;
                self.dirty_entities.insert(entity);

                if is_pawn {
                    out.push_contract_command(&ModifyStatCmd::new(entity, STABILITY, -drain));
                }
                out.push_contract_event(&ChromeGlitchEvent {
                    entity,
                    strain,
                    stability_drain: drain,
                    tick,
                });
            }
        }

        let mut sources: Vec<(EntityId, Vec3, f32, u8, FirmwareStrain, bool)> = Vec::new();
        for (&emitter_id, emitter) in &self.emitters {
            if !emitter.active
                || emitter.radius_tiles <= f32::EPSILON
                || emitter.signal_strength == 0
            {
                continue;
            }
            if let Some(tf) = query.entity_transform(emitter_id) {
                sources.push((
                    emitter_id,
                    tf.position,
                    emitter.radius_tiles,
                    emitter.signal_strength,
                    emitter.strain,
                    false,
                ));
            }
        }
        for (&carrier, inf) in &self.infections {
            if !inf.strain.is_repeater_capable() {
                continue;
            }
            if let Some(tf) = query.entity_transform(carrier) {
                sources.push((
                    carrier,
                    tf.position,
                    REPEATER_RADIUS_TILES,
                    REPEATER_SIGNAL_STRENGTH,
                    inf.strain,
                    true,
                ));
            }
        }

        for (source_id, center, radius, strength, strain, via_repeater) in sources {
            let candidates = query.entities_in_radius(center, radius);
            for target in candidates {
                if target == source_id
                    || self.infections.contains_key(&target)
                    || self.emitters.get(&target).is_some_and(|e| e.active)
                    || self.is_immune(target, strain, tick)
                {
                    continue;
                }
                let is_pawn = query.entity_has_tag(target, TAG_ACTOR_PAWN);
                let is_machine = query.entity_has_tag(target, TAG_POWERED_ELECTRONIC);
                if !is_pawn && !is_machine {
                    continue;
                }
                let Some(t_pos) = query.entity_transform(target).map(|t| t.position) else {
                    continue;
                };
                let dist = super::distance_3d(center, t_pos);
                let target_bw = if is_pawn {
                    let snap = store.get(entity_stat_snapshot_key(target)).ok().flatten();
                    effective_bandwidth(snap.as_ref())
                } else {
                    10.0
                };
                let chance = compute_infection_chance_pct(strength, dist, radius, target_bw);
                if chance == 0 {
                    continue;
                }
                if chance >= 100 || self.next_roll_percent() < chance {
                    self.apply_infection(
                        tick,
                        target,
                        strain,
                        Some(source_id),
                        via_repeater,
                        is_pawn,
                        out,
                    );
                    if !via_repeater && let Some(em) = self.emitters.get_mut(&source_id) {
                        em.infections_caused = em.infections_caused.saturating_add(1);
                    }
                }
            }
        }
    }

    // allow-reason: internal helper consolidates infection state, modifiers, rig overlay, and event emission
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_infection(
        &mut self,
        tick: u64,
        target: EntityId,
        strain: FirmwareStrain,
        source_emitter: Option<EntityId>,
        via_repeater: bool,
        is_pawn: bool,
        out: &mut TickOutput,
    ) {
        let severity = strain.default_severity();
        self.infections.insert(
            target,
            ActiveInfection {
                strain,
                source_emitter,
                infected_tick: tick,
                severity,
                last_glitch_tick: tick,
                glitch_count: 0,
            },
        );
        self.total_infections = self.total_infections.saturating_add(1);
        self.dirty_entities.insert(target);

        if is_pawn {
            out.push_contract_command(&ApplyStatModifierCmd::new(
                target,
                STABILITY,
                MODIFIER_FIRMWARE_STABILITY,
                strain.stability_penalty(),
                None,
                SLICE_ID,
            ));
            out.push_contract_command(&ApplyStatModifierCmd::new(
                target,
                BANDWIDTH,
                MODIFIER_FIRMWARE_BANDWIDTH,
                strain.bandwidth_penalty(),
                None,
                SLICE_ID,
            ));
            out.push_contract_command(&SetRigAttachmentCmd::new(
                target,
                faceplate_corruption_attachment(strain),
            ));
            out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                target,
                ExpressionId::CyberpsychosisTwitch,
                65,
                2,
                SLICE_ID,
            )));
            self.faceplate_corrupted.insert(target);
        }

        let mut prov = RecordProvenanceCmd::new(
            target,
            ProvenanceEventKind::Damaged,
            format!("caught {} rogue firmware", strain.display_name()),
        )
        .with_tick(tick);
        if let Some(src) = source_emitter {
            prov = prov.with_actor(src);
        }
        out.push_contract_command(&prov);

        out.push_contract_event(&FirmwareInfectedEvent {
            target,
            strain,
            source_emitter,
            severity,
            via_repeater,
        });
    }

    pub(crate) fn clear_infection_effects(&mut self, target: EntityId, out: &mut TickOutput) {
        out.push_contract_command(&RemoveStatModifierCmd::new(
            target,
            STABILITY,
            MODIFIER_FIRMWARE_STABILITY,
            SLICE_ID,
        ));
        out.push_contract_command(&RemoveStatModifierCmd::new(
            target,
            BANDWIDTH,
            MODIFIER_FIRMWARE_BANDWIDTH,
            SLICE_ID,
        ));
        if self.faceplate_corrupted.remove(&target) {
            out.push_contract_command(&RemoveRigAttachmentCmd::new(
                target,
                ATTACHMENT_FACEPLATE_POPUP_AD,
            ));
            out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                target,
                ExpressionId::Neutral,
                0,
                1,
                SLICE_ID,
            )));
        }
    }

    pub(crate) fn clear_overclock_effects(&mut self, target: EntityId, out: &mut TickOutput) {
        out.push_contract_command(&RemoveStatModifierCmd::new(
            target,
            TEMPO,
            MODIFIER_OVERCLOCK_TEMPO,
            SLICE_ID,
        ));
        out.push_contract_command(&RemoveStatModifierCmd::new(
            target,
            STABILITY,
            MODIFIER_OVERCLOCK_STABILITY,
            SLICE_ID,
        ));
        out.push_contract_command(&RemoveRigAttachmentCmd::new(
            target,
            ATTACHMENT_CHROME_OVERCLOCK_GLOW,
        ));
    }

    pub(crate) fn handle_entity_despawned(&mut self, id: EntityId, out: &mut TickOutput) {
        self.emitters.remove(&id);
        let had_infection = self.infections.remove(&id).is_some();
        let had_faceplate = self.faceplate_corrupted.contains(&id);
        if had_infection || had_faceplate {
            self.clear_infection_effects(id, out);
            self.dirty_entities.insert(id);
        }
        if self.overclocks.remove(&id).is_some() {
            self.clear_overclock_effects(id, out);
            self.dirty_entities.insert(id);
        }
        if self.immunities.remove(&id).is_some() {
            self.dirty_entities.insert(id);
        }
        self.entity_glitch_totals.remove(&id);
        self.entity_patch_totals.remove(&id);
        if self.selected_target == Some(id) {
            self.selected_target = None;
        }
    }
}

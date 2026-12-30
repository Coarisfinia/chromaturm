//! Field jury-rigging handler (on-the-spot salvage surgery without a surgery bench).

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{EntityId, RawTypedStore, TickOutput, TypedStore, WorldQuery};
use lib_provenance_contract::{
    EntityArchetype, JuryRigCompletedEvent, JuryRigPartCmd, JuryRigRecord, JuryRigRejectReason,
    JuryRigRejectedEvent, ProvenanceEntry, ProvenanceEventKind,
};
use lib_stat_contract::tags::STABILITY;
use lib_stat_contract::{
    ApplyStatModifierCmd, BodyPartId, RemoveRigAttachmentCmd, RemoveStatModifierCmd,
    SetRigAttachmentCmd, SetStatCmd, body_part_to_socket, entity_stat_snapshot_key,
};

use crate::SLICE_ID;
use crate::content::{
    JURY_RIG_RESTORE_FRACTION, JURY_RIG_STABILITY_PENALTY, MODIFIER_JURY_RIG_STABILITY,
    jury_rig_attachment_id, jury_rig_prosthetic_attachment,
};
use crate::state::ProvenanceSlice;

impl ProvenanceSlice {
    pub(super) fn handle_jury_rig(
        &mut self,
        tick: u64,
        cmd: JuryRigPartCmd,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let mut reject = |reason: JuryRigRejectReason| {
            self.rejected_jury_rigs = self.rejected_jury_rigs.saturating_add(1);
            out.push_contract_event(&JuryRigRejectedEvent {
                pawn: cmd.pawn,
                target_part: cmd.target_part,
                salvage_entity: cmd.salvage_entity,
                reason,
            });
        };

        if query.entity_transform(cmd.pawn).is_none() {
            reject(JuryRigRejectReason::PawnNotFound);
            return;
        }
        if body_part_to_socket(cmd.target_part).is_none() {
            reject(JuryRigRejectReason::PartNotRigSocket);
            return;
        }
        if self.jury_rigs.contains_key(&(cmd.pawn, cmd.target_part)) {
            reject(JuryRigRejectReason::SocketAlreadyJuryRigged);
            return;
        }

        // Verify the target anatomical part is missing (`HP <= 0`) AND every ancestor limb is intact.
        let stat_snap = store.get(entity_stat_snapshot_key(cmd.pawn)).ok().flatten();
        let part_hp = stat_snap
            .as_ref()
            .and_then(|snap| snap.effective_body_part(cmd.target_part))
            .unwrap_or_else(|| cmd.target_part.max_hp());
        if part_hp > f32::EPSILON {
            reject(JuryRigRejectReason::PartAlreadyIntact);
            return;
        }
        let mut cursor = cmd.target_part.parent();
        while let Some(ancestor) = cursor {
            let anc_hp = stat_snap
                .as_ref()
                .and_then(|snap| snap.effective_body_part(ancestor))
                .unwrap_or_else(|| ancestor.max_hp());
            if anc_hp <= f32::EPSILON {
                reject(JuryRigRejectReason::ParentPartMissing);
                return;
            }
            cursor = ancestor.parent();
        }

        // Guard against self-installation, despawned/missing salvage entities, and double-installation.
        if cmd.salvage_entity == cmd.pawn || query.entity_transform(cmd.salvage_entity).is_none() {
            reject(JuryRigRejectReason::SalvageEntityMissing);
            return;
        }
        if self.installed_salvage.contains_key(&cmd.salvage_entity) {
            reject(JuryRigRejectReason::SalvageAlreadyInstalled);
            return;
        }

        let pawn_name = self.ensure_named(cmd.pawn, EntityArchetype::Pawn, None);
        let salvage_name = if let Some(label) = cmd.salvage_label_override {
            let trimmed = label.trim().to_string();
            if !trimmed.is_empty() {
                self.names.insert(
                    cmd.salvage_entity,
                    (EntityArchetype::SalvagedPart, trimmed.clone()),
                );
                trimmed
            } else {
                self.ensure_named(cmd.salvage_entity, EntityArchetype::SalvagedPart, None)
            }
        } else {
            self.ensure_named(cmd.salvage_entity, EntityArchetype::SalvagedPart, None)
        };

        if cmd.disassemble_source {
            let salvage_entry = ProvenanceEntry {
                tick,
                kind: ProvenanceEventKind::Salvaged,
                actor_id: Some(cmd.pawn),
                actor_display_name: pawn_name.clone(),
                target_part: None,
                detail: format!("Field-disassembled from {salvage_name}"),
            };
            self.append_entry(cmd.salvage_entity, salvage_entry, out);
        }

        let restored_hp = (cmd.target_part.max_hp() * JURY_RIG_RESTORE_FRACTION)
            .round()
            .max(1.0);
        let record = JuryRigRecord {
            pawn: cmd.pawn,
            part: cmd.target_part,
            salvage_entity: cmd.salvage_entity,
            salvage_name: salvage_name.clone(),
            installed_tick: tick,
            restored_hp,
            stability_penalty: JURY_RIG_STABILITY_PENALTY,
        };
        self.jury_rigs.insert((cmd.pawn, cmd.target_part), record);
        self.installed_salvage
            .insert(cmd.salvage_entity, (cmd.pawn, cmd.target_part));

        // Aggregate `-Stability` penalty across all active jury-rigged sockets on this pawn.
        let pawn_rig_count = self
            .jury_rigs
            .keys()
            .filter(|(p, _)| *p == cmd.pawn)
            .count() as f32;
        let total_stability_penalty = JURY_RIG_STABILITY_PENALTY * pawn_rig_count;

        // 1. Restore partial limb HP in `slice-anatomy` / `slice-pawn-stats`.
        out.push_contract_command(&SetStatCmd::for_body_part(
            cmd.pawn,
            cmd.target_part,
            restored_hp,
        ));
        // 2. Apply transparent `-Stability` tradeoff via `lib-stat-contract`.
        out.push_contract_command(&ApplyStatModifierCmd::new(
            cmd.pawn,
            STABILITY,
            MODIFIER_JURY_RIG_STABILITY,
            total_stability_penalty,
            None,
            SLICE_ID,
        ));
        // 3. Mount visibly mismatched industrial salvage prosthetic on the procedural rig.
        if let Some(attachment) =
            jury_rig_prosthetic_attachment(cmd.target_part, cmd.salvage_entity)
        {
            out.push_contract_command(&SetRigAttachmentCmd::new(cmd.pawn, attachment));
        }

        // 4. Append provenance lineage to BOTH the salvaged part AND recipient pawn.
        let part_label = cmd.target_part.display_name();
        self.append_entry(
            cmd.salvage_entity,
            ProvenanceEntry {
                tick,
                kind: ProvenanceEventKind::JuryRigged,
                actor_id: Some(cmd.pawn),
                actor_display_name: pawn_name,
                target_part: Some(cmd.target_part),
                detail: format!("Jury-rigged onto {part_label} socket"),
            },
            out,
        );
        self.append_entry(
            cmd.pawn,
            ProvenanceEntry {
                tick,
                kind: ProvenanceEventKind::JuryRigged,
                actor_id: Some(cmd.salvage_entity),
                actor_display_name: salvage_name.clone(),
                target_part: Some(cmd.target_part),
                detail: format!("Jury-rigged {salvage_name} onto {part_label} socket"),
            },
            out,
        );

        out.push_contract_event(&JuryRigCompletedEvent {
            pawn: cmd.pawn,
            target_part: cmd.target_part,
            salvage_entity: cmd.salvage_entity,
            salvage_name,
            restored_hp,
            stability_penalty: JURY_RIG_STABILITY_PENALTY,
        });
    }

    /// Reconciles active jury-rigs whose rigged body part (or an ancestor) dropped to `0 HP`.
    /// Clears the socket & salvage lock, detaches the procedural prosthetic, and recalculates
    /// or removes the pawn's `-Stability` tradeoff modifier.
    pub(super) fn reconcile_broken_jury_rigs(
        &mut self,
        tick: u64,
        broken: Vec<(EntityId, BodyPartId)>,
        out: &mut TickOutput,
    ) -> bool {
        let mut affected_pawns: BTreeSet<EntityId> = BTreeSet::new();
        for key in broken {
            if let Some(rec) = self.jury_rigs.remove(&key) {
                self.installed_salvage.remove(&rec.salvage_entity);
                out.push_contract_command(&RemoveRigAttachmentCmd::new(
                    rec.pawn,
                    jury_rig_attachment_id(rec.part, rec.salvage_entity),
                ));
                let part_label = rec.part.display_name();
                self.append_entry(
                    rec.pawn,
                    ProvenanceEntry {
                        tick,
                        kind: ProvenanceEventKind::Removed,
                        actor_id: Some(rec.salvage_entity),
                        actor_display_name: rec.salvage_name,
                        target_part: Some(rec.part),
                        detail: format!("lost jury-rigged {part_label} prosthetic"),
                    },
                    out,
                );
                self.dirty_lineages.insert(rec.pawn);
                affected_pawns.insert(rec.pawn);
            }
        }
        for pawn in &affected_pawns {
            let remaining = self.jury_rigs.keys().filter(|(p, _)| p == pawn).count() as f32;
            if remaining > 0.0 {
                out.push_contract_command(&ApplyStatModifierCmd::new(
                    *pawn,
                    STABILITY,
                    MODIFIER_JURY_RIG_STABILITY,
                    JURY_RIG_STABILITY_PENALTY * remaining,
                    None,
                    SLICE_ID,
                ));
            } else {
                out.push_contract_command(&RemoveStatModifierCmd::new(
                    *pawn,
                    STABILITY,
                    MODIFIER_JURY_RIG_STABILITY,
                    SLICE_ID,
                ));
            }
        }
        !affected_pawns.is_empty()
    }
}

//! Command handlers and megacorp signal-interference seeding for `slice-firmware`.

use chromaturm_slice_sdk::{
    EntityId, RawTypedStore, TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery,
};
use lib_firmware_contract::{
    ActiveOverclock, ChromeOverclockedEvent, DeactivateFirmwareEmitterCmd, EmitterSourceKind,
    FirmwareActionRejectReason, FirmwareActionRejectedEvent, FirmwareEmitterSnapshot,
    FirmwarePatchedEvent, FirmwareStrain, MAX_NETRUNNER_LINK_RANGE, MIN_OVERCLOCK_BANDWIDTH,
    MIN_PATCH_BANDWIDTH, OverclockChromeCmd, PatchFirmwareCmd, RegisterFirmwareEmitterCmd,
    StrainImmunity, compute_overclock_profile, compute_patch_immunity_ticks,
    compute_patch_success_pct, effective_bandwidth,
};
use lib_provenance_contract::{ProvenanceEventKind, RecordProvenanceCmd};
use lib_stat_contract::tags::{STABILITY, TEMPO};
use lib_stat_contract::{ApplyStatModifierCmd, SetRigAttachmentCmd, entity_stat_snapshot_key};
use lib_vending_contract::{MegacorpRetaliationEvent, RetaliationKind};

use crate::SLICE_ID;
use crate::content::{
    MODIFIER_OVERCLOCK_STABILITY, MODIFIER_OVERCLOCK_TEMPO, chrome_overclock_attachment,
};
use crate::state::FirmwareSlice;

impl FirmwareSlice {
    pub(crate) fn handle_register_emitter(&mut self, cmd: RegisterFirmwareEmitterCmd) {
        let prev_infections = self
            .emitters
            .get(&cmd.emitter_id)
            .map_or(0, |e| e.infections_caused);
        self.emitters.insert(
            cmd.emitter_id,
            FirmwareEmitterSnapshot {
                emitter_id: cmd.emitter_id,
                source_kind: cmd.source_kind,
                label: cmd.label,
                strain: cmd.strain,
                radius_tiles: cmd.radius_tiles.max(0.0),
                signal_strength: cmd.signal_strength.min(100),
                active: true,
                remaining_ttl_ticks: cmd.ttl_ticks,
                infections_caused: prev_infections,
            },
        );
    }

    pub(crate) fn handle_deactivate_emitter(
        &mut self,
        cmd: DeactivateFirmwareEmitterCmd,
        out: &mut TickOutput,
    ) {
        if let Some(emitter) = self.emitters.get_mut(&cmd.emitter_id) {
            emitter.active = false;
            emitter.remaining_ttl_ticks = None;
        } else {
            out.push_contract_event(&FirmwareActionRejectedEvent {
                actor: cmd.emitter_id,
                target: cmd.emitter_id,
                reason: FirmwareActionRejectReason::EmitterNotFound,
            });
        }
    }

    /// Hooks `slice-vending`'s `MegacorpRetaliationEvent::SignalInterference` into a live
    /// rogue firmware emitter centered on the tampered vending machine.
    pub(crate) fn handle_megacorp_retaliation(
        &mut self,
        ev: MegacorpRetaliationEvent,
        tick: u64,
        out: &mut TickOutput,
    ) {
        if ev.kind != RetaliationKind::SignalInterference {
            return;
        }
        let strain = if ev.severity >= 3 {
            FirmwareStrain::ViralAdware
        } else {
            FirmwareStrain::CorpJammer
        };
        let radius = (5.0 + f32::from(ev.severity.min(5))).min(12.0);
        let strength = 75u8.saturating_add(ev.severity.saturating_mul(5)).min(100);
        let label = if ev.corp_name.is_empty() {
            "Megacorp Signal Jammer".to_string()
        } else {
            format!("{} Signal Retaliation", ev.corp_name)
        };
        self.handle_register_emitter(RegisterFirmwareEmitterCmd {
            emitter_id: ev.machine_id,
            source_kind: EmitterSourceKind::MegacorpRetaliation,
            label,
            strain,
            radius_tiles: radius,
            signal_strength: strength,
            ttl_ticks: Some(200),
        });
        self.megacorp_emitters_seeded = self.megacorp_emitters_seeded.saturating_add(1);
        out.push_contract_command(
            &RecordProvenanceCmd::new(
                ev.machine_id,
                ProvenanceEventKind::Custom,
                format!(
                    "megacorp signal interference broadcast ({})",
                    strain.display_name()
                ),
            )
            .with_actor(ev.offender)
            .with_tick(tick),
        );
    }

    pub(crate) fn handle_patch(
        &mut self,
        tick: u64,
        cmd: PatchFirmwareCmd,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let Some(nr_pos) = query.entity_transform(cmd.netrunner).map(|t| t.position) else {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::ActorNotFound,
                out,
            );
            return;
        };
        let Some(target_pos) = query.entity_transform(cmd.target).map(|t| t.position) else {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::TargetNotFound,
                out,
            );
            return;
        };
        if super::distance_3d(nr_pos, target_pos) > MAX_NETRUNNER_LINK_RANGE {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::OutOfRange,
                out,
            );
            return;
        }

        let nr_snap = store
            .get(entity_stat_snapshot_key(cmd.netrunner))
            .ok()
            .flatten();
        let nr_bw = effective_bandwidth(nr_snap.as_ref());
        if nr_bw < MIN_PATCH_BANDWIDTH {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::InsufficientBandwidth,
                out,
            );
            return;
        }

        let active_infection = self.infections.get(&cmd.target).copied();
        let active_emitter_strain = self
            .emitters
            .get(&cmd.target)
            .filter(|e| e.active)
            .map(|e| e.strain);

        let (strain, severity) = match (active_infection, active_emitter_strain) {
            (Some(inf), _) => (inf.strain, inf.severity),
            (None, Some(s)) => (s, s.default_severity()),
            (None, None) => {
                emit_reject(
                    cmd.netrunner,
                    cmd.target,
                    FirmwareActionRejectReason::NotInfected,
                    out,
                );
                return;
            }
        };

        let success_pct = compute_patch_success_pct(nr_bw, severity);
        if success_pct < 100 && self.next_roll_percent() >= success_pct {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::InsufficientBandwidth,
                out,
            );
            return;
        }

        if active_infection.is_some() {
            self.infections.remove(&cmd.target);
            self.clear_infection_effects(cmd.target, out);
        }
        if let Some(emitter) = self.emitters.get_mut(&cmd.target)
            && emitter.active
        {
            emitter.active = false;
            emitter.remaining_ttl_ticks = None;
        }

        let immunity_until_tick = tick.saturating_add(compute_patch_immunity_ticks(nr_bw));
        let imm_list = self.immunities.entry(cmd.target).or_default();
        if let Some(existing) = imm_list.iter_mut().find(|i| i.strain == strain) {
            existing.expires_tick = existing.expires_tick.max(immunity_until_tick);
        } else {
            imm_list.push(StrainImmunity {
                strain,
                expires_tick: immunity_until_tick,
            });
        }

        self.total_patches = self.total_patches.saturating_add(1);
        *self.entity_patch_totals.entry(cmd.target).or_insert(0) += 1;
        self.dirty_entities.insert(cmd.target);

        out.push_contract_command(
            &RecordProvenanceCmd::new(
                cmd.target,
                ProvenanceEventKind::Repaired,
                format!("patched {} rogue firmware", strain.display_name()),
            )
            .with_actor(cmd.netrunner)
            .with_tick(tick),
        );
        out.push_contract_event(&FirmwarePatchedEvent {
            netrunner: cmd.netrunner,
            target: cmd.target,
            cleared_strain: strain,
            immunity_until_tick,
        });
    }

    pub(crate) fn handle_overclock(
        &mut self,
        tick: u64,
        cmd: OverclockChromeCmd,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let Some(nr_pos) = query.entity_transform(cmd.netrunner).map(|t| t.position) else {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::ActorNotFound,
                out,
            );
            return;
        };
        let Some(target_pos) = query.entity_transform(cmd.target).map(|t| t.position) else {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::TargetNotFound,
                out,
            );
            return;
        };
        if !query.entity_has_tag(cmd.target, TAG_ACTOR_PAWN) {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::TargetNotFound,
                out,
            );
            return;
        }
        if super::distance_3d(nr_pos, target_pos) > MAX_NETRUNNER_LINK_RANGE {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::OutOfRange,
                out,
            );
            return;
        }
        if self.infections.contains_key(&cmd.target) {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::TargetInfected,
                out,
            );
            return;
        }
        if self.overclocks.contains_key(&cmd.target) {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::AlreadyOverclocked,
                out,
            );
            return;
        }

        let nr_snap = store
            .get(entity_stat_snapshot_key(cmd.netrunner))
            .ok()
            .flatten();
        let nr_bw = effective_bandwidth(nr_snap.as_ref());
        if nr_bw < MIN_OVERCLOCK_BANDWIDTH {
            emit_reject(
                cmd.netrunner,
                cmd.target,
                FirmwareActionRejectReason::InsufficientBandwidth,
                out,
            );
            return;
        }

        let profile = compute_overclock_profile(nr_bw);
        let duration = cmd
            .duration_ticks
            .unwrap_or(profile.default_duration_ticks)
            .clamp(5, 300);
        let expires_tick = tick.saturating_add(u64::from(duration));

        self.overclocks.insert(
            cmd.target,
            ActiveOverclock {
                overclocker: cmd.netrunner,
                applied_tick: tick,
                expires_tick,
                tempo_bonus: profile.tempo_bonus,
                stability_cost: profile.stability_cost,
            },
        );
        self.total_overclocks = self.total_overclocks.saturating_add(1);
        self.dirty_entities.insert(cmd.target);

        out.push_contract_command(
            &ApplyStatModifierCmd::new(
                cmd.target,
                TEMPO,
                MODIFIER_OVERCLOCK_TEMPO,
                profile.tempo_bonus,
                Some(duration),
                SLICE_ID,
            )
            .with_max_delta(profile.tempo_bonus),
        );
        out.push_contract_command(&ApplyStatModifierCmd::new(
            cmd.target,
            STABILITY,
            MODIFIER_OVERCLOCK_STABILITY,
            -profile.stability_cost,
            Some(duration),
            SLICE_ID,
        ));
        if query.entity_has_tag(cmd.target, TAG_ACTOR_PAWN) {
            out.push_contract_command(&SetRigAttachmentCmd::new(
                cmd.target,
                chrome_overclock_attachment(),
            ));
        }

        out.push_contract_command(
            &RecordProvenanceCmd::new(
                cmd.target,
                ProvenanceEventKind::Custom,
                format!(
                    "overclocked chrome (+{:.1} Tempo / -{:.1} Stability)",
                    profile.tempo_bonus, profile.stability_cost
                ),
            )
            .with_actor(cmd.netrunner)
            .with_tick(tick),
        );
        out.push_contract_event(&ChromeOverclockedEvent {
            netrunner: cmd.netrunner,
            target: cmd.target,
            tempo_bonus: profile.tempo_bonus,
            stability_cost: profile.stability_cost,
            expires_tick,
        });
    }
}

fn emit_reject(
    actor: EntityId,
    target: EntityId,
    reason: FirmwareActionRejectReason,
    out: &mut TickOutput,
) {
    out.push_contract_event(&FirmwareActionRejectedEvent {
        actor,
        target,
        reason,
    });
}

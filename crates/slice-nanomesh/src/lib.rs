//! Uniform vertical slice: `slice-nanomesh`.
//!
//! Built with co-located pure-Rust [`ContentEntry`] + [`SliceBuilder`] + strictly typed
//! [`StatKey<S>`]:
//! - Defines its own zero-sized stat tag via `define_stat_tag!(pub struct NanomeshActive = "slice_nanomesh:active");`
//! - Registers `HEALTH` (`0..=100`, default `100`) and `NANOMESH_ACTIVE` / `NANOMESH_HP`
//!   (`0..=30`, default `30`, physical durability HP) with `slice-pawn-stats`.
//! - When a pawn has `NANOMESH_ACTIVE > 0.0`, passively regenerates `HEALTH` when below `100.0`
//!   (`ModifyStatCmd::new(pawn, HEALTH, +2.5)`) and maintains permanent tradeoff modifiers:
//!   `+5.0` `STABILITY` and `-3.0` `BANDWIDTH`.
//! - Cleanly removes its stats and modifiers when `slice-nanomesh` is unmounted or disabled.

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    BuiltSlice, ContentEntry, CoreEvent, CorePrimitive, EntityId, EntrySpec, EventTopic,
    FallbackChain, RawTypedStore, SliceBuilder, SliceError, Snapshot, TAG_ACTOR_PAWN, TickOutput,
    TypedStore, WorldQuery,
};
use lib_render_desc::{
    AttachmentDesc, PrimitiveDesc, PrimitiveShape, SocketAnchorTier, SocketId, SocketZone,
};
use lib_stat_contract::tags::{BANDWIDTH, HEALTH, STABILITY};
use lib_stat_contract::{
    ApplyStatModifierCmd, ModifyStatCmd, RegisterStatCmd, RemoveRigAttachmentCmd,
    RemoveStatModifierCmd, SetRigAttachmentCmd, StatKey, StatTag, UnregisterStatCmd,
    define_stat_tag, entity_stat_snapshot_key,
};

pub const SLICE_ID: &str = "slice-nanomesh";
pub const ELEMENT_DERMAL_NANOMESH: &str = "slice_nanomesh:dermal_nanomesh";
pub const ATTACHMENT_NANOMESH_DERMAL: &str = "slice_nanomesh:dermal_weave";
pub const ATTACHMENT_FOREARM_BLADE: &str = "slice_nanomesh:forearm_blade";
pub const MODIFIER_NANOMESH_STABILITY: &str = "nanomesh_stability";
pub const MODIFIER_NANOMESH_BANDWIDTH: &str = "nanomesh_bandwidth_load";

pub const HEALTH_MIN: f32 = 0.0;
pub const HEALTH_MAX: f32 = 100.0;
pub const HEALTH_DEFAULT: f32 = 100.0;
pub const HEALTH_LOW_THRESHOLD: f32 = 25.0;
pub const HEALTH_CRITICAL_THRESHOLD: f32 = 10.0;
pub const NANOMESH_HP_MIN: f32 = 0.0;
pub const NANOMESH_HP_MAX: f32 = 30.0;
pub const NANOMESH_HP_DEFAULT: f32 = 30.0;
pub const NANOMESH_REGEN_PER_TICK: f32 = 2.5;
pub const NANOMESH_STABILITY_BONUS: f32 = 5.0;
pub const NANOMESH_BANDWIDTH_PENALTY: f32 = -3.0;

const ENTRY_SNAPSHOT_VERSION: u32 = 1;

define_stat_tag!(
    /// Physical durability HP (`0.0..=30.0`, default `30.0`; active while `hp > 0.0`) for dermal nanomesh cyberware.
    pub struct NanomeshActive = "slice_nanomesh:active"
);

/// Zero-sized compile-time typed key for [`NanomeshActive`] (30 HP durability; active while `> 0.0`).
pub const NANOMESH_ACTIVE: StatKey<NanomeshActive> = StatKey::new();
/// Semantic alias for [`NANOMESH_ACTIVE`] emphasizing physical equipment durability HP (`0..=30`).
pub const NANOMESH_HP: StatKey<NanomeshActive> = NANOMESH_ACTIVE;

/// Pure-Rust primitive-kitbash descriptor (~10 LOC) for the metallic/emissive Dermal Nanomesh
/// subdermal collar & chest weave anchored to `Torso::OuterSkinPoint`.
pub fn nanomesh_dermal_attachment() -> AttachmentDesc {
    AttachmentDesc::new(
        ATTACHMENT_NANOMESH_DERMAL,
        SocketId::Torso,
        SocketAnchorTier::OuterSkinPoint,
    )
    .with_zone(SocketZone::TorsoFront)
    .with_stack_layer(0, 0.008)
    .with_dermal_offset(0.008)
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Box, [0.34, 0.06, 0.03], 2)
            .with_offset([0.0, 0.22, 0.015]),
    )
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::TaperedPrism, [0.18, 0.22, 0.025], 3)
            .with_offset([0.0, 0.02, 0.02])
            .with_emissive([0.08, 0.90, 1.0]),
    )
}

/// Pure-Rust primitive-kitbash augment (~10 LOC): a cyberpunk forearm mantis blade anchored to
/// `RightArm::OuterSkinPoint` (`ForearmOuter` zone), dynamically clearing the skin whenever `Nanomesh` is installed.
pub fn nanomesh_forearm_blade_attachment() -> AttachmentDesc {
    AttachmentDesc::new(
        ATTACHMENT_FOREARM_BLADE,
        SocketId::RightArm,
        SocketAnchorTier::OuterSkinPoint,
    )
    .with_zone(SocketZone::ForearmOuter)
    .with_stack_layer(10, 0.020)
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Box, [0.035, 0.14, 0.055], 2)
            .with_offset([0.018, 0.04, 0.0]),
    )
    .with_primitive(
        PrimitiveDesc::new(PrimitiveShape::Wedge, [0.022, 0.24, 0.050], 3)
            .with_offset([0.045, -0.08, 0.03])
            .with_emissive([0.10, 0.94, 1.0]),
    )
}

/// Co-located pure-Rust [`ContentEntry`] for `slice_nanomesh:dermal_nanomesh`.
#[derive(Debug, Default)]
pub struct NanomeshImplantEntry {
    registered: bool,
    pending_unregister: bool,
    active_pawns: BTreeSet<EntityId>,
}

impl NanomeshImplantEntry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests explicit stat unregistration on the next tick.
    pub fn request_unregister(&mut self) {
        self.pending_unregister = true;
    }

    fn emit_registrations(&self, out: &mut TickOutput) {
        out.push_contract_command(
            &RegisterStatCmd::for_key(
                HEALTH,
                "Health",
                HEALTH_MIN,
                HEALTH_MAX,
                HEALTH_DEFAULT,
                0.0,
                SLICE_ID,
            )
            .with_thresholds(
                Some(HEALTH_LOW_THRESHOLD),
                Some(HEALTH_CRITICAL_THRESHOLD),
                None,
            )
            .with_tags(["vital"])
            .with_description(
                "Physical tissue integrity; passively regenerated (+2.5/tick) while Dermal Nanomesh is online.",
            )
            .with_influences([
                "Dermal Nanomesh active regeneration restores +2.5 Health/tick below 100",
                "Low (<= 25) and Critical (<= 10) trigger urgent medical thresholds",
            ]),
        );
        out.push_contract_command(
            &RegisterStatCmd::for_key(
                NANOMESH_ACTIVE,
                "Nanomesh Active",
                NANOMESH_HP_MIN,
                NANOMESH_HP_MAX,
                NANOMESH_HP_DEFAULT,
                0.0,
                SLICE_ID,
            )
            .with_thresholds(Some(10.0), Some(5.0), None)
            .with_tags(["cyberware", "equipment"])
            .with_description(
                "Sub-dermal carbon-weave implant (30 HP durability; online while HP > 0).",
            )
            .with_influences([
                "While active: +5 Stability & +2.5 Health/tick regen",
                "Neural bus load imposes -3 Bandwidth tradeoff",
            ]),
        );
    }
}

impl ContentEntry for NanomeshImplantEntry {
    fn spec(&self) -> EntrySpec {
        EntrySpec::new(
            ELEMENT_DERMAL_NANOMESH,
            "Dermal Nanomesh Implant",
            FallbackChain::builder()
                .prefer_tag("tag:cyberware")
                .floor(CorePrimitive::ItemGeneric),
        )
        .with_tags(["cyberware", "implant", "medical"])
        .with_stat(HEALTH.canonical_name())
        .with_stat(NanomeshActive::CANONICAL_NAME)
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[
            EventTopic::TickStarted,
            EventTopic::EntityLifecycle,
            EventTopic::SliceLifecycle,
        ]
    }

    fn on_event(
        &mut self,
        _tick: u64,
        event: &CoreEvent,
        _query: &dyn WorldQuery,
        _store: &mut dyn RawTypedStore,
        _out: &mut TickOutput,
    ) {
        match event {
            CoreEvent::EntityDespawned(id) => {
                self.active_pawns.remove(id);
            }
            CoreEvent::SliceMounted(mounted_id)
                if mounted_id == SLICE_ID || mounted_id == "slice-pawn-stats" =>
            {
                self.registered = false;
                self.pending_unregister = false;
                self.active_pawns.clear();
            }
            _ => {}
        }
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let saw_tick_started = events
            .iter()
            .any(|e| matches!(e, CoreEvent::TickStarted(_)));
        if !saw_tick_started {
            return;
        }

        if self.pending_unregister {
            for pawn in core::mem::take(&mut self.active_pawns) {
                out.push_contract_command(&RemoveStatModifierCmd::new(
                    pawn,
                    STABILITY,
                    MODIFIER_NANOMESH_STABILITY,
                    SLICE_ID,
                ));
                out.push_contract_command(&RemoveStatModifierCmd::new(
                    pawn,
                    BANDWIDTH,
                    MODIFIER_NANOMESH_BANDWIDTH,
                    SLICE_ID,
                ));
                out.push_contract_command(&RemoveRigAttachmentCmd::new(
                    pawn,
                    ATTACHMENT_NANOMESH_DERMAL,
                ));
            }
            out.push_contract_command(&UnregisterStatCmd::new(NANOMESH_ACTIVE, SLICE_ID));
            out.push_contract_command(&UnregisterStatCmd::new(HEALTH, SLICE_ID));
            self.pending_unregister = false;
            self.registered = false;
            return;
        }

        if !self.registered {
            self.emit_registrations(out);
            self.registered = true;
        }

        self.active_pawns
            .retain(|&id| query.entity_transform(id).is_some());

        for pawn in query.entities_with_tag(TAG_ACTOR_PAWN) {
            let Some(snap) = store.get(entity_stat_snapshot_key(pawn)).ok().flatten() else {
                continue;
            };
            let is_active = snap.effective(NANOMESH_ACTIVE).unwrap_or(0.0) > 0.0;
            if is_active {
                if let Some(health) = snap.effective(HEALTH)
                    && health < HEALTH_MAX
                {
                    out.push_contract_command(&ModifyStatCmd::new(
                        pawn,
                        HEALTH,
                        NANOMESH_REGEN_PER_TICK,
                    ));
                }
                if self.active_pawns.insert(pawn) {
                    out.push_contract_command(&ApplyStatModifierCmd::new(
                        pawn,
                        STABILITY,
                        MODIFIER_NANOMESH_STABILITY,
                        NANOMESH_STABILITY_BONUS,
                        None,
                        SLICE_ID,
                    ));
                    out.push_contract_command(&ApplyStatModifierCmd::new(
                        pawn,
                        BANDWIDTH,
                        MODIFIER_NANOMESH_BANDWIDTH,
                        NANOMESH_BANDWIDTH_PENALTY,
                        None,
                        SLICE_ID,
                    ));
                    out.push_contract_command(&SetRigAttachmentCmd::new(
                        pawn,
                        nanomesh_dermal_attachment(),
                    ));
                }
            } else if self.active_pawns.remove(&pawn) {
                out.push_contract_command(&RemoveStatModifierCmd::new(
                    pawn,
                    STABILITY,
                    MODIFIER_NANOMESH_STABILITY,
                    SLICE_ID,
                ));
                out.push_contract_command(&RemoveStatModifierCmd::new(
                    pawn,
                    BANDWIDTH,
                    MODIFIER_NANOMESH_BANDWIDTH,
                    SLICE_ID,
                ));
                out.push_contract_command(&RemoveRigAttachmentCmd::new(
                    pawn,
                    ATTACHMENT_NANOMESH_DERMAL,
                ));
            }
        }
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let count = u32::try_from(self.active_pawns.len())
            .map_err(|_| SliceError::new("slice-nanomesh active_pawns overflow"))?;
        let mut out = Vec::with_capacity(6 + self.active_pawns.len() * 8);
        out.push(u8::from(self.registered));
        out.push(u8::from(self.pending_unregister));
        out.extend_from_slice(&count.to_le_bytes());
        for &pawn in &self.active_pawns {
            out.extend_from_slice(&pawn.to_u64().to_le_bytes());
        }
        Ok(Snapshot::new(ENTRY_SNAPSHOT_VERSION, out))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != ENTRY_SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-nanomesh snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() < 6 {
            return Err(SliceError::new("truncated slice-nanomesh snapshot"));
        }
        self.pending_unregister = snapshot.payload[1] != 0;
        let count =
            u32::from_le_bytes(snapshot.payload[2..6].try_into().expect("4 bytes")) as usize;
        let expected = count
            .checked_mul(8)
            .and_then(|n| n.checked_add(6))
            .ok_or_else(|| SliceError::new("slice-nanomesh snapshot length overflow"))?;
        if snapshot.payload.len() != expected {
            return Err(SliceError::new("corrupt slice-nanomesh snapshot length"));
        }
        self.active_pawns.clear();
        for i in 0..count {
            let o = 6 + i * 8;
            let id = EntityId::from_u64(u64::from_le_bytes(
                snapshot.payload[o..o + 8].try_into().expect("8 bytes"),
            ));
            self.active_pawns.insert(id);
        }
        self.registered = false;
        Ok(())
    }
}

/// Builds the ready-to-mount `slice-nanomesh` [`BuiltSlice`] using [`SliceBuilder`].
pub fn build_nanomesh_slice() -> BuiltSlice {
    SliceBuilder::new(SLICE_ID)
        .entry(NanomeshImplantEntry::new())
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::Slice;

    #[test]
    fn nanomesh_slice_exposes_colocated_spec_and_stat_key() {
        let slice = build_nanomesh_slice();
        assert_eq!(slice.id(), SLICE_ID);
        let elems = slice.registered_elements();
        assert_eq!(elems.len(), 1);
        assert_eq!(elems[0].element_id, ELEMENT_DERMAL_NANOMESH);
        assert_eq!(NANOMESH_ACTIVE.canonical_name(), "slice_nanomesh:active");
    }
}

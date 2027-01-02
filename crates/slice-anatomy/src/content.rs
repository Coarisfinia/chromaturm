//! Pure content definitions, stat contribution tables, and procedural rig projection for `slice-anatomy`.

use lib_identity_contract::PawnIdentitySnapshot;
use lib_render_desc::{
    AttachmentDesc, HoloFaceplateState, PawnRigSnapshot, SilhouetteProfile, SocketId,
};
use lib_stat_contract::tags::{MOOD, STABILITY};
use lib_stat_contract::{
    BodyPartId, BodyPartKind, RegisterStatCmd, StatId, StatTableSnapshot, body_part_to_socket,
};

use crate::SLICE_ID;

/// Outward dermal clearance shift (meters) applied to `outer_skin_point` while Dermal Nanomesh is online.
pub const NANOMESH_DERMAL_OFFSET_METERS: f32 = 0.025;

/// Default outerwear jacket thickness (meters) applied to `outermost_layer_point`.
pub const DEFAULT_OUTERWEAR_OFFSET_METERS: f32 = 0.032;

const STAT_CAFFEINATED: StatId = StatId::from_canonical_name("slice_coffee:caffeinated");
const STAT_NANOMESH_ACTIVE: StatId = StatId::from_canonical_name("slice_nanomesh:active");

/// Additive baseline stat boost contributed by a body part at full durability HP.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BodyPartContribution {
    pub tempo: f32,
    pub bandwidth: f32,
    pub stability: f32,
}

impl BodyPartContribution {
    pub const fn new(tempo: f32, bandwidth: f32, stability: f32) -> Self {
        Self {
            tempo,
            bandwidth,
            stability,
        }
    }

    pub fn scaled(self, factor: f32) -> Self {
        let f = factor.clamp(0.0, 1.0);
        Self {
            tempo: self.tempo * f,
            bandwidth: self.bandwidth * f,
            stability: self.stability * f,
        }
    }

    pub fn add(&mut self, other: Self) {
        self.tempo += other.tempo;
        self.bandwidth += other.bandwidth;
        self.stability += other.stability;
    }

    pub fn is_nonzero(self) -> bool {
        self.tempo.abs() > f32::EPSILON
            || self.bandwidth.abs() > f32::EPSILON
            || self.stability.abs() > f32::EPSILON
    }
}

/// Returns the full-HP baseline stat boost contributed by `part` while intact (`HP > 0` and all
/// ancestors intact).
///
/// Total intact body contributions across all 42 parts:
/// - `+7.0 Tempo`
/// - `+5.5 Bandwidth`
/// - `+7.5 Stability`
pub const fn body_part_contribution(part: BodyPartId) -> BodyPartContribution {
    match part {
        // Trunk & internal torso organs
        BodyPartId::Torso => BodyPartContribution::new(0.5, 0.0, 1.0),
        BodyPartId::Heart | BodyPartId::Lungs => BodyPartContribution::new(0.5, 0.0, 0.5),
        BodyPartId::Liver | BodyPartId::Stomach | BodyPartId::Kidneys => {
            BodyPartContribution::new(0.0, 0.0, 0.5)
        }
        BodyPartId::Spine => BodyPartContribution::new(0.5, 0.5, 0.5),
        // Head, OLED/holo faceplate, sensory organs & brain
        BodyPartId::Head => BodyPartContribution::new(0.0, 0.5, 0.5),
        BodyPartId::HoloFaceplate => BodyPartContribution::new(0.2, 1.0, 0.2),
        BodyPartId::LeftEar | BodyPartId::RightEar | BodyPartId::Mouth => {
            BodyPartContribution::new(0.0, 0.2, 0.1)
        }
        BodyPartId::Nose => BodyPartContribution::new(0.0, 0.1, 0.1),
        BodyPartId::Brain => BodyPartContribution::new(0.3, 1.5, 0.5),
        // Arms, hands & 10 individual fingers
        BodyPartId::LeftArm | BodyPartId::RightArm => BodyPartContribution::new(0.4, 0.2, 0.2),
        BodyPartId::LeftHand | BodyPartId::RightHand => BodyPartContribution::new(0.3, 0.2, 0.0),
        BodyPartId::LeftThumb
        | BodyPartId::LeftIndexFinger
        | BodyPartId::LeftMiddleFinger
        | BodyPartId::LeftRingFinger
        | BodyPartId::LeftPinkyFinger
        | BodyPartId::RightThumb
        | BodyPartId::RightIndexFinger
        | BodyPartId::RightMiddleFinger
        | BodyPartId::RightRingFinger
        | BodyPartId::RightPinkyFinger => BodyPartContribution::new(0.1, 0.05, 0.0),
        // Legs, feet & 10 individual toes
        BodyPartId::LeftLeg | BodyPartId::RightLeg => BodyPartContribution::new(0.5, 0.0, 0.3),
        BodyPartId::LeftFoot | BodyPartId::RightFoot => BodyPartContribution::new(0.3, 0.0, 0.2),
        BodyPartId::LeftBigToe
        | BodyPartId::LeftSecondToe
        | BodyPartId::LeftMiddleToe
        | BodyPartId::LeftFourthToe
        | BodyPartId::LeftPinkyToe
        | BodyPartId::RightBigToe
        | BodyPartId::RightSecondToe
        | BodyPartId::RightMiddleToe
        | BodyPartId::RightFourthToe
        | BodyPartId::RightPinkyToe => BodyPartContribution::new(0.05, 0.0, 0.05),
    }
}

/// Computes the combined full-HP contribution of `root` plus all of its strict descendants.
///
/// Used by the collapsed HUD card when `root` is missing (`HP == 0`) to display the total
/// stat loss of the entire severed/missing subtree in one clean summary.
pub fn subtree_full_contribution(root: BodyPartId) -> BodyPartContribution {
    let mut total = body_part_contribution(root);
    for child in root.descendants() {
        total.add(body_part_contribution(child));
    }
    total
}

/// Returns a concise player-facing description for a body part's `StatDefinition`.
pub fn body_part_description(part: BodyPartId) -> String {
    let parent_note = match part.parent() {
        Some(parent) => format!("Attached to {}.", parent.display_name()),
        None => "Root structural segment of the pawn anatomy tree.".into(),
    };
    let kind_note = match part.kind() {
        BodyPartKind::Faceplate => {
            "OLED/holo faceplate (optical & sensory augments attach here; no organic eyes)."
        }
        BodyPartKind::InternalOrgan => "Internal vital organ.",
        BodyPartKind::Digit => "Individual digit contributing fine motor precision.",
        BodyPartKind::Sensory => "External sensory & facial feature.",
        BodyPartKind::Structural => "Structural body segment.",
    };
    format!("{kind_note} {parent_note}")
}

/// Builds the [`RegisterStatCmd`] for a single [`BodyPartId`] durability HP stat.
pub fn build_register_cmd(part: BodyPartId) -> RegisterStatCmd {
    let boost = body_part_contribution(part);
    let mut influences = Vec::new();
    let mut parts = Vec::new();
    if boost.tempo > 0.0 {
        parts.push(format!("+{:.2} Tempo", boost.tempo));
    }
    if boost.bandwidth > 0.0 {
        parts.push(format!("+{:.2} Bandwidth", boost.bandwidth));
    }
    if boost.stability > 0.0 {
        parts.push(format!("+{:.2} Stability", boost.stability));
    }
    if !parts.is_empty() {
        influences.push(format!("While intact: {}", parts.join(", ")));
    }
    if let Some(parent) = part.parent() {
        influences.push(format!(
            "Becomes missing automatically if {} reaches 0 HP",
            parent.display_name()
        ));
    }
    let max_hp = part.max_hp();
    RegisterStatCmd::for_body_part(part, SLICE_ID)
        .with_thresholds(Some(max_hp * 0.5), Some(max_hp * 0.2), None)
        .with_description(body_part_description(part))
        .with_influences(influences)
}

/// Projects a pawn's live [`StatTableSnapshot`] + registered [`AttachmentDesc`]s into a compact
/// [`PawnRigSnapshot`] (SSOT from `slice-anatomy` + `slice-nanomesh` + `slice-pawn-stats`).
pub fn project_pawn_rig(
    snap: &StatTableSnapshot,
    attachments: &[AttachmentDesc],
) -> PawnRigSnapshot {
    project_pawn_rig_with_identity(snap, attachments, None)
}

/// Projects a pawn's live [`StatTableSnapshot`], [`AttachmentDesc`]s, and optional
/// [`PawnIdentitySnapshot`] (from `slice-pawn-identity`) into a [`PawnRigSnapshot`].
pub fn project_pawn_rig_with_identity(
    snap: &StatTableSnapshot,
    attachments: &[AttachmentDesc],
    identity: Option<&PawnIdentitySnapshot>,
) -> PawnRigSnapshot {
    let mut missing_body = [false; BodyPartId::COUNT];
    let mut missing_mask: u64 = 0;
    let mut damaged_parts: Vec<(SocketId, f32)> = Vec::new();

    for part in BodyPartId::ALL {
        let idx = part.as_u8() as usize;
        let parent_missing = part
            .parent()
            .is_some_and(|parent| missing_body[parent.as_u8() as usize]);
        let raw_hp = snap
            .effective_body_part(part)
            .unwrap_or_else(|| part.max_hp());
        let is_missing = parent_missing || raw_hp <= f32::EPSILON;
        missing_body[idx] = is_missing;

        if let Some(socket) = body_part_to_socket(part) {
            if is_missing {
                missing_mask |= socket.bit_mask();
            } else {
                let ratio = (raw_hp / part.max_hp().max(f32::EPSILON)).clamp(0.0, 1.0);
                if ratio < 0.999 {
                    damaged_parts.push((socket, (ratio * 100.0).round() / 100.0));
                }
            }
        }
    }

    let stat_val = |id: StatId| -> Option<f32> {
        snap.entries
            .iter()
            .find(|entry| entry.stat_id == id)
            .map(|entry| entry.effective_value)
    };
    let mood_score = snap.effective(MOOD).unwrap_or(75.0).round();
    let stability = snap.effective(STABILITY).unwrap_or(15.0).round();
    let caffeinated = (stat_val(STAT_CAFFEINATED).unwrap_or(0.0) / 5.0).round() * 5.0;
    let nanomesh_online = stat_val(STAT_NANOMESH_ACTIVE).unwrap_or(0.0) > 0.0;

    let faceplate_intact = !missing_body[BodyPartId::HoloFaceplate.as_u8() as usize];
    let faceplate_hp = if faceplate_intact {
        snap.effective_body_part(BodyPartId::HoloFaceplate)
            .unwrap_or_else(|| BodyPartId::HoloFaceplate.max_hp())
    } else {
        0.0
    };

    let mut faceplate = HoloFaceplateState::from_stats(
        mood_score,
        caffeinated,
        stability,
        faceplate_hp,
        BodyPartId::HoloFaceplate.max_hp(),
        faceplate_intact,
    );
    let (palette, silhouette) = if let Some(id) = identity {
        faceplate =
            faceplate.with_identity(id.lineage, id.consumer_chassis, id.glyph, id.mod_flags);
        (Some(id.palette), id.silhouette.clamped())
    } else {
        (None, SilhouetteProfile::default())
    };

    PawnRigSnapshot {
        missing_mask,
        damaged_parts,
        global_dermal_offset: if nanomesh_online {
            NANOMESH_DERMAL_OFFSET_METERS
        } else {
            0.0
        },
        global_outerwear_offset: DEFAULT_OUTERWEAR_OFFSET_METERS,
        faceplate,
        attachments: attachments.to_vec(),
        palette,
        silhouette,
    }
}

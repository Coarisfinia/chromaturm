//! Stat-driven procedural pawn rig descriptors (`PawnRigSnapshot`), 3-tier dynamic socket
//! anchors, pure-Rust primitive kitbashing (`AttachmentDesc`), and OLED `HoloFaceplateState`.

pub mod attachment;
mod codec;
pub mod faceplate;
pub mod identity;
pub mod layout;
pub mod socket;

pub use attachment::{
    ATTACHMENT_ELBOW_BLADE, AttachmentDesc, PartCoverage, PrimitiveDesc, PrimitiveShape,
    elbow_blade_attachment,
};
pub use faceplate::{FaceplateMood, HoloFaceplateState};
pub use identity::{
    ConsumerChassisStyle, FACEPLATE_MOD_ANTENNA_STUB, FACEPLATE_MOD_BANDANA_TRIM,
    FACEPLATE_MOD_FARADAY_MESH, FACEPLATE_MOD_SCRATCHED_LOGO, FACEPLATE_MOD_STATUS_LED_STRIP,
    FACEPLATE_MOD_TAPE_GRAFFITI, FaceplateLineage, HeadgearStyle, OledGlyph, OuterwearStyle,
    PawnPalette, PostureStyle, SILHOUETTE_GEAR_BACKPACK_POUCHES,
    SILHOUETTE_GEAR_JURY_RIG_PROSTHETIC, SILHOUETTE_GEAR_NETRUNNER_DECK,
    SILHOUETTE_GEAR_SLUNG_RIFLE, SILHOUETTE_GEAR_TEAM_LEAD_CREST, SilhouetteProfile,
};
pub use layout::{SocketLayout, default_socket_layout};
pub use socket::{SocketAnchorTier, SocketAnchors, SocketId, SocketZone};

/// Canonical Tier 3 `TypedStore` namespace owning serialized [`PawnRigSnapshot`] entries.
pub const PAWN_RIG_NAMESPACE: &str = "slice_anatomy";

/// Deterministic key salt combined with `EntityId` to address per-pawn rig snapshots.
pub const PAWN_RIG_KEY_SALT: u64 = 0x5249_475F_534E_4150;

/// Compact stat-driven procedural rig snapshot carried across `RenderDelta`.
#[derive(Debug, Clone, PartialEq)]
pub struct PawnRigSnapshot {
    /// Bitmask of missing anatomical sockets (`bit_mask(socket)` set => `HP == 0`).
    pub missing_mask: u64,
    /// Present sockets with partial durability (`0.0 < hp_ratio < 1.0`).
    pub damaged_parts: Vec<(SocketId, f32)>,
    /// Global dermal thickness shift in meters (e.g. `0.025` when `Nanomesh` is active).
    pub global_dermal_offset: f32,
    /// Global clothing/jacket thickness shift in meters on outerwear-bearing sockets.
    pub global_outerwear_offset: f32,
    /// Stat-driven OLED holo-faceplate expression, caffeinated pulse, glitch & damage state.
    pub faceplate: HoloFaceplateState,
    /// Pure-Rust primitive-kitbash attachments anchored to dynamic sockets.
    pub attachments: Vec<AttachmentDesc>,
    /// Optional 3-color pawn palette (`Primary`, `Secondary`, `Accent`).
    pub palette: Option<PawnPalette>,
    /// Silhouette-first headgear, outerwear, build/posture & visible gear descriptor.
    pub silhouette: SilhouetteProfile,
}

impl Default for PawnRigSnapshot {
    fn default() -> Self {
        Self {
            missing_mask: 0,
            damaged_parts: Vec::new(),
            global_dermal_offset: 0.0,
            global_outerwear_offset: 0.032,
            faceplate: HoloFaceplateState::default(),
            attachments: Vec::new(),
            palette: None,
            silhouette: SilhouetteProfile::default(),
        }
    }
}

impl PawnRigSnapshot {
    /// Returns `true` iff `socket` and all of its anatomical ancestors are intact (`HP > 0`).
    pub fn is_socket_present(&self, socket: SocketId) -> bool {
        let mut cursor = Some(socket);
        while let Some(s) = cursor {
            if (self.missing_mask & s.bit_mask()) != 0 {
                return false;
            }
            cursor = s.parent();
        }
        true
    }

    /// Marks `socket` as missing (`HP == 0`).
    pub fn mark_missing(&mut self, socket: SocketId) {
        self.missing_mask |= socket.bit_mask();
    }

    /// Returns durability HP ratio in `0.0..=1.0` (`0.0` if missing or ancestor missing).
    pub fn socket_hp_ratio(&self, socket: SocketId) -> f32 {
        if !self.is_socket_present(socket) {
            return 0.0;
        }
        self.damaged_parts
            .iter()
            .find(|&&(s, _)| s == socket)
            .map_or(1.0, |&(_, r)| r.clamp(0.0, 1.0))
    }

    /// Resolves the 3-tier dynamic anchors (`bone_origin`, `outer_skin_point`, `outermost_layer_point`)
    /// for `socket`, combining global dermal/outerwear thickness with any per-socket attachment offsets.
    pub fn socket_anchors(&self, socket: SocketId) -> SocketAnchors {
        let mut dermal = self.global_dermal_offset.max(0.0);
        let mut outerwear = self.global_outerwear_offset.max(0.0);
        for att in &self.attachments {
            if att.socket == socket {
                dermal += att.dermal_offset.max(0.0);
                outerwear += att.outerwear_offset.max(0.0);
            }
        }
        SocketAnchors::resolve(socket, dermal, outerwear)
    }

    /// Returns the pawn-local origin `[x, y, z]` for `attachment`, accumulating the surface stack
    /// (`layer_order`, `thickness`) along its directional [`SocketZone`] normal so stacked items
    /// never clip or share the exact same outer anchor point.
    pub fn attachment_pawn_origin(&self, attachment: &AttachmentDesc) -> [f32; 3] {
        let layout = default_socket_layout(attachment.socket);
        let anchors = self.socket_anchors(attachment.socket);
        let zone_normal = attachment.zone.surface_normal(attachment.socket);
        let zone_offset = attachment.zone.local_offset();

        let mut stack_clearance = 0.0_f32;
        if attachment.anchor != SocketAnchorTier::BoneOrigin {
            for other in &self.attachments {
                if other.socket == attachment.socket
                    && other.zone == attachment.zone
                    && other.anchor != SocketAnchorTier::BoneOrigin
                    && (other.layer_order < attachment.layer_order
                        || (other.layer_order == attachment.layer_order
                            && other.attachment_id < attachment.attachment_id))
                {
                    stack_clearance += other.thickness.max(0.0);
                }
            }
        }

        let tier_dist = match attachment.anchor {
            SocketAnchorTier::BoneOrigin => 0.0,
            SocketAnchorTier::OuterSkinPoint => {
                layout.skin_radius + anchors.dermal_thickness + stack_clearance
            }
            SocketAnchorTier::OutermostLayerPoint => {
                layout.skin_radius
                    + anchors.dermal_thickness
                    + anchors.outerwear_thickness
                    + stack_clearance
            }
        };
        [
            layout.origin[0] + zone_offset[0] + zone_normal[0] * tier_dist,
            layout.origin[1] + zone_offset[1] + zone_normal[1] * tier_dist,
            layout.origin[2] + zone_offset[2] + zone_normal[2] * tier_dist,
        ]
    }

    /// Returns `true` strictly when an active attachment explicitly declares `100%` opaque
    /// [`PartCoverage`] over `socket` (never inferred; partial coverage like `0%` or `10%` never culls).
    pub fn is_socket_fully_occluded(&self, socket: SocketId) -> bool {
        self.attachments.iter().any(|att| {
            self.is_socket_present(att.socket)
                && att
                    .coverage
                    .iter()
                    .any(|cov| cov.socket == socket && cov.is_full_opaque())
        })
    }

    /// Returns `true` if any active attachment on `socket` replaces its base anatomical mesh.
    pub fn socket_base_replaced(&self, socket: SocketId) -> bool {
        self.attachments
            .iter()
            .any(|att| att.socket == socket && att.replaces_base)
    }

    /// Deterministic FNV-1a 64-bit hash of the encoded rig snapshot for change detection.
    pub fn fnv1a_hash(&self) -> u64 {
        let bytes = self.encode_bytes();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash
    }
}

#[cfg(test)]
mod tests;

//! Stat-driven procedural pawn rig descriptors (`PawnRigSnapshot`), 3-tier dynamic socket
//! anchors, pure-Rust primitive kitbashing (`AttachmentDesc`), and OLED `HoloFaceplateState`.

pub mod attachment;
pub mod faceplate;
pub mod layout;
pub mod socket;

pub use attachment::{
    ATTACHMENT_ELBOW_BLADE, AttachmentDesc, PartCoverage, PrimitiveDesc, PrimitiveShape,
    elbow_blade_attachment,
};
pub use faceplate::{FaceplateMood, HoloFaceplateState};
pub use layout::{SocketLayout, default_socket_layout};
pub use socket::{SocketAnchorTier, SocketAnchors, SocketId, SocketZone};

/// Canonical Tier 3 `TypedStore` namespace owning serialized [`PawnRigSnapshot`] entries.
pub const PAWN_RIG_NAMESPACE: &str = "slice_anatomy";

/// Deterministic key salt combined with `EntityId` to address per-pawn rig snapshots.
pub const PAWN_RIG_KEY_SALT: u64 = 0x5249_475F_534E_4150;

const RIG_CODEC_VERSION: u8 = 1;
const MAX_DAMAGED_PARTS: usize = SocketId::COUNT;
const MAX_ATTACHMENTS: usize = 64;
const MAX_PRIMITIVES_PER_ATTACHMENT: usize = 32;
const MAX_ID_BYTES: usize = 256;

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

        // Cumulative surface-stack clearance from all items beneath `attachment` on the same `(socket, zone)`.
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

    /// Deterministic wire-size estimate in bytes for `RenderDelta::estimated_serialized_bytes`.
    pub fn estimated_wire_bytes(&self) -> u64 {
        // header (1+8+4+4+faceplate 18) + counts
        let mut total: u64 = 1 + 8 + 4 + 4 + 18 + 2 + 2;
        total = total.saturating_add((self.damaged_parts.len() as u64) * 5);
        for att in &self.attachments {
            total = total.saturating_add(
                2 + att.attachment_id.len() as u64 + 1 + 1 + 1 + 4 + 4 + 1 + 4 + 4 + 2 + 2,
            );
            total = total.saturating_add((att.coverage.len() as u64) * 2);
            for prim in &att.primitives {
                total = total.saturating_add(1 + 12 + 12 + 12 + 2 + 1);
                if prim.emissive_tint.is_some() {
                    total = total.saturating_add(12);
                }
            }
        }
        total
    }

    /// Deterministic zero-dependency binary encoding.
    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.estimated_wire_bytes() as usize);
        out.push(RIG_CODEC_VERSION);
        out.extend_from_slice(&self.missing_mask.to_le_bytes());
        out.extend_from_slice(&self.global_dermal_offset.to_le_bytes());
        out.extend_from_slice(&self.global_outerwear_offset.to_le_bytes());

        // HoloFaceplateState (18 bytes)
        out.push(self.faceplate.mood.as_u8());
        out.push(u8::from(self.faceplate.intact));
        out.extend_from_slice(&self.faceplate.mood_score.to_le_bytes());
        out.extend_from_slice(&self.faceplate.caffeinated.to_le_bytes());
        out.extend_from_slice(&self.faceplate.stability.to_le_bytes());
        out.extend_from_slice(&self.faceplate.damage_ratio.to_le_bytes());

        let dmg_len = self.damaged_parts.len().min(MAX_DAMAGED_PARTS) as u16;
        out.extend_from_slice(&dmg_len.to_le_bytes());
        for &(socket, ratio) in self.damaged_parts.iter().take(dmg_len as usize) {
            out.push(socket.as_u8());
            out.extend_from_slice(&ratio.to_le_bytes());
        }

        let att_len = self.attachments.len().min(MAX_ATTACHMENTS) as u16;
        out.extend_from_slice(&att_len.to_le_bytes());
        for att in self.attachments.iter().take(att_len as usize) {
            let id_bytes = att.attachment_id.as_bytes();
            let mut id_len = id_bytes.len().min(MAX_ID_BYTES);
            while id_len > 0 && !att.attachment_id.is_char_boundary(id_len) {
                id_len -= 1;
            }
            out.extend_from_slice(&(id_len as u16).to_le_bytes());
            out.extend_from_slice(&id_bytes[..id_len]);
            out.push(att.socket.as_u8());
            out.push(att.zone.as_u8());
            out.push(att.anchor.as_u8());
            out.extend_from_slice(&att.layer_order.to_le_bytes());
            out.extend_from_slice(&att.thickness.to_le_bytes());
            out.push(u8::from(att.replaces_base));
            out.extend_from_slice(&att.dermal_offset.to_le_bytes());
            out.extend_from_slice(&att.outerwear_offset.to_le_bytes());
            let cov_len = att.coverage.len().min(SocketId::COUNT) as u16;
            out.extend_from_slice(&cov_len.to_le_bytes());
            for cov in att.coverage.iter().take(cov_len as usize) {
                out.push(cov.socket.as_u8());
                out.push(cov.coverage_pct.min(100));
            }
            let prim_len = att.primitives.len().min(MAX_PRIMITIVES_PER_ATTACHMENT) as u16;
            out.extend_from_slice(&prim_len.to_le_bytes());
            for prim in att.primitives.iter().take(prim_len as usize) {
                out.push(prim.shape.as_u8());
                for v in prim.local_offset {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                for v in prim.scale {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                for v in prim.rotation_euler {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                out.extend_from_slice(&prim.material.to_le_bytes());
                if let Some(rgb) = prim.emissive_tint {
                    out.push(1);
                    for c in rgb {
                        out.extend_from_slice(&c.to_le_bytes());
                    }
                } else {
                    out.push(0);
                }
            }
        }
        out
    }

    /// Deterministic zero-dependency binary decoding.
    pub fn decode_bytes(bytes: &[u8]) -> Result<Self, &'static str> {
        let mut cursor = 0usize;
        let read_u8 = |c: &mut usize| -> Result<u8, &'static str> {
            let b = *bytes.get(*c).ok_or("truncated rig snapshot")?;
            *c += 1;
            Ok(b)
        };
        let read_u16 = |c: &mut usize| -> Result<u16, &'static str> {
            let s = bytes.get(*c..*c + 2).ok_or("truncated u16")?;
            *c += 2;
            Ok(u16::from_le_bytes([s[0], s[1]]))
        };
        let read_u64 = |c: &mut usize| -> Result<u64, &'static str> {
            let s = bytes.get(*c..*c + 8).ok_or("truncated u64")?;
            *c += 8;
            Ok(u64::from_le_bytes(s.try_into().map_err(|_| "bad u64")?))
        };
        let read_f32 = |c: &mut usize| -> Result<f32, &'static str> {
            let s = bytes.get(*c..*c + 4).ok_or("truncated f32")?;
            *c += 4;
            let v = f32::from_le_bytes(s.try_into().map_err(|_| "bad f32")?);
            if !v.is_finite() {
                return Err("non-finite f32 in rig snapshot");
            }
            Ok(v)
        };
        let read_vec3 = |c: &mut usize| -> Result<[f32; 3], &'static str> {
            Ok([read_f32(c)?, read_f32(c)?, read_f32(c)?])
        };

        let ver = read_u8(&mut cursor)?;
        if ver != RIG_CODEC_VERSION {
            return Err("unsupported rig snapshot version");
        }
        let missing_mask = read_u64(&mut cursor)?;
        let global_dermal_offset = read_f32(&mut cursor)?;
        let global_outerwear_offset = read_f32(&mut cursor)?;

        let mood = FaceplateMood::from_u8(read_u8(&mut cursor)?).ok_or("invalid FaceplateMood")?;
        let intact = read_u8(&mut cursor)? != 0;
        let mood_score = read_f32(&mut cursor)?;
        let caffeinated = read_f32(&mut cursor)?;
        let stability = read_f32(&mut cursor)?;
        let damage_ratio = read_f32(&mut cursor)?;

        let dmg_len = read_u16(&mut cursor)? as usize;
        if dmg_len > MAX_DAMAGED_PARTS {
            return Err("damaged_parts exceeds limit");
        }
        let mut damaged_parts = Vec::with_capacity(dmg_len);
        for _ in 0..dmg_len {
            let socket = SocketId::from_u8(read_u8(&mut cursor)?).ok_or("invalid SocketId")?;
            let ratio = read_f32(&mut cursor)?;
            damaged_parts.push((socket, ratio));
        }

        let att_len = read_u16(&mut cursor)? as usize;
        if att_len > MAX_ATTACHMENTS {
            return Err("attachments exceeds limit");
        }
        let mut attachments = Vec::with_capacity(att_len);
        for _ in 0..att_len {
            let id_len = read_u16(&mut cursor)? as usize;
            if id_len > MAX_ID_BYTES {
                return Err("attachment_id exceeds limit");
            }
            let id_slice = bytes
                .get(cursor..cursor + id_len)
                .ok_or("truncated attachment_id")?;
            cursor += id_len;
            let attachment_id =
                String::from_utf8(id_slice.to_vec()).map_err(|_| "invalid utf8 attachment_id")?;
            let socket = SocketId::from_u8(read_u8(&mut cursor)?).ok_or("invalid SocketId")?;
            let zone = SocketZone::from_u8(read_u8(&mut cursor)?).ok_or("invalid SocketZone")?;
            let anchor =
                SocketAnchorTier::from_u8(read_u8(&mut cursor)?).ok_or("invalid anchor tier")?;
            let layer_order = {
                let s = bytes.get(cursor..cursor + 4).ok_or("truncated i32")?;
                cursor += 4;
                i32::from_le_bytes(s.try_into().map_err(|_| "bad i32")?)
            };
            let thickness = read_f32(&mut cursor)?;
            let replaces_base = read_u8(&mut cursor)? != 0;
            let dermal_offset = read_f32(&mut cursor)?;
            let outerwear_offset = read_f32(&mut cursor)?;
            let cov_len = read_u16(&mut cursor)? as usize;
            if cov_len > SocketId::COUNT {
                return Err("coverage exceeds limit");
            }
            let mut coverage = Vec::with_capacity(cov_len);
            for _ in 0..cov_len {
                let cov_socket =
                    SocketId::from_u8(read_u8(&mut cursor)?).ok_or("invalid coverage SocketId")?;
                let pct = read_u8(&mut cursor)?;
                coverage.push(PartCoverage::new(cov_socket, pct));
            }
            let prim_len = read_u16(&mut cursor)? as usize;
            if prim_len > MAX_PRIMITIVES_PER_ATTACHMENT {
                return Err("primitives exceeds limit");
            }
            let mut primitives = Vec::with_capacity(prim_len);
            for _ in 0..prim_len {
                let shape =
                    PrimitiveShape::from_u8(read_u8(&mut cursor)?).ok_or("invalid shape")?;
                let local_offset = read_vec3(&mut cursor)?;
                let scale = read_vec3(&mut cursor)?;
                let rotation_euler = read_vec3(&mut cursor)?;
                let material = read_u16(&mut cursor)?;
                let has_emissive = read_u8(&mut cursor)? != 0;
                let emissive_tint = if has_emissive {
                    Some(read_vec3(&mut cursor)?)
                } else {
                    None
                };
                primitives.push(PrimitiveDesc {
                    shape,
                    local_offset,
                    scale,
                    rotation_euler,
                    material,
                    emissive_tint,
                });
            }
            attachments.push(AttachmentDesc {
                attachment_id,
                socket,
                zone,
                anchor,
                layer_order,
                thickness,
                replaces_base,
                dermal_offset,
                outerwear_offset,
                coverage,
                primitives,
            });
        }

        if cursor != bytes.len() {
            return Err("trailing bytes in rig snapshot");
        }

        Ok(Self {
            missing_mask,
            damaged_parts,
            global_dermal_offset,
            global_outerwear_offset,
            faceplate: HoloFaceplateState {
                mood,
                mood_score,
                caffeinated,
                stability,
                damage_ratio,
                intact,
            },
            attachments,
        })
    }
}

#[cfg(test)]
mod tests;

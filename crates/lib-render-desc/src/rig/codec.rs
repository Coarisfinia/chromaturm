//! Deterministic zero-dependency binary codec for [`PawnRigSnapshot`].

use super::{
    AttachmentDesc, ConsumerChassisStyle, FaceplateLineage, FaceplateMood, HeadgearStyle,
    HoloFaceplateState, OledGlyph, OuterwearStyle, PartCoverage, PawnPalette, PawnRigSnapshot,
    PostureStyle, PrimitiveDesc, PrimitiveShape, SilhouetteProfile, SocketAnchorTier, SocketId,
    SocketZone,
};

const RIG_CODEC_VERSION_V1: u8 = 1;
const RIG_CODEC_VERSION: u8 = 2;
const MAX_DAMAGED_PARTS: usize = SocketId::COUNT;
const MAX_ATTACHMENTS: usize = 64;
const MAX_PRIMITIVES_PER_ATTACHMENT: usize = 32;
const MAX_ID_BYTES: usize = 256;

impl PawnRigSnapshot {
    /// Deterministic wire-size estimate in bytes for `RenderDelta::estimated_serialized_bytes`.
    pub fn estimated_wire_bytes(&self) -> u64 {
        let mut total: u64 = 1 + 8 + 4 + 4 + 22 + 2 + 2 + 1 + 12;
        if self.palette.is_some() {
            total = total.saturating_add(9);
        }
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

        // HoloFaceplateState (22 bytes in v2)
        out.push(self.faceplate.mood.as_u8());
        out.push(u8::from(self.faceplate.intact));
        out.extend_from_slice(&self.faceplate.mood_score.to_le_bytes());
        out.extend_from_slice(&self.faceplate.caffeinated.to_le_bytes());
        out.extend_from_slice(&self.faceplate.stability.to_le_bytes());
        out.extend_from_slice(&self.faceplate.damage_ratio.to_le_bytes());
        out.push(self.faceplate.lineage.as_u8());
        out.push(self.faceplate.consumer_chassis.as_u8());
        out.push(self.faceplate.glyph.as_u8());
        out.push(self.faceplate.mod_flags);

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

        if let Some(pal) = self.palette {
            out.push(1);
            out.extend_from_slice(&pal.primary);
            out.extend_from_slice(&pal.secondary);
            out.extend_from_slice(&pal.accent);
        } else {
            out.push(0);
        }
        let sil = self.silhouette.clamped();
        out.push(sil.headgear.as_u8());
        out.push(sil.outerwear.as_u8());
        out.push(sil.posture.as_u8());
        out.extend_from_slice(&sil.height_scale.to_le_bytes());
        out.extend_from_slice(&sil.shoulder_scale.to_le_bytes());
        out.push(sil.gear_flags);
        out
    }

    /// Deterministic zero-dependency binary decoding (supports both v1 and v2).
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
        if ver != RIG_CODEC_VERSION_V1 && ver != RIG_CODEC_VERSION {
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
        let (lineage, consumer_chassis, glyph, mod_flags) = if ver >= RIG_CODEC_VERSION {
            let lin = FaceplateLineage::from_u8(read_u8(&mut cursor)?)
                .ok_or("invalid FaceplateLineage")?;
            let chassis = ConsumerChassisStyle::from_u8(read_u8(&mut cursor)?)
                .ok_or("invalid ConsumerChassisStyle")?;
            let gl = OledGlyph::from_u8(read_u8(&mut cursor)?).ok_or("invalid OledGlyph")?;
            let mf = read_u8(&mut cursor)?;
            (lin, chassis, gl, mf)
        } else {
            (
                FaceplateLineage::ConsumerStreet,
                ConsumerChassisStyle::BulkyCrt,
                OledGlyph::HorizontalVisorBar,
                0,
            )
        };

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

        let (palette, silhouette) = if ver >= RIG_CODEC_VERSION {
            let has_pal = read_u8(&mut cursor)? != 0;
            let pal = if has_pal {
                let s = bytes.get(cursor..cursor + 9).ok_or("truncated palette")?;
                cursor += 9;
                Some(PawnPalette::new(
                    [s[0], s[1], s[2]],
                    [s[3], s[4], s[5]],
                    [s[6], s[7], s[8]],
                ))
            } else {
                None
            };
            let headgear =
                HeadgearStyle::from_u8(read_u8(&mut cursor)?).ok_or("invalid HeadgearStyle")?;
            let outerwear =
                OuterwearStyle::from_u8(read_u8(&mut cursor)?).ok_or("invalid OuterwearStyle")?;
            let posture =
                PostureStyle::from_u8(read_u8(&mut cursor)?).ok_or("invalid PostureStyle")?;
            let height_scale = read_f32(&mut cursor)?;
            let shoulder_scale = read_f32(&mut cursor)?;
            let gear_flags = read_u8(&mut cursor)?;
            (
                pal,
                SilhouetteProfile {
                    headgear,
                    outerwear,
                    posture,
                    height_scale,
                    shoulder_scale,
                    gear_flags,
                }
                .clamped(),
            )
        } else {
            (None, SilhouetteProfile::default())
        };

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
                lineage,
                consumer_chassis,
                glyph,
                mod_flags,
            },
            attachments,
            palette,
            silhouette,
        })
    }
}

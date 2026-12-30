//! Material x Thickness x Item-Multiplier equipment stat derivation & explicit body-part coverage.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::CodecError;
use lib_render_desc::{
    PartCoverage, SocketAnchorTier, SocketId, SocketZone, default_socket_layout,
};

use crate::codec::{ByteReader, write_f32, write_str};
use crate::materials::{MaterialComposition, MaterialId, MaterialSpec};
use crate::storage::ContainerSpec;

/// Maximum explicit [`PartCoverage`] entries per [`EquipmentSpec`].
pub const MAX_COVERAGE_ENTRIES: usize = SocketId::COUNT;

/// Returns the approximate external surface area in square meters (`m^2`) of `socket`,
/// derived deterministically from `lib_render_desc::default_socket_layout(socket).half_extents`.
pub fn socket_surface_area_m2(socket: SocketId) -> f32 {
    let [hx, hy, hz] = default_socket_layout(socket).half_extents;
    let w = hx * 2.0;
    let h = hy * 2.0;
    let d = hz * 2.0;
    2.0 * (w * h + w * d + h * d)
}

/// Strictly typed wearable equipment descriptor sharing `(layer_order, thickness, coverage)`
/// directly with `lib-render-desc`'s procedural rig cumulative surface stack.
#[derive(Debug, Clone, PartialEq)]
pub struct EquipmentSpec {
    pub item_name: String,
    pub mount_socket: SocketId,
    pub mount_zone: SocketZone,
    pub anchor: SocketAnchorTier,
    /// Cumulative surface-stack order on `(mount_socket, mount_zone)`.
    pub layer_order: i32,
    /// Physical thickness in meters (shared directly with `AttachmentDesc::thickness`).
    pub thickness: f32,
    /// Item-specific weight multiplier so equal-thickness items (e.g. padded jacket vs.
    /// ballistic vest) derive distinct weights.
    pub weight_mult: f32,
    /// Item-specific armor multiplier so equal-thickness items derive distinct armor ratings.
    pub armor_mult: f32,
    /// Explicit per-socket coverage percentages (`0..=100%`, NEVER inferred automatically).
    /// Examples: earring = `0%`, fingerless glove = `10%` per finger, ballistic vest = `100%` torso.
    pub coverage: Vec<PartCoverage>,
    /// Multi-material `%` composition summing to `100%`.
    pub composition: MaterialComposition,
    /// Base unshrunk volume in liters (`L`).
    pub base_volume_l: f32,
    /// Optional worn storage container (e.g. `CourierPack` on `TorsoBack`).
    pub container: Option<ContainerSpec>,
}

impl EquipmentSpec {
    /// Returns explicit coverage percentage (`0..=100`) for `socket` (`0` if not listed).
    pub fn coverage_for(&self, socket: SocketId) -> u8 {
        self.coverage
            .iter()
            .find(|c| c.socket == socket)
            .map_or(0, |c| c.coverage_pct.min(100))
    }

    /// Returns total covered anatomical surface area in square meters (`m^2`).
    pub fn covered_surface_area_m2(&self) -> f32 {
        self.coverage
            .iter()
            .map(|c| {
                socket_surface_area_m2(c.socket) * (f32::from(c.coverage_pct.min(100)) / 100.0)
            })
            .sum()
    }

    /// Derives physical weight in kilograms (`kg`) from:
    /// `covered_surface_area_m2 * thickness * blended_density * weight_mult * shrink_scale`.
    ///
    /// For zero-coverage accessories (e.g. an earring with `0%` coverage), falls back to
    /// `base_volume_l * 0.001 * blended_density * weight_mult * shrink_scale` so tiny items
    /// still carry realistic non-zero mass.
    pub fn derived_weight_kg(
        &self,
        materials: &BTreeMap<MaterialId, MaterialSpec>,
        shrink_scale: f32,
    ) -> f32 {
        let scale = shrink_scale.clamp(0.01, 1.0);
        let density = self.composition.blended_density_kg_per_m3(materials);
        let area = self.covered_surface_area_m2();
        let volume_m3 = if area > 1e-6 && self.thickness > 0.0 {
            area * self.thickness
        } else {
            self.base_volume_l.max(0.0) * 0.001
        };
        let base_mass = volume_m3 * density * self.weight_mult.max(0.0);
        base_mass * scale
    }

    /// Derives effective volume in liters (`L`) under `shrink_scale`.
    pub fn derived_volume_l(&self, shrink_scale: f32) -> f32 {
        self.base_volume_l.max(0.0) * shrink_scale.clamp(0.01, 1.0)
    }

    /// Derives armor rating on `socket` from:
    /// `(thickness_mm) * blended_armor_factor * armor_mult * (coverage_pct / 100.0)`.
    ///
    /// Unlisted sockets and `0%` coverage items (like an earring) always yield `0.0`.
    pub fn derived_armor_rating(
        &self,
        socket: SocketId,
        materials: &BTreeMap<MaterialId, MaterialSpec>,
    ) -> f32 {
        let cov = self.coverage_for(socket);
        if cov == 0 || self.thickness <= 0.0 {
            return 0.0;
        }
        let thickness_mm = self.thickness * 1000.0;
        let armor_factor = self.composition.blended_armor_factor(materials);
        thickness_mm * armor_factor * self.armor_mult.max(0.0) * (f32::from(cov) / 100.0)
    }

    /// Returns the peak derived armor rating across all explicitly covered sockets.
    pub fn peak_armor_rating(&self, materials: &BTreeMap<MaterialId, MaterialSpec>) -> f32 {
        self.coverage
            .iter()
            .map(|c| self.derived_armor_rating(c.socket, materials))
            .fold(0.0_f32, f32::max)
    }

    /// Computes unshrunk multi-material scrap yield in `kg` for field disassembly (Issue #28).
    pub fn scrap_yield(
        &self,
        materials: &BTreeMap<MaterialId, MaterialSpec>,
    ) -> Vec<(MaterialId, f32)> {
        let unshrunk_kg = self.derived_weight_kg(materials, 1.0);
        self.composition.scrap_breakdown(unshrunk_kg)
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_str(out, &self.item_name);
        out.push(self.mount_socket.as_u8());
        out.push(self.mount_zone.as_u8());
        out.push(self.anchor.as_u8());
        out.extend_from_slice(&self.layer_order.to_le_bytes());
        write_f32(out, self.thickness);
        write_f32(out, self.weight_mult);
        write_f32(out, self.armor_mult);
        let cov_len = u32::try_from(self.coverage.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&cov_len.to_le_bytes());
        for cov in &self.coverage {
            out.push(cov.socket.as_u8());
            out.push(cov.coverage_pct);
        }
        self.composition.encode_into(out);
        write_f32(out, self.base_volume_l);
        match &self.container {
            Some(c) => {
                out.push(1);
                c.encode_into(out);
            }
            None => out.push(0),
        }
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let item_name = reader.read_str()?;
        let mount_socket = SocketId::from_u8(reader.read_u8()?)
            .ok_or(CodecError::InvalidValue("unknown SocketId"))?;
        let mount_zone = SocketZone::from_u8(reader.read_u8()?)
            .ok_or(CodecError::InvalidValue("unknown SocketZone"))?;
        let anchor = SocketAnchorTier::from_u8(reader.read_u8()?)
            .ok_or(CodecError::InvalidValue("unknown SocketAnchorTier"))?;
        let layer_order = reader.read_i32()?;
        let thickness = reader.read_finite_f32()?;
        let weight_mult = reader.read_finite_f32()?;
        let armor_mult = reader.read_finite_f32()?;
        if thickness < 0.0 || weight_mult < 0.0 || armor_mult < 0.0 {
            return Err(CodecError::InvalidValue(
                "equipment thickness and multipliers must be non-negative",
            ));
        }
        let cov_len = reader.read_len(MAX_COVERAGE_ENTRIES)?;
        let mut coverage = Vec::with_capacity(cov_len);
        for _ in 0..cov_len {
            let socket = SocketId::from_u8(reader.read_u8()?)
                .ok_or(CodecError::InvalidValue("unknown coverage SocketId"))?;
            let pct = reader.read_u8()?;
            coverage.push(PartCoverage::new(socket, pct));
        }
        let composition = MaterialComposition::decode_from(reader)?;
        let base_volume_l = reader.read_finite_f32()?;
        if base_volume_l < 0.0 {
            return Err(CodecError::InvalidValue(
                "base_volume_l must be non-negative",
            ));
        }
        let container = match reader.read_u8()? {
            0 => None,
            1 => Some(ContainerSpec::decode_from(reader)?),
            _ => return Err(CodecError::InvalidValue("invalid container option tag")),
        };
        Ok(Self {
            item_name,
            mount_socket,
            mount_zone,
            anchor,
            layer_order,
            thickness,
            weight_mult,
            armor_mult,
            coverage,
            composition,
            base_volume_l,
            container,
        })
    }
}

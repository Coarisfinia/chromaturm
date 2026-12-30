//! Strictly typed `N`-material percentage composition (`MaterialId`, `MaterialSpec`,
//! `MaterialComposition`) and deterministic property blending + scrap breakdown helpers.

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{CodecError, fnv1a_64_str};
use lib_render_desc::MaterialId as RenderMaterialId;

use crate::codec::{ByteReader, write_f32, write_str};

/// Maximum distinct material components allowed in a single [`MaterialComposition`].
pub const MAX_MATERIAL_COMPONENTS: usize = 16;

/// Strictly typed material identifier for physical items, equipment, and scrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaterialId(pub u32);

impl MaterialId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn as_u32(self) -> u32 {
        self.0
    }

    /// Deterministically derives a non-zero [`MaterialId`] from a canonical name
    /// (e.g. `"slice_inventory:steel"`).
    pub const fn from_canonical_name(name: &str) -> Self {
        let hash = fnv1a_64_str(name);
        let folded = ((hash ^ (hash >> 32)) as u32) | 1;
        Self(folded)
    }
}

/// Canonical built-in material IDs.
pub const MAT_STEEL: MaterialId = MaterialId::new(1);
pub const MAT_SYNTHWEAVE: MaterialId = MaterialId::new(2);
pub const MAT_TITANIUM: MaterialId = MaterialId::new(3);
pub const MAT_POLYMER: MaterialId = MaterialId::new(4);
pub const MAT_CARBON_FIBER: MaterialId = MaterialId::new(5);
pub const MAT_GOLD_ALLOY: MaterialId = MaterialId::new(6);

/// Physical, defensive, and visual specification for one material type.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialSpec {
    pub id: MaterialId,
    pub name: String,
    /// Physical density in `kg / m^3` (e.g. Steel `7850.0`, Synthweave `1150.0`).
    pub density_kg_per_m3: f32,
    /// Baseline armor effectiveness multiplier (`1.0` = standard rolled steel).
    pub armor_factor: f32,
    /// Acid resistance in `0.0..=1.0` (`1.0` = fully acid-proof).
    pub acid_resistance: f32,
    /// Linear RGB base color for procedural shading & UI swatches.
    pub base_rgb: [f32; 3],
    /// Metallic factor in `0.0..=1.0`.
    pub metallic: f32,
    /// Preferred `lib-render-desc` palette index when projecting onto procedural rigs.
    pub render_material: RenderMaterialId,
}

impl MaterialSpec {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.id.as_u32().to_le_bytes());
        write_str(out, &self.name);
        write_f32(out, self.density_kg_per_m3);
        write_f32(out, self.armor_factor);
        write_f32(out, self.acid_resistance);
        for c in self.base_rgb {
            write_f32(out, c);
        }
        write_f32(out, self.metallic);
        out.extend_from_slice(&self.render_material.to_le_bytes());
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let id = MaterialId::new(reader.read_u32()?);
        let name = reader.read_str()?;
        let density_kg_per_m3 = reader.read_finite_f32()?;
        let armor_factor = reader.read_finite_f32()?;
        let acid_resistance = reader.read_finite_f32()?;
        let base_rgb = [
            reader.read_finite_f32()?,
            reader.read_finite_f32()?,
            reader.read_finite_f32()?,
        ];
        let metallic = reader.read_finite_f32()?;
        let render_material = reader.read_u16()?;
        if density_kg_per_m3 < 0.0 || armor_factor < 0.0 {
            return Err(CodecError::InvalidValue(
                "material density and armor_factor must be non-negative",
            ));
        }
        Ok(Self {
            id,
            name,
            density_kg_per_m3,
            armor_factor,
            acid_resistance: acid_resistance.clamp(0.0, 1.0),
            base_rgb,
            metallic: metallic.clamp(0.0, 1.0),
            render_material,
        })
    }
}

/// Strictly typed `N`-material percentage composition summing to exactly `100%`.
///
/// Example: `60% Steel + 40% Synthweave`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialComposition {
    components: Vec<(MaterialId, u8)>,
}

impl MaterialComposition {
    /// Creates a validated multi-material composition whose percentages sum to exactly `100`.
    pub fn new(components: Vec<(MaterialId, u8)>) -> Result<Self, &'static str> {
        if components.is_empty() {
            return Err("MaterialComposition cannot be empty");
        }
        if components.len() > MAX_MATERIAL_COMPONENTS {
            return Err("MaterialComposition exceeds MAX_MATERIAL_COMPONENTS");
        }
        let mut sum: u16 = 0;
        for &(_, pct) in &components {
            if pct == 0 {
                return Err("MaterialComposition entries must have percentage > 0");
            }
            sum += u16::from(pct);
        }
        if sum != 100 {
            return Err("MaterialComposition percentages must sum to exactly 100");
        }
        Ok(Self { components })
    }

    /// Creates a `100%` single-material composition.
    pub fn pure(material: MaterialId) -> Self {
        Self {
            components: vec![(material, 100)],
        }
    }

    /// Returns the `(MaterialId, percent)` slices summing to `100`.
    pub fn components(&self) -> &[(MaterialId, u8)] {
        &self.components
    }

    /// Returns the dominant material (highest percentage, tie-broken by first occurrence).
    pub fn dominant_material(&self) -> MaterialId {
        let mut best_id = MAT_POLYMER;
        let mut best_pct = 0u8;
        for &(id, pct) in &self.components {
            if pct > best_pct {
                best_pct = pct;
                best_id = id;
            }
        }
        best_id
    }

    /// Computes weighted density in `kg / m^3` across all registered components.
    /// Unknown materials fall back to `1200.0 kg/m^3` (generic polymer).
    pub fn blended_density_kg_per_m3(&self, registry: &BTreeMap<MaterialId, MaterialSpec>) -> f32 {
        self.components
            .iter()
            .map(|&(id, pct)| {
                let density = registry
                    .get(&id)
                    .map_or(1200.0, |spec| spec.density_kg_per_m3.max(0.0));
                density * (f32::from(pct) / 100.0)
            })
            .sum()
    }

    /// Computes weighted armor factor across all registered components.
    pub fn blended_armor_factor(&self, registry: &BTreeMap<MaterialId, MaterialSpec>) -> f32 {
        self.components
            .iter()
            .map(|&(id, pct)| {
                let armor = registry
                    .get(&id)
                    .map_or(0.25, |spec| spec.armor_factor.max(0.0));
                armor * (f32::from(pct) / 100.0)
            })
            .sum()
    }

    /// Computes weighted acid resistance in `0.0..=1.0`.
    pub fn blended_acid_resistance(&self, registry: &BTreeMap<MaterialId, MaterialSpec>) -> f32 {
        self.components
            .iter()
            .map(|&(id, pct)| {
                let resist = registry
                    .get(&id)
                    .map_or(0.5, |spec| spec.acid_resistance.clamp(0.0, 1.0));
                resist * (f32::from(pct) / 100.0)
            })
            .sum::<f32>()
            .clamp(0.0, 1.0)
    }

    /// Computes blended linear RGB base color.
    pub fn blended_base_rgb(&self, registry: &BTreeMap<MaterialId, MaterialSpec>) -> [f32; 3] {
        let mut rgb = [0.0_f32; 3];
        for &(id, pct) in &self.components {
            let weight = f32::from(pct) / 100.0;
            let c = registry
                .get(&id)
                .map_or([0.45, 0.45, 0.50], |spec| spec.base_rgb);
            rgb[0] += c[0] * weight;
            rgb[1] += c[1] * weight;
            rgb[2] += c[2] * weight;
        }
        rgb
    }

    /// Computes blended metallic factor in `0.0..=1.0`.
    pub fn blended_metallic(&self, registry: &BTreeMap<MaterialId, MaterialSpec>) -> f32 {
        self.components
            .iter()
            .map(|&(id, pct)| {
                let m = registry
                    .get(&id)
                    .map_or(0.2, |spec| spec.metallic.clamp(0.0, 1.0));
                m * (f32::from(pct) / 100.0)
            })
            .sum::<f32>()
            .clamp(0.0, 1.0)
    }

    /// Computes proportional multi-material scrap yields in kilograms for future field
    /// disassembly (Issue #28), combining duplicate material IDs deterministically.
    pub fn scrap_breakdown(&self, total_mass_kg: f32) -> Vec<(MaterialId, f32)> {
        let mass = total_mass_kg.max(0.0);
        let mut by_mat: BTreeMap<MaterialId, f32> = BTreeMap::new();
        for &(id, pct) in &self.components {
            *by_mat.entry(id).or_insert(0.0) += mass * (f32::from(pct) / 100.0);
        }
        by_mat.into_iter().collect()
    }

    /// Formats a compact human-readable label (e.g. `"60% Steel + 40% Synthweave"`).
    pub fn format_label(&self, registry: &BTreeMap<MaterialId, MaterialSpec>) -> String {
        self.components
            .iter()
            .map(|&(id, pct)| {
                let name = registry
                    .get(&id)
                    .map_or("Unknown", |spec| spec.name.as_str());
                format!("{pct}% {name}")
            })
            .collect::<Vec<_>>()
            .join(" + ")
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        let len = u32::try_from(self.components.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        for &(id, pct) in &self.components {
            out.extend_from_slice(&id.as_u32().to_le_bytes());
            out.push(pct);
        }
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let len = reader.read_len(MAX_MATERIAL_COMPONENTS)?;
        let mut components = Vec::with_capacity(len);
        for _ in 0..len {
            let id = MaterialId::new(reader.read_u32()?);
            let pct = reader.read_u8()?;
            components.push((id, pct));
        }
        Self::new(components).map_err(CodecError::InvalidValue)
    }
}

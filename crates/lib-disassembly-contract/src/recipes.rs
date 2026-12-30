//! Slice-extensible field disassembly & assembly recipe definitions.

use chromaturm_slice_sdk::CodecError;
use lib_inventory_contract::{MaterialComposition, MaterialId};

use crate::codec::{ByteReader, MAX_VEC_LEN, write_f32, write_str};

/// Maximum distinct material components encoded inside a recipe's [`MaterialComposition`].
const MAX_COMPOSITION_COMPONENTS: usize = 16;

/// Slice-extensible disassembly recipe declaring how an element breaks down in the field.
#[derive(Debug, Clone, PartialEq)]
pub struct DisassemblyRecipe {
    pub recipe_id: String,
    pub owner_slice: String,
    /// Target `element_id` matched when disassembling an entity (e.g. `"slice_inventory:ballistic_vest"`).
    pub element_id: String,
    pub display_name: String,
    pub composition: MaterialComposition,
    pub total_mass_kg: f32,
    pub base_work_ticks: u32,
}

impl DisassemblyRecipe {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_str(out, &self.recipe_id);
        write_str(out, &self.owner_slice);
        write_str(out, &self.element_id);
        write_str(out, &self.display_name);
        encode_composition(&self.composition, out);
        write_f32(out, self.total_mass_kg);
        out.extend_from_slice(&self.base_work_ticks.to_le_bytes());
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let recipe_id = reader.read_str()?;
        let owner_slice = reader.read_str()?;
        let element_id = reader.read_str()?;
        let display_name = reader.read_str()?;
        let composition = decode_composition(reader)?;
        let total_mass_kg = reader.read_finite_f32()?;
        let base_work_ticks = reader.read_u32()?.max(1);
        if total_mass_kg < 0.0 {
            return Err(CodecError::InvalidValue(
                "DisassemblyRecipe total_mass_kg must be non-negative",
            ));
        }
        Ok(Self {
            recipe_id,
            owner_slice,
            element_id,
            display_name,
            composition,
            total_mass_kg,
            base_work_ticks,
        })
    }
}

/// One required scrap/material ingredient for a field [`AssemblyRecipe`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssemblyIngredient {
    pub material_id: MaterialId,
    pub required_mass_kg: f32,
}

impl AssemblyIngredient {
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.material_id.as_u32().to_le_bytes());
        write_f32(out, self.required_mass_kg);
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let material_id = MaterialId::new(reader.read_u32()?);
        let required_mass_kg = reader.read_finite_f32()?;
        if required_mass_kg <= 0.0 {
            return Err(CodecError::InvalidValue(
                "AssemblyIngredient required_mass_kg must be > 0",
            ));
        }
        Ok(Self {
            material_id,
            required_mass_kg,
        })
    }
}

/// Slice-extensible field assembly recipe declaring an item/component that can be assembled
/// anywhere in the field (no workbench required).
#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyRecipe {
    pub recipe_id: String,
    pub owner_slice: String,
    pub output_element_id: String,
    pub display_name: String,
    pub output_composition: MaterialComposition,
    pub output_weight_kg: f32,
    pub output_volume_l: f32,
    pub ingredients: Vec<AssemblyIngredient>,
    pub base_work_ticks: u32,
}

impl AssemblyRecipe {
    pub fn total_ingredient_mass_kg(&self) -> f32 {
        self.ingredients.iter().map(|i| i.required_mass_kg).sum()
    }

    pub fn encode_into(&self, out: &mut Vec<u8>) {
        write_str(out, &self.recipe_id);
        write_str(out, &self.owner_slice);
        write_str(out, &self.output_element_id);
        write_str(out, &self.display_name);
        encode_composition(&self.output_composition, out);
        write_f32(out, self.output_weight_kg);
        write_f32(out, self.output_volume_l);
        let len = u32::try_from(self.ingredients.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for ing in self.ingredients.iter().take(MAX_VEC_LEN) {
            ing.encode_into(out);
        }
        out.extend_from_slice(&self.base_work_ticks.to_le_bytes());
    }

    pub fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let recipe_id = reader.read_str()?;
        let owner_slice = reader.read_str()?;
        let output_element_id = reader.read_str()?;
        let display_name = reader.read_str()?;
        let output_composition = decode_composition(reader)?;
        let output_weight_kg = reader.read_finite_f32()?;
        let output_volume_l = reader.read_finite_f32()?;
        if output_weight_kg < 0.0 || output_volume_l < 0.0 {
            return Err(CodecError::InvalidValue(
                "AssemblyRecipe output weight/volume must be non-negative",
            ));
        }
        let len = reader.read_len(MAX_VEC_LEN)?;
        let mut ingredients = Vec::with_capacity(len);
        for _ in 0..len {
            ingredients.push(AssemblyIngredient::decode_from(reader)?);
        }
        let base_work_ticks = reader.read_u32()?.max(1);
        Ok(Self {
            recipe_id,
            owner_slice,
            output_element_id,
            display_name,
            output_composition,
            output_weight_kg,
            output_volume_l,
            ingredients,
            base_work_ticks,
        })
    }
}

pub(crate) fn encode_composition(comp: &MaterialComposition, out: &mut Vec<u8>) {
    let comps = comp.components();
    let len = u32::try_from(comps.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    for &(id, pct) in comps {
        out.extend_from_slice(&id.as_u32().to_le_bytes());
        out.push(pct);
    }
}

pub(crate) fn decode_composition(
    reader: &mut ByteReader<'_>,
) -> Result<MaterialComposition, CodecError> {
    let len = reader.read_len(MAX_COMPOSITION_COMPONENTS)?;
    let mut comps = Vec::with_capacity(len);
    for _ in 0..len {
        let id = MaterialId::new(reader.read_u32()?);
        let pct = reader.read_u8()?;
        comps.push((id, pct));
    }
    MaterialComposition::new(comps).map_err(CodecError::InvalidValue)
}

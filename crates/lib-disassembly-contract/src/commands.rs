//! Tier 4 typed contract commands, events, and Tier 3 summary snapshot for `slice-disassembly`.

use chromaturm_slice_sdk::{
    CodecError, EntityId, SchemaTyped, SliceContractCommand, SliceContractEvent, VoxelPos,
    fnv1a_64_str,
};
use lib_inventory_contract::{MaterialComposition, MaterialId};
use lib_jobs_contract::JobPriority;

use crate::codec::{ByteReader, MAX_VEC_LEN, write_entity, write_f32, write_str, write_voxel_pos};
use crate::recipes::{AssemblyRecipe, DisassemblyRecipe, decode_composition, encode_composition};

/// Tier 4 command registering or updating a [`DisassemblyRecipe`] in `slice-disassembly`.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterDisassemblyRecipeCmd {
    pub recipe: DisassemblyRecipe,
}

impl SliceContractCommand for RegisterDisassemblyRecipeCmd {
    const INTERFACE_ID: &'static str = "chromaturm:disassembly/register-disassembly-recipe@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:disassembly/register-disassembly-recipe@0.1.0|RegisterDisassemblyRecipeCmd",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96);
        self.recipe.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let recipe = DisassemblyRecipe::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self { recipe })
    }
}

/// Tier 4 command registering or updating a field [`AssemblyRecipe`] in `slice-disassembly`.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterAssemblyRecipeCmd {
    pub recipe: AssemblyRecipe,
}

impl SliceContractCommand for RegisterAssemblyRecipeCmd {
    const INTERFACE_ID: &'static str = "chromaturm:disassembly/register-assembly-recipe@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:disassembly/register-assembly-recipe@0.1.0|RegisterAssemblyRecipeCmd",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(128);
        self.recipe.encode_into(&mut out);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let recipe = AssemblyRecipe::decode_from(&mut reader)?;
        reader.finish()?;
        Ok(Self { recipe })
    }
}

/// Tier 4 command designating `target_entity` for dynamic field disassembly
/// (**no disassembly bench required** — enqueues a `JobKind::Disassemble` job in `slice-jobs`
/// right at the target entity's current world location).
#[derive(Debug, Clone, PartialEq)]
pub struct DesignateDisassembleCmd {
    pub target_entity: EntityId,
    pub priority: JobPriority,
    /// Optional explicit material composition override (used when the entity has custom
    /// multi-material composition not covered by a static element recipe).
    pub override_composition: Option<MaterialComposition>,
    /// Optional explicit total mass in kg.
    pub override_mass_kg: Option<f32>,
    /// Optional explicit base work ticks before skill speed scaling.
    pub override_base_ticks: Option<u32>,
}

impl DesignateDisassembleCmd {
    pub fn new(target_entity: EntityId, priority: JobPriority) -> Self {
        Self {
            target_entity,
            priority,
            override_composition: None,
            override_mass_kg: None,
            override_base_ticks: None,
        }
    }

    pub fn with_material_override(
        mut self,
        composition: MaterialComposition,
        mass_kg: f32,
        base_ticks: u32,
    ) -> Self {
        self.override_composition = Some(composition);
        self.override_mass_kg = Some(mass_kg.max(0.0));
        self.override_base_ticks = Some(base_ticks.max(1));
        self
    }
}

impl SliceContractCommand for DesignateDisassembleCmd {
    const INTERFACE_ID: &'static str = "chromaturm:disassembly/designate-disassemble@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:disassembly/designate-disassemble@0.1.0|DesignateDisassembleCmd(target,prio,ov)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        write_entity(&mut out, self.target_entity);
        out.push(self.priority.as_u8());
        match &self.override_composition {
            Some(c) => {
                out.push(1);
                encode_composition(c, &mut out);
            }
            None => out.push(0),
        }
        match self.override_mass_kg {
            Some(m) => {
                out.push(1);
                write_f32(&mut out, m);
            }
            None => out.push(0),
        }
        match self.override_base_ticks {
            Some(t) => {
                out.push(1);
                out.extend_from_slice(&t.to_le_bytes());
            }
            None => out.push(0),
        }
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let target_entity = reader.read_entity()?;
        let priority = JobPriority::from_u8(reader.read_u8()?)?;
        let override_composition = if reader.read_bool()? {
            Some(decode_composition(&mut reader)?)
        } else {
            None
        };
        let override_mass_kg = if reader.read_bool()? {
            let m = reader.read_finite_f32()?;
            if m < 0.0 {
                return Err(CodecError::InvalidValue("override_mass_kg must be >= 0"));
            }
            Some(m)
        } else {
            None
        };
        let override_base_ticks = if reader.read_bool()? {
            Some(reader.read_u32()?.max(1))
        } else {
            None
        };
        reader.finish()?;
        Ok(Self {
            target_entity,
            priority,
            override_composition,
            override_mass_kg,
            override_base_ticks,
        })
    }
}

/// Tier 4 command designating a dynamic field assembly job at `location` (**no bench required**).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignateAssembleCmd {
    pub recipe_id: String,
    pub location: VoxelPos,
    pub material_entities: Vec<EntityId>,
    pub priority: JobPriority,
}

impl SliceContractCommand for DesignateAssembleCmd {
    const INTERFACE_ID: &'static str = "chromaturm:disassembly/designate-assemble@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:disassembly/designate-assemble@0.1.0|DesignateAssembleCmd(recipe,loc,mats,prio)",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_str(&mut out, &self.recipe_id);
        write_voxel_pos(&mut out, self.location);
        let len = u32::try_from(self.material_entities.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        for &e in self.material_entities.iter().take(MAX_VEC_LEN) {
            write_entity(&mut out, e);
        }
        out.push(self.priority.as_u8());
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let recipe_id = reader.read_str()?;
        let location = reader.read_voxel_pos()?;
        let len = reader.read_len(MAX_VEC_LEN)?;
        let mut material_entities = Vec::with_capacity(len);
        for _ in 0..len {
            material_entities.push(reader.read_entity()?);
        }
        let priority = JobPriority::from_u8(reader.read_u8()?)?;
        reader.finish()?;
        Ok(Self {
            recipe_id,
            location,
            material_entities,
            priority,
        })
    }
}

/// Tier 4 event emitted when a field disassembly finishes and all multi-material scrap
/// entities have been spawned.
#[derive(Debug, Clone, PartialEq)]
pub struct DisassemblyCompletedEvent {
    pub target_entity: EntityId,
    pub worker: EntityId,
    pub scrap_entities: Vec<EntityId>,
    pub scrap_yields: Vec<(MaterialId, f32)>,
    pub recovery_rate: f32,
    pub xp_gained: f32,
}

impl SliceContractEvent for DisassemblyCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:disassembly/disassembly-completed@0.1.0";
    const SCHEMA_HASH: u64 = fnv1a_64_str(
        "chromaturm:disassembly/disassembly-completed@0.1.0|DisassemblyCompletedEvent",
    );

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_entity(&mut out, self.target_entity);
        write_entity(&mut out, self.worker);
        let s_len = u32::try_from(self.scrap_entities.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&s_len.to_le_bytes());
        for &e in self.scrap_entities.iter().take(MAX_VEC_LEN) {
            write_entity(&mut out, e);
        }
        let y_len = u32::try_from(self.scrap_yields.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&y_len.to_le_bytes());
        for &(mat, kg) in self.scrap_yields.iter().take(MAX_VEC_LEN) {
            out.extend_from_slice(&mat.as_u32().to_le_bytes());
            write_f32(&mut out, kg);
        }
        write_f32(&mut out, self.recovery_rate);
        write_f32(&mut out, self.xp_gained);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let target_entity = reader.read_entity()?;
        let worker = reader.read_entity()?;
        let s_len = reader.read_len(MAX_VEC_LEN)?;
        let mut scrap_entities = Vec::with_capacity(s_len);
        for _ in 0..s_len {
            scrap_entities.push(reader.read_entity()?);
        }
        let y_len = reader.read_len(MAX_VEC_LEN)?;
        let mut scrap_yields = Vec::with_capacity(y_len);
        for _ in 0..y_len {
            let mat = MaterialId::new(reader.read_u32()?);
            let kg = reader.read_finite_f32()?;
            scrap_yields.push((mat, kg));
        }
        let recovery_rate = reader.read_finite_f32()?;
        let xp_gained = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            target_entity,
            worker,
            scrap_entities,
            scrap_yields,
            recovery_rate,
            xp_gained,
        })
    }
}

/// Tier 4 event emitted when a field assembly finishes and the new item entity is spawned.
#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyCompletedEvent {
    pub recipe_id: String,
    pub worker: EntityId,
    pub assembled_entity: EntityId,
    pub consumed_materials: Vec<EntityId>,
    pub quality_factor: f32,
    pub xp_gained: f32,
}

impl SliceContractEvent for AssemblyCompletedEvent {
    const INTERFACE_ID: &'static str = "chromaturm:disassembly/assembly-completed@0.1.0";
    const SCHEMA_HASH: u64 =
        fnv1a_64_str("chromaturm:disassembly/assembly-completed@0.1.0|AssemblyCompletedEvent");

    fn encode_contract(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        write_str(&mut out, &self.recipe_id);
        write_entity(&mut out, self.worker);
        write_entity(&mut out, self.assembled_entity);
        let c_len = u32::try_from(self.consumed_materials.len().min(MAX_VEC_LEN)).unwrap_or(0);
        out.extend_from_slice(&c_len.to_le_bytes());
        for &e in self.consumed_materials.iter().take(MAX_VEC_LEN) {
            write_entity(&mut out, e);
        }
        write_f32(&mut out, self.quality_factor);
        write_f32(&mut out, self.xp_gained);
        out
    }

    fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let recipe_id = reader.read_str()?;
        let worker = reader.read_entity()?;
        let assembled_entity = reader.read_entity()?;
        let c_len = reader.read_len(MAX_VEC_LEN)?;
        let mut consumed_materials = Vec::with_capacity(c_len);
        for _ in 0..c_len {
            consumed_materials.push(reader.read_entity()?);
        }
        let quality_factor = reader.read_finite_f32()?;
        let xp_gained = reader.read_finite_f32()?;
        reader.finish()?;
        Ok(Self {
            recipe_id,
            worker,
            assembled_entity,
            consumed_materials,
            quality_factor,
            xp_gained,
        })
    }
}

/// Focused pawn's derived Assembly/Disassembly skill snapshot for HUD projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PawnAssemblyHudInfo {
    pub pawn: EntityId,
    pub effective_skill: f32,
    pub tempo_component: f32,
    pub xp_component: f32,
    pub tool_component: f32,
    pub dexterity_factor: f32,
    pub intact_hands: u8,
    pub intact_fingers: u8,
    pub recovery_rate: f32,
    pub speed_multiplier: f32,
}

impl PawnAssemblyHudInfo {
    fn encode_into(&self, out: &mut Vec<u8>) {
        write_entity(out, self.pawn);
        write_f32(out, self.effective_skill);
        write_f32(out, self.tempo_component);
        write_f32(out, self.xp_component);
        write_f32(out, self.tool_component);
        write_f32(out, self.dexterity_factor);
        out.push(self.intact_hands);
        out.push(self.intact_fingers);
        write_f32(out, self.recovery_rate);
        write_f32(out, self.speed_multiplier);
    }

    fn decode_from(reader: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            pawn: reader.read_entity()?,
            effective_skill: reader.read_finite_f32()?,
            tempo_component: reader.read_finite_f32()?,
            xp_component: reader.read_finite_f32()?,
            tool_component: reader.read_finite_f32()?,
            dexterity_factor: reader.read_finite_f32()?,
            intact_hands: reader.read_u8()?,
            intact_fingers: reader.read_u8()?,
            recovery_rate: reader.read_finite_f32()?,
            speed_multiplier: reader.read_finite_f32()?,
        })
    }
}

/// Compact Tier 3 read-only snapshot published by `slice-disassembly`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisassemblySummarySnapshot {
    pub registered_disassembly_recipes: u32,
    pub registered_assembly_recipes: u32,
    pub pending_disassemblies: u32,
    pub pending_assemblies: u32,
    pub completed_disassemblies: u32,
    pub completed_assemblies: u32,
    pub total_scrap_spawned_kg: f32,
    pub focused_pawn: Option<PawnAssemblyHudInfo>,
}

impl SchemaTyped for DisassemblySummarySnapshot {
    const SCHEMA_NAME: &'static str = "chromaturm:lib_disassembly_contract/summary:v1";

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(72);
        out.extend_from_slice(&self.registered_disassembly_recipes.to_le_bytes());
        out.extend_from_slice(&self.registered_assembly_recipes.to_le_bytes());
        out.extend_from_slice(&self.pending_disassemblies.to_le_bytes());
        out.extend_from_slice(&self.pending_assemblies.to_le_bytes());
        out.extend_from_slice(&self.completed_disassemblies.to_le_bytes());
        out.extend_from_slice(&self.completed_assemblies.to_le_bytes());
        write_f32(&mut out, self.total_scrap_spawned_kg);
        match self.focused_pawn {
            Some(info) => {
                out.push(1);
                info.encode_into(&mut out);
            }
            None => out.push(0),
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut reader = ByteReader::new(bytes);
        let registered_disassembly_recipes = reader.read_u32()?;
        let registered_assembly_recipes = reader.read_u32()?;
        let pending_disassemblies = reader.read_u32()?;
        let pending_assemblies = reader.read_u32()?;
        let completed_disassemblies = reader.read_u32()?;
        let completed_assemblies = reader.read_u32()?;
        let total_scrap_spawned_kg = reader.read_finite_f32()?;
        let focused_pawn = if reader.read_bool()? {
            Some(PawnAssemblyHudInfo::decode_from(&mut reader)?)
        } else {
            None
        };
        reader.finish()?;
        Ok(Self {
            registered_disassembly_recipes,
            registered_assembly_recipes,
            pending_disassemblies,
            pending_assemblies,
            completed_disassemblies,
            completed_assemblies,
            total_scrap_spawned_kg,
            focused_pawn,
        })
    }
}

//! Authoritative Tier 2 state & deterministic binary save/load for `slice-disassembly`.

use std::collections::{BTreeMap, BTreeSet};

use chromaturm_slice_sdk::{EntityId, SliceError, Snapshot, VoxelPos};
use lib_disassembly_contract::codec::{
    ByteReader, write_entity, write_f32, write_str, write_voxel_pos,
};
use lib_disassembly_contract::{
    AssemblyRecipe, DisassemblyRecipe, DisassemblySummarySnapshot, PawnAssemblyHudInfo,
};
use lib_inventory_contract::{MaterialComposition, MaterialId};
use lib_jobs_contract::JobId;

use crate::content::{builtin_assembly_recipes, builtin_disassembly_recipes};

const SNAPSHOT_VERSION: u32 = 1;
const INITIAL_JOB_ID: u64 = 700_000;
const MAX_SNAPSHOT_RECORDS: usize = 4096;

/// Pending field disassembly job tracked until `slice-jobs` emits `JobCompletedEvent`.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingDisassembly {
    pub job_id: JobId,
    pub target_entity: EntityId,
    pub target_voxel: VoxelPos,
    pub display_name: String,
    pub composition: MaterialComposition,
    pub total_mass_kg: f32,
    pub base_work_ticks: u32,
}

/// Pending field assembly job tracked until `slice-jobs` emits `JobCompletedEvent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAssembly {
    pub job_id: JobId,
    pub recipe_id: String,
    pub location: VoxelPos,
    pub material_entities: Vec<EntityId>,
}

/// One expected scrap entity spawn waiting for `CoreEvent::EntitySpawned` to bind its `EntityId`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpectedScrapSpawn {
    pub element_id: String,
    pub material_id: MaterialId,
    pub recovered_mass_kg: f32,
    pub spawned_entity: Option<EntityId>,
}

/// Completed disassembly waiting for its newly spawned scrap `EntityId`s so it can register
/// them in `slice-inventory` and emit [`lib_disassembly_contract::DisassemblyCompletedEvent`].
#[derive(Debug, Clone, PartialEq)]
pub struct AwaitingScrapBatch {
    pub target_entity: EntityId,
    pub worker: EntityId,
    pub location: VoxelPos,
    pub recovery_rate: f32,
    pub xp_gained: f32,
    pub expected: Vec<ExpectedScrapSpawn>,
}

/// Completed field assembly waiting for its newly spawned output `EntityId`.
#[derive(Debug, Clone, PartialEq)]
pub struct AwaitingAssemblySpawn {
    pub recipe_id: String,
    pub worker: EntityId,
    pub location: VoxelPos,
    pub output_element_id: String,
    pub display_name: String,
    pub output_composition: MaterialComposition,
    pub output_weight_kg: f32,
    pub output_volume_l: f32,
    pub consumed_materials: Vec<EntityId>,
    pub quality_factor: f32,
    pub xp_gained: f32,
}

/// Dynamic field disassembly & assembly vertical slice (`slice-disassembly`).
#[derive(Debug)]
pub struct DisassemblySlice {
    pub(crate) registered_stats: bool,
    pub(crate) next_job_id: u64,
    pub(crate) entity_elements: BTreeMap<EntityId, String>,
    pub(crate) disassembly_recipes: BTreeMap<String, DisassemblyRecipe>,
    pub(crate) assembly_recipes: BTreeMap<String, AssemblyRecipe>,
    pub(crate) pending_disassemblies: BTreeMap<JobId, PendingDisassembly>,
    pub(crate) pending_assemblies: BTreeMap<JobId, PendingAssembly>,
    pub(crate) awaiting_scrap_batches: Vec<AwaitingScrapBatch>,
    pub(crate) awaiting_assembly_spawns: Vec<AwaitingAssemblySpawn>,
    pub(crate) wrist_torch_equipped: BTreeSet<EntityId>,
    pub(crate) dirty_skill_pawns: BTreeSet<EntityId>,
    pub(crate) last_synced_skill: BTreeMap<EntityId, f32>,
    pub(crate) completed_disassemblies: u32,
    pub(crate) completed_assemblies: u32,
    pub(crate) total_scrap_spawned_kg: f32,
    pub(crate) last_focused_pawn: Option<EntityId>,
    pub(crate) last_published_summary: Option<DisassemblySummarySnapshot>,
    pub(crate) last_emitted_ui_hash: Option<u64>,
}

impl Default for DisassemblySlice {
    fn default() -> Self {
        Self::new()
    }
}

impl DisassemblySlice {
    pub fn new() -> Self {
        let mut disassembly_recipes = BTreeMap::new();
        for recipe in builtin_disassembly_recipes() {
            disassembly_recipes.insert(recipe.recipe_id.clone(), recipe);
        }
        let mut assembly_recipes = BTreeMap::new();
        for recipe in builtin_assembly_recipes() {
            assembly_recipes.insert(recipe.recipe_id.clone(), recipe);
        }
        Self {
            registered_stats: false,
            next_job_id: INITIAL_JOB_ID,
            entity_elements: BTreeMap::new(),
            disassembly_recipes,
            assembly_recipes,
            pending_disassemblies: BTreeMap::new(),
            pending_assemblies: BTreeMap::new(),
            awaiting_scrap_batches: Vec::new(),
            awaiting_assembly_spawns: Vec::new(),
            wrist_torch_equipped: BTreeSet::new(),
            dirty_skill_pawns: BTreeSet::new(),
            last_synced_skill: BTreeMap::new(),
            completed_disassemblies: 0,
            completed_assemblies: 0,
            total_scrap_spawned_kg: 0.0,
            last_focused_pawn: None,
            last_published_summary: None,
            last_emitted_ui_hash: None,
        }
    }

    pub(crate) fn allocate_job_id(&mut self) -> JobId {
        let id = JobId::new(self.next_job_id);
        self.next_job_id = self.next_job_id.saturating_add(1);
        id
    }

    pub(crate) fn find_disassembly_recipe_for_element(
        &self,
        element_id: &str,
    ) -> Option<&DisassemblyRecipe> {
        self.disassembly_recipes
            .values()
            .find(|r| r.element_id == element_id)
    }

    pub(crate) fn build_summary_snapshot(
        &self,
        focused_pawn: Option<PawnAssemblyHudInfo>,
    ) -> DisassemblySummarySnapshot {
        DisassemblySummarySnapshot {
            registered_disassembly_recipes: self.disassembly_recipes.len() as u32,
            registered_assembly_recipes: self.assembly_recipes.len() as u32,
            pending_disassemblies: self.pending_disassemblies.len() as u32,
            pending_assemblies: self.pending_assemblies.len() as u32,
            completed_disassemblies: self.completed_disassemblies,
            completed_assemblies: self.completed_assemblies,
            total_scrap_spawned_kg: self.total_scrap_spawned_kg,
            focused_pawn,
        }
    }

    pub(crate) fn save_state(&self) -> Result<Snapshot, SliceError> {
        let mut out = Vec::with_capacity(512);
        out.extend_from_slice(&self.next_job_id.to_le_bytes());
        out.extend_from_slice(&self.completed_disassemblies.to_le_bytes());
        out.extend_from_slice(&self.completed_assemblies.to_le_bytes());
        write_f32(&mut out, self.total_scrap_spawned_kg);

        write_len(&mut out, self.entity_elements.len())?;
        for (&entity, elem) in &self.entity_elements {
            write_entity(&mut out, entity);
            write_str(&mut out, elem);
        }

        write_len(&mut out, self.disassembly_recipes.len())?;
        for recipe in self.disassembly_recipes.values() {
            recipe.encode_into(&mut out);
        }

        write_len(&mut out, self.assembly_recipes.len())?;
        for recipe in self.assembly_recipes.values() {
            recipe.encode_into(&mut out);
        }

        write_len(&mut out, self.pending_disassemblies.len())?;
        for p in self.pending_disassemblies.values() {
            out.extend_from_slice(&p.job_id.to_u64().to_le_bytes());
            write_entity(&mut out, p.target_entity);
            write_voxel_pos(&mut out, p.target_voxel);
            write_str(&mut out, &p.display_name);
            encode_comp(&p.composition, &mut out);
            write_f32(&mut out, p.total_mass_kg);
            out.extend_from_slice(&p.base_work_ticks.to_le_bytes());
        }

        write_len(&mut out, self.pending_assemblies.len())?;
        for p in self.pending_assemblies.values() {
            out.extend_from_slice(&p.job_id.to_u64().to_le_bytes());
            write_str(&mut out, &p.recipe_id);
            write_voxel_pos(&mut out, p.location);
            write_len(&mut out, p.material_entities.len())?;
            for &m in &p.material_entities {
                write_entity(&mut out, m);
            }
        }

        write_len(&mut out, self.wrist_torch_equipped.len())?;
        for &pawn in &self.wrist_torch_equipped {
            write_entity(&mut out, pawn);
        }

        Ok(Snapshot::new(SNAPSHOT_VERSION, out))
    }

    pub(crate) fn load_state(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != SNAPSHOT_VERSION {
            return Err(SliceError::new(format!(
                "unsupported slice-disassembly snapshot version {}",
                snapshot.schema_version
            )));
        }
        let mut r = ByteReader::new(&snapshot.payload);
        let map_err = |e| SliceError::new(format!("slice-disassembly snapshot decode error: {e}"));

        let next_job_id = r.read_u64().map_err(map_err)?;
        let completed_disassemblies = r.read_u32().map_err(map_err)?;
        let completed_assemblies = r.read_u32().map_err(map_err)?;
        let total_scrap_spawned_kg = r.read_finite_f32().map_err(map_err)?;

        let ee_len = r.read_len(MAX_SNAPSHOT_RECORDS).map_err(map_err)?;
        let mut entity_elements = BTreeMap::new();
        for _ in 0..ee_len {
            let entity = r.read_entity().map_err(map_err)?;
            let elem = r.read_str().map_err(map_err)?;
            entity_elements.insert(entity, elem);
        }

        let dr_len = r.read_len(MAX_SNAPSHOT_RECORDS).map_err(map_err)?;
        let mut disassembly_recipes = BTreeMap::new();
        for _ in 0..dr_len {
            let recipe = DisassemblyRecipe::decode_from(&mut r).map_err(map_err)?;
            disassembly_recipes.insert(recipe.recipe_id.clone(), recipe);
        }

        let ar_len = r.read_len(MAX_SNAPSHOT_RECORDS).map_err(map_err)?;
        let mut assembly_recipes = BTreeMap::new();
        for _ in 0..ar_len {
            let recipe = AssemblyRecipe::decode_from(&mut r).map_err(map_err)?;
            assembly_recipes.insert(recipe.recipe_id.clone(), recipe);
        }

        let pd_len = r.read_len(MAX_SNAPSHOT_RECORDS).map_err(map_err)?;
        let mut pending_disassemblies = BTreeMap::new();
        for _ in 0..pd_len {
            let job_id = JobId::new(r.read_u64().map_err(map_err)?);
            let target_entity = r.read_entity().map_err(map_err)?;
            let target_voxel = r.read_voxel_pos().map_err(map_err)?;
            let display_name = r.read_str().map_err(map_err)?;
            let composition = decode_comp(&mut r).map_err(map_err)?;
            let total_mass_kg = r.read_finite_f32().map_err(map_err)?;
            let base_work_ticks = r.read_u32().map_err(map_err)?.max(1);
            pending_disassemblies.insert(
                job_id,
                PendingDisassembly {
                    job_id,
                    target_entity,
                    target_voxel,
                    display_name,
                    composition,
                    total_mass_kg,
                    base_work_ticks,
                },
            );
        }

        let pa_len = r.read_len(MAX_SNAPSHOT_RECORDS).map_err(map_err)?;
        let mut pending_assemblies = BTreeMap::new();
        for _ in 0..pa_len {
            let job_id = JobId::new(r.read_u64().map_err(map_err)?);
            let recipe_id = r.read_str().map_err(map_err)?;
            let location = r.read_voxel_pos().map_err(map_err)?;
            let m_len = r.read_len(128).map_err(map_err)?;
            let mut material_entities = Vec::with_capacity(m_len);
            for _ in 0..m_len {
                material_entities.push(r.read_entity().map_err(map_err)?);
            }
            pending_assemblies.insert(
                job_id,
                PendingAssembly {
                    job_id,
                    recipe_id,
                    location,
                    material_entities,
                },
            );
        }

        let wt_len = r.read_len(MAX_SNAPSHOT_RECORDS).map_err(map_err)?;
        let mut wrist_torch_equipped = BTreeSet::new();
        for _ in 0..wt_len {
            wrist_torch_equipped.insert(r.read_entity().map_err(map_err)?);
        }

        r.finish().map_err(map_err)?;

        self.next_job_id = next_job_id;
        self.completed_disassemblies = completed_disassemblies;
        self.completed_assemblies = completed_assemblies;
        self.total_scrap_spawned_kg = total_scrap_spawned_kg;
        self.entity_elements = entity_elements;
        self.disassembly_recipes = disassembly_recipes;
        self.assembly_recipes = assembly_recipes;
        self.pending_disassemblies = pending_disassemblies;
        self.pending_assemblies = pending_assemblies;
        self.awaiting_scrap_batches.clear();
        self.awaiting_assembly_spawns.clear();
        self.wrist_torch_equipped = wrist_torch_equipped;
        self.dirty_skill_pawns.clear();
        self.last_synced_skill.clear();
        self.registered_stats = false;
        self.last_published_summary = None;
        self.last_emitted_ui_hash = None;
        Ok(())
    }
}

fn write_len(out: &mut Vec<u8>, len: usize) -> Result<(), SliceError> {
    let n = u32::try_from(len)
        .map_err(|_| SliceError::new("slice-disassembly snapshot length overflow"))?;
    out.extend_from_slice(&n.to_le_bytes());
    Ok(())
}

fn encode_comp(comp: &MaterialComposition, out: &mut Vec<u8>) {
    let comps = comp.components();
    out.extend_from_slice(&(comps.len() as u32).to_le_bytes());
    for &(id, pct) in comps {
        out.extend_from_slice(&id.as_u32().to_le_bytes());
        out.push(pct);
    }
}

fn decode_comp(
    r: &mut ByteReader<'_>,
) -> Result<MaterialComposition, chromaturm_slice_sdk::CodecError> {
    let len = r.read_len(16)?;
    let mut comps = Vec::with_capacity(len);
    for _ in 0..len {
        let id = MaterialId::new(r.read_u32()?);
        let pct = r.read_u8()?;
        comps.push((id, pct));
    }
    MaterialComposition::new(comps).map_err(chromaturm_slice_sdk::CodecError::InvalidValue)
}

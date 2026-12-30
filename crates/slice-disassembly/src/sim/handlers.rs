//! Contract command & event handlers for dynamic field disassembly & assembly.

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, EntityId, EntitySpawnedEvent, RawTypedStore, SpawnEntityCmd,
    TAG_ACTOR_PAWN, TickOutput, Transform, TypedStore, VoxelPos, WorldQuery,
    decode_contract_commands, decode_contract_events,
};
use lib_disassembly_contract::{
    ASSEMBLY_XP, AssemblyCompletedEvent, AssemblySkillBreakdown, DesignateAssembleCmd,
    DesignateDisassembleCmd, DisassemblyCompletedEvent, JOB_KIND_FIELD_ASSEMBLE,
    RegisterAssemblyRecipeCmd, RegisterDisassemblyRecipeCmd, compute_assembly_preview,
    compute_disassembly_preview, derive_assembly_skill_from_stats,
};
use lib_inventory_contract::{
    EntityLocation, MAT_STEEL, MaterialComposition, RegisterItemCmd, entity_inventory_snapshot_key,
};
use lib_jobs_contract::{EnqueueJobCmd, JobCancelledEvent, JobCompletedEvent, JobKind, JobSpec};
use lib_stat_contract::ModifyStatCmd;

use crate::content::{scrap_display_name, scrap_element_id};
use crate::sim::read_pawn_stats;
use crate::state::{
    AwaitingAssemblySpawn, AwaitingScrapBatch, DisassemblySlice, ExpectedScrapSpawn,
    PendingAssembly, PendingDisassembly,
};

impl DisassemblySlice {
    pub(super) fn process_contract_commands(
        &mut self,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        for cmd in decode_contract_commands::<RegisterDisassemblyRecipeCmd>(events)
            .into_iter()
            .flatten()
        {
            if !cmd.recipe.recipe_id.is_empty() {
                self.disassembly_recipes
                    .insert(cmd.recipe.recipe_id.clone(), cmd.recipe);
            }
        }

        for cmd in decode_contract_commands::<RegisterAssemblyRecipeCmd>(events)
            .into_iter()
            .flatten()
        {
            if !cmd.recipe.recipe_id.is_empty() {
                self.assembly_recipes
                    .insert(cmd.recipe.recipe_id.clone(), cmd.recipe);
            }
        }

        for cmd in decode_contract_commands::<DesignateDisassembleCmd>(events)
            .into_iter()
            .flatten()
        {
            self.handle_designate_disassemble(cmd, query, store, out);
        }

        for cmd in decode_contract_commands::<DesignateAssembleCmd>(events)
            .into_iter()
            .flatten()
        {
            self.handle_designate_assemble(cmd, query, store, out);
        }
    }

    fn handle_designate_disassemble(
        &mut self,
        cmd: DesignateDisassembleCmd,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        if self
            .pending_disassemblies
            .values()
            .any(|p| p.target_entity == cmd.target_entity)
        {
            return;
        }
        let Some(tf) = query.entity_transform(cmd.target_entity) else {
            return;
        };
        let target_voxel = VoxelPos::new(
            tf.position.x.floor() as i32,
            tf.position.y.floor() as i32,
            tf.position.z.floor() as i32,
        );

        let (display_name, composition, total_mass_kg, base_work_ticks) =
            self.resolve_disassembly_target(&cmd, query, store);

        let est_skill = best_available_pawn_skill(query, store);
        let preview =
            compute_disassembly_preview(&composition, total_mass_kg, base_work_ticks, est_skill);
        let job_id = self.allocate_job_id();

        self.pending_disassemblies.insert(
            job_id,
            PendingDisassembly {
                job_id,
                target_entity: cmd.target_entity,
                target_voxel,
                display_name: display_name.clone(),
                composition,
                total_mass_kg,
                base_work_ticks,
            },
        );

        out.push_contract_command(&EnqueueJobCmd {
            spec: JobSpec {
                job_id,
                kind: JobKind::Disassemble,
                title: format!("Field Disassemble {display_name}"),
                target_entity: Some(cmd.target_entity),
                target_voxel: Some(target_voxel),
                required_work_ticks: preview.work_ticks,
                priority: cmd.priority,
                pre_task_hook_tag: Some("field_disassembly".into()),
            },
        });
    }

    fn handle_designate_assemble(
        &mut self,
        cmd: DesignateAssembleCmd,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let Some(recipe) = self.assembly_recipes.get(&cmd.recipe_id).cloned() else {
            return;
        };
        if !recipe.ingredients.is_empty() && cmd.material_entities.is_empty() {
            return;
        }
        let mut seen = BTreeSet::new();
        for &mat in &cmd.material_entities {
            if !seen.insert(mat)
                || query.entity_transform(mat).is_none()
                || self.is_entity_claimed_by_pending_job(mat)
            {
                return;
            }
        }
        let est_skill = best_available_pawn_skill(query, store);
        let preview = compute_assembly_preview(
            recipe.base_work_ticks,
            recipe.total_ingredient_mass_kg(),
            est_skill,
        );
        let job_id = self.allocate_job_id();

        self.pending_assemblies.insert(
            job_id,
            PendingAssembly {
                job_id,
                recipe_id: cmd.recipe_id,
                location: cmd.location,
                material_entities: cmd.material_entities,
            },
        );

        out.push_contract_command(&EnqueueJobCmd {
            spec: JobSpec {
                job_id,
                kind: JobKind::Custom(JOB_KIND_FIELD_ASSEMBLE),
                title: format!("Field Assemble {}", recipe.display_name),
                target_entity: None,
                target_voxel: Some(cmd.location),
                required_work_ticks: preview.work_ticks,
                priority: cmd.priority,
                pre_task_hook_tag: Some("field_assembly".into()),
            },
        });
    }

    pub(super) fn process_job_events(
        &mut self,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        for ev in decode_contract_events::<JobCancelledEvent>(events)
            .into_iter()
            .flatten()
        {
            self.pending_disassemblies.remove(&ev.job_id);
            self.pending_assemblies.remove(&ev.job_id);
        }

        for ev in decode_contract_events::<JobCompletedEvent>(events)
            .into_iter()
            .flatten()
        {
            if let Some(pending) = self.pending_disassemblies.remove(&ev.job_id) {
                self.complete_disassembly(pending, ev.pawn, query, store, out);
            } else if let Some(pending) = self.pending_assemblies.remove(&ev.job_id) {
                self.complete_assembly(pending, ev.pawn, query, store, out);
            }
        }
    }

    fn complete_disassembly(
        &mut self,
        pending: PendingDisassembly,
        worker: EntityId,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        if query.entity_transform(pending.target_entity).is_none() {
            return;
        }
        let stats = read_pawn_stats(worker, store);
        let skill = derive_assembly_skill_from_stats(&stats);
        let preview = compute_disassembly_preview(
            &pending.composition,
            pending.total_mass_kg,
            pending.base_work_ticks,
            skill,
        );

        out.push_command(CoreCommand::DespawnEntity(pending.target_entity));
        out.push_contract_command(&ModifyStatCmd::new(worker, ASSEMBLY_XP, preview.xp_reward));
        self.dirty_skill_pawns.insert(worker);

        let mut expected = Vec::new();
        for (idx, entry) in preview.yields.iter().enumerate() {
            if entry.recovered_mass_kg <= 0.0 {
                continue;
            }
            let element_id = scrap_element_id(entry.material_id);
            let offset_x = (idx as f32) * 0.15;
            out.push_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
                element_id: element_id.clone(),
                transform: Transform::from_xyz(
                    pending.target_voxel.x as f32 + 0.5 + offset_x,
                    pending.target_voxel.y as f32,
                    pending.target_voxel.z as f32 + 0.5,
                ),
                mesh: None,
            }));
            expected.push(ExpectedScrapSpawn {
                element_id,
                material_id: entry.material_id,
                recovered_mass_kg: entry.recovered_mass_kg,
                spawned_entity: None,
            });
        }

        self.completed_disassemblies = self.completed_disassemblies.saturating_add(1);
        self.total_scrap_spawned_kg += preview.total_recovered_mass_kg;

        if expected.is_empty() {
            out.push_contract_event(&DisassemblyCompletedEvent {
                target_entity: pending.target_entity,
                worker,
                scrap_entities: Vec::new(),
                scrap_yields: Vec::new(),
                recovery_rate: preview.recovery_rate,
                xp_gained: preview.xp_reward,
            });
        } else {
            self.awaiting_scrap_batches.push(AwaitingScrapBatch {
                target_entity: pending.target_entity,
                worker,
                location: pending.target_voxel,
                recovery_rate: preview.recovery_rate,
                xp_gained: preview.xp_reward,
                expected,
            });
        }
    }

    fn complete_assembly(
        &mut self,
        pending: PendingAssembly,
        worker: EntityId,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
        out: &mut TickOutput,
    ) {
        let Some(recipe) = self.assembly_recipes.get(&pending.recipe_id).cloned() else {
            return;
        };
        if !pending
            .material_entities
            .iter()
            .all(|&e| query.entity_transform(e).is_some())
        {
            return;
        }
        let stats = read_pawn_stats(worker, store);
        let skill = derive_assembly_skill_from_stats(&stats);
        let preview = compute_assembly_preview(
            recipe.base_work_ticks,
            recipe.total_ingredient_mass_kg(),
            skill,
        );

        for &mat_entity in &pending.material_entities {
            out.push_command(CoreCommand::DespawnEntity(mat_entity));
        }
        out.push_contract_command(&ModifyStatCmd::new(worker, ASSEMBLY_XP, preview.xp_reward));
        self.dirty_skill_pawns.insert(worker);
        out.push_command(CoreCommand::SpawnEntity(SpawnEntityCmd {
            element_id: recipe.output_element_id.clone(),
            transform: Transform::from_xyz(
                pending.location.x as f32 + 0.5,
                pending.location.y as f32,
                pending.location.z as f32 + 0.5,
            ),
            mesh: None,
        }));

        self.completed_assemblies = self.completed_assemblies.saturating_add(1);
        self.awaiting_assembly_spawns.push(AwaitingAssemblySpawn {
            recipe_id: recipe.recipe_id,
            worker,
            location: pending.location,
            output_element_id: recipe.output_element_id,
            display_name: recipe.display_name,
            output_composition: recipe.output_composition,
            output_weight_kg: recipe.output_weight_kg,
            output_volume_l: recipe.output_volume_l,
            consumed_materials: pending.material_entities,
            quality_factor: preview.quality_factor,
            xp_gained: preview.xp_reward,
        });
    }

    pub(super) fn handle_entity_spawned(&mut self, ev: &EntitySpawnedEvent, out: &mut TickOutput) {
        // 1. Match against awaiting scrap batches.
        let mut completed_batch_idx: Option<usize> = None;
        for (b_idx, batch) in self.awaiting_scrap_batches.iter_mut().enumerate() {
            if let Some(slot) = batch
                .expected
                .iter_mut()
                .find(|s| s.spawned_entity.is_none() && s.element_id == ev.element_id)
            {
                slot.spawned_entity = Some(ev.entity);
                out.push_contract_command(&RegisterItemCmd {
                    entity: ev.entity,
                    name: scrap_display_name(slot.material_id),
                    weight_kg: slot.recovered_mass_kg,
                    volume_l: (slot.recovered_mass_kg * 0.4).max(0.1),
                    composition: MaterialComposition::pure(slot.material_id),
                    equipment: None,
                    initial_location: EntityLocation::Placed(batch.location),
                });
                if batch.expected.iter().all(|s| s.spawned_entity.is_some()) {
                    completed_batch_idx = Some(b_idx);
                }
                break;
            }
        }
        if let Some(idx) = completed_batch_idx {
            let batch = self.awaiting_scrap_batches.remove(idx);
            let scrap_entities = batch
                .expected
                .iter()
                .filter_map(|s| s.spawned_entity)
                .collect();
            let scrap_yields = batch
                .expected
                .iter()
                .map(|s| (s.material_id, s.recovered_mass_kg))
                .collect();
            out.push_contract_event(&DisassemblyCompletedEvent {
                target_entity: batch.target_entity,
                worker: batch.worker,
                scrap_entities,
                scrap_yields,
                recovery_rate: batch.recovery_rate,
                xp_gained: batch.xp_gained,
            });
            return;
        }

        // 2. Match against awaiting field assembly outputs.
        if let Some(idx) = self
            .awaiting_assembly_spawns
            .iter()
            .position(|a| a.output_element_id == ev.element_id)
        {
            let asm = self.awaiting_assembly_spawns.remove(idx);
            out.push_contract_command(&RegisterItemCmd {
                entity: ev.entity,
                name: asm.display_name,
                weight_kg: asm.output_weight_kg,
                volume_l: asm.output_volume_l,
                composition: asm.output_composition,
                equipment: None,
                initial_location: EntityLocation::Placed(asm.location),
            });
            out.push_contract_event(&AssemblyCompletedEvent {
                recipe_id: asm.recipe_id,
                worker: asm.worker,
                assembled_entity: ev.entity,
                consumed_materials: asm.consumed_materials,
                quality_factor: asm.quality_factor,
                xp_gained: asm.xp_gained,
            });
        }
    }

    fn is_entity_claimed_by_pending_job(&self, entity: EntityId) -> bool {
        self.pending_disassemblies
            .values()
            .any(|p| p.target_entity == entity)
            || self
                .pending_assemblies
                .values()
                .any(|p| p.material_entities.contains(&entity))
    }

    fn resolve_disassembly_target(
        &self,
        cmd: &DesignateDisassembleCmd,
        query: &dyn WorldQuery,
        store: &dyn RawTypedStore,
    ) -> (String, MaterialComposition, f32, u32) {
        if let Some(comp) = &cmd.override_composition {
            return (
                "Field Item".into(),
                comp.clone(),
                cmd.override_mass_kg.unwrap_or(2.0),
                cmd.override_base_ticks.unwrap_or(4),
            );
        }
        if let Some(elem) = self.entity_elements.get(&cmd.target_entity)
            && let Some(recipe) = self.find_disassembly_recipe_for_element(elem)
        {
            return (
                recipe.display_name.clone(),
                recipe.composition.clone(),
                cmd.override_mass_kg.unwrap_or(recipe.total_mass_kg),
                cmd.override_base_ticks.unwrap_or(recipe.base_work_ticks),
            );
        }
        for pawn in query.entities_with_tag(TAG_ACTOR_PAWN) {
            if let Ok(Some(inv)) = store.get(entity_inventory_snapshot_key(pawn)) {
                let found = inv
                    .carried_in_hands
                    .iter()
                    .chain(inv.equipped.iter())
                    .chain(inv.contained_items.iter())
                    .find(|item| item.entity == cmd.target_entity);
                if let Some(item) = found {
                    return (
                        item.name.clone(),
                        item.composition.clone(),
                        cmd.override_mass_kg.unwrap_or(item.effective_weight_kg),
                        cmd.override_base_ticks.unwrap_or(5),
                    );
                }
            }
        }
        (
            "Field Salvage".into(),
            MaterialComposition::pure(MAT_STEEL),
            cmd.override_mass_kg.unwrap_or(2.0),
            cmd.override_base_ticks.unwrap_or(4),
        )
    }
}

fn best_available_pawn_skill(
    query: &dyn WorldQuery,
    store: &dyn RawTypedStore,
) -> AssemblySkillBreakdown {
    query
        .entities_with_tag(TAG_ACTOR_PAWN)
        .into_iter()
        .map(|pawn| derive_assembly_skill_from_stats(&read_pawn_stats(pawn, store)))
        .max_by(|a, b| a.effective_skill.total_cmp(&b.effective_skill))
        .unwrap_or_else(|| derive_assembly_skill_from_stats(&Default::default()))
}

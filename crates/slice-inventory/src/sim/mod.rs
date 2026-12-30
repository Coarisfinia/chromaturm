//! Simulation tick loop for `slice-inventory`.
//!
//! Command handlers live in [`handlers`] so every module stays cohesive and <= 500 LOC.

mod handlers;

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, RawTypedStore, SchemaTyped, SliceContractCommand,
    TAG_ACTOR_PAWN, TickOutput, TypedStore, WorldQuery, fnv1a_64,
};
use lib_inventory_contract::{
    EntityLocation, PawnInventorySnapshot, WORLD_ITEMS_SNAPSHOT_KEY, WorldItemEntry,
    WorldItemsSnapshot, entity_inventory_snapshot_key,
};
use lib_transport_contract::{CargoClass, SetPawnCargoCmd};
use lib_ui_contract::{RemoveUiPanelCmd, UI_FOCUS_KEY, UiTreeUpdatedEvent};

use crate::SLICE_ID;
use crate::state::InventorySlice;
use crate::ui;

const HEAVY_FREIGHT_WEIGHT_KG: f32 = 25.0;
const HEAVY_FREIGHT_VOLUME_L: f32 = 40.0;
const LIGHT_CARGO_WEIGHT_KG: f32 = 8.0;

impl InventorySlice {
    pub(crate) fn run_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();
        let mut saw_tick_started = false;
        let mut dirty_pawns: BTreeSet<EntityId> = BTreeSet::new();
        let mut ui_dirty = false;

        let ui_updated_id = ContractTopic::of::<UiTreeUpdatedEvent>().interface_id;
        let mut has_contract_cmds = false;

        for event in events {
            match event {
                CoreEvent::TickStarted(_) => saw_tick_started = true,
                CoreEvent::EntitySpawned(spawned) => {
                    if query.entity_has_tag(spawned.entity, TAG_ACTOR_PAWN) {
                        self.ensure_pawn_starter_pockets(spawned.entity);
                        dirty_pawns.insert(spawned.entity);
                        ui_dirty = true;
                    }
                }
                CoreEvent::EntityDespawned(id) => {
                    self.items.remove(id);
                    self.containers.remove(id);
                    if let Some(default_cid) = self.pawn_default_containers.remove(id) {
                        self.containers.remove(&default_cid);
                    }
                    self.last_cargo_class.remove(id);
                    if self.last_focused_pawn == Some(*id) {
                        ui_dirty = true;
                    }
                }
                CoreEvent::SliceMounted(mounted_id)
                    if mounted_id == SLICE_ID || mounted_id == "slice-ui-base" =>
                {
                    self.last_emitted_ui_hash = None;
                    ui_dirty = true;
                }
                CoreEvent::Contract(ev) if ev.interface_id == ui_updated_id => {
                    ui_dirty = true;
                }
                CoreEvent::ContractCommand(_) => {
                    has_contract_cmds = true;
                }
                _ => {}
            }
        }

        let live_pawns = query.entities_with_tag(TAG_ACTOR_PAWN);
        if saw_tick_started {
            for &pawn in &live_pawns {
                if !self.pawn_default_containers.contains_key(&pawn) {
                    self.ensure_pawn_starter_pockets(pawn);
                    dirty_pawns.insert(pawn);
                }
            }
        }

        if has_contract_cmds {
            self.process_commands(events, query, &mut dirty_pawns, &mut out);
            ui_dirty = true;
        }

        // Publish updated Tier 3 snapshots and sync `CargoClass` to `slice-movement`.
        for &pawn in &dirty_pawns {
            let snap = self.build_pawn_snapshot(pawn);
            let cargo = classify_pawn_cargo(&snap);
            if self.last_cargo_class.get(&pawn).copied() != Some(cargo) {
                self.last_cargo_class.insert(pawn, cargo);
                out.push_contract_command(&SetPawnCargoCmd {
                    entity: pawn,
                    cargo,
                });
            }
            let _ = store.set(entity_inventory_snapshot_key(pawn), &snap);
        }

        // Publish compact Tier 3 snapshot of all world-placed items when changed.
        if has_contract_cmds || saw_tick_started || ui_dirty {
            let world_snap = self.build_world_items_snapshot();
            let world_hash = fnv1a_64(&world_snap.encode());
            if self.last_world_items_hash != Some(world_hash) {
                self.last_world_items_hash = Some(world_hash);
                let _ = store.set(WORLD_ITEMS_SNAPSHOT_KEY, &world_snap);
            }
        }

        // Project focused pawn's stateless vertical `INVENTORY` HUD panel.
        let focused = store
            .get(UI_FOCUS_KEY)
            .ok()
            .flatten()
            .and_then(|f| f.selected_pawn)
            .or_else(|| live_pawns.first().copied());

        if focused != self.last_focused_pawn {
            self.last_focused_pawn = focused;
            ui_dirty = true;
        }

        if ui_dirty || saw_tick_started {
            match focused {
                Some(pawn) => {
                    let snap = self.build_pawn_snapshot(pawn);
                    let cmd = ui::project_inventory_panel(pawn, &snap, &self.materials);
                    let hash = fnv1a_64(&cmd.encode_contract());
                    if self.last_emitted_ui_hash != Some(hash) {
                        self.last_emitted_ui_hash = Some(hash);
                        out.push_contract_command(&cmd);
                    }
                }
                None => {
                    if self.last_emitted_ui_hash.take().is_some() {
                        out.push_contract_command(&RemoveUiPanelCmd::new(
                            ui::INVENTORY_PANEL_ID,
                            SLICE_ID,
                        ));
                    }
                }
            }
        }

        out
    }
}

fn classify_pawn_cargo(snap: &PawnInventorySnapshot) -> CargoClass {
    let has_heavy_hands_item = snap.carried_in_hands.iter().any(|item| {
        item.effective_weight_kg >= HEAVY_FREIGHT_WEIGHT_KG
            || item.effective_volume_l >= HEAVY_FREIGHT_VOLUME_L
    });
    if has_heavy_hands_item || snap.total_weight_kg >= 35.0 {
        CargoClass::HeavyFreight
    } else if !snap.carried_in_hands.is_empty() || snap.total_weight_kg >= LIGHT_CARGO_WEIGHT_KG {
        CargoClass::Light
    } else {
        CargoClass::None
    }
}

impl InventorySlice {
    fn build_world_items_snapshot(&self) -> WorldItemsSnapshot {
        let mut items = Vec::new();
        for rec in self.items.values() {
            if let EntityLocation::Placed(pos) = rec.location {
                items.push(WorldItemEntry {
                    entity: rec.entity,
                    name: rec.name.clone(),
                    pos,
                    effective_weight_kg: self.effective_item_weight_kg(rec.entity, 0),
                    effective_volume_l: self.effective_item_volume_l(rec.entity),
                    shrink_scale: rec.shrink_scale,
                    is_container: self.containers.contains_key(&rec.entity),
                });
            }
        }
        WorldItemsSnapshot { items }
    }
}

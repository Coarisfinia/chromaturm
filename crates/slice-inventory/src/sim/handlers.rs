//! Tier 4 command handlers for `slice-inventory` (zero-clone pickup, store, drop, equip,
//! unequip, shrink, and material/item/container registration).

use std::collections::BTreeSet;

use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, EntityId, SliceContractCommand, TAG_POWERED_ELECTRONIC, TickOutput,
    VoxelPos, WorldQuery,
};
use lib_inventory_contract::{
    ApplyShrinkCmd, DropEntityCmd, EntityLocation, EntityLocationChangedEvent, EquipItemCmd,
    MAT_STEEL, MaterialComposition, PickUpEntityCmd, RegisterContainerCmd, RegisterItemCmd,
    RegisterMaterialCmd, StoreInContainerCmd, UnequipItemCmd,
};
use lib_stat_contract::{RemoveRigAttachmentCmd, SetRigAttachmentCmd};

use crate::content::{equipment_to_rig_attachment, rig_attachment_id_for_item};
use crate::state::{ContainerRecord, InventorySlice, ItemRecord};

impl InventorySlice {
    pub(super) fn process_commands(
        &mut self,
        events: &[CoreEvent],
        query: &dyn WorldQuery,
        dirty_pawns: &mut BTreeSet<EntityId>,
        out: &mut TickOutput,
    ) {
        let reg_mat_id = ContractTopic::of_command::<RegisterMaterialCmd>().interface_id;
        let reg_item_id = ContractTopic::of_command::<RegisterItemCmd>().interface_id;
        let reg_cont_id = ContractTopic::of_command::<RegisterContainerCmd>().interface_id;
        let pickup_id = ContractTopic::of_command::<PickUpEntityCmd>().interface_id;
        let store_id = ContractTopic::of_command::<StoreInContainerCmd>().interface_id;
        let drop_id = ContractTopic::of_command::<DropEntityCmd>().interface_id;
        let equip_id = ContractTopic::of_command::<EquipItemCmd>().interface_id;
        let unequip_id = ContractTopic::of_command::<UnequipItemCmd>().interface_id;
        let shrink_id = ContractTopic::of_command::<ApplyShrinkCmd>().interface_id;

        // Process contract commands in exact FIFO arrival order so same-tick chains
        // (e.g. Drop -> PickUp, Shrink -> Store, Register -> Equip -> Store) execute cleanly.
        for event in events {
            let CoreEvent::ContractCommand(env) = event else {
                continue;
            };
            let id = env.interface_id.as_str();
            if id == reg_mat_id {
                if let Ok(cmd) = RegisterMaterialCmd::decode_contract(&env.payload) {
                    self.materials.insert(cmd.spec.id, cmd.spec);
                    for &pawn in self.pawn_default_containers.keys() {
                        dirty_pawns.insert(pawn);
                    }
                }
            } else if id == reg_item_id {
                if let Ok(cmd) = RegisterItemCmd::decode_contract(&env.payload) {
                    if let Some(ref eq) = cmd.equipment
                        && let Some(ref c_spec) = eq.container
                    {
                        let owner = location_owner(cmd.initial_location);
                        self.containers.insert(
                            cmd.entity,
                            ContainerRecord {
                                entity: cmd.entity,
                                owner,
                                spec: c_spec.clone(),
                                location: cmd.initial_location,
                            },
                        );
                    }
                    let prev = self.items.get(&cmd.entity).map(|r| r.location);
                    self.items.insert(
                        cmd.entity,
                        ItemRecord {
                            entity: cmd.entity,
                            name: cmd.name,
                            base_weight_kg: cmd.weight_kg.max(0.0),
                            base_volume_l: cmd.volume_l.max(0.0),
                            shrink_scale: 1.0,
                            composition: cmd.composition,
                            equipment: cmd.equipment,
                            location: cmd.initial_location,
                        },
                    );
                    mark_location_pawns(prev, dirty_pawns);
                    mark_location_pawns(Some(cmd.initial_location), dirty_pawns);
                    if prev != Some(cmd.initial_location) {
                        out.push_contract_event(&EntityLocationChangedEvent {
                            entity: cmd.entity,
                            previous: prev,
                            current: cmd.initial_location,
                        });
                    }
                }
            } else if id == reg_cont_id {
                if let Ok(cmd) = RegisterContainerCmd::decode_contract(&env.payload) {
                    if let Some(owner) = cmd.owner {
                        dirty_pawns.insert(owner);
                    }
                    mark_location_pawns(Some(cmd.location), dirty_pawns);
                    self.containers.insert(
                        cmd.entity,
                        ContainerRecord {
                            entity: cmd.entity,
                            owner: cmd.owner,
                            spec: cmd.spec,
                            location: cmd.location,
                        },
                    );
                }
            } else if id == pickup_id {
                if let Ok(cmd) = PickUpEntityCmd::decode_contract(&env.payload) {
                    self.handle_pickup(cmd, query, dirty_pawns, out);
                }
            } else if id == store_id {
                if let Ok(cmd) = StoreInContainerCmd::decode_contract(&env.payload) {
                    self.handle_store(cmd, dirty_pawns, out);
                }
            } else if id == drop_id {
                if let Ok(cmd) = DropEntityCmd::decode_contract(&env.payload) {
                    self.handle_drop(cmd, dirty_pawns, out);
                }
            } else if id == equip_id {
                if let Ok(cmd) = EquipItemCmd::decode_contract(&env.payload) {
                    self.handle_equip(cmd, dirty_pawns, out);
                }
            } else if id == unequip_id {
                if let Ok(cmd) = UnequipItemCmd::decode_contract(&env.payload) {
                    self.handle_unequip(cmd, dirty_pawns, out);
                }
            } else if id == shrink_id
                && let Ok(cmd) = ApplyShrinkCmd::decode_contract(&env.payload)
                && let Some(rec) = self.items.get_mut(&cmd.item)
            {
                rec.shrink_scale = cmd.shrink_scale.clamp(0.01, 1.0);
                let loc = rec.location;
                mark_location_pawns(Some(loc), dirty_pawns);
                if let EntityLocation::ContainedIn(cid) = loc
                    && let Some(owner) = self.resolve_container_owner(cid)
                {
                    dirty_pawns.insert(owner);
                }
            }
        }
    }

    fn handle_pickup(
        &mut self,
        cmd: PickUpEntityCmd,
        query: &dyn WorldQuery,
        dirty_pawns: &mut BTreeSet<EntityId>,
        out: &mut TickOutput,
    ) {
        if cmd.carrier == cmd.item {
            return;
        }
        self.ensure_pawn_starter_pockets(cmd.carrier);

        self.items.entry(cmd.item).or_insert_with(|| {
            let is_heavy_electronic = query.entity_has_tag(cmd.item, TAG_POWERED_ELECTRONIC);
            let pos = query
                .entity_transform(cmd.item)
                .map_or(VoxelPos::new(0, 0, 0), |t| {
                    VoxelPos::new(
                        t.position.x.floor() as i32,
                        t.position.y.floor() as i32,
                        t.position.z.floor() as i32,
                    )
                });
            let (name, weight_kg, volume_l) = if is_heavy_electronic {
                ("Vending Unit".to_string(), 65.0, 120.0)
            } else {
                ("World Entity".to_string(), 4.0, 6.0)
            };
            ItemRecord {
                entity: cmd.item,
                name,
                base_weight_kg: weight_kg,
                base_volume_l: volume_l,
                shrink_scale: 1.0,
                composition: MaterialComposition::pure(MAT_STEEL),
                equipment: None,
                location: EntityLocation::Placed(pos),
            }
        });

        let prev = self.items.get(&cmd.item).map(|r| r.location);
        if let Some(EntityLocation::EquippedOn { wearer, .. }) = prev {
            out.push_contract_command(&RemoveRigAttachmentCmd::new(
                wearer,
                rig_attachment_id_for_item(cmd.item),
            ));
        }

        let new_loc = EntityLocation::CarriedBy(cmd.carrier);
        if let Some(rec) = self.items.get_mut(&cmd.item) {
            rec.location = new_loc;
        }
        if let Some(cont) = self.containers.get_mut(&cmd.item) {
            cont.owner = Some(cmd.carrier);
            cont.location = new_loc;
        }

        mark_location_pawns(prev, dirty_pawns);
        if let Some(EntityLocation::ContainedIn(cid)) = prev
            && let Some(owner) = self.resolve_container_owner(cid)
        {
            dirty_pawns.insert(owner);
        }
        dirty_pawns.insert(cmd.carrier);

        out.push_contract_event(&EntityLocationChangedEvent {
            entity: cmd.item,
            previous: prev,
            current: new_loc,
        });
    }

    fn handle_store(
        &mut self,
        cmd: StoreInContainerCmd,
        dirty_pawns: &mut BTreeSet<EntityId>,
        out: &mut TickOutput,
    ) {
        let Some(cont_spec) = self.containers.get(&cmd.container).map(|c| c.spec.clone()) else {
            return;
        };
        let Some(prev) = self.items.get(&cmd.item).map(|r| r.location) else {
            return;
        };
        if prev == EntityLocation::ContainedIn(cmd.container) {
            return;
        }
        if self.would_create_cycle(cmd.item, cmd.container) {
            return;
        }

        let item_w = self.effective_item_weight_kg(cmd.item, 0);
        let item_v = self.effective_item_volume_l(cmd.item);
        let (used_w, used_v, _) = self.container_used_totals(cmd.container);
        if used_w + item_w > cont_spec.max_weight_kg + 1e-4
            || used_v + item_v > cont_spec.max_volume_l + 1e-4
        {
            return;
        }
        // Validate ancestor containers' weight capacities along the `ContainedIn` chain so
        // storing into a nested container cannot bypass outer container weight limits.
        if !self.ancestors_can_accept_weight(cmd.container, item_w) {
            return;
        }

        if let EntityLocation::EquippedOn { wearer, .. } = prev {
            out.push_contract_command(&RemoveRigAttachmentCmd::new(
                wearer,
                rig_attachment_id_for_item(cmd.item),
            ));
        }

        let new_loc = EntityLocation::ContainedIn(cmd.container);
        if let Some(rec) = self.items.get_mut(&cmd.item) {
            rec.location = new_loc;
        }
        if let Some(cont) = self.containers.get_mut(&cmd.item) {
            cont.owner = None;
            cont.location = new_loc;
        }

        mark_location_pawns(Some(prev), dirty_pawns);
        if let EntityLocation::ContainedIn(prev_cid) = prev
            && let Some(prev_owner) = self.resolve_container_owner(prev_cid)
        {
            dirty_pawns.insert(prev_owner);
        }
        dirty_pawns.insert(cmd.actor);
        if let Some(owner) = self.resolve_container_owner(cmd.container) {
            dirty_pawns.insert(owner);
        }

        out.push_contract_event(&EntityLocationChangedEvent {
            entity: cmd.item,
            previous: Some(prev),
            current: new_loc,
        });
    }

    fn handle_drop(
        &mut self,
        cmd: DropEntityCmd,
        dirty_pawns: &mut BTreeSet<EntityId>,
        out: &mut TickOutput,
    ) {
        let Some(prev) = self.items.get(&cmd.item).map(|r| r.location) else {
            return;
        };
        if let EntityLocation::EquippedOn { wearer, .. } = prev {
            out.push_contract_command(&RemoveRigAttachmentCmd::new(
                wearer,
                rig_attachment_id_for_item(cmd.item),
            ));
        }

        let new_loc = EntityLocation::Placed(cmd.pos);
        if let Some(rec) = self.items.get_mut(&cmd.item) {
            rec.location = new_loc;
        }
        if let Some(cont) = self.containers.get_mut(&cmd.item) {
            cont.owner = None;
            cont.location = new_loc;
        }

        mark_location_pawns(Some(prev), dirty_pawns);
        if let EntityLocation::ContainedIn(cid) = prev
            && let Some(owner) = self.resolve_container_owner(cid)
        {
            dirty_pawns.insert(owner);
        }
        dirty_pawns.insert(cmd.actor);

        out.push_contract_event(&EntityLocationChangedEvent {
            entity: cmd.item,
            previous: Some(prev),
            current: new_loc,
        });
    }

    fn handle_equip(
        &mut self,
        cmd: EquipItemCmd,
        dirty_pawns: &mut BTreeSet<EntityId>,
        out: &mut TickOutput,
    ) {
        self.ensure_pawn_starter_pockets(cmd.wearer);
        let Some(mut eq_spec) = self
            .items
            .get(&cmd.item)
            .and_then(|rec| rec.equipment.clone())
        else {
            return;
        };
        eq_spec.mount_socket = cmd.socket;
        eq_spec.mount_zone = cmd.zone;

        let prev = self.items.get(&cmd.item).map(|r| r.location);
        if let Some(EntityLocation::EquippedOn {
            wearer: prev_wearer,
            ..
        }) = prev
            && prev_wearer != cmd.wearer
        {
            out.push_contract_command(&RemoveRigAttachmentCmd::new(
                prev_wearer,
                rig_attachment_id_for_item(cmd.item),
            ));
        }

        let new_loc = EntityLocation::EquippedOn {
            wearer: cmd.wearer,
            socket: cmd.socket,
            zone: cmd.zone,
        };

        if let Some(rec) = self.items.get_mut(&cmd.item) {
            rec.location = new_loc;
            rec.equipment = Some(eq_spec.clone());
        }
        if let Some(ref c_spec) = eq_spec.container {
            self.containers.insert(
                cmd.item,
                ContainerRecord {
                    entity: cmd.item,
                    owner: Some(cmd.wearer),
                    spec: c_spec.clone(),
                    location: new_loc,
                },
            );
        } else if let Some(cont) = self.containers.get_mut(&cmd.item) {
            cont.owner = Some(cmd.wearer);
            cont.location = new_loc;
        }

        let attachment = equipment_to_rig_attachment(cmd.item, &eq_spec, &self.materials);
        out.push_contract_command(&SetRigAttachmentCmd::new(cmd.wearer, attachment));

        mark_location_pawns(prev, dirty_pawns);
        if let Some(EntityLocation::ContainedIn(prev_cid)) = prev
            && let Some(prev_owner) = self.resolve_container_owner(prev_cid)
        {
            dirty_pawns.insert(prev_owner);
        }
        dirty_pawns.insert(cmd.wearer);

        out.push_contract_event(&EntityLocationChangedEvent {
            entity: cmd.item,
            previous: prev,
            current: new_loc,
        });
    }

    fn handle_unequip(
        &mut self,
        cmd: UnequipItemCmd,
        dirty_pawns: &mut BTreeSet<EntityId>,
        out: &mut TickOutput,
    ) {
        let Some(prev) = self.items.get(&cmd.item).map(|r| r.location) else {
            return;
        };
        let EntityLocation::EquippedOn { wearer, .. } = prev else {
            return;
        };
        if wearer != cmd.wearer {
            return;
        }

        let new_loc = EntityLocation::CarriedBy(cmd.wearer);
        if let Some(rec) = self.items.get_mut(&cmd.item) {
            rec.location = new_loc;
        }
        if let Some(cont) = self.containers.get_mut(&cmd.item) {
            cont.owner = Some(cmd.wearer);
            cont.location = new_loc;
        }

        out.push_contract_command(&RemoveRigAttachmentCmd::new(
            cmd.wearer,
            rig_attachment_id_for_item(cmd.item),
        ));
        dirty_pawns.insert(cmd.wearer);

        out.push_contract_event(&EntityLocationChangedEvent {
            entity: cmd.item,
            previous: Some(prev),
            current: new_loc,
        });
    }

    fn ancestors_can_accept_weight(&self, start_container: EntityId, added_weight_kg: f32) -> bool {
        let mut child_id = start_container;
        let mut delta_w = added_weight_kg;
        for _ in 0..16 {
            let child_scale = self
                .items
                .get(&child_id)
                .map_or(1.0, |r| r.shrink_scale.clamp(0.01, 1.0));
            delta_w *= child_scale;
            let parent = self.items.get(&child_id).and_then(|r| match r.location {
                EntityLocation::ContainedIn(p) => Some(p),
                _ => None,
            });
            let Some(parent_id) = parent else {
                break;
            };
            if let Some(parent_rec) = self.containers.get(&parent_id) {
                let (used_w, _, _) = self.container_used_totals(parent_id);
                if used_w + delta_w > parent_rec.spec.max_weight_kg + 1e-4 {
                    return false;
                }
            }
            child_id = parent_id;
        }
        true
    }

    fn resolve_container_owner(&self, container: EntityId) -> Option<EntityId> {
        self.containers
            .get(&container)
            .and_then(|c| c.owner.or_else(|| location_owner(c.location)))
    }
}

fn location_owner(loc: EntityLocation) -> Option<EntityId> {
    match loc {
        EntityLocation::CarriedBy(c) => Some(c),
        EntityLocation::EquippedOn { wearer, .. } => Some(wearer),
        EntityLocation::Placed(_) | EntityLocation::ContainedIn(_) => None,
    }
}

fn mark_location_pawns(loc: Option<EntityLocation>, dirty: &mut BTreeSet<EntityId>) {
    if let Some(pawn) = loc.and_then(location_owner) {
        dirty.insert(pawn);
    }
}

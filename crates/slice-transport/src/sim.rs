use chromaturm_slice_sdk::{
    ContractTopic, CoreEvent, CorePrimitive, ElementRegistration, EventTopic, FallbackChain,
    RawTypedStore, Slice, SliceError, Snapshot, TAG_POWERED_ELECTRONIC, TickOutput, TypedStore,
    WorldQuery, decode_contract_commands,
};
use lib_transport_contract::{
    RegisterTransportShaftCmd, RemoveTransportShaftCmd, SetShaftPowerCmd, TRANSPORT_NETWORK_KEY,
    TransportShaftDesc,
};

use crate::content::{ELEMENT_FREIGHT_LIFT_CAGE, ELEMENT_MAG_RAIL_SPINE, ELEMENT_PNEUMATIC_TUBE};
use crate::state::TransportSlice;

impl Slice for TransportSlice {
    fn visuals(&self) -> lib_render_desc::Visuals {
        let mut out = lib_render_desc::Visuals {
            materials: crate::material_defs(),
            ..Default::default()
        };
        crate::content::visuals::register(&mut out.prefabs);
        out
    }
    fn id(&self) -> &'static str {
        "slice-transport"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::TickStarted]
    }

    fn handled_contract_commands(&self) -> &[ContractTopic] {
        const COMMANDS: &[ContractTopic] = &[
            ContractTopic::of_command::<RegisterTransportShaftCmd>(),
            ContractTopic::of_command::<SetShaftPowerCmd>(),
            ContractTopic::of_command::<RemoveTransportShaftCmd>(),
        ];
        COMMANDS
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                ELEMENT_MAG_RAIL_SPINE,
                FallbackChain::builder()
                    .prefer_tag("tag:vertical_transport")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("vertical_transport")
            .with_tag("mag_rail")
            .with_tag(TAG_POWERED_ELECTRONIC),
            ElementRegistration::new(
                ELEMENT_PNEUMATIC_TUBE,
                FallbackChain::builder()
                    .prefer_tag("tag:vertical_transport")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("vertical_transport")
            .with_tag("pneumatic_tube")
            .with_tag(TAG_POWERED_ELECTRONIC),
            ElementRegistration::new(
                ELEMENT_FREIGHT_LIFT_CAGE,
                FallbackChain::builder()
                    .prefer_tag("tag:vertical_transport")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("vertical_transport")
            .with_tag("freight_lift")
            .with_tag(TAG_POWERED_ELECTRONIC),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        for cmd in decode_contract_commands::<RegisterTransportShaftCmd>(events)
            .into_iter()
            .flatten()
        {
            let (min_y, max_y) = if cmd.min_y <= cmd.max_y {
                (cmd.min_y, cmd.max_y)
            } else {
                (cmd.max_y, cmd.min_y)
            };
            self.shafts.insert(
                cmd.shaft_id,
                TransportShaftDesc {
                    shaft_id: cmd.shaft_id,
                    kind: cmd.kind,
                    x: cmd.x,
                    z: cmd.z,
                    min_y,
                    max_y,
                    powered: cmd.powered,
                    capacity: cmd.kind.default_capacity(),
                    active_riders: 0,
                },
            );
            self.dirty = true;
        }

        for cmd in decode_contract_commands::<SetShaftPowerCmd>(events)
            .into_iter()
            .flatten()
        {
            if let Some(shaft) = self.shafts.get_mut(&cmd.shaft_id)
                && shaft.powered != cmd.powered
            {
                shaft.powered = cmd.powered;
                self.dirty = true;
            }
        }

        for cmd in decode_contract_commands::<RemoveTransportShaftCmd>(events)
            .into_iter()
            .flatten()
        {
            if self.shafts.remove(&cmd.shaft_id).is_some() {
                self.dirty = true;
            }
        }

        if self.dirty {
            let snapshot = self.network_snapshot();
            let _ = store.set(TRANSPORT_NETWORK_KEY, &snapshot);
            self.dirty = false;
        }

        TickOutput::new()
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        self.save_state()
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        self.load_state(snapshot)
    }
}

//! Uniform vertical slice: `slice-faulty-vending` (Architecture Step 3 Vertical Slice Zero).
//!
//! Subscribes to [`CoreEvent::ItemDispensed`], deterministically rolls a 10%
//! malfunction chance (configurable for deterministic testing), and on malfunction emits:
//! - Tier 4 [`ModifyNeedCmd`] (`Mood`, `-20.0`) via [`CoreCommand::DispatchContract`]
//! - [`CoreCommand::EmitSpark`]
//! - Prioritized [`CoreCommand::SetExpression`] (`ExpressionId::Annoyed`, acute burst TTL)

use chromaturm_slice_sdk::{
    CoreCommand, CoreEvent, CorePrimitive, EXPRESSION_PRIORITY_ACUTE, ElementRegistration,
    EventTopic, ExpressionId, FallbackChain, ModifyNeedCmd, NeedKind, RawTypedStore,
    SetExpressionCmd, Slice, SliceError, Snapshot, SparkEffectEvent, TAG_POWERED_ELECTRONIC,
    TickOutput, TypedKey, TypedStore, WorldQuery,
};

/// Tier 3 shared counter of total vending malfunctions triggered.
pub const VENDING_MALFUNCTIONS_KEY: TypedKey<u64> = TypedKey::new("slice_faulty_vending", 1);

/// Default burst duration (in ticks) for the acute `Annoyed` expression after a spark.
pub const VENDING_ANNOYED_TTL_TICKS: u32 = 4;

#[derive(Debug)]
pub struct FaultyVendingSlice {
    /// Deterministic xorshift64 PRNG state for reproducible simulation ticks.
    rng_state: u64,
    /// Malfunction probability percentage in `[0, 100]` (default `10` = 10%).
    malfunction_percent: u8,
    malfunction_count: u64,
}

impl Default for FaultyVendingSlice {
    fn default() -> Self {
        Self::new(0x5EED_C0DE_2077_0001, 10)
    }
}

impl FaultyVendingSlice {
    pub fn new(seed: u64, malfunction_percent: u8) -> Self {
        Self {
            rng_state: seed.max(1),
            malfunction_percent: malfunction_percent.min(100),
            malfunction_count: 0,
        }
    }

    fn next_roll_percent(&mut self) -> u8 {
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        let mixed = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (mixed % 100) as u8
    }

    pub const fn malfunction_count(&self) -> u64 {
        self.malfunction_count
    }
}

impl Slice for FaultyVendingSlice {
    fn visuals(&self) -> lib_render_desc::Visuals {
        let mut out = lib_render_desc::Visuals::default();
        crate::content::register(&mut out.prefabs);
        out
    }
    fn id(&self) -> &'static str {
        "slice-faulty-vending"
    }

    fn subscriptions(&self) -> &[EventTopic] {
        &[EventTopic::ItemDispensed]
    }

    fn registered_elements(&self) -> Vec<ElementRegistration> {
        vec![
            ElementRegistration::new(
                "slice_faulty_vending:synth_noodle_vender",
                FallbackChain::builder()
                    .prefer_tag("tag:food_dispenser")
                    .floor(CorePrimitive::PropStatic),
            )
            .with_tag("food_dispenser")
            .with_tag("cyberpunk_prop")
            .with_tag(TAG_POWERED_ELECTRONIC),
            ElementRegistration::new(
                "slice_faulty_vending:synth_noodles",
                FallbackChain::builder()
                    .prefer_tag("tag:packaged_food")
                    .floor(CorePrimitive::ItemGeneric),
            )
            .with_tag("packaged_food"),
        ]
    }

    fn on_tick(
        &mut self,
        _tick: u64,
        events: &[CoreEvent],
        _query: &dyn WorldQuery,
        store: &mut dyn RawTypedStore,
    ) -> TickOutput {
        let mut out = TickOutput::new();

        for event in events {
            if let CoreEvent::ItemDispensed(dispensed) = event {
                let roll = self.next_roll_percent();
                if roll < self.malfunction_percent {
                    self.malfunction_count += 1;
                    let _ = store.set(VENDING_MALFUNCTIONS_KEY, &self.malfunction_count);

                    out.push_contract_command(&ModifyNeedCmd {
                        entity: dispensed.recipient,
                        need: NeedKind::Mood,
                        delta: -20.0,
                    });
                    out.push_command(CoreCommand::EmitSpark(SparkEffectEvent {
                        position: dispensed.position,
                        intensity: 1.0,
                    }));
                    out.push_command(CoreCommand::SetExpression(SetExpressionCmd::new(
                        dispensed.recipient,
                        ExpressionId::Annoyed,
                        EXPRESSION_PRIORITY_ACUTE,
                        VENDING_ANNOYED_TTL_TICKS,
                        self.id(),
                    )));
                }
            }
        }

        out
    }

    fn save(&self) -> Result<Snapshot, SliceError> {
        let mut bytes = Vec::with_capacity(16);
        bytes.extend_from_slice(&self.rng_state.to_le_bytes());
        bytes.extend_from_slice(&self.malfunction_count.to_le_bytes());
        Ok(Snapshot::new(1, bytes))
    }

    fn load(&mut self, snapshot: Snapshot) -> Result<(), SliceError> {
        if snapshot.schema_version != 1 {
            return Err(SliceError::new(format!(
                "unsupported slice-faulty-vending snapshot version {}",
                snapshot.schema_version
            )));
        }
        if snapshot.payload.len() == 16 {
            self.rng_state = u64::from_le_bytes(snapshot.payload[0..8].try_into().unwrap()).max(1);
            self.malfunction_count =
                u64::from_le_bytes(snapshot.payload[8..16].try_into().unwrap());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::{
        EmptyWorldQuery, EntityId, ItemDispensedEvent, SliceContractCommand, StoreError,
        TypedKeyHeader, Vec3,
    };

    struct DummyStore;
    impl RawTypedStore for DummyStore {
        fn get_raw(&self, _key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
            Ok(None)
        }
        fn set_raw(&mut self, _key: &TypedKeyHeader, _value: Vec<u8>) -> Result<(), StoreError> {
            Ok(())
        }
        fn remove_raw(&mut self, _key: &TypedKeyHeader) -> Result<bool, StoreError> {
            Ok(false)
        }
        fn get_raw_any_schema(
            &self,
            _namespace: &str,
            _id: u64,
        ) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
            Ok(None)
        }
        fn remove_any_schema(&mut self, _namespace: &str, _id: u64) -> Result<bool, StoreError> {
            Ok(false)
        }
    }

    #[test]
    fn emits_mood_contract_spark_and_prioritized_annoyed_expression_on_malfunction() {
        let mut slice = FaultyVendingSlice::new(42, 100);
        let mut store = DummyStore;
        let pawn = EntityId::new(1, 1);
        let dispenser = EntityId::new(0, 1);

        let event = CoreEvent::ItemDispensed(ItemDispensedEvent {
            dispenser,
            recipient: pawn,
            item_element_id: "slice_faulty_vending:synth_noodles".into(),
            position: Vec3::new(3.0, 1.0, 2.0),
        });

        let out = slice.on_tick(5, &[event], &EmptyWorldQuery, &mut store);
        assert_eq!(slice.malfunction_count(), 1);
        assert_eq!(out.commands.len(), 3);
        match &out.commands[0] {
            CoreCommand::DispatchContract(env) => {
                let cmd = ModifyNeedCmd::from_envelope(env).unwrap();
                assert_eq!(cmd.entity, pawn);
                assert_eq!(cmd.need, NeedKind::Mood);
                assert!((cmd.delta - (-20.0)).abs() < f32::EPSILON);
            }
            other => panic!("expected DispatchContract(ModifyNeedCmd), got {other:?}"),
        }
        assert!(matches!(out.commands[1], CoreCommand::EmitSpark(_)));
        assert!(matches!(
            &out.commands[2],
            CoreCommand::SetExpression(SetExpressionCmd {
                entity,
                expression: ExpressionId::Annoyed,
                priority,
                ttl_ticks,
                ..
            }) if *entity == pawn && *priority == EXPRESSION_PRIORITY_ACUTE && *ttl_ticks == VENDING_ANNOYED_TTL_TICKS
        ));
    }
}

mod content;

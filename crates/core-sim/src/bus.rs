//! Tick-batched Central Event Bus with Tier 1 Core events, Tier 4 slice-to-slice
//! typed contract events, and Tier 4 typed slice command envelopes
//! (Architecture Sections 3 & 4).

use std::collections::BTreeMap;

use chromaturm_slice_sdk::{
    ContractCommandEnvelope, ContractError, ContractEventEnvelope, ContractTopic, CoreCommand,
    CoreEvent, EventTopic, SliceContractCommand, SliceContractEvent,
};

/// Commands emitted by a single slice during one tick or sub-pass, applied in deterministic order.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandBatch {
    pub slice_id: String,
    pub commands: Vec<CoreCommand>,
}

/// Central tick-batched event bus supporting bounded intra-tick reactive sub-passes.
///
/// Tier 4 cross-slice contract events and contract commands are strictly verified by
/// `(interface_id, schema_hash)` at registration, enqueue, and delivery boundaries.
#[derive(Debug, Default)]
pub struct EventBus {
    current_tick_events: Vec<CoreEvent>,
    next_tick_events: Vec<CoreEvent>,
    /// Canonical `interface_id -> (schema_hash, ref_count)` for mounted Tier 4 contracts.
    registered_contracts: BTreeMap<String, (u64, usize)>,
    /// Runtime schema-mismatch errors rejected since the last drain.
    rejected_contracts: Vec<ContractError>,
}

/// One lazy cache per wave. Identical single-topic consumers share a scan,
/// including the common case of an empty match on large pawn event waves.
/// Contracts still take the validating path for every subscriber.
#[derive(Default)]
pub(crate) struct TopicCache(BTreeMap<EventTopic, Vec<CoreEvent>>);
impl TopicCache {
    pub fn filter<'a>(
        &'a mut self,
        bus: &mut EventBus,
        batch: Option<&[CoreEvent]>,
        slice: &dyn chromaturm_slice_sdk::Slice,
    ) -> std::borrow::Cow<'a, [CoreEvent]> {
        let topics = slice.subscriptions();
        let contracts = slice.contract_subscriptions();
        let commands = slice.handled_contract_commands();
        if let ([topic], [], []) = (topics, contracts, commands) {
            return std::borrow::Cow::Borrowed(self.0.entry(*topic).or_insert_with(
                || match batch {
                    Some(events) => bus.filter_batch_for_slice(events, topics, contracts, commands),
                    None => bus.filter_for_topics(topics),
                },
            ));
        }
        std::borrow::Cow::Owned(match batch {
            Some(events) => bus.filter_batch_for_slice(events, topics, contracts, commands),
            None => bus.filter_for_slice(topics, contracts, commands),
        })
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a Tier 4 contract topic's canonical `schema_hash`.
    ///
    /// Multiple slices referencing the same `interface_id` must agree on the exact
    /// `schema_hash`; any mismatch is rejected immediately with [`ContractError::SchemaMismatch`].
    pub fn register_contract(&mut self, topic: ContractTopic) -> Result<(), ContractError> {
        if let Some((existing_hash, count)) = self.registered_contracts.get_mut(topic.interface_id)
        {
            if *existing_hash != topic.schema_hash {
                let err = ContractError::SchemaMismatch {
                    interface_id: topic.interface_id.to_string(),
                    expected: *existing_hash,
                    found: topic.schema_hash,
                };
                self.rejected_contracts.push(err.clone());
                return Err(err);
            }
            *count += 1;
        } else {
            self.registered_contracts
                .insert(topic.interface_id.to_string(), (topic.schema_hash, 1));
        }
        Ok(())
    }

    /// Releases one slice's registration for a Tier 4 contract topic (called on unmount).
    pub fn unregister_contract(&mut self, topic: ContractTopic) {
        if let Some((existing_hash, count)) = self.registered_contracts.get_mut(topic.interface_id)
            && *existing_hash == topic.schema_hash
        {
            if *count <= 1 {
                self.registered_contracts.remove(topic.interface_id);
            } else {
                *count -= 1;
            }
        }
    }

    /// Returns the registered canonical `schema_hash` for `interface_id`, if any.
    pub fn registered_schema_hash(&self, interface_id: &str) -> Option<u64> {
        self.registered_contracts
            .get(interface_id)
            .map(|(hash, _)| *hash)
    }

    /// Validates an `(interface_id, schema_hash)` pair against registered Tier 4 contracts.
    pub fn validate_contract_schema(
        &mut self,
        interface_id: &str,
        schema_hash: u64,
    ) -> Result<(), ContractError> {
        if let Some((expected_hash, _)) = self.registered_contracts.get(interface_id)
            && *expected_hash != schema_hash
        {
            let err = ContractError::SchemaMismatch {
                interface_id: interface_id.to_string(),
                expected: *expected_hash,
                found: schema_hash,
            };
            self.rejected_contracts.push(err.clone());
            return Err(err);
        }
        Ok(())
    }

    /// Publishes a strongly typed Tier 4 [`SliceContractEvent`] onto the next-tick bus
    /// with runtime `schema_hash` verification.
    pub fn publish_contract<E: SliceContractEvent>(
        &mut self,
        event: &E,
    ) -> Result<(), ContractError> {
        self.enqueue_contract_envelope(event.to_envelope())
    }

    /// Dispatches a strongly typed Tier 4 [`SliceContractCommand`] onto the next-tick bus
    /// with runtime `schema_hash` verification.
    pub fn dispatch_contract_command<C: SliceContractCommand>(
        &mut self,
        command: &C,
    ) -> Result<(), ContractError> {
        self.enqueue_contract_command_envelope(command.to_envelope())
    }

    /// Validates and enqueues a raw Tier 4 [`ContractEventEnvelope`] for the upcoming tick.
    pub fn enqueue_contract_envelope(
        &mut self,
        envelope: ContractEventEnvelope,
    ) -> Result<(), ContractError> {
        self.validate_contract_schema(&envelope.interface_id, envelope.schema_hash)?;
        self.next_tick_events.push(CoreEvent::Contract(envelope));
        Ok(())
    }

    /// Validates and enqueues a raw Tier 4 [`ContractCommandEnvelope`] for the upcoming tick.
    pub fn enqueue_contract_command_envelope(
        &mut self,
        envelope: ContractCommandEnvelope,
    ) -> Result<(), ContractError> {
        self.validate_contract_schema(&envelope.interface_id, envelope.schema_hash)?;
        self.next_tick_events
            .push(CoreEvent::ContractCommand(envelope));
        Ok(())
    }

    /// Validates a single event for intra-tick reactive routing, dropping mismatched Tier 4 envelopes.
    pub fn validate_event(&mut self, event: CoreEvent) -> Option<CoreEvent> {
        match event {
            CoreEvent::Contract(envelope) => {
                if self
                    .validate_contract_schema(&envelope.interface_id, envelope.schema_hash)
                    .is_ok()
                {
                    Some(CoreEvent::Contract(envelope))
                } else {
                    None
                }
            }
            CoreEvent::ContractCommand(envelope) => {
                if self
                    .validate_contract_schema(&envelope.interface_id, envelope.schema_hash)
                    .is_ok()
                {
                    Some(CoreEvent::ContractCommand(envelope))
                } else {
                    None
                }
            }
            other => Some(other),
        }
    }

    /// Enqueues an event to be delivered on the upcoming tick.
    pub fn enqueue_next(&mut self, event: CoreEvent) {
        if let Some(valid) = self.validate_event(event) {
            self.next_tick_events.push(valid);
        }
    }

    /// Enqueues multiple events for the upcoming tick, validating any Tier 4 envelopes.
    pub fn extend_next(&mut self, events: impl IntoIterator<Item = CoreEvent>) {
        for event in events {
            self.enqueue_next(event);
        }
    }

    /// Transitions queued next-tick events into the active tick batch and prepends `TickStarted`.
    pub fn begin_tick(&mut self, tick: u64) -> &[CoreEvent] {
        self.current_tick_events.clear();
        self.current_tick_events.push(CoreEvent::TickStarted(tick));
        self.current_tick_events.append(&mut self.next_tick_events);
        &self.current_tick_events
    }

    /// Returns all events in the current tick batch.
    pub fn current_events(&self) -> &[CoreEvent] {
        &self.current_tick_events
    }

    /// Returns queued events scheduled for the upcoming tick.
    pub(crate) fn next_tick_events(&self) -> &[CoreEvent] {
        &self.next_tick_events
    }

    /// Replaces queued next-tick events and clears current-tick state when restoring a save.
    pub(crate) fn replace_next_tick_events(&mut self, events: Vec<CoreEvent>) {
        self.current_tick_events.clear();
        self.next_tick_events = events;
    }

    /// Filters current tick Tier 1 events matching `topics`.
    ///
    /// Tier 4 [`CoreEvent::Contract`] and [`CoreEvent::ContractCommand`] envelopes are
    /// never delivered through untyped [`EventTopic`] subscriptions.
    pub fn filter_for_topics(&self, topics: &[EventTopic]) -> Vec<CoreEvent> {
        if topics.is_empty() {
            return Vec::new();
        }
        self.current_tick_events
            .iter()
            .filter(|event| {
                !matches!(
                    event,
                    CoreEvent::Contract(_) | CoreEvent::ContractCommand(_)
                ) && topics.contains(&event.topic())
            })
            .cloned()
            .collect()
    }

    /// Filters an arbitrary event slice (either the initial tick batch or an intra-tick
    /// reactive wave) for a slice's Tier 1 `topics`, Tier 4 `contracts`, and Tier 4
    /// `command_contracts`.
    pub fn filter_batch_for_slice(
        &mut self,
        batch: &[CoreEvent],
        topics: &[EventTopic],
        contracts: &[ContractTopic],
        command_contracts: &[ContractTopic],
    ) -> Vec<CoreEvent> {
        if topics.is_empty() && contracts.is_empty() && command_contracts.is_empty() {
            return Vec::new();
        }

        let mut out = Vec::new();
        for event in batch {
            match event {
                CoreEvent::Contract(envelope) => {
                    for sub in contracts {
                        if sub.interface_id == envelope.interface_id {
                            if sub.schema_hash == envelope.schema_hash {
                                out.push(CoreEvent::Contract(envelope.clone()));
                            } else {
                                self.rejected_contracts.push(ContractError::SchemaMismatch {
                                    interface_id: envelope.interface_id.clone(),
                                    expected: sub.schema_hash,
                                    found: envelope.schema_hash,
                                });
                            }
                            break;
                        }
                    }
                }
                CoreEvent::ContractCommand(envelope) => {
                    for sub in command_contracts {
                        if sub.interface_id == envelope.interface_id {
                            if sub.schema_hash == envelope.schema_hash {
                                out.push(CoreEvent::ContractCommand(envelope.clone()));
                            } else {
                                self.rejected_contracts.push(ContractError::SchemaMismatch {
                                    interface_id: envelope.interface_id.clone(),
                                    expected: sub.schema_hash,
                                    found: envelope.schema_hash,
                                });
                            }
                            break;
                        }
                    }
                }
                tier1 => {
                    if topics.contains(&tier1.topic()) {
                        out.push(tier1.clone());
                    }
                }
            }
        }
        out
    }

    /// Filters the current tick batch for a slice's Tier 1 `topics`, Tier 4 `contracts`,
    /// and Tier 4 `command_contracts`.
    pub fn filter_for_slice(
        &mut self,
        topics: &[EventTopic],
        contracts: &[ContractTopic],
        command_contracts: &[ContractTopic],
    ) -> Vec<CoreEvent> {
        let current = std::mem::take(&mut self.current_tick_events);
        let filtered = self.filter_batch_for_slice(&current, topics, contracts, command_contracts);
        self.current_tick_events = current;
        filtered
    }

    /// Returns all rejected Tier 4 contract schema mismatches accumulated so far.
    pub fn rejected_contracts(&self) -> &[ContractError] {
        &self.rejected_contracts
    }

    /// Drains and returns all rejected Tier 4 contract schema mismatches.
    pub fn take_rejected_contracts(&mut self) -> Vec<ContractError> {
        std::mem::take(&mut self.rejected_contracts)
    }

    /// Returns the number of events queued for the next tick.
    pub fn pending_next_count(&self) -> usize {
        self.next_tick_events.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::{
        CodecError, EntityId, SparkEffectEvent, Vec3, decode_contract_commands,
        decode_contract_events, fnv1a_64_str,
    };

    #[derive(Debug, Clone, PartialEq)]
    struct TestShortCircuitV1 {
        entity: EntityId,
        severity: u8,
    }

    impl SliceContractEvent for TestShortCircuitV1 {
        const INTERFACE_ID: &'static str = "chromaturm:cyberware/events@0.1.0";
        const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:cyberware/events@0.1.0|v1");

        fn encode_contract(&self) -> Vec<u8> {
            let mut buf = Vec::with_capacity(9);
            buf.extend_from_slice(&self.entity.to_u64().to_le_bytes());
            buf.push(self.severity);
            buf
        }

        fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
            if bytes.len() != 9 {
                return Err(CodecError::UnexpectedEof);
            }
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&bytes[..8]);
            Ok(Self {
                entity: EntityId::from_u64(u64::from_le_bytes(raw)),
                severity: bytes[8],
            })
        }
    }

    #[derive(Debug, Clone, PartialEq)]
    struct TestMoveOrderCmd {
        entity: EntityId,
        speed: u8,
    }

    impl SliceContractCommand for TestMoveOrderCmd {
        const INTERFACE_ID: &'static str = "chromaturm:test/move_order@0.1.0";
        const SCHEMA_HASH: u64 = fnv1a_64_str("chromaturm:test/move_order@0.1.0|v1");

        fn encode_contract(&self) -> Vec<u8> {
            let mut buf = Vec::with_capacity(9);
            buf.extend_from_slice(&self.entity.to_u64().to_le_bytes());
            buf.push(self.speed);
            buf
        }

        fn decode_contract(bytes: &[u8]) -> Result<Self, CodecError> {
            if bytes.len() != 9 {
                return Err(CodecError::UnexpectedEof);
            }
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&bytes[..8]);
            Ok(Self {
                entity: EntityId::from_u64(u64::from_le_bytes(raw)),
                speed: bytes[8],
            })
        }
    }

    #[test]
    fn filters_events_by_typed_subscription_topics() {
        let mut bus = EventBus::new();
        bus.enqueue_next(CoreEvent::SparkEffect(SparkEffectEvent {
            position: Vec3::new(1.0, 2.0, 3.0),
            intensity: 0.8,
        }));
        bus.enqueue_next(CoreEvent::SliceMounted("slice-needs".into()));

        bus.begin_tick(0);

        let spark_only = bus.filter_for_topics(&[EventTopic::SparkEffect]);
        assert_eq!(spark_only.len(), 1);
        assert!(matches!(spark_only[0], CoreEvent::SparkEffect(_)));

        let tick_and_slice =
            bus.filter_for_topics(&[EventTopic::TickStarted, EventTopic::SliceLifecycle]);
        assert_eq!(tick_and_slice.len(), 2);
    }

    #[test]
    fn routes_tier4_contract_events_and_commands_and_rejects_mismatched_schema_hash() {
        let mut bus = EventBus::new();
        let valid_topic = ContractTopic::of::<TestShortCircuitV1>();
        let valid_cmd_topic = ContractTopic::of_command::<TestMoveOrderCmd>();
        bus.register_contract(valid_topic).unwrap();
        bus.register_contract(valid_cmd_topic).unwrap();

        let wrong_topic = ContractTopic::new(TestShortCircuitV1::INTERFACE_ID, 0xBAD5_C4E1);
        assert!(matches!(
            bus.register_contract(wrong_topic),
            Err(ContractError::SchemaMismatch { .. })
        ));
        assert_eq!(bus.take_rejected_contracts().len(), 1);

        let ev = TestShortCircuitV1 {
            entity: EntityId::new(3, 1),
            severity: 70,
        };
        let cmd = TestMoveOrderCmd {
            entity: EntityId::new(3, 1),
            speed: 4,
        };
        bus.publish_contract(&ev).unwrap();
        bus.dispatch_contract_command(&cmd).unwrap();

        let bad_env = ContractEventEnvelope::new(
            TestShortCircuitV1::INTERFACE_ID,
            0xDEAD_BEEF,
            ev.encode_contract(),
        );
        assert!(matches!(
            bus.enqueue_contract_envelope(bad_env),
            Err(ContractError::SchemaMismatch { .. })
        ));
        assert_eq!(bus.take_rejected_contracts().len(), 1);

        bus.begin_tick(0);

        assert!(
            bus.filter_for_topics(&[EventTopic::Contract, EventTopic::ContractCommand])
                .is_empty()
        );

        let matched = bus.filter_for_slice(&[], &[valid_topic], &[valid_cmd_topic]);
        let decoded_events: Vec<TestShortCircuitV1> = decode_contract_events(&matched)
            .into_iter()
            .collect::<Result<_, _>>()
            .unwrap();
        let decoded_cmds: Vec<TestMoveOrderCmd> = decode_contract_commands(&matched)
            .into_iter()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(decoded_events, vec![ev]);
        assert_eq!(decoded_cmds, vec![cmd]);
        assert!(bus.rejected_contracts().is_empty());

        let mismatched = bus.filter_for_slice(&[], &[wrong_topic], &[]);
        assert!(mismatched.is_empty());
        assert_eq!(bus.take_rejected_contracts().len(), 1);
    }
}

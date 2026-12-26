//! Tick-batched Central Event Bus (Architecture Section 4).

use chromaturm_slice_sdk::{CoreCommand, CoreEvent, EventTopic};

/// Commands emitted by a single slice during one tick, applied in deterministic slice load order.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandBatch {
    pub slice_id: String,
    pub commands: Vec<CoreCommand>,
}

/// Central tick-batched event bus.
///
/// Events emitted during Tick `N` are queued for delivery at the start of Tick `N + 1`,
/// ensuring every active slice receives a single contiguous filtered batch per tick.
#[derive(Debug, Default)]
pub struct EventBus {
    current_tick_events: Vec<CoreEvent>,
    next_tick_events: Vec<CoreEvent>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues an event to be delivered on the upcoming tick.
    pub fn enqueue_next(&mut self, event: CoreEvent) {
        self.next_tick_events.push(event);
    }

    /// Enqueues multiple events for the upcoming tick.
    pub fn extend_next(&mut self, events: impl IntoIterator<Item = CoreEvent>) {
        self.next_tick_events.extend(events);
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

    /// Filters current tick events to only those matching `topics`.
    pub fn filter_for_topics(&self, topics: &[EventTopic]) -> Vec<CoreEvent> {
        if topics.is_empty() {
            return Vec::new();
        }
        self.current_tick_events
            .iter()
            .filter(|event| topics.contains(&event.topic()))
            .cloned()
            .collect()
    }

    /// Returns the number of events queued for the next tick.
    pub fn pending_next_count(&self) -> usize {
        self.next_tick_events.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chromaturm_slice_sdk::{SparkEffectEvent, Vec3};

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
}

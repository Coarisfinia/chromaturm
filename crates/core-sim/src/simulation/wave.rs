//! A wave reads one frozen world and one committed KV snapshot. Only the owning
//! namespace can observe staged schema changes, so independent writes commute.
use std::collections::BTreeSet;
use std::sync::Mutex;

use super::{InMemoryTypedStore, SimWorldView, Simulation};
use crate::bus::{CommandBatch, TopicCache};
use chromaturm_slice_sdk::{
    CoreEvent, RawTypedStore, Slice, StoreError, TickOutput, TypedKeyHeader,
    canonical_slice_namespace,
};

struct WaveStore<'a, 'b> {
    store: &'a Mutex<&'b mut InMemoryTypedStore>,
    id: &'static str,
}

impl RawTypedStore for WaveStore<'_, '_> {
    fn get_raw(&self, key: &TypedKeyHeader) -> Result<Option<Vec<u8>>, StoreError> {
        self.store.lock().unwrap().get_raw(key)
    }
    fn set_raw(&mut self, key: &TypedKeyHeader, value: Vec<u8>) -> Result<(), StoreError> {
        self.store
            .lock()
            .unwrap()
            .scoped(self.id)
            .set_raw(key, value)
    }
    fn remove_raw(&mut self, key: &TypedKeyHeader) -> Result<bool, StoreError> {
        self.store.lock().unwrap().scoped(self.id).remove_raw(key)
    }
    fn get_raw_any_schema(
        &self,
        namespace: &str,
        id: u64,
    ) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
        self.store
            .lock()
            .unwrap()
            .scoped(self.id)
            .get_raw_any_schema(namespace, id)
    }
    fn remove_any_schema(&mut self, namespace: &str, id: u64) -> Result<bool, StoreError> {
        self.store
            .lock()
            .unwrap()
            .scoped(self.id)
            .remove_any_schema(namespace, id)
    }
}

struct Job<'a> {
    index: usize,
    slice: &'a mut dyn Slice,
    events: Vec<CoreEvent>,
}

struct Response {
    index: usize,
    id: &'static str,
    output: TickOutput,
    nanos: u128,
    fuel: u64,
}

impl Job<'_> {
    fn invoke(self, world: &SimWorldView<'_>, store: &mut dyn RawTypedStore) -> Response {
        let (output, nanos) = super::tick::profile_invocation(|| {
            self.slice
                .on_tick(world.current_tick, &self.events, world, store)
        });
        Response {
            index: self.index,
            id: self.slice.id(),
            output,
            nanos,
            fuel: self.slice.last_tick_fuel_consumed(),
        }
    }
}

impl Simulation {
    pub(super) fn invoke_wave(
        &mut self,
        wave: Option<&[CoreEvent]>,
        batches: &mut Vec<CommandBatch>,
        events: &mut Vec<CoreEvent>,
        times: &mut [u128],
        fuel: &mut [u64],
    ) -> u64 {
        let mut topics = TopicCache::default();
        let mut jobs = Vec::new();
        let mut dispatched = 0;
        for (index, slice) in self.slices.iter_mut().enumerate() {
            let batch = topics.filter(&mut self.bus, wave, slice.as_ref());
            if batch.is_empty() && (wave.is_some() || !slice.poll_empty_tick()) {
                continue;
            }
            dispatched += batch.len() as u64;
            jobs.push(Job {
                index,
                slice: slice.as_mut(),
                events: batch.into_owned(),
            });
        }
        let world = SimWorldView {
            by_tag: Default::default(),
            spatial: &self.spatial,
            entities: &self.entities,
            voxels: &self.voxels,
            fallbacks: &self.fallbacks,
            reservations: &self.reservations,
            current_tick: self.tick,
        };
        let mut owners = BTreeSet::new();
        // Keep native hooks, external capabilities and namespace aliases in mount order.
        let independent = jobs.iter().all(|j| {
            j.slice.independent_guest() && owners.insert(canonical_slice_namespace(j.slice.id()))
        });
        let mut responses = if independent && jobs.len() >= 4 {
            self.independent_waves = self.independent_waves.saturating_add(1);
            parallel(jobs, &world, &mut self.store)
        } else {
            jobs.into_iter()
                .map(|j| {
                    let mut scoped = self.store.scoped(j.slice.id());
                    j.invoke(&world, &mut scoped)
                })
                .collect()
        };
        if independent {
            responses.sort_unstable_by_key(|r| r.id);
        }
        for r in responses {
            times[r.index] += r.nanos;
            fuel[r.index] = fuel[r.index].saturating_add(r.fuel);
            if !r.output.commands.is_empty() {
                batches.push(CommandBatch {
                    slice_id: r.id.to_string(),
                    commands: r.output.commands,
                });
            }
            events.extend(
                r.output
                    .events
                    .into_iter()
                    .filter_map(|ev| self.bus.validate_event(ev)),
            );
        }
        dispatched
    }
}

fn parallel(
    jobs: Vec<Job<'_>>,
    world: &SimWorldView<'_>,
    store: &mut InMemoryTypedStore,
) -> Vec<Response> {
    let store = Mutex::new(store);
    // Pop dynamically to balance expensive guests against small subscribers.
    let jobs = Mutex::new(jobs.into_iter());
    let run = || {
        let mut results = Vec::new();
        loop {
            let Some(job) = jobs.lock().unwrap().next() else {
                break;
            };
            let mut kv = WaveStore {
                store: &store,
                id: job.slice.id(),
            };
            results.push(job.invoke(world, &mut kv));
        }
        results
    };
    std::thread::scope(|s| {
        let workers: Vec<_> = (1..std::thread::available_parallelism()
            .map_or(1, |n| n.get().min(4)))
            .map(|_| s.spawn(run))
            .collect();
        let mut results = run();
        for worker in workers {
            results.extend(worker.join().unwrap());
        }
        results
    })
}

//! Domain-agnostic async multi-core COW batch pathfinding worker pool (Architecture Section 8).
//!
//! Dispatches batched [`RequestAsyncPathCmd`] jobs against immutable `Arc<VoxelChunk>`
//! copy-on-write snapshots across a pure-Rust `std::thread` worker pool off the sim/render
//! thread, and drains completed [`AsyncPathResolvedEvent`] results strictly sorted by
//! `(origin_tick, request_id)` for bit-for-bit determinism regardless of thread scheduling.

pub mod astar;

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use chromaturm_slice_sdk::{AsyncPathResolvedEvent, ChunkCoord, RequestAsyncPathCmd};

use crate::voxel::VoxelChunk;

use self::astar::find_path_on_cow_chunks;

/// Shared immutable COW voxel chunk snapshot passed to background pathfinding workers.
pub type CowChunkMap = Arc<BTreeMap<ChunkCoord, Arc<VoxelChunk>>>;

struct PathJob {
    origin_tick: u64,
    chunks: CowChunkMap,
    cmd: RequestAsyncPathCmd,
}

#[derive(Default)]
struct WorkQueue {
    jobs: VecDeque<PathJob>,
    shutdown: bool,
}

#[derive(Default)]
struct DoneQueue {
    results: Vec<AsyncPathResolvedEvent>,
    in_flight: usize,
}

struct PoolShared {
    work_mu: Mutex<WorkQueue>,
    work_cv: Condvar,
    done_mu: Mutex<DoneQueue>,
    done_cv: Condvar,
}

/// Multi-core background worker pool for deterministic COW batch pathfinding.
///
/// Workers shut down and join cleanly on [`Drop`].
pub struct AsyncPathPool {
    shared: Arc<PoolShared>,
    workers: Vec<JoinHandle<()>>,
    worker_count: usize,
}

impl fmt::Debug for AsyncPathPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AsyncPathPool")
            .field("worker_count", &self.worker_count)
            .field("in_flight", &self.in_flight_count())
            .finish()
    }
}

impl Default for AsyncPathPool {
    fn default() -> Self {
        Self::new(default_worker_count())
    }
}

/// Returns a sensible default worker thread count (`1..=4` based on host CPU parallelism).
pub fn default_worker_count() -> usize {
    thread::available_parallelism()
        .map(|n| n.get().clamp(1, 4))
        .unwrap_or(2)
}

impl AsyncPathPool {
    /// Spawns a background pool with `worker_count.max(1)` pure-Rust `std::thread` workers.
    pub fn new(worker_count: usize) -> Self {
        let count = worker_count.max(1);
        let shared = Arc::new(PoolShared {
            work_mu: Mutex::new(WorkQueue::default()),
            work_cv: Condvar::new(),
            done_mu: Mutex::new(DoneQueue::default()),
            done_cv: Condvar::new(),
        });

        let mut workers = Vec::with_capacity(count);
        for idx in 0..count {
            let shared_clone = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name(format!("chromaturm-path-{idx}"))
                .spawn(move || worker_loop(shared_clone))
                .expect("spawn async pathfinding worker thread");
            workers.push(handle);
        }

        Self {
            shared,
            workers,
            worker_count: count,
        }
    }

    /// Number of background worker threads owned by this pool.
    pub const fn worker_count(&self) -> usize {
        self.worker_count
    }

    /// Number of submitted path jobs currently queued or executing on worker threads.
    pub fn in_flight_count(&self) -> usize {
        self.shared
            .done_mu
            .lock()
            .expect("pathfinding done_mu poisoned")
            .in_flight
    }

    /// Submits a batch of pathfinding requests against a single immutable COW chunk snapshot.
    ///
    /// Never blocks the caller waiting for pathfinding computation.
    pub fn submit_batch(
        &self,
        chunks: BTreeMap<ChunkCoord, Arc<VoxelChunk>>,
        requests: Vec<(u64, RequestAsyncPathCmd)>,
    ) {
        if requests.is_empty() {
            return;
        }
        let shared_chunks: CowChunkMap = Arc::new(chunks);
        let count = requests.len();

        {
            let mut done = self
                .shared
                .done_mu
                .lock()
                .expect("pathfinding done_mu poisoned");
            done.in_flight = done.in_flight.saturating_add(count);
        }

        {
            let mut work = self
                .shared
                .work_mu
                .lock()
                .expect("pathfinding work_mu poisoned");
            for (origin_tick, cmd) in requests {
                work.jobs.push_back(PathJob {
                    origin_tick,
                    chunks: Arc::clone(&shared_chunks),
                    cmd,
                });
            }
        }
        self.shared.work_cv.notify_all();
    }

    /// Non-blocking drain of all completed paths so far, sorted strictly by
    /// `(origin_tick, request_id)` for deterministic event bus delivery.
    pub fn drain_ready_non_blocking(&self) -> Vec<AsyncPathResolvedEvent> {
        let mut results = {
            let mut done = self
                .shared
                .done_mu
                .lock()
                .expect("pathfinding done_mu poisoned");
            std::mem::take(&mut done.results)
        };
        sort_deterministic(&mut results);
        results
    }

    /// Deterministic tick-barrier flush: waits until all currently in-flight path jobs finish,
    /// then drains and returns all results sorted strictly by `(origin_tick, request_id)`.
    pub fn drain_all_blocking(&self) -> Vec<AsyncPathResolvedEvent> {
        let mut done = self
            .shared
            .done_mu
            .lock()
            .expect("pathfinding done_mu poisoned");
        while done.in_flight > 0 {
            done = self
                .shared
                .done_cv
                .wait(done)
                .expect("pathfinding done_cv poisoned");
        }
        let mut results = std::mem::take(&mut done.results);
        drop(done);
        sort_deterministic(&mut results);
        results
    }
}

impl Drop for AsyncPathPool {
    fn drop(&mut self) {
        {
            let mut work = self
                .shared
                .work_mu
                .lock()
                .expect("pathfinding work_mu poisoned");
            work.shutdown = true;
        }
        self.shared.work_cv.notify_all();
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

fn sort_deterministic(results: &mut [AsyncPathResolvedEvent]) {
    results.sort_by_key(|ev| (ev.origin_tick, ev.request_id));
}

fn worker_loop(shared: Arc<PoolShared>) {
    loop {
        let job = {
            let mut work = shared.work_mu.lock().expect("pathfinding work_mu poisoned");
            while work.jobs.is_empty() && !work.shutdown {
                work = shared
                    .work_cv
                    .wait(work)
                    .expect("pathfinding work_cv poisoned");
            }
            match work.jobs.pop_front() {
                Some(job) => job,
                None => break,
            }
        };

        let path = find_path_on_cow_chunks(
            &job.chunks,
            job.cmd.start,
            job.cmd.goal,
            &job.cmd.cost_profile,
        );

        let event = AsyncPathResolvedEvent {
            request_id: job.cmd.request_id,
            requester_entity: job.cmd.requester_entity,
            origin_tick: job.origin_tick,
            path,
        };

        let mut done = shared.done_mu.lock().expect("pathfinding done_mu poisoned");
        done.results.push(event);
        done.in_flight = done.in_flight.saturating_sub(1);
        if done.in_flight == 0 {
            shared.done_cv.notify_all();
        }
    }
}

#[cfg(test)]
mod tests;

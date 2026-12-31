//! Separate-core deterministic COW async abstract base simulation pool (`AsyncFactionPool`).
//!
//! Follows the exact immutable COW snapshot + `(origin_tick, request_id, base_id)` deterministic
//! barrier ordering pattern used by `AsyncPathPool` (`core-sim`), updating dormant unexplored
//! faction bases off the main simulation thread while committing results in strict deterministic order.

use std::fmt;

use lib_factions_contract::{FactionBaseId, FactionId, RaidDoctrine};

/// Immutable COW snapshot of one dormant faction base sent to the off-thread worker pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbstractBaseSnapshot {
    pub base_id: FactionBaseId,
    pub faction_id: FactionId,
    pub opinion: i32,
    pub doctrine: RaidDoctrine,
    pub garrison_count: u32,
    pub supplies: u32,
    pub morale: u32,
    pub raid_readiness: u32,
}

/// Deterministic output of one off-thread abstract base simulation step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbstractBaseStepResult {
    pub origin_tick: u64,
    pub request_id: u64,
    pub base_id: FactionBaseId,
    pub supplies: u32,
    pub morale: u32,
    pub raid_readiness: u32,
}

/// Pure deterministic integer step for one dormant unexplored faction base.
pub fn step_abstract_base(
    origin_tick: u64,
    request_id: u64,
    snap: AbstractBaseSnapshot,
) -> AbstractBaseStepResult {
    // Scavenging & supply logistics (capped at 200).
    let supply_gain = if snap.garrison_count > 0 { 2 } else { 1 };
    let supplies = snap.supplies.saturating_add(supply_gain).min(200);

    // Morale drifts gently toward 85 when supplied, or drops slightly if starved.
    let morale = if supplies >= 20 {
        if snap.morale < 85 {
            snap.morale.saturating_add(1).min(85)
        } else {
            snap.morale.min(100)
        }
    } else {
        snap.morale.saturating_sub(1)
    };

    // Raid readiness builds faster when the faction is hostile and has garrison & supplies.
    let readiness_gain = if snap.garrison_count == 0 {
        0
    } else {
        match snap.doctrine {
            RaidDoctrine::Peaceful => 1,
            RaidDoctrine::NonLethalStunBonkLootCapture => 4,
            RaidDoctrine::LethalBladesFirearms => 7,
        }
    };
    let raid_readiness = snap.raid_readiness.saturating_add(readiness_gain).min(100);

    AbstractBaseStepResult {
        origin_tick,
        request_id,
        base_id: snap.base_id,
        supplies,
        morale,
        raid_readiness,
    }
}

fn sort_results_deterministic(results: &mut [AbstractBaseStepResult]) {
    results.sort_by_key(|r| (r.origin_tick, r.request_id, r.base_id));
}

#[cfg(not(target_arch = "wasm32"))]
mod native_pool {
    use std::collections::VecDeque;
    use std::sync::{Arc, Condvar, Mutex};
    use std::thread::{self, JoinHandle};

    use super::{
        AbstractBaseSnapshot, AbstractBaseStepResult, sort_results_deterministic,
        step_abstract_base,
    };

    struct BaseJob {
        origin_tick: u64,
        request_id: u64,
        bases: Arc<Vec<AbstractBaseSnapshot>>,
        index: usize,
    }

    #[derive(Default)]
    struct WorkQueue {
        jobs: VecDeque<BaseJob>,
        shutdown: bool,
    }

    #[derive(Default)]
    struct DoneQueue {
        results: Vec<AbstractBaseStepResult>,
        in_flight: usize,
    }

    struct PoolShared {
        work_mu: Mutex<WorkQueue>,
        work_cv: Condvar,
        done_mu: Mutex<DoneQueue>,
        done_cv: Condvar,
    }

    /// Separate-core background worker pool for deterministic COW abstract base simulation.
    pub struct AsyncFactionPool {
        shared: Arc<PoolShared>,
        workers: Vec<JoinHandle<()>>,
        worker_count: usize,
    }

    impl AsyncFactionPool {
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
                    .name(format!("chromaturm-factions-{idx}"))
                    .spawn(move || worker_loop(shared_clone))
                    .expect("spawn async faction base worker thread");
                workers.push(handle);
            }

            Self {
                shared,
                workers,
                worker_count: count,
            }
        }

        pub const fn worker_count(&self) -> usize {
            self.worker_count
        }

        pub fn in_flight_count(&self) -> usize {
            self.shared
                .done_mu
                .lock()
                .expect("faction done_mu poisoned")
                .in_flight
        }

        pub fn submit_batch(
            &self,
            origin_tick: u64,
            request_id: u64,
            bases: Arc<Vec<AbstractBaseSnapshot>>,
        ) {
            if bases.is_empty() {
                return;
            }
            let count = bases.len();
            {
                let mut done = self
                    .shared
                    .done_mu
                    .lock()
                    .expect("faction done_mu poisoned");
                done.in_flight = done.in_flight.saturating_add(count);
            }
            {
                let mut work = self
                    .shared
                    .work_mu
                    .lock()
                    .expect("faction work_mu poisoned");
                for index in 0..count {
                    work.jobs.push_back(BaseJob {
                        origin_tick,
                        request_id,
                        bases: Arc::clone(&bases),
                        index,
                    });
                }
            }
            self.shared.work_cv.notify_all();
        }

        pub fn drain_all_blocking(&self) -> Vec<AbstractBaseStepResult> {
            let mut done = self
                .shared
                .done_mu
                .lock()
                .expect("faction done_mu poisoned");
            while done.in_flight > 0 {
                done = self
                    .shared
                    .done_cv
                    .wait(done)
                    .expect("faction done_cv poisoned");
            }
            let mut results = std::mem::take(&mut done.results);
            drop(done);
            sort_results_deterministic(&mut results);
            results
        }
    }

    impl Drop for AsyncFactionPool {
        fn drop(&mut self) {
            {
                let mut work = self
                    .shared
                    .work_mu
                    .lock()
                    .expect("faction work_mu poisoned");
                work.shutdown = true;
            }
            self.shared.work_cv.notify_all();
            for handle in self.workers.drain(..) {
                let _ = handle.join();
            }
        }
    }

    fn worker_loop(shared: Arc<PoolShared>) {
        loop {
            let job = {
                let mut work = shared.work_mu.lock().expect("faction work_mu poisoned");
                while work.jobs.is_empty() && !work.shutdown {
                    work = shared.work_cv.wait(work).expect("faction work_cv poisoned");
                }
                match work.jobs.pop_front() {
                    Some(job) => job,
                    None => break,
                }
            };

            let snap = job.bases[job.index];
            let res = step_abstract_base(job.origin_tick, job.request_id, snap);

            let mut done = shared.done_mu.lock().expect("faction done_mu poisoned");
            done.results.push(res);
            done.in_flight = done.in_flight.saturating_sub(1);
            if done.in_flight == 0 {
                shared.done_cv.notify_all();
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_pool {
    use std::cell::RefCell;
    use std::sync::Arc;

    use super::{
        AbstractBaseSnapshot, AbstractBaseStepResult, sort_results_deterministic,
        step_abstract_base,
    };

    /// Deterministic inline fallback for single-threaded WASI guest targets.
    pub struct AsyncFactionPool {
        results: RefCell<Vec<AbstractBaseStepResult>>,
    }

    impl AsyncFactionPool {
        pub fn new(_worker_count: usize) -> Self {
            Self {
                results: RefCell::new(Vec::new()),
            }
        }

        pub const fn worker_count(&self) -> usize {
            1
        }

        pub fn in_flight_count(&self) -> usize {
            0
        }

        pub fn submit_batch(
            &self,
            origin_tick: u64,
            request_id: u64,
            bases: Arc<Vec<AbstractBaseSnapshot>>,
        ) {
            let mut out = self.results.borrow_mut();
            for &snap in bases.iter() {
                out.push(step_abstract_base(origin_tick, request_id, snap));
            }
        }

        pub fn drain_all_blocking(&self) -> Vec<AbstractBaseStepResult> {
            let mut results = std::mem::take(&mut *self.results.borrow_mut());
            sort_results_deterministic(&mut results);
            results
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native_pool::AsyncFactionPool;
#[cfg(target_arch = "wasm32")]
pub use wasm_pool::AsyncFactionPool;

impl Default for AsyncFactionPool {
    fn default() -> Self {
        Self::new(2)
    }
}

impl fmt::Debug for AsyncFactionPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AsyncFactionPool")
            .field("worker_count", &self.worker_count())
            .field("in_flight", &self.in_flight_count())
            .finish()
    }
}

//! Background-thread asynchronous copy-on-write (COW) autosave worker.
//!
//! The simulation thread hands off a cheaply captured [`SaveGameSnapshot`] (which shares
//! `Arc<VoxelChunk>` references with the live `VoxelGrid`) in `<1 ms` with zero disk I/O.
//! The dedicated worker thread encodes deterministically, computes SHA-256, and writes
//! atomically via `<path>.tmp` -> `rename`.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use super::SaveError;
use super::snapshot::SaveGameSnapshot;

/// Metadata reported upon completion of a background autosave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutosaveReceipt {
    pub path: PathBuf,
    pub tick: u64,
    pub bytes_written: usize,
    pub sha256: [u8; 32],
    pub elapsed_us: u64,
}

/// Error reported when a background autosave fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutosaveError {
    pub path: PathBuf,
    pub tick: u64,
    pub error: SaveError,
}

/// Completion result emitted by [`AsyncAutosaveWorker`].
pub type AutosaveOutcome = Result<AutosaveReceipt, AutosaveError>;

#[derive(Debug)]
struct AutosaveJob {
    snapshot: SaveGameSnapshot,
    path: PathBuf,
}

#[derive(Debug, Default)]
struct AutosaveSlot {
    /// Latest-wins pending job: if a newer autosave is requested while the worker is busy,
    /// it replaces any unstarted job so the simulation thread never stalls.
    pending: Option<AutosaveJob>,
    busy: bool,
    shutdown: bool,
}

/// Dedicated background thread handling non-blocking COW autosaves.
///
/// Dropping [`AsyncAutosaveWorker`] signals shutdown and joins the worker thread cleanly
/// so background threads are never leaked.
#[derive(Debug)]
pub struct AsyncAutosaveWorker {
    state: Arc<(Mutex<AutosaveSlot>, Condvar)>,
    results: Receiver<AutosaveOutcome>,
    handle: Option<JoinHandle<()>>,
}

impl Default for AsyncAutosaveWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl AsyncAutosaveWorker {
    /// Spawns the dedicated background autosave worker thread.
    pub fn new() -> Self {
        let state = Arc::new((Mutex::new(AutosaveSlot::default()), Condvar::new()));
        let (tx, rx) = mpsc::channel();
        let worker_state = Arc::clone(&state);

        let handle = thread::Builder::new()
            .name("chromaturm-autosave".to_string())
            .spawn(move || worker_loop(worker_state, tx))
            .expect("failed to spawn chromaturm-autosave worker thread");

        Self {
            state,
            results: rx,
            handle: Some(handle),
        }
    }

    /// Hands off a COW [`SaveGameSnapshot`] to the background worker with zero disk I/O
    /// on the calling (simulation) thread.
    ///
    /// Uses a latest-wins bounded slot: if an older unstarted job is still queued, it is
    /// replaced by this newer snapshot so the sim thread never blocks.
    pub fn request_autosave(&self, snapshot: SaveGameSnapshot, path: PathBuf) {
        let (lock, cvar) = &*self.state;
        let mut slot = lock.lock().expect("autosave mutex poisoned");
        slot.pending = Some(AutosaveJob { snapshot, path });
        cvar.notify_one();
    }

    /// Non-blocking poll for the next completed autosave outcome.
    pub fn poll_result(&self) -> Option<AutosaveOutcome> {
        self.results.try_recv().ok()
    }

    /// Drains all currently available autosave outcomes without blocking.
    pub fn drain_results(&self) -> Vec<AutosaveOutcome> {
        let mut out = Vec::new();
        while let Some(res) = self.poll_result() {
            out.push(res);
        }
        out
    }

    /// Returns `true` if a job is currently queued or being written on the background thread.
    pub fn is_busy(&self) -> bool {
        let (lock, _) = &*self.state;
        let slot = lock.lock().expect("autosave mutex poisoned");
        slot.busy || slot.pending.is_some()
    }

    /// Blocks until all currently queued/in-flight autosaves finish and returns their outcomes.
    /// Useful for clean application shutdown and deterministic tests.
    pub fn flush(&self) -> Vec<AutosaveOutcome> {
        let (lock, cvar) = &*self.state;
        let mut slot = lock.lock().expect("autosave mutex poisoned");
        while slot.busy || slot.pending.is_some() {
            slot = cvar.wait(slot).expect("autosave mutex poisoned");
        }
        drop(slot);
        self.drain_results()
    }
}

impl Drop for AsyncAutosaveWorker {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.state;
            if let Ok(mut slot) = lock.lock() {
                slot.shutdown = true;
                cvar.notify_all();
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn worker_loop(state: Arc<(Mutex<AutosaveSlot>, Condvar)>, tx: Sender<AutosaveOutcome>) {
    let (lock, cvar) = &*state;
    loop {
        let job = {
            let mut slot = lock.lock().expect("autosave mutex poisoned");
            while slot.pending.is_none() && !slot.shutdown {
                slot = cvar.wait(slot).expect("autosave mutex poisoned");
            }
            if let Some(job) = slot.pending.take() {
                slot.busy = true;
                job
            } else {
                // `shutdown == true` and no pending job remains.
                return;
            }
        };

        let start = Instant::now();
        let tick = job.snapshot.tick;
        let outcome = match job.snapshot.save_to_file(&job.path) {
            Ok((bytes_written, sha256)) => Ok(AutosaveReceipt {
                path: job.path,
                tick,
                bytes_written,
                sha256,
                elapsed_us: u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX),
            }),
            Err(error) => Err(AutosaveError {
                path: job.path,
                tick,
                error,
            }),
        };

        let _ = tx.send(outcome);

        {
            let mut slot = lock.lock().expect("autosave mutex poisoned");
            slot.busy = false;
            cvar.notify_all();
        }
    }
}

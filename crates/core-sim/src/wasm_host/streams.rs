use std::collections::BTreeSet;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::task::{Context, Poll};
use std::thread;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
use wasmtime::Engine;
use wasmtime::component::ResourceTable;
use wasmtime_wasi::cli::{IsTerminal, StdinStream, StdoutStream};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use super::{HostError, SliceResourceLimiter};

/// Deduplicating, 100%-safe string interner for dynamic WASM slice IDs and
/// Tier 4 contract interface IDs required as `&'static str` by the [`Slice`] trait.
pub(super) fn intern_static_str(s: &str) -> &'static str {
    static INTERNER: OnceLock<Mutex<BTreeSet<&'static str>>> = OnceLock::new();
    let set = INTERNER.get_or_init(|| Mutex::new(BTreeSet::new()));
    let mut guard = set.lock().expect("string interner lock");
    if let Some(&existing) = guard.get(s) {
        return existing;
    }
    let leaked: &'static str = Box::leak(s.to_owned().into_boxed_str());
    guard.insert(leaked);
    leaked
}

/// Background on-demand 1 ms epoch ticker for a Wasmtime [`Engine`].
///
/// Parks cleanly on a [`Condvar`] whenever zero guest calls are active (0% idle CPU)
/// and shuts down deterministically when dropped.
pub(super) struct EpochTicker {
    state: Arc<(Mutex<EpochTickerState>, Condvar)>,
    shutdown: Arc<AtomicBool>,
    handle: Mutex<Option<thread::JoinHandle<()>>>,
}

pub(super) struct EpochTickerState {
    active_calls: usize,
}

impl EpochTicker {
    pub(super) fn start(engine: Engine) -> Result<Arc<Self>, HostError> {
        let state = Arc::new((
            Mutex::new(EpochTickerState { active_calls: 0 }),
            Condvar::new(),
        ));
        let shutdown = Arc::new(AtomicBool::new(false));
        let state_bg = Arc::clone(&state);
        let shutdown_bg = Arc::clone(&shutdown);

        let handle = thread::Builder::new()
            .name("chromaturm-wasm-epoch".to_string())
            .spawn(move || {
                let (lock, cvar) = &*state_bg;
                let mut guard = match lock.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                while !shutdown_bg.load(Ordering::Relaxed) {
                    if guard.active_calls == 0 {
                        guard = match cvar.wait(guard) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                        continue;
                    }
                    let (next_guard, _) = match cvar.wait_timeout(guard, Duration::from_millis(1)) {
                        Ok(res) => res,
                        Err(_) => return,
                    };
                    guard = next_guard;
                    if !shutdown_bg.load(Ordering::Relaxed) && guard.active_calls > 0 {
                        engine.increment_epoch();
                    }
                }
            })
            .map_err(|err| HostError::InstantiationFailed {
                slice_id: "<epoch-ticker>".to_string(),
                reason: format!("failed to spawn Wasmtime epoch ticker thread: {err}"),
            })?;

        Ok(Arc::new(Self {
            state,
            shutdown,
            handle: Mutex::new(Some(handle)),
        }))
    }

    pub(super) fn begin_call(self: &Arc<Self>) -> EpochCallGuard {
        let (lock, cvar) = &*self.state;
        if let Ok(mut guard) = lock.lock() {
            guard.active_calls += 1;
            if guard.active_calls == 1 {
                cvar.notify_one();
            }
        }
        EpochCallGuard {
            ticker: Arc::clone(self),
        }
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.state.1.notify_all();
        if let Ok(mut guard) = self.handle.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

pub(super) struct EpochCallGuard {
    ticker: Arc<EpochTicker>,
}

impl Drop for EpochCallGuard {
    fn drop(&mut self) {
        let (lock, _) = &*self.ticker.state;
        if let Ok(mut guard) = lock.lock() {
            guard.active_calls = guard.active_calls.saturating_sub(1);
        }
    }
}

/// Shared in-memory duplex stream adapter implementing WASI `StdinStream` with
/// an explicit close handle so trapped guests immediately unblock pending host writes.
#[derive(Clone)]
pub(super) struct DuplexStdin {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl DuplexStdin {
    pub(super) fn new(stream: DuplexStream) -> (Self, DuplexCloser) {
        let inner = Arc::new(Mutex::new(Some(stream)));
        (
            Self {
                inner: Arc::clone(&inner),
            },
            DuplexCloser { inner },
        )
    }
}

impl IsTerminal for DuplexStdin {
    fn is_terminal(&self) -> bool {
        false
    }
}

struct SharedDuplexReader {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl AsyncRead for SharedDuplexReader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let Ok(mut guard) = self.inner.lock() else {
            return Poll::Ready(Ok(()));
        };
        let Some(stream) = guard.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        Pin::new(stream).poll_read(cx, buf)
    }
}

impl StdinStream for DuplexStdin {
    fn async_stream(&self) -> Box<dyn AsyncRead + Send + Sync> {
        Box::new(SharedDuplexReader {
            inner: Arc::clone(&self.inner),
        })
    }
}

/// Shared in-memory duplex stream adapter implementing WASI `StdoutStream` with
/// explicit host-side close handle so trapped guests never stall the RPC reader.
#[derive(Clone)]
pub(super) struct DuplexStdout {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl DuplexStdout {
    pub(super) fn new(stream: DuplexStream) -> (Self, DuplexCloser) {
        let inner = Arc::new(Mutex::new(Some(stream)));
        (
            Self {
                inner: Arc::clone(&inner),
            },
            DuplexCloser { inner },
        )
    }
}

pub(super) struct DuplexCloser {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl DuplexCloser {
    pub(super) fn close(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }
}

impl IsTerminal for DuplexStdout {
    fn is_terminal(&self) -> bool {
        false
    }
}

struct SharedDuplexWriter {
    inner: Arc<Mutex<Option<DuplexStream>>>,
}

impl AsyncWrite for SharedDuplexWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let Ok(mut guard) = self.inner.lock() else {
            return Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "stdout pipe closed",
            )));
        };
        let Some(stream) = guard.as_mut() else {
            return Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "stdout pipe closed",
            )));
        };
        Pin::new(stream).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let Ok(mut guard) = self.inner.lock() else {
            return Poll::Ready(Ok(()));
        };
        let Some(stream) = guard.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        Pin::new(stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let Ok(mut guard) = self.inner.lock() else {
            return Poll::Ready(Ok(()));
        };
        let Some(stream) = guard.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        Pin::new(stream).poll_shutdown(cx)
    }
}

impl StdoutStream for DuplexStdout {
    fn async_stream(&self) -> Box<dyn AsyncWrite + Send + Sync> {
        Box::new(SharedDuplexWriter {
            inner: Arc::clone(&self.inner),
        })
    }
}

/// Per-store host state attaching [`WasiCtx`], [`ResourceTable`], and [`SliceResourceLimiter`].
pub(super) struct WasmSliceStoreData {
    pub(super) wasi: WasiCtx,
    pub(super) table: ResourceTable,
    pub(super) limiter: SliceResourceLimiter,
}

impl WasiView for WasmSliceStoreData {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

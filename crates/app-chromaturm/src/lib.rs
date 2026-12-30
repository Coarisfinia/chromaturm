//! Chromaturm thin binary composition root (`app-chromaturm`).
//!
//! Sole workspace crate that wires `core-sim` (`chromaturm-core`), `core-shell`
//! (`chromaturm-shell`), shared `lib-*` descriptors, and the native dev-mode
//! vertical slice catalog (until dynamic WASI `.wasm` loading replaces static
//! dev wiring).

pub mod catalog;
mod catalog_prefabs;
pub mod scene;

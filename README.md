# Chromaturm

A vertical, neon-lit cyberpunk colony sim — *The Sims* meets *RimWorld* and *Stonehearth* — written in 100% Pure Rust (`wgpu` + `winit` + `egui`) with a thin core, central typed event bus, and uniform WASI 0.3 (`wasm32-wasip3`) vertical slices.

## Documentation

- [Architecture Brainstorm](docs/architecture.md)

## Local Development

All shared libraries (`lib-*`), core engine/shell crates (`core-*`), uniform vertical slices (`slice-*`, compiled to `wasm32-wasip3`), and the thin composition root (`app-chromaturm`) live cleanly under `crates/` with test-enforced hard dependency boundaries.

See [docs/architecture.md](docs/architecture.md) for the workspace layout and multi-step execution plan.

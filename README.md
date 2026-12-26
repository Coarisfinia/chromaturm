# Chromaturm

A vertical, neon-lit cyberpunk colony sim — *The Sims* meets *RimWorld* and *Stonehearth* — written in 100% Pure Rust (`wgpu` + `winit` + `egui`) with a thin core, central typed event bus, and uniform WASI 0.3 (`wasm32-wasip3`) vertical slices.

## Documentation

- [Architecture Brainstorm](docs/architecture.md)

## Local Development

All reusable host packages (`package-*`) and uniform vertical slices (`slice-*`, compiled to `wasm32-wasip3`) live cleanly under `crates/` and are loaded at runtime through the same Wasmtime host boundary.

See [docs/architecture.md](docs/architecture.md) for the workspace layout and multi-step execution plan.

# Chromaturm

A vertical, neon-lit cyberpunk colony sim — *The Sims* meets *RimWorld* and *Stonehearth* — written in 100% Pure Rust (`wgpu` + `winit` + `egui`) with a thin core, central typed event bus, and uniform WASI 0.3 (`wasm32-wasip3`) vertical slices.

## Documentation

- [Architecture Brainstorm](docs/architecture.md)

## Local Development

All features (movement, needs, voxel building, cyberware, weather, etc.) live as uniform vertical slices compiled to `wasm32-wasip3` under `slices/` and loaded through the same Wasmtime host boundary.

See [docs/architecture.md](docs/architecture.md) for the workspace layout and multi-step execution plan.

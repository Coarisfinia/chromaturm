# Chromaturm

A vertical 2.5D, neon-lit cyberpunk colony sim — *The Sims* meets *RimWorld* and *Fallout Shelter* — written in 100% Pure Rust (`unsafe_code = "forbid"`, `wgpu` + `winit` + `egui`) with a headless deterministic Thin Core, central typed event bus, and uniform WASI 0.3 (`wasm32-wasip3`) vertical slices.

![Chromaturm 2.5D vertical cyberpunk tower — stat-driven procedural pawns with OLED holo-faceplates, visible background transport layer, hierarchical anatomy HUD & Approach B stats](docs/screenshots/chromaturm-latest.png)

## Documentation

- [Architecture & Design](docs/architecture.md)
- [Roadmap & Issues (SSOT)](https://github.com/Coarisfinia/chromaturm/issues)

## Local Development

All shared libraries (`lib-*`), core engine/shell crates (`core-*`), uniform vertical slices (`slice-*`, compiled to `wasm32-wasip3`), the tooling CLI (`app-cli`), and the thin composition root (`app-chromaturm`) live cleanly under `crates/` with test-enforced hard dependency boundaries and a 500-LOC per-file hygiene cap.

See [docs/architecture.md](docs/architecture.md) for the workspace layout and architecture.

### Running the demo

Install the guest target once with `rustup target add wasm32-wasip3`. Run
`cargo run --locked -p app-chromaturm -- --backend wgpu --tower-25d --acid-rain --width 1920 --height 1152 --screenshot docs/screenshots/chromaturm-latest.png`
for a headless capture. The first launch builds the workspace guests and compiles
them with Wasmtime. Subsequent launches reuse Cargo and Wasmtime caches.

Set `CHROMATURM_SLICES` to a staged `slices/` directory to use packaged
components without invoking Cargo. Workspace discovery orders manifests by
`mount_order` and then by ID. The compact rooftop and stress scenes select
providers using the `compact` and `compact_weather` manifest flags.

Run `cargo run --locked -p app-cli -- check-all` to check the workspace.
The `check-no-slice-lists` suite rejects concrete component references in hosts
and hardcoded component lists throughout production Rust.

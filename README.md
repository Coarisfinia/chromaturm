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

In the apartment, gold rings appear when a guard calls for help.
A nearby operator automatically tries to stop the call. A blue arc shows
the connection. Right-click a camera to blind it or send a false feed.
Right-click a captured guard to see the odds of tapping the link, sending
a false distress call, or disabling the transmitter. A room can block
calls with copper mesh or a powered jammer.

Choose **English** or **Deutsch** in the tower HUD to switch languages.
Set `CHROMATURM_LOCALE=de` for a German capture. The language pack covers
the top bar, panel titles, door controls, and selected section headings.
Other text remains in English.

Set `CHROMATURM_SLICES` to a staged `slices/` directory to use packaged
components without invoking Cargo. Workspace discovery orders manifests by
`mount_order` and then by ID. The compact rooftop and stress scenes select
providers using the `compact` and `compact_weather` manifest flags.

Run `cargo run --locked -p app-cli -- check-all` to check the workspace.
The `check-i18n` suite validates locale files and compares named arguments
with their English definitions.
The `check-no-slice-lists` suite rejects concrete component references in hosts
and hardcoded component lists throughout production Rust.

### Synthetic city benchmark

Run from the workspace with the guest target installed and `CHROMATURM_SLICES` unset.

```sh
cargo run --locked --release -p app-chromaturm -- --stress-city --backend wgpu --auto-close-frames 11 --screenshot /tmp/chromaturm-city.png
```

The headless run mounts every workspace component, fills the remaining slots to
500 with independent instances of one WASI probe, and stages 20 data-only
packages. The probes receive tick events and update private typed counters.
One projects a live HUD panel. The simulation moves 300 pawns through 100
multi-story blocks with 300 props and edits 1,000 voxels every tenth tick.

After initialization, the CLI measures 100 simulation ticks.
It reports mean fuel use per tick, peak fuel use per tick, and linear memory across all guests.
It also reports individual dirty chunk mesh times and turnaround
for batches of 300 paths and 300 abstract faction bases. Linear memory is
logical guest allocation and excludes JIT code and other host allocations.
Frame timing includes encoding and synchronous frame transfers to the CPU, with the first frame
excluded when multiple frames are requested. Use `--backend software` for CPU
rendering. The benchmark exits with an error on an incomplete workload or
budget overrun. Normal gameplay limits are unchanged.

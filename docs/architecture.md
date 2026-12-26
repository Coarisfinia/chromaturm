# Chromaturm — Architecture Brainstorm

**Vibe:** *The Sims* meets *RimWorld* and *Stonehearth* in a vertical, neon-lit cyberpunk world.
**Targets:** Windows, Linux, macOS (100% Pure Rust).
**Core Mandate:** Thin wrapper (`wgpu` + `winit` + `egui`), thin core, central event bus, **everything is a vertical slice** (one uniform way for all—zero distinction between built-in features and user-created slices), **zero scripting languages**, and **100% type safety**.

---

## 1. The Vibe & Gameplay Pillars

* **The Sims (Micro / Domesticity):** Pawns ("Tenants" or "Runners") have granular personal needs (caffeine, bandwidth, sleep, social, street cred), messy interpersonal drama, and care deeply about their apartment decor and comfort.
* **RimWorld (Systemic Drama):** A **City Director** (e.g., *Megacorp Auditor*, *Blackout*, *Street Prophet*) drives emergent stories—corporate shakedowns, cyberpsychosis, black-market chrome harvesting, and faction beefs.
* **Stonehearth (Tactile Vertical Building):** Voxel/modular block construction. Stack neon-lit shipping containers, rooftop ramen stalls, server farms, and catwalks into a vertical enclave with clear, readable job trees (Scavenger $\rightarrow$ Ripperdoc, Script Kiddie $\rightarrow$ Netrunner).

---

## 2. High-Level Architecture: Thin Wrapper, Thin Core, Uniform Slices

```text
+-------------------------------------------------------------------+
|  THIN WRAPPER (shell / app)                                       |
|  winit (Window/Input) + wgpu (Hybrid PBR/Voxel Renderer) + egui   |
|  - Translates OS/UI input -> Typed Core Commands                  |
|  - Consumes typed RenderDelta stream & interpolates frames        |
|  - Runs async deterministic Asset Baker (.glb -> Voxel LOD cache) |
+---------------------------------+---------------------------------+
                                  |
                                  v
+-------------------------------------------------------------------+
|  THIN CORE (core)                                                 |
|  - Deterministic Fixed-Timestep Loop (sim_tick @ 20-30 Hz)        |
|  - Entity Registry (Generational EntityIds)                       |
|  - Strictly Typed Central Event Bus (Tick-Batched)                |
|  - Strictly Typed Core Tables (Spatial, Voxel Grid, Renderables)  |
|  - Capability Broker & Slice Lifecycle Manager (Wasmtime Host)    |
+---------------------------------+---------------------------------+
                                  | (Uniform WASI 0.3 / WIT Boundary)
         +------------------------+------------------------+
         v                        v                        v
+-----------------+      +-----------------+      +-----------------+
| slice_needs     |      | slice_cyberware |      | slice_acid_rain |
+-----------------+      +-----------------+      +-----------------+
```

* **Zero Rendering in Core:** The core has no GPU or OS windowing dependencies. It can run headless for automated balance testing, benchmarking, CI, or dedicated servers on Win/Linux/Mac.
* **One Way For All:** There is no concept of "base game features" vs. "mods," and no dual-target native/WASM split. Every feature—movement, needs, voxel building, cyberware, acid rain—is a uniform Slice loaded from `/slices` through the exact same pipeline.

---

## 3. Achieving 100% Type Safety Across the Slice Boundary

To avoid untyped blackboards (`HashMap<String, Vec<u8>>` or `serde_json::Value`) while keeping slices completely modular and hackable, state and messaging are split into four strictly typed tiers:

### Tier 1: Core Schema (WIT-Defined)
The `core` crate defines its foundational types in **WIT (WebAssembly Interface Types)**, which compiles down to 100% strongly typed Rust structs and enums.
* **Core Tables:** Owned by the Core (e.g., `EntityId`, `VoxelPos`, `Transform`, `RenderMeshId`).
* **Core Events & Commands:** Strict Rust `enum`s (WIT `variant`s). No stringly-typed event names.

### Tier 2: Slice-Owned Internal State
Each slice owns its own strongly typed Rust data structures internally (e.g., `slice_needs` owns `HashMap<EntityId, NeedsProfile>`).
* The Core never needs to know the internal schema of a slice.
* Slices implement `save() -> Snapshot` and `load(Snapshot)` using strictly typed, versioned structs (e.g., via `postcard` or `bincode` with schema version headers).

### Tier 3: Strictly Typed KV-Store (For Shared Persistence & Queries)
Where a centralized KV-store is useful (such as unified save files, undo/redo history, or cross-slice read-only state), it is exposed via **Typed Keys** rather than raw strings:

```rust
// A key carries its exact Value type at compile time
pub struct TypedKey<V> {
    pub namespace: &'static str,
    pub id: u64,
    pub schema_hash: u64, // Compile-time hash of V's layout
    _marker: PhantomData<V>,
}

// Impossible to read or write the wrong type
pub trait TypedStore {
    fn get<V: SchemaTyped>(&self, key: TypedKey<V>) -> Option<V>;
    fn set<V: SchemaTyped>(&mut self, key: TypedKey<V>, value: V);
}
```
At runtime across the WASM boundary, the `schema_hash` guarantees that even if two slices accidentally pick the same ID, the core rejects any type mismatch immediately instead of silently corrupting data.

### Tier 4: Slice-to-Slice Typed Contracts
If `slice_acid_rain` wants to react to events from `slice_cyberware` (e.g., `ImplantShortCircuited`), it does **not** listen to an untyped string topic. Instead:
1. `slice_cyberware` publishes a tiny, dependency-free **`cyberware-api.wit`** containing its public event/data types.
2. `slice_acid_rain` imports `cyberware-api.wit` at compile time.
3. The Central Event Bus routes `cyberware::Event` batches directly to any slice that declared a typed subscription to that interface.

---

## 4. The Central Event Bus & Tick Batching

To keep the WASM boundary fast without chatty FFI overhead, the event bus uses **Tick Batching**:

1. **Collect:** Core gathers all typed events emitted during Tick $N$.
2. **Route & Batch:** Core filters events by each slice's typed subscriptions and passes a single contiguous buffer per tick:
   ```rust
   fn on_tick(&mut self, tick: u64, events: &[CoreEvent]) -> Vec<CoreCommand>;
   ```
3. **Process:** Each slice processes its entire batch internally at near-native speed and returns a batch of typed `CoreCommand`s and new events.
4. **Apply Deterministically:** Core applies commands in deterministic load order and queues new events for Tick $N+1$.

**Result:** Instead of 10,000 boundary crossings per tick, you pay for **1 crossing per active slice per tick**.

---

## 5. Rendering & UI Architecture (`wgpu` + `winit` + `egui`)

Designed to hit locked 144+ FPS with **100+ multi-story voxel buildings, 200+ colonists, 300+ furniture props, and dense neon lighting**—combining **tactical voxel clarity zoomed out** with **expressive, agent-friendly Stylized PBR zoomed in**.

### A. Decoupled Sync: The Typed `RenderDelta` Stream
* **Simulation (Thin Core):** Runs at a fixed tick (20–30 Hz). At the end of each tick, it emits a strictly typed `RenderDelta` buffer containing only what changed: dirty voxel chunk coordinates, updated entity transforms, animation/expression IDs, and light deltas.
* **Renderer (`wgpu` Shell):** Runs uncapped (60–144+ FPS), consumes `RenderDelta`, updates GPU buffers, and smoothly interpolates colonist transforms between Tick $N-1$ and Tick $N$. Zero lock contention.

### B. Dual-Scale Visual Pipeline & Diegetic Zoom Transition
* **Zoomed Out (Tactical Netrunner View):** Crisp, color-coded voxel silhouettes for buildings, props, and pawns with clean architectural massing and data overlays (heatmaps, power grids, mood icons). Pure *RimWorld* / *Stonehearth* readability.
* **Zoomed In (Live Optical Feed):** Crossing the zoom threshold triggers a fast, diegetic cyberpunk transition (subtle scanline / chromatic-aberration iris wipe) into smooth Stylized PBR characters, detailed props, and wet neon interiors—nailing the *Sims* domestic vibe without an uncanny LOD pop.

### C. Voxel Buildings (100+ Structures): Binary Greedy Meshing + Triplanar PBR
* **Chunking & Async Meshing:** World is partitioned into `32×32×32` chunks. Background worker threads run **Binary Greedy Meshing** in microseconds on dirty chunks.
* **Tight Vertex Packing & GPU Megabuffer:** Pack voxel vertices into **4–8 bytes** (local XYZ, normal, AO, material index) and sub-allocate into a single arena-managed GPU megabuffer drawn in **1–2 draw calls** via `multi_draw_indirect` + compute-shader frustum culling.
* **Triplanar PBR & Beveled Normals (Up Close):** To prevent style clash with smooth pawns when zoomed in, voxel surfaces are shaded via **Triplanar PBR materials** (wet concrete, brushed steel, neon grates, tiled walls) with world-space grime, **GTAO**, and cheap shader-level edge beveling to soften 90° corners.
* **Instant Floor Cutaways:** Pass a `cutaway_y` uniform to the shader and discard fragments (or cull indirect draw commands) above the active floor level. Zero CPU remeshing.

### D. Colonists (200+): 1 Shared Rig + 2D Expressive Face Atlases
* **Single Master Humanoid Rig:** Every colonist shares one stylized rig and shared animation library driven via GPU-instanced compute skinning / Vertex Animation Textures (VAT).
* **Modular `.glb` Attachments:** Cyberarms, trenchcoats, visors, and hairstyles are `.glb` pieces snapped to bone sockets.
* **2D Decal Face Atlases:** Instead of complex 50-bone facial rigs, project a crisp 2D eye/brow/mouth texture atlas onto the stylized head. Swapping expressions (`annoyed`, `caffeinated`, `cyberpsychosis_twitch`) is a single integer UV offset driven directly by `slice_needs` events.

### E. Furniture & Props (300+): Palette-Mapped PBR (Zero UV Hell)
* **Material Palette Workflow:** Props are clean, beveled `.glb` meshes using flat material IDs or a tiny 16×16 color/roughness/metallic/emissive lookup texture—eliminating manual UV unwrapping and making procedural/agent-generated assets effortless.
* **GPU Instancing:** Shared mesh buffer rendered via `draw_indexed_indirect`.

### F. Deterministic Async Local Asset Baker (`.glb` $\rightarrow$ Voxel LOD)
* **Single Source of Truth:** Slices ship only their stylized `.glb` assets in `/slices/<id>/assets/`.
* **Background Baking:** When the slice watcher detects a new/updated slice (in parallel with Wasmtime compilation), a deterministic Rust Asset Baker voxelizes each `.glb` (surface voxelization + dominant PBR albedo/emissive sampling $\rightarrow$ binary greedy mesh) and caches the tiny zoomed-out voxel LOD on disk keyed by the asset's SHA-256 hash.
* **Low Barrier to Entry:** If a slice author only provides a quick voxel model and no `.glb`, the renderer uses it at both zoom levels with triplanar/beveled PBR shading up close.

### G. Cyberpunk Lighting Pipeline
* **Voxel RGB Light Propagation:** Fast flood-fill RGB lightmaps per chunk provide true colored neon bounce light through alleys and apartment windows at near-zero GPU cost.
* **Clustered Forward+:** Frustum-clustered lighting for dozens/hundreds of dynamic point and spot lights (flickering holograms, streetlamps, welding sparks).
* **Post-Processing:** GTAO, HDR tone mapping, and multi-pass bloom in `wgpu` for the signature neon glow.

### H. UI Layer (`egui`)
* Integrated directly into the `winit` + `wgpu` render pass (`egui-wgpu` + `egui-winit`).
* Reads immutable UI snapshots from Core and dispatches typed `CoreCommand`s back onto the event bus (build designations, job assignments, cutaway floor controls, slice permission modals).

---

## 6. Uniform Cross-Platform Delivery: WASI 0.3 (`wasm32-wasip3`)

Because Rust lacks a stable native ABI, shipping `.dll`/`.so`/`.dylib` plugins forces a 3-OS build matrix and removes sandboxing. Instead, we standardize on **one cutting-edge path for all slices**:

* **WASI 0.3 Components (`wasm32-wasip3` + Wasmtime 46+):**
  * Every slice compiles via `cargo build --target wasm32-wasip3` into a single `slice.wasm` binary.
  * Runs identically on Windows, Linux, and macOS, sandboxed by default with near-native Cranelift JIT performance.
  * Unlocks native WIT async/streams (and cooperative multi-threading as WASI 0.3.x matures) for heavy slices like pathfinding or AI planning.
* **Data-Only Slices:**
  * A slice that only adds new cyberpunk furniture, ramen recipes, or voxel palettes doesn't need a `slice.wasm`—just a `manifest.toml` and strictly typed `.ron`/`.glb` assets validated against the schema at load time.

---

## 7. Slice Permissions, Live Hot-Loading & Graceful Fallbacks

Because every slice is a sandboxed WASI 0.3 component, the Thin Core acts as a strict **Capability Broker**—enforcing permissions at the host boundary with zero trust in guest binaries.

### A. WASI 0.3 Capability Model
Each slice declares its requested capabilities in `manifest.toml`. Wasmtime constructs a scoped `WasiCtx` per slice granting only approved capabilities:
* **`fs:isolated` (Implicit / Auto-granted):** Every slice receives its own sandboxed directory for local config/cache. No user prompt required.
* **`network:domains([...])`:** Host-side allowlist permitting outbound connections only to specific domains/ports.
* **`network:full`:** Unrestricted outbound sockets.
* **`fs:read(path)` / `fs:write(path)`:** Explicit host directory access (e.g., exporting screenshots or reading custom audio).
* **`host:privileged_events`:** Access to sensitive lifecycle hooks (e.g., raw input streams, save-file inspection, or cross-slice telemetry).

### B. Live Detection & Risk-Tiered Confirmation UI
A background file watcher (`notify`) monitors `/slices` even mid-game. When new, modified, or removed slices are detected, the UI displays a **Slice Changes Modal** showing all permissions and diffs. To prevent "muscle-memory OK" security leaks, toggles follow **Risk-Tiered Defaults**:

| Slice State | UI Toggle Default | Behavior |
| :--- | :--- | :--- |
| **New, zero extra permissions** (pure gameplay/content) | **ON** (pre-checked) | One-click OK, zero friction. |
| **Updated binary, identical permissions** (SHA-256 changed) | **Preserves prior state** | Displays *"Updated (no new permissions)"* badge. |
| **New or updated WITH capabilities** (network, host FS, privileged) | **OFF** (unchecked) | Highlighted with a permission diff; user must explicitly opt in. |

### C. Async Compilation & Tick-Barrier Mounting
To keep the `wgpu` render loop stutter-free while preserving deterministic simulation state:
1. **Persist:** When the user clicks **OK**, approved permissions and binary SHA-256 hashes are written to `slices_lock.toml`.
2. **Compile & Bake Async:** Background worker threads compile new/updated `.wasm` modules via Wasmtime (Cranelift), instantiate scoped `WasiCtx` instances, and run the Local Asset Baker on any new `.glb` files off the main thread.
3. **Mount at Tick Barrier:** At the exact boundary between Tick $N$ and Tick $N+1$, the Thin Core atomically swaps the active slice registry, runs `on_load()` / fallback sweeps, and resumes. Zero mid-tick race conditions.

### D. Graceful Slice Removal: Core Primitive Floor & Typed Fallback Chains
To preserve **"one way for all"** (no hardcoded "base game" slice), missing elements are resolved through a **Core Primitive Floor + Ordered Fallback Chain** rather than a single base-game reference:

1. **The Core Primitive Floor:** The Thin Core defines a tiny, immutable set of structural fallback primitives so the world remains valid and renderable even if *zero* content slices are loaded:
   * `core:voxel_solid` (generic collision block)
   * `core:prop_static` (generic 1x1x1 placeholder object)
   * `core:item_generic` (generic scrap item)
   * `core:actor_pawn` (generic unarmed humanoid)
2. **Ordered Fallback Chains:** Every registered element declares a strictly typed, ordered fallback list—preferring semantic equivalents, then typed trait tags, and finally the guaranteed Core floor:
   ```toml
   # Registered by slice_zombies
   id = "slice_zombies:zombie"
   fallbacks = [
     "slice_raiders:raider",   # 1. Specific slice element (if loaded)
     "tag:hostile_humanoid",   # 2. Any loaded element implementing this typed tag
     "core:actor_pawn"         # 3. Guaranteed Core floor (compiler-enforced)
   ]
   ```
   *(Similarly: `uzi` $\rightarrow$ `slice_weapons:handgun` $\rightarrow$ `tag:ranged_1h` $\rightarrow$ `core:item_generic`; `cyber_chair` $\rightarrow$ `slice_furniture:armchair` $\rightarrow$ `tag:seat_1x1` $\rightarrow$ `core:prop_static`.)*
3. **Non-Destructive Tombstoning:** When a slice is removed, the Slice Changes Modal displays a warning listing affected elements and their resolved fallbacks. In the save data, the original ID (`slice_zombies:zombie`) and its serialized slice-private blob are preserved in a **dormant tombstone** on the entity while the live simulation projects it as its resolved fallback (`raider`). If the slice is restored later, the original entities return intact. An explicit **"Permanently convert / purge missing data"** button lets players strip tombstones intentionally.

---

## 8. Workspace & Runtime Layout

Every slice is an independent package that compiles into the exact same runtime folder structure:

```text
# Development Workspace
chromaturm/
├── Cargo.toml                        # Workspace root
├── README.md
├── docs/
│   └── architecture.md
└── crates/                           # All workspace packages & uniform slices
    ├── package-core/                 # Thin Core: tick loop, typed bus, entity/voxel tables, Wasmtime host
    ├── package-shell/                # Thin Wrapper: winit + wgpu Hybrid PBR/Voxel renderer + Asset Baker + egui
    ├── package-slice-sdk/            # Ergonomic Rust macros, TypedKey helpers & WIT protocol
    │   └── wit/
    │       └── core-protocol.wit     # Single source of truth for Core types & bus
    ├── slice-movement/               # Uniform slice (built to wasm32-wasip3)
    ├── slice-needs/                  # Uniform slice (built to wasm32-wasip3)
    ├── slice-voxel-build/            # Uniform slice (built to wasm32-wasip3)
    └── slice-faulty-vending/         # Uniform slice (built to wasm32-wasip3)

# Runtime Distribution (Win / Linux / Mac)
chromaturm-app/
├── chromaturm(.exe)            # Thin Wrapper (wgpu/winit/egui) + Thin Core
├── slices_lock.toml            # Persisted slice approvals, permissions & SHA-256 hashes
├── cache/                      # Deterministic SHA-256 keyed auto-baked voxel LODs
└── slices/                     # All slices live here, loaded identically
    ├── slice-movement/
    │   ├── manifest.toml
    │   └── slice.wasm
    ├── slice-needs/
    │   ├── manifest.toml
    │   └── slice.wasm
    ├── slice-voxel-build/
    │   ├── manifest.toml
    │   └── slice.wasm
    └── slice-acid-rain/        # Dropped in by a player; indistinguishable from the rest
        ├── manifest.toml
        ├── slice.wasm
        └── assets/
```

---

## 9. Multi-Step Execution Plan

We will build the smallest possible runnable executable first, then benchmark real workloads to validate our architecture and lock in the path forward.

### Step 1: The Contract & Headless Thin Core
* **Goal:** A compiling, headless Rust simulation that loads and ticks `wasm32-wasip3` slices.
* **Deliverables:**
  * Draft `crates/package-slice-sdk/wit/core-protocol.wit` (Core events, commands, `EntityId`, `VoxelPos`, `Transform`, `TypedKey`, Core Primitive Floor).
  * Implement `crates/package-core`: fixed-timestep tick loop, entity registry, chunked `32×32×32` voxel grid, tick-batched event bus, Wasmtime 46+ WASI 0.3 host with capability broker, and `slices_lock.toml` persistence.
  * Implement `crates/package-slice-sdk` with ergonomic traits, fallback chain declarations, and `TypedKey<V>` schema-hashing macros.
  * Verify with a headless CLI test that loads two dummy `.wasm` slices and exchanges typed events across ticks.

### Step 2: The Thin Wrapper (`wgpu` + `winit` + `egui`)
* **Goal:** A window rendering the Core's `RenderDelta` stream at 60–144+ FPS with the dual-scale visual pipeline.
* **Deliverables:**
  * Set up `winit` windowing, `wgpu` device/surface, and `egui` overlay (including the Slice Changes & Permissions Modal).
  * Implement the decoupled `RenderDelta` channel between Core (20–30 Hz) and Shell (uncapped FPS) with transform interpolation.
  * Build the initial voxel chunk mesher (binary greedy meshing + triplanar PBR shader) and camera + `cutaway_y` floor slider in `egui`.
  * Build the GPU-instanced Stylized PBR pipeline (palette-mapped `.glb` props, 1 shared colonist rig + 2D face atlas) and the async Local Asset Baker for zoomed-out voxel LODs + optical-feed zoom transition.

### Step 3: Vertical Slice Zero (First Runnable Executable)
* **Goal:** A playable, cross-platform executable proving the entire end-to-end loop—including live slice hot-loading, asset baking, and fallback resolution.
* **Deliverables:**
  * **Scene:** One cyberpunk rooftop apartment (`32×32×32` chunk) with 2 pawns, 3 needs (Hunger, Sleep, Entertainment), and 3 palette-mapped `.glb` props (Bed, Synth-Noodle Vending Machine, Neon TV).
  * **Four Identical WASM Slices in `/slices`:**
    1. `slice-voxel-build`
    2. `slice-movement`
    3. `slice-needs`
    4. `slice-faulty-vending` (Subscribes to `CoreEvent::ItemDispensed`, rolls a 10% chance, emits `CoreCommand::ModifyNeed { pawn, need: Mood, delta: -20 }` + `CoreEvent::SparkEffect` + swaps pawn 2D face atlas to `annoyed`).
  * Confirm identical execution on Windows, Linux, and macOS, and test dropping/removing a slice mid-game via the async tick-barrier loader.

### Step 4: Benchmarking & Architectural Validation
* **Goal:** Replace assumptions with hard numbers before scaling up gameplay features.
* **Stress-Test Harness:** Generate a synthetic city inside the runnable executable with **100+ multi-story voxel buildings, 200+ active colonists, 300+ furniture props, and 100+ dynamic neon lights**.
* **Benchmarks to Run:**
  1. **Slice Boundary & Bus Throughput:** Measure `sim_tick` latency with 10+ active `wasm32-wasip3` slices processing thousands of batched events per tick. Compare against a native baseline (and evaluate whether `stabby` or batch-layout tuning is ever warranted).
  2. **Voxel Meshing & Dual-Scale Rendering:** Measure chunk remesh times under heavy simultaneous building/destruction, Local Asset Baker throughput, and GPU frame times at both Tactical Voxel zoom and Stylized PBR close-up zoom.
  3. **Lighting & Post-Processing:** Profile Voxel RGB light propagation vs. Clustered Forward+ + GTAO + HDR bloom to lock in the target lighting budget.
* **Decision Gate:** Use the benchmark data to finalize buffer layouts, chunk sizes, tick rates, and threading strategy.

### Step 5: Vertical Expansion & Core Gameplay
* **Goal:** Build out the full *Sims* × *RimWorld* × *Stonehearth* cyberpunk experience as modular slices.
* **Deliverables:**
  * Core gameplay slices: `slice-cyberware`, `slice-social`, `slice-economy`, `slice-jobs`, `slice-city-director`.
  * Deterministic save/load pipeline (Core tables + `TypedStore` + slice snapshots + dormant tombstones).
  * Slice-to-slice WIT contract registry and hot-reload workflow for rapid iteration.

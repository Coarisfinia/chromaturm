# Chromaturm — Architecture Brainstorm

**Vibe:** *The Sims* meets *RimWorld* and *Stonehearth* in a vertical, neon-lit cyberpunk world.
**Targets:** Windows, Linux, macOS (100% Pure Rust).
**Core Mandate:** Thin wrapper (`wgpu` + `winit` + `egui`), thin core, central event bus, **everything is a vertical slice** (one uniform way for all—zero distinction between built-in features and user-created slices), **zero scripting languages**, and **100% type safety**.

---

## 1. The Vibe & Gameplay Pillars

* **The Sims (Micro / Domesticity):** Pawns ("Tenants" or "Runners") have granular personal needs (caffeine, mood, thirst, sleep, social, street cred), messy interpersonal drama, and care deeply about their apartment decor and comfort.
* **RimWorld (Systemic Drama):** A **City Director** (e.g., *Megacorp Auditor*, *Blackout*, *Street Prophet*) drives emergent stories—corporate shakedowns, cyberpsychosis, black-market chrome harvesting, and faction beefs.
* **Stonehearth / Fallout Shelter (Tactile 2.5D Vertical Building):** Voxel/modular block construction viewed in a 2.5D side-view cross-section. Stack neon-lit shipping containers, rooftop ramen stalls, server farms, and catwalks into a vertical tower with clear, readable job trees (Scavenger $\rightarrow$ Ripperdoc, Script Kiddie $\rightarrow$ Netrunner).
* **3-Stat Baseline & Tradeoff Triangle (`Bandwidth` · `Tempo` · `Stability`):** Every pawn's core baseline is dictated by exactly three strictly typed stats (`StatKey<S>` in `lib-stat-contract`, owned by `slice-stat-baseline`, base range **`0–30`**, default **`15`**; **`30+`** is reachable through advanced/late-game strategies and ceiling-raising modifiers via `StatModifier::max_delta`):
  * **`Bandwidth`** — cognitive/neural/tech/social throughput
  * **`Tempo`** — physical pace, reflexes, work & movement cadence
  * **`Stability`** — mental & physical resilience against stress, acid rain, withdrawal, and cyberpsychosis
  * **Core Tradeoff Principle:** Many gameplay features, augments, and consumables that boost one baseline stat lower one or more others (e.g., canned coffee grants `+4 Tempo` at the cost of `-3 Stability`; nanomesh grants `+5 Stability` & health regen at the cost of `-3 Bandwidth`). All other stats—needs, health, injuries, cyber-augments, and toggleable addictions—are plug-in slices registered against the domain-agnostic `slice-pawn-stats` ledger.
  * **Transparent Cross-Stat Influences & `(?)` Docs Popover:** Stats influencing each other are actively encouraged and always transparent to the player. Every stat in the UI displays a circular **`?`** button next to it that opens a live docs popover populated directly from registered slice metadata and active modifiers—showing what the stat governs, its base vs. effective ceiling (including `30+` ceiling-raisers), every active source/tradeoff currently pushing it up or down, and which mounted slices/stats influence or depend on it (zero hardcoded stale wiki text).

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

### Tier 1: Core Schema & Read-Only World Queries (WIT-Defined)
The `lib-slice-sdk` crate defines foundational types in **WIT (WebAssembly Interface Types)**, compiling down to 100% strongly typed Rust structs and enums:
* **Core Tables (Domain-Agnostic):** Owned by `core-sim` (`EntityId`, `VoxelPos`, `Transform`, `RenderMeshId`, typed element tags, atomic resource reservations, and prioritized expression slots with `(priority, ttl_ticks, source_slice)`). Gameplay-specific stats like needs belong to `slice-needs` (Tier 2/3) rather than duplicating state in Core.
* **Read-Only `world-query` Host Interface:** Slices query authoritative Core state directly (`get_voxel`, `column_top_y`, `entity_transform`, `entity_has_tag`, `entities_with_tag`, `entities_in_radius`) plus host-accelerated spatial/pathfinding services (`find_path`) and atomic exclusive resource leases (`try_reserve(target, claimant, ttl_ticks) -> bool`). Slices never shadow Core's voxel grid or use substring hacks on element IDs, so mid-game hot-mounted slices immediately see the live world.
* **Core Events & Commands:** Strict Rust `enum`s (WIT `variant`s). No stringly-typed event names.

### Tier 2: Slice-Owned Internal State
Each slice owns its own strongly typed Rust data structures internally (e.g., `slice-needs` is the sole owner of `HashMap<EntityId, NeedsProfile>`).
* The Core never needs to know the internal schema of a slice.
* Slices implement `save() -> Snapshot` and `load(Snapshot)` using strictly typed, versioned structs (`serde` + `postcard` with explicit versioned enum envelopes once online), preserving full slice state (queues, targets, expressions) losslessly across reloads.

### Tier 3: Strictly Typed, Namespace-Isolated KV-Store
Where a centralized KV-store is useful (unified save files, cross-slice read-only state), it is exposed via **Typed Keys** with **per-namespace write isolation** and **double-buffered per-tick reads**:

```rust
// A key carries its exact Value type at compile time
pub struct TypedKey<V> {
    pub namespace: &'static str,
    pub id: u64,
    pub schema_hash: u64, // Compile-time layout hash of V (via #[derive(SchemaTyped)])
    _marker: PhantomData<V>,
}

// Impossible to read or write the wrong type
pub trait TypedStore {
    fn get<V: SchemaTyped>(&self, key: TypedKey<V>) -> Option<V>;
    fn set<V: SchemaTyped>(&mut self, key: TypedKey<V>, value: V);
}
```
* **Write Isolation:** Slice `X` may only write or delete keys in namespace `X`; writes to foreign namespaces return `StoreError::PermissionDenied`. Reads see a consistent snapshot of the tick so load order never causes split-brain reads.
* **Schema Evolution & Migrations:** At runtime, `schema_hash` rejects accidental type mismatches. Namespace owners also have an explicit migration path (reading/removing old-version entries or storing versioned enum payloads) so upgrading a struct in v2 never bricks existing saves.

### Tier 4: Slice-to-Slice Typed Event & Command Contracts (Pub/Sub Envelopes)
Rather than hard static WIT imports (which break optional/hot-swappable slices when a peer isn't mounted), cross-slice communication uses **typed pub/sub envelopes** backed by shared `lib-*` contract types:
1. A slice publishes a typed contract event (`ContractEventEnvelope` carrying `(interface_id, schema_hash, payload)`) or accepts a typed slice command (`CoreCommand::DispatchContract(ContractCommandEnvelope)` — e.g., `DesignateBuild`, `SetMoveTarget`).
2. Other slices (or Shell UI) optionally subscribe to or dispatch that exact `(interface_id, schema_hash)` contract without coupling to each other at link time.
3. The Central Event Bus verifies `schema_hash` at registration, enqueue, and delivery, cleanly rejecting mismatches.

---

## 4. The Central Event Bus & Bounded Intra-Tick Sub-Passes

To keep the WASM boundary fast without chatty FFI overhead while keeping causal chains crisp at 20–30 Hz:

1. **Tick-Start Snapshot & Stage Swap:** Apply any queued tick-barrier slice mounts/unmounts atomically, freeze `TypedStore` reads for the tick, and deliver `TickStarted` plus any cross-tick events.
2. **Phase 1 — Commands & Reservations:** Active slices process the tick batch (`on_tick`) and emit typed `CoreCommand`s, atomic `try_reserve` leases, and Tier 4 `DispatchContract` commands. Core applies them in deterministic load order.
3. **Phase 2 — Bounded Intra-Tick Reactions (depth ≤ 3):** Newly emitted reactive events (e.g., `ItemDispensed` → `FaultyVending` → `NeedChanged` → `NeedsSlice`) route through subscribed slices within the same tick up to a fixed safety depth cap (remaining overflow queues cleanly for Tick $N+1$).
4. **Phase 3 — Presentation & `RenderDelta`:** Resolve prioritized `(priority, ttl_ticks)` expressions, emit a single typed `RenderDelta` carrying COW dirty chunk snapshots (`Option<Arc<VoxelChunk>>`), and commit staged `TypedStore` writes.

**Result:** Multi-hop gameplay chains (`DispenseItem → Malfunction → Mood Drop → Annoyed Face`) resolve in **1 tick** with zero reservation races and deterministic ordering.

---

## 5. Rendering & UI Architecture (`wgpu` + `winit` + `egui`)

**Primary Camera & Perspective (2.5D Side-View Cross-Section):**
* **Side-View Dollhouse Camera (`8–12°` gentle downward tilt):** Looks straight into the sliced front face of the tower (*Fallout Shelter* × *Project Highrise* × *The Sims* in wet neon cyberpunk) with a subtle downward tilt so floor tiles, furniture spacing, wet reflections, and room depth remain crisp and readable.
* **Always-Hidden Front Wall + Flexible Back Depth:** The camera-facing front facade (`front_cutaway_z`) is always automatically culled/hidden with clean architectural cross-section framing. Rooms default to **6 tiles deep** extending away from the camera, **never locked in**—slices declare and build whatever extra depth toward the back they need (e.g., deep server vaults, transit bays, rooftop pads).
* **Single Megablock Now, Horizontally Expandable via Slices:** Starts as one vertical tower (~24–32 tiles wide, stacking up & digging down) with zero hardcoded horizontal limits in Core so future DLC-style slices can expand sideways into adjacent towers and skybridges.
* **Smooth Macro-to-Micro Zoom:** Continuous zoom from **macro tower view** (8–15+ glowing floors at once against a parallax rainy skyline) right into a **single-room close-up** for micro *Sims* domesticity.

Built in two clear tiers so we reach playable, great-looking cyberpunk gameplay fast without over-engineering v1:
- **v1 (Step 2):** A single cohesive **stylized-voxel + articulated-voxel-pawn** 2.5D side-view pipeline (100% aligned with `AGENTS.md`'s simple-voxel rule) with face-culled/2D greedy chunk meshing, 4-corner vertex AO, front-wall auto-culling + optional floor cutaways, 2D expressive face decals, Voxel RGB bounce light + up to 64 dynamic point lights, HDR + ACES + bloom, and `egui` HUD.
- **Later Milestone (Step 6 — Post-Benchmark Polish & AAA Scaling):** Dual-Scale `.glb`/voxel pipeline, Local Asset Baker, GPU arena megabuffer + `multi_draw_indirect` + compute frustum culling, Triplanar PBR + GTAO, VAT compute skinning, and Clustered Forward+ — unlocked only when Step 4 benchmarks or real `.glb` art assets demand them.

### A. Decoupled Sync: The Typed `RenderDelta` Stream *(v1)*
* **Simulation (Thin Core):** Runs at a fixed tick (20–30 Hz). At the end of each tick, it emits a strictly typed `RenderDelta` buffer containing only what changed: dirty voxel chunk snapshots (`Option<Arc<VoxelChunk>>`), updated entity transforms, animation/expression IDs, and light/spark deltas.
* **Renderer (`wgpu` Shell):** Runs uncapped (60–144+ FPS), consumes `RenderDelta` (never reading `Simulation::voxels()` directly), updates per-chunk GPU buffers, and smoothly interpolates colonist transforms between Tick $N-1$ and Tick $N$. Zero lock contention.

### B. 2.5D Side-View Cross-Section & Voxel Buildings *(v1)*
* **Chunking & Per-Chunk Meshing:** World is partitioned into `32×32×32` sparse chunks (unbounded horizontally, vertically, and toward the back). Dirty chunks are face-culled / 2D greedy meshed with 4-corner vertex AO and uploaded to per-chunk GPU vertex/index buffers.
* **Front-Wall Auto-Culling (`front_cutaway_z`) & Watertight Framing:** The camera-facing front plane is automatically hidden with clean solid cross-section framing on sliced walls/floors, while optional `cutaway_y` / X-ray overlays remain available for utility inspection.

### C. Colonists & Props *(v1)*
* **Articulated Simple Voxel Assemblies:** Colonists and props render from data-driven voxel box prefabs (head/torso/arms/legs, vending kiosks, beds, rain collectors) defined in shared `lib-*` descriptors — zero hardcoded `slice-*` imports in Shell.
* **2D Decal Face / Visor Expressions:** Swapping expressions (`neutral`, `happy`, `annoyed`, `caffeinated`, `cyberpsychosis_twitch`) is a single integer atlas/visor offset driven by `RenderDelta`.

### D. Cyberpunk Lighting & Post-Processing *(v1)*
* **Voxel RGB Light Propagation:** Fast flood-fill RGB lightmaps per chunk provide true colored neon bounce light through alleys and apartment windows at near-zero GPU cost.
* **Dynamic Point Lights (≤64):** Storage/uniform buffer for live flickering signs, welding/vending sparks, and visor glows.
* **Post-Processing:** HDR ACES tone mapping and multi-pass bloom in `wgpu` for the signature Chromaturm neon glow.

### E. UI Layer (`egui`, Vertical Slices & Stateless Reactive Flow) *(v1)*
* **Vertical-Slice UI Ownership:** Feature UI lives vertically inside its own feature slice (e.g. `slice-pawn-stats/src/ui.rs`), registering strictly typed declarative `UiPanel`s and live `(?)` `UiPopover` docs into `slice-ui-base` via `lib-ui-contract` (never horizontal `slice-ui-*` crates).
* **Stateless & Reactive Event-Bus UI:** Feature UI modules are pure stateless view projections from authoritative slice state (no duplicate cached simulation state), and `core-shell`'s `egui` renderer (`egui-wgpu` + `egui-winit`) is strictly stateless — rendering the latest immutable `UiTree` snapshot and translating any user click (such as a `(?)` docs button or close button) purely into typed `CoreCommand` / Tier 4 contract commands dispatched onto the Central Event Bus.

### F. Deferred Visual & GPU Scaling Upgrades *(Later Milestone — Step 6)*
Moved out of v1 until real `.glb` art assets (tracked in `docs/asset-todos.md`) or Step 4 stress-test benchmarks justify the complexity:
* **Dual-Scale Optical-Feed Pipeline & `.glb` → Voxel Local Asset Baker:** Stylized PBR `.glb` props/colonists zoomed in with diegetic scanline/chromatic-aberration zoom transition and SHA-256 cached background `.glb` voxelization.
* **1 Shared Humanoid Rig + VAT Compute Skinning + Modular `.glb` Bone Sockets:** Upgrading articulated voxel pawns to skinned `.glb` colonists with cyberarm/trenchcoat/hair sockets.
* **GPU Arena Megabuffer + `multi_draw_indirect` + Compute Frustum Culling:** Tight 4–8 byte packed voxel vertices drawn in 1–2 indirect draw calls.
* **Triplanar PBR + Shader Edge Beveling + GTAO:** World-space wet concrete grime, micro-beveled corners, and screen-space ambient occlusion.
* **Clustered Forward+ Lighting:** Scaling past 64 dynamic lights into hundreds of frustum-clustered point/spot lights.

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

### A. WASI 0.3 Capability Model & Resource Guardrails
Each slice declares its requested capabilities in `manifest.toml`. Wasmtime constructs a scoped `WasiCtx` (backed by real `cap-std` / `preopened_dir` descriptors) per slice granting only approved capabilities:
* **`fs:isolated` (Implicit / Auto-granted):** Every slice receives its own sandboxed directory for local config/cache. No user prompt required.
* **`network:domains([...])`:** Host-side allowlist permitting outbound connections only to specific domains/ports.
* **`network:full`:** Unrestricted outbound sockets.
* **`fs:read(path)` / `fs:write(path)`:** Explicit host directory access (e.g., exporting screenshots or reading custom audio).
* **`host:privileged_events`:** Access to sensitive lifecycle hooks (e.g., raw input streams, save-file inspection, or cross-slice telemetry).
* **CPU & Memory Isolation (Implicit / Always Enforced):** Every slice runs under sensible default Wasmtime resource guardrails so a buggy or hostile slice cannot freeze or OOM the host:
  * **Per-tick CPU budget:** `10_000_000` fuel / **4 ms epoch timeout** per slice per tick (soft warning logged at `> 1.5 ms`; hard trap + auto-disable on overrun so a single slice can never blow a 20 Hz / 50 ms sim tick).
  * **Linear memory cap (`ResourceLimiter`):** **64 MiB default** per slice (up to **256 MiB** max when explicitly opted in via host policy).
  * **Table / instance bounds:** max `10_000` table elements and `16` component instances per slice.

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
└── crates/                           # All workspace crates with zero-exception hard layering boundaries
    ├── app-chromaturm/               # Thin binary composition root (`chromaturm`) + single canonical E2E test
    ├── core-sim/                     # Thin Core: tick loop, typed bus, entity/voxel tables, Wasmtime host
    ├── core-shell/                   # Thin Wrapper: RenderDelta consumer, renderer, UI controller (zero slice-* deps)
    ├── lib-slice-sdk/                # Ergonomic Rust macros, TypedKey helpers & WIT protocol
    │   └── wit/
    │       └── core-protocol.wit     # Single source of truth for Core types & bus
    ├── lib-render-desc/              # Pure shared visual descriptors (MaterialPalette, VoxelPrefab, WeatherVisualState)
    ├── lib-crypto/                   # Pure zero-dependency FIPS 180-4 SHA-256 shared by core-sim & core-shell
    ├── slice-movement/               # Uniform slice (built to wasm32-wasip3)
    ├── slice-needs/                  # Uniform slice (built to wasm32-wasip3)
    ├── slice-voxel-build/            # Uniform slice (built to wasm32-wasip3)
    ├── slice-faulty-vending/         # Uniform slice (built to wasm32-wasip3)
    └── slice-acid-rain/              # Uniform slice (built to wasm32-wasip3)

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
  * Draft `crates/lib-slice-sdk/wit/core-protocol.wit` (Core events, commands, `EntityId`, `VoxelPos`, `Transform`, `TypedKey`, Core Primitive Floor).
  * Implement `crates/core-sim`: fixed-timestep tick loop, entity registry, chunked `32×32×32` voxel grid, tick-batched event bus, Wasmtime 46+ WASI 0.3 host with capability broker, and `slices_lock.toml` persistence.
  * Implement `crates/lib-slice-sdk` with ergonomic traits, fallback chain declarations, and `TypedKey<V>` schema-hashing macros.
  * Verify with a headless CLI test that loads two dummy `.wasm` slices and exchanges typed events across ticks.

### Step 2: The Thin Wrapper (`wgpu` + `winit` + `egui` — Cohesive Voxel v1)
* **Goal:** A window rendering the Core's `RenderDelta` stream at 60–144+ FPS with a cohesive stylized-voxel look and zero hardcoded slice imports.
* **Deliverables:**
  * Set up `winit` windowing (with `--screenshot` + `--auto-close-frames` unattended safety), `wgpu` device/surface, and `egui` overlay (including the Slice Changes & Permissions Modal and `cutaway_y` floor slider).
  * Implement the decoupled `RenderDelta` channel (carrying COW dirty chunk snapshots) between Core (20–30 Hz) and Shell (uncapped FPS) with transform interpolation.
  * Build per-chunk face-culled/2D greedy voxel meshing + 4-corner vertex AO + watertight capped floor cutaways.
  * Build data-driven articulated voxel pawn & prop rendering + 2D expressive face/visor offsets + Voxel RGB light propagation + ≤64 dynamic point lights + HDR ACES bloom.

### Step 3: Vertical Slice Zero (First Runnable Executable)
* **Goal:** A playable, cross-platform executable proving the entire end-to-end loop—including live slice hot-loading and fallback resolution.
* **Deliverables:**
  * **Scene:** One cyberpunk rooftop apartment (`32×32×32` chunk) with 2 voxel pawns, 3 needs (Hunger, Sleep, Entertainment), and simple voxel props (Bed, Synth-Noodle Vending Machine, Neon TV, Rain Collector).
  * **Uniform WASM Slices in `/slices`:**
    1. `slice-voxel-build`
    2. `slice-movement`
    3. `slice-needs`
    4. `slice-faulty-vending` (Subscribes to `CoreEvent::ItemDispensed`, rolls a 10% chance, emits `CoreCommand::ModifyNeed { pawn, need: Mood, delta: -20 }` + `CoreEvent::SparkEffect` + swaps pawn expression to `annoyed`).
    5. `slice-acid-rain` (Weather cycle + roof-aware shelter detection + exposed pawn/electronics reactions).
  * Confirm identical execution on Windows, Linux, and macOS, and test dropping/removing a slice mid-game via the async tick-barrier loader.

### Step 4: In-Game Perf Analyzer, Benchmarking & Architectural Validation
* **Goal:** Replace assumptions with hard numbers and catch performance regressions automatically before scaling up gameplay or GPU complexity.
* **Milestone 4a — In-Game Perf Analyzer & 200+ Pawn E2E Spike Guard:**
  * Add rolling per-tick telemetry (`PerfSnapshot`) in `core-sim` & `core-shell`: p50 / p95 / max `sim_tick` duration, per-slice execution time & Wasmtime fuel consumed, `RenderDelta` byte/chunk counts, chunk remesh time, and frame time.
  * Expose a toggleable **In-Game Perf Analyzer HUD** panel in `core-shell` (`egui`) showing live per-slice timing bars, fuel usage, and memory footprint so players and slice authors immediately spot hotspots.
  * Wire the `PerfSnapshot` assertions into our single canonical **E2E flow** (`tests/e2e_user_journey.rs`) with a **200+ pawn stress phase** asserting no tick-time spikes exceed budget (protecting against accidental $O(N^2)$ regressions in CI).
* **Milestone 4b — Full Synthetic City Stress Harness:** Generate a synthetic city inside the runnable executable with **100+ multi-story voxel buildings, 200+ active colonists, 300+ voxel props, and 64+ dynamic neon lights**:
  1. **Slice Boundary & Bus Throughput:** Measure `sim_tick` latency with 10+ active `wasm32-wasip3` slices processing thousands of batched events per tick.
  2. **Voxel Meshing & Rendering:** Measure per-chunk remesh times under heavy simultaneous building/destruction and GPU frame times.
  3. **Lighting & Post-Processing:** Profile Voxel RGB light propagation + dynamic point lights + HDR bloom to decide whether GPU megabuffers or Clustered Forward+ are actually needed.
* **Decision Gate:** Use benchmark data to decide which Step 6 upgrades earn their complexity.

### Step 5: Vertical Expansion & Core Gameplay
* **Goal:** Build out the full *Sims* × *RimWorld* × *Stonehearth* cyberpunk experience as modular slices.
* **Deliverables:**
  * Core gameplay slices: `slice-cyberware`, `slice-social`, `slice-economy`, `slice-jobs`, `slice-city-director`.
  * Deterministic save/load pipeline (Core tables + `TypedStore` + slice snapshots + dormant tombstones).
  * Slice-to-slice typed contract registry and hot-reload workflow for rapid iteration.

### Step 6: Later Milestone — Visual Polish & GPU Scaling Upgrades (Deferred)
* **Goal:** Layer in AAA visual fidelity and GPU-driven scaling only after core gameplay is fun and Step 4 benchmarks / real `.glb` art assets justify them.
* **Deferred Deliverables:**
  * Dual-Scale Optical-Feed zoom transition & `.glb` Stylized PBR pipeline + SHA-256 cached Local Asset Baker (`.glb` → Voxel LOD).
  * Single Master Humanoid Rig + GPU-instanced VAT compute skinning + modular `.glb` bone-socket attachments.
  * GPU arena megabuffer + `multi_draw_indirect` + compute frustum culling + 4–8 byte packed voxel vertices.
  * Triplanar PBR + shader edge beveling + GTAO.
  * Clustered Forward+ lighting for hundreds of dynamic point/spot lights.

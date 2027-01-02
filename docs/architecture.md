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
  * **Core Tradeoff Principle:** Many gameplay features, augments, and consumables that boost one baseline stat lower one or more others (e.g., canned coffee grants `+4 Tempo` at the cost of `-3 Stability`; Nanomesh grants `+5 Stability` & health regen at the cost of `-3 Bandwidth`). All other stats—needs, health, injuries, cyber-augments, and togglable addictions—are plug-in slices registered against the domain-agnostic `slice-pawn-stats` ledger.
  * **Transparent Cross-Stat Influences & Click-to-Unfold Accordions:** Stats influencing each other are actively encouraged and always transparent to the player. Every stat row and condition/augment source card in the UI is directly clickable (with a subtle `▸`/`▾` chevron) to unfold an inline accordion populated directly from registered slice metadata and live modifiers—showing what the stat or augment governs, its exact base + modifier math and effective ceiling (including `30+` ceiling-raisers), every active source/tradeoff currently pushing it up or down, and live cross-stat influences (zero hardcoded stale wiki text). Physical equipment/augments track durability HP (e.g. `30 HP`) and show their HP bar & numbers only when damaged (`hp < max_hp`), keeping undamaged gear clutter-free.

---

## 2. High-Level Architecture: Thin Wrapper, Thin Core, Uniform Slices

```text
+-------------------------------------------------------------------+
|  THIN WRAPPER (shell / app)                                       |
|  winit (Window/Input) + wgpu (Unified Voxel/Primitive Renderer)   |
|  - Translates OS/UI input -> Typed Core Commands                  |
|  - Consumes typed RenderDelta stream & interpolates frames        |
|  - Projects stat-driven procedural rigs & OLED holo-faceplates    |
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
* **Core Tables (Domain-Agnostic):** Owned by `core-sim` (`EntityId`, `VoxelPos`, `Transform`, `RenderMeshId`, typed element tags, atomic resource reservations, and prioritized expression slots with `(priority, ttl_ticks, source_slice)`). Gameplay-specific stats (such as pawn needs) belong to `slice-needs` (Tier 2/3) rather than duplicating state in Core.
* **Read-only world queries.** The host indexes live entities by chunk. `entities_in_chunks`, `entities_in_radius`, and `entities_in_radius_with_tag` return unique IDs in entity order. `positions` can filter a batch by open sky. Host voxel traversal powers `has_line_of_sight` and `entities_in_fov`. Compare `chunk_version` for every chunk a query touches, including intervening sight lines. Voxel edits and position changes invalidate affected chunks. Discard cached results on lifecycle changes that can replace tags and on loading a save.
* **Core Events & Commands:** Strict Rust `enum` types (WIT `variant` types). No stringly-typed event names.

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
2. **Phase 1 — Commands and reservations.** WASI guests receive matching events and commands. Subscribe to `TickStarted` to poll every tick. The host skips empty batches and applies shell commands before guest output.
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

Built as **one unified procedural model at all zoom levels** (no split zoomed-in vs. zoomed-out models or LOD proxy swaps):
- **Core v1 (Step 2):** A single cohesive **stylized-voxel + stat-driven procedural primitive rig** 2.5D side-view pipeline with face-culled/2D greedy chunk meshing, 4-corner vertex AO, front-wall auto-culling + optional floor cutaways, procedural OLED holo-faceplates, Voxel RGB bounce light + up to 64 dynamic point lights, HDR + ACES + bloom, and `egui` HUD.
- **Later Milestone (Step 6 — Post-Benchmark Polish & GPU Scaling):** GPU arena megabuffer + `multi_draw_indirect` + compute frustum culling, Triplanar PBR + GTAO, Clustered Forward+, and optional `.glb` hero-prop rendering — unlocked only when Step 4 benchmarks or custom hero props demand them.

### 5.1 Decoupled Sync: The Typed `RenderDelta` Stream *(v1)*
* **Simulation (Thin Core):** Runs at a fixed tick (20–30 Hz). At the end of each tick, it emits a strictly typed `RenderDelta` buffer containing only what changed: dirty voxel chunk snapshots (`Option<Arc<VoxelChunk>>`), updated entity transforms, animation/expression IDs, and light/spark deltas.
* **Renderer (`wgpu` Shell):** Runs uncapped (60–144+ FPS), consumes `RenderDelta` (never reading `Simulation::voxels()` directly), updates per-chunk GPU buffers, and smoothly interpolates colonist transforms between Tick $N-1$ and Tick $N$. Zero lock contention.

### 5.2 2.5D Side-View Cross-Section & Voxel Buildings *(v1)*
* **Chunking & Per-Chunk Meshing:** World is partitioned into `32×32×32` sparse chunks (unbounded horizontally, vertically, and toward the back). Dirty chunks are face-culled / 2D greedy meshed with 4-corner vertex AO and uploaded to per-chunk GPU vertex/index buffers.
* **Front-Wall Auto-Culling (`front_cutaway_z`) & Watertight Framing:** The camera-facing front plane is automatically hidden with clean solid cross-section framing on sliced walls/floors, while optional `cutaway_y` / X-ray overlays remain available for utility inspection.

### 5.3 Stat-Driven Procedural Colonists, Dynamic Sockets & Holo-Faceplates *(v1)*
* **Single Unified Model Across All Zooms:** Pawns use the exact same instanced procedural primitive rig from `SideMacro` to `SideRoom` (zero split-model swaps or pop-in). At extreme macro zoom, tiny sub-pixel leaf sockets (e.g. individual fingers/toes) may simply be culled.
* **3-Tier Dynamic Socket Anchors (Anatomy SSOT):** Every anatomical socket driven by `slice-anatomy` exposes three dynamic anchors in normalized socket-local axes:
  * `bone_origin` — skeletal/internal anchor (full limb replacements, deep cyberware).
  * `outer_skin_point` — dynamic surface anchor shifted outward by dermal/subdermal implants (e.g. `Nanomesh`, subdermal armor) so exposed augments like an elbow blade always clear the skin cleanly.
  * `outermost_layer_point` — dynamic outer anchor shifted by clothing/outerwear so holsters, straps, or armor plates never clip jackets.
* **Agent-Friendly Primitive Kitbashing:** Mod slices register pure-Rust `AttachmentDesc` primitive assemblies (`Box`, `Wedge`, `Cylinder`, `Capsule`, `TaperedPrism`) anchored to named sockets — zero Blender/Meshy required. Missing anatomy parts (`HP == 0`) omit their bone + child sub-meshes automatically; damaged parts (`0 < HP < max`) apply procedural damage feedback.
* **OLED / Holo-Faceplates Only (No Vanilla Human Eyes / Eye Bionics):** Every pawn has a stylized procedural OLED holo-faceplate rendering crisp SDF/vector expressions driven purely by stats (`Mood`, `Caffeinated`, `Stability` glitch scanlines, faceplate cracks). Optical/sensory augments attach as cyberpunk augments of the faceplate.

### 5.4 Cyberpunk Lighting & Post-Processing *(v1)*
* **Voxel RGB Light Propagation:** Fast flood-fill RGB lightmaps per chunk provide true colored neon bounce light through alleys and apartment windows at near-zero GPU cost.
* **Dynamic Point Lights (≤64):** Storage/uniform buffer for live flickering signs, welding/vending sparks, and visor glows.
* **Post-Processing:** HDR ACES tone mapping and multi-pass bloom in `wgpu` for the signature Chromaturm neon glow.

### 5.5 UI Layer (`egui`, Vertical Slices & Stateless Reactive Flow) *(v1)*
* **Vertical-Slice UI Ownership:** Feature UI lives vertically inside its own feature slice (e.g. `slice-pawn-stats/src/ui.rs`), registering strictly typed declarative `UiPanel` definitions with unified `SourceCard` items and inline `UiAccordionDetail` payloads into `slice-ui-base` via `lib-ui-contract` (never horizontal `slice-ui-*` crates).
* **Stateless & Reactive Event-Bus UI:** Feature UI modules are pure stateless view projections from authoritative slice state (no duplicate cached simulation state), and the `core-shell` `egui` renderer (`egui-wgpu` + `egui-winit`) is strictly stateless — rendering the latest immutable `UiTree` snapshot (including `expanded_ids`) and translating any user click (such as unfolding/collapsing a stat row or condition/augment card via `ToggleExpandCmd`) purely into typed `CoreCommand` / Tier 4 contract commands dispatched onto the Central Event Bus.

### 5.6 Deferred Visual & GPU Scaling Upgrades *(Later Milestone)*
Moved out of v1 until real `.glb` art assets or stress-test benchmarks justify the complexity — tracked in [GitHub Issues](https://github.com/Coarisfinia/chromaturm/issues) (`later-milestone` / `assets` labels).

---

### HUD localization

A manifest with `projection_only = true` mounts a display guest outside simulation ticks and saves. The host gives it a separate typed store with the source tree and mounted TOML assets. Each guest writes the projected tree to the same slot in its own namespace. Button actions carry typed commands back to this display pass. The shell receives the resulting UTF-8 text.

Feature slices put English messages in `assets/locales/en.toml` under `[messages]`. Quote dotted keys and use named arguments such as `{pawn}`. A language pack needs only a manifest and an `assets/locales/<lang>.toml` file. The file can set `display_name` and `fallback` before the messages table. The localization guest merges contributions in slice ID order, with later definitions taking precedence. It tries the active language, its fallback, English, and finally the key itself.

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

### 7.1 WASI 0.3 Capability Model & Resource Guardrails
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

### 7.2 Live Detection & Risk-Tiered Confirmation UI
A background file watcher (`notify`) monitors `/slices` even mid-game. When new, modified, or removed slices are detected, the UI displays a **Slice Changes Modal** showing all permissions and diffs. To prevent "muscle-memory OK" security leaks, toggles follow **Risk-Tiered Defaults**:

| Slice State | UI Toggle Default | Behavior |
| :--- | :--- | :--- |
| **New, zero extra permissions** (pure gameplay/content) | **ON** (pre-checked) | One-click OK, zero friction. |
| **Updated binary, identical permissions** (SHA-256 changed) | **Preserves prior state** | Displays *"Updated (no new permissions)"* badge. |
| **New or updated WITH capabilities** (network, host FS, privileged) | **OFF** (unchecked) | Highlighted with a permission diff; user must explicitly opt in. |

### 7.3 Async Compilation & Tick-Barrier Mounting
To keep the `wgpu` render loop stutter-free while preserving deterministic simulation state:
1. **Persist:** When the user clicks **OK**, approved permissions and binary SHA-256 hashes are written to `slices_lock.toml`.
2. **Compile Async:** Background worker threads compile new/updated `.wasm` modules via Wasmtime (Cranelift) and instantiate scoped `WasiCtx` instances off the main thread.
3. **Mount at Tick Barrier:** At the exact boundary between Tick $N$ and Tick $N+1$, the Thin Core atomically swaps the active slice registry, runs `on_load()` / fallback sweeps, and resumes. Zero mid-tick race conditions.

### 7.4 Graceful Slice Removal: Core Primitive Floor & Typed Fallback Chains
To preserve **"one way for all"** (no hardcoded "base game" slice), missing elements are resolved through a **Core Primitive Floor + Ordered Fallback Chain** rather than a single base-game reference:

1. **The Core Primitive Floor:** The Thin Core defines a tiny, immutable set of structural fallback primitives so the world remains valid and renderable even if *zero* content slices are loaded:
   * `core:voxel_solid` (generic collision block)
   * `core:prop_static` (generic `1×1×1` placeholder object)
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

## 8. Multi-Core & Threading Architecture

Chromaturm separates deterministic simulation, uncapped presentation, and heavy background compute across three explicit execution domains with zero shared mutable state between threads:

```text
+-----------------------------------------------------------------------+
|  SIM THREAD (1 thread, deterministic 20–30 Hz fixed timestep)         |
|  - Central Event Bus + Phase 1 / 2 / 3 tick loop                      |
|  - Double-buffered Tier 3 TypedStore & tick-barrier slice swaps       |
|  - Optional future read-only Phase-1 slice fan-out (merged in load    |
|    order before command application)                                  |
+----------------------------------+------------------------------------+
                                   |
        Immutable COW RenderDelta (Arc<VoxelChunk>) + UiTree snapshots
                                   |
          +------------------------+------------------------+
          v                                                 v
+-----------------------------------+   +---------------------------------------+
|  RENDER & UI THREAD (60–144 FPS)  |   |  BACKGROUND WORKER POOL               |
|  - core-shell (winit + wgpu +     |   |  - Chunk remeshing & 4-corner AO      |
|    stateless egui HUD overlay)    |   |  - Batch pathfinding vs Arc<VoxelChunk>|
|  - Transform interpolation N-1→N  |   |  - Async Wasmtime Cranelift compiles  |
|  - Translates clicks -> CoreCmds  |   |  - Async COW autosave & compression   |
+-----------------------------------+   +---------------------------------------+
```

* **Simulation thread.** The simulation owns the world and applies commands between waves. Each wave shares a read-only world snapshot and the same frozen `TypedStore` reads for the entire tick. Independent WASI guests run on up to four threads and merge commands and events in slice ID order. A wave with native hooks, overlapping namespaces, network access, or explicit host file access runs in mount order. Each write still passes through the namespace and schema checks.
* **Render & UI Thread (`core-shell` `wgpu` + `egui`, 60–144 FPS):** Completely decoupled from `Simulation::sim_tick()` via immutable COW `RenderDelta` streams (`Option<Arc<VoxelChunk>>`) and immutable `UiTree` snapshots. Interpolates transforms between Tick $N-1$ and Tick $N$ and sends user input back strictly as typed `CoreCommand` values with zero lock contention.
* **Background Worker Pool:** Consumes immutable COW snapshots (`Arc<VoxelChunk>`, `Snapshot`) off the critical path for CPU chunk remeshing & vertex AO, batch pathfinding against frozen chunk snapshots, async Wasmtime Cranelift compilation, and async COW autosave serialization & compression.

---

## 9. Workspace & Runtime Layout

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
├── cache/                      # Compiled Wasmtime module cache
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

### Witnesses and communication

Combat publishes `Incapacitated` when a strike disables a pawn.
The `slice-intel` component uses nearby actors, sight lines, and the field
of view to track witnesses. It records one caller per room and keeps the
call, the interception roll, and the room policy in its binary snapshot.
A report can change faction opinion through `AdjustFactionOpinionCmd`.
A successful tap reveals the entrance of a known faction base through
`RevealFogCmd`.

A response reserves existing guards. Local guards receive movement orders
after a delay. Remote guards travel as passengers. The arrival event carries
the same entity identifiers into the simulation at the drop point. The
shell projects the signal paths, hand poses, and labels from the latest
`UiTree`.

## 10. Roadmap & Open Work (SSOT)

All open milestones, gameplay slices, performance work, and non-voxel 3D asset TODOs are tracked exclusively in **[GitHub Issues](https://github.com/Coarisfinia/chromaturm/issues)** (Single Source of Truth — never duplicated in docs).

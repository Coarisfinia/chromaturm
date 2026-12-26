# Chromaturm — Architectural Audit & Recommendations

> Independent review of [architecture.md](architecture.md), [AGENTS.md](../AGENTS.md), and the initial implementation across `main`, `renderer`, `wasi-host`, and `e2e-flow`.

**Executive Summary:** The core instinct — headless deterministic fixed-timestep Core, strict typing across boundaries, fallback chains + non-destructive tombstoning, and risk-tiered capability consent — is **genuinely strong**. However, **two ideological over-commitments** are already causing cracks in the built code:
1. **"Zero base game / event-only slices"** is forcing slices to shadow Core world state (breaking mid-game hot-reload), leaking substring hacks (`contains("pawn")`), and forcing Shell/tests to abuse `TypedStore` as a backdoor command queue.
2. **Section 5's AAA rendering buzzword stack** (dual-scale `.glb`/voxel renderer + runtime Asset Baker + VAT compute skinning + GPU megabuffer `multi_draw_indirect` + Triplanar PBR + GTAO + Clustered Forward+) directly contradicts `AGENTS.md` (simple voxel shapes only) and will burn months before the game is fun.

---

## Top 7 Recommended Changes Before Locking In Wasmtime/WIT & `wgpu`

1. **Add a Read-Only `world-query` WIT Interface + Atomic Reservation Table to Core *(Rethink)***
   - Expose `get-voxel`, `column-top-y`, `entity-transform`, `entity-has-tag`, `entities-with-tag`, `entities-in-radius`, and `try-reserve(target, claimant, ttl_ticks) -> bool` on the host.
   - Immediately rip out `AcidRainSlice`'s broken `solid_columns`/`tracked_entities` mirrors (which break mid-game hot-mount!) and every `.contains("pawn")` / `.contains("vender")` string hack across the repo.
   - Keep **Spatial Indexing & 3D Voxel Pathfinding** as host Core services (`find-path`) rather than duplicating `32×32×32` voxel chunks into WASM slices.

2. **Fix Tick Semantics: Intra-Tick Sub-Passes + Tier 4 Typed Commands + Namespace-Isolated `TypedStore` *(Rethink)***
   - Add bounded intra-tick reactive resolution (Phase 1: Commands/Reservations → Phase 2: Reactions up to depth 2–3 → Phase 3: Derived Presentation) so `DispenseItem → FaultyVending → Needs → Expression` settles in **1 tick**, not 3.
   - Add `CoreCommand::DispatchContract(ContractEnvelope)` so Shell/UI and slices send typed slice commands (`DesignateBuild`, `SetMoveTarget`) over the bus — eliminating `e2e-flow`'s `TypedStore` inbox hack and `renderer/scene.rs` bypassing `MovementSlice`.
   - Enforce **`TypedStore` write isolation** in Core (slice `X` can only write/remove namespace `X`, returning `StoreError::PermissionDenied` otherwise) and double-buffer/snapshot `TypedStore` reads per tick so there's no split-brain load-order leakage.

3. **Decouple `package-shell` From `slice-*` Crates & Ship COW Chunk Snapshots in `RenderDelta` *(Fix Built Code)***
   - Remove all concrete `slice-*` dependencies from `package-shell/Cargo.toml`.
   - Make voxel material palettes (`MaterialDef`), simple voxel prefab assemblies, and HUD telemetry descriptors **data-driven** via slice manifests/Core registries instead of hardcoded in `renderer/mod.rs`, `entities.rs`, and `app_session.rs`.
   - Change `RenderDelta::dirty_chunks` to carry `Option<Arc<VoxelChunk>>` (copy-on-write on dirty) so Shell never reads `Simulation::voxels()` directly.

4. **Resolve the Core-vs-Slice State Split & Expression Priority *(Clean Up)***
   - Pick **one** owner for needs: either Core owns a generic typed stat/attribute map and `slice-needs` mutates it via commands (no mirrored `NeedsProfile`), OR `slice-needs` owns needs exclusively in Tier 2/3 and `EntityRecord.needs` & `NeedKind` are removed from Tier 1 `core-protocol.wit`.
   - Add priority/TTL to `SetExpression` (or route all expression changes through one presentation/mood slice) so weather, vending, and needs don't silently overwrite each other based on mount order.

5. **Kill Hand-Rolled Byte Codecs & Fix `TypedStore` Schema Evolution *(Rethink)***
   - Replace manual `to_le_bytes` codecs (3 of 5 slices already lose state on `save()`/`load()`: `target`, `last_expression`, and `queue`), hand-rolled SHA-256, and custom TOML parser with `serde` + `postcard`, `sha2`, `toml` once online.
   - Replace manual `SCHEMA_NAME` strings with a `#[derive(SchemaTyped)]` proc-macro hashing actual field names/types, AND add a **`TypedStore` migration path** (allow a namespace owner to read/remove old-version bytes or store versioned enum envelopes) so v2 structs don't brick existing saves.
   - Codify `wasi-host`'s typed pub/sub `ContractEventEnvelope` model in `architecture.md` Tier 4 (superior to hard static WIT imports, which break optional hot-swapping).

6. **Target `wasm32-wasip2` First + Add Wasmtime Fuel & Memory Caps *(De-Risk)***
   - Ship Component Model slices on production-stable `wasm32-wasip2` first (our synchronous tick-batched `on-tick` doesn't need `wasip3` async streams yet; upgrade cleanly later).
   - Add per-slice **fuel/epoch execution budgets** and **linear memory limits** to `WasiCapabilityScope` and Section 7, and back path checks with real `cap-std`/`preopened_dir` once Wasmtime lands.

7. **Cut Dual-Scale `.glb`/Asset Baker & Simplify Section 5 `wgpu` Renderer *(Cut / Simplify)***
   - **Cut for v1:** Dual-scale optical-feed transition, Local `.glb`→Voxel Asset Baker, VAT compute skinning, GPU arena megabuffer + `multi_draw_indirect` + compute frustum culling, Triplanar PBR, GTAO, and Clustered Forward+.
   - **Build in Step 2 `wgpu`:** Single cohesive voxel + articulated-voxel-pawn renderer (100% aligned with `AGENTS.md`), per-chunk face-culled/2D greedy meshing, 4-corner vertex AO, 2D expressive face atlas, watertight floor cutaways (capped cross-sections), Voxel RGB light propagation + ≤64 dynamic point lights, and HDR + ACES + bloom.

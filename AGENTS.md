# Chromaturm — Project Agent Instructions

## Workflow & Autonomy

- **No manual code review:** The user does not review code for this project. Do **not** pause or wait for the user to approve PRs, diffs, or implementations.
- **No soft / advisory CI gates:** Every linter, audit, and check in CI must be a strict hard-failing gate. Never bypass a check with `|| true`, `|| echo`, or `continue-on-error: true` — instead tune the tool's config/dictionary or fix the source cleanly.
- **Self-initiated review with strictly one review–rework cycle:** Each implementation agent is responsible for kicking off its **own** independent reviewer subagent before reporting done to the organiser. Use **Claude Opus 5.6** agents for reviews (falling back to the main/default model if usage limits are reached). **Always run all agents and reviewers on `medium` effort (`--effort medium`).** The reviewer checks architecture alignment, correctness, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`. Run **at most one** review–rework step (1 review pass → 1 rework pass to fix findings, if any → done; **no more** review loops), then report ready for autonomous merge into `main`.
- **Always show an inline screenshot in chat whenever something is done:** Every completed milestone — including backend, runtime, and architecture milestones — must capture and display a fresh screenshot inline in chat (via `::orca-visual` when available) proving the current build visually. Never finish a milestone with a text-only report.
- **Keep `README.md` updated with fresh screenshots:** Whenever a milestone meaningfully updates visuals, HUD, or gameplay presentation, refresh `docs/screenshots/chromaturm-latest.png` (and any featured gallery shots referenced in `README.md`) so the repository landing page always reflects the current build.
- **Unattended-safe rendering:** The user may be away from their PC. Never launch a GUI window that waits indefinitely for manual closing — always support headless rendering and/or `--screenshot <path>` + `--auto-close-frames <N>` auto-exit flags.
- **GitHub Issues = Single Source of Truth (SSOT) for TODOs & Milestone Dependency Graph:** Track all open roadmap items, engineering TODOs, and non-voxel 3D asset requests exclusively in GitHub Issues (`https://github.com/Coarisfinia/chromaturm/issues`) — never duplicate TODO lists inside `docs/*.md`.
  - **Sensible `blocked_by` edges are mandatory:** Every issue gets `blocked_by` edges to each prerequisite issue it waits on (no cycles).
  - **Milestone issues:** File explicit milestone issues (e.g., `Milestone: Foundation & CI Hygiene`, `Milestone: Chromaturm v1`) that are **blocked by their child issues**. A `v1` milestone may be blocked by prerequisite milestones and prepwork, and the `v1` milestone itself may block post-v1 / new feature work.
  - **Merge trains:** Operate with **merge trains** (feature branches → Pull Requests → required CI checks / merge queue → squash-merge onto `main`; never push changes directly to `main`).

## Repo Layout & Worktree Conventions

- **Always use Orca-managed Git worktrees** under `/home/felix/_dev/workspaces/chromaturm/` for implementation work; merge verified milestones into `main` at `/home/felix/_dev/chromaturm`.
- **Keep the repo root tidy** (`Cargo.toml`, `Cargo.lock`, `README.md`, `AGENTS.md`, `docs/`, `crates/`):
  - Shared pure libraries live under `crates/lib-*` (`lib-slice-sdk`, `lib-render-desc`, `lib-crypto`) — may **never** import `core-*`, `slice-*`, or `app-*`.
  - Engine/host core crates live under `crates/core-*` (`core-sim`, `core-shell`) — may **never** import `slice-*` or `app-*`, may import `lib-*`.
  - WIT protocol definitions live inside `crates/lib-slice-sdk/wit/core-protocol.wit` (and other `crates/lib-*` crates).
  - Uniform vertical slices live under `crates/slice-*`.
  - Thin binary composition root lives under `crates/app-*` (`app-chromaturm`).
- **Zero-exception hard dependency boundaries (enforced by `crates/core-sim/tests/dependency_boundaries.rs`):**
  - `crates/lib-*` may **never** import `core-*`, `slice-*`, or `app-*` (only other `lib-*` if needed).
  - `crates/core-*` (`core-sim`, `core-shell`) may **never** import any `slice-*` or `app-*` crate (in `[dependencies]`, `[build-dependencies]`, or `[dev-dependencies]`); `core-sim` may never import `core-shell`.
  - `crates/slice-*` may **never** import `core-*` or `app-*` in `[dependencies]` or `[build-dependencies]` (dev-dep on `core-sim` only for headless integration tests); both `core-*` and `slice-*` **may** import `lib-*` crates.
  - Production code in core-sim, core-shell, and app-chromaturm is strictly slice-agnostic. Never name or depend on any slice-* crate. Discover WASI components by manifest. Only application tests may use native slice dev-dependencies.
  - Hardcoded slice enumerations are banned throughout production Rust. CI enforces chromaturm-cli check-no-slice-lists through check-all.
- **Canonical horizontal slice layout & 500-LOC cap (enforced by `crates/core-sim/tests/workspace_hygiene.rs`):**
  - Every `crates/slice-*` must have `manifest.toml`, `src/lib.rs` (thin wiring + `Slice` impl), and `src/main.rs` (uniform WASI 0.3 entry point). Any additional top-level modules under `crates/slice-*/src/` MUST belong strictly to `{sim, state, content, ui}` (`.rs` or non-empty dir) plus optional `*_tests.rs` / `tests.rs` unit tests; omit unused modules (no empty boilerplate).
  - Every non-test `.rs` file under `crates/*/src/**/*.rs` (excluding `*_tests.rs` and `tests.rs`) must be **≤ 500 lines**. Split large production modules into cohesive submodules and extract large inline `#[cfg(test)]` blocks to sibling `*_tests.rs` / `tests.rs` or `tests/`.

## Architecture & Asset Guardrails

- **No closed cross-slice enums and no `element_id` substring sniffing.** Cross-cutting slices must classify entities through ordered manifest `tags` and slice-contributed manifest or SDK data, including `naming_pool` and `[naming.pools.<name>]`. This lets 100–500+ mods compose without manual wiring.

- Source of truth: [docs/architecture.md](docs/architecture.md).
- **100% Pure Rust** (`unsafe_code = "forbid"`), zero scripting languages, strict compile-time typing across the slice boundary.
- **Zero rendering/GPU/windowing dependencies in `core-sim`:** Keep the Thin Core completely headless and deterministic.
- **One way for all:** Every gameplay feature is a uniform slice under `crates/slice-*` with its own `manifest.toml`.
- **Vertical, stateless & reactive UI:** Feature UI MUST live vertically inside its own feature slice (e.g. `slice-pawn-stats/src/ui.rs`), docking declarative panels, unified condition/augment source cards, and inline click-to-unfold accordion details into `slice-ui-base` via `lib-ui-contract` — never create horizontal `slice-ui-*` crates. Feature UI modules are pure stateless projections over authoritative slice state, and `core-shell`'s `egui` overlay is strictly stateless (rendering the latest immutable `UiTree` snapshot and translating clicks purely into typed Central Event Bus commands such as `ToggleExpandCmd`).
- **Simple voxel shapes only for agent-authored geometry:** Agents must **not** model anything more complicated than simple voxel shapes (blocky primitives / voxel assemblies). Any geometry or asset more complex than simple voxel shapes (e.g., stylized rigged colonists, beveled `.glb` furniture/props, detailed decals, VFX meshes) must be filed as a GitHub Issue with the `assets` label rather than hand-modeled in code.

## Testing Strategy

- **Headless simulation tests by default:** Test core systems, event bus routing, slices, fallbacks, persistence, and balance deterministically and headlessly via `cargo test --workspace` against `chromaturm-core`.
- **Exactly one E2E click-through user flow (no more):** Maintain **one single** end-to-end test (`crates/app-chromaturm/tests/e2e_user_journey.rs`) that exercises the full player click-through journey from start to finish (launch → Slice Changes Modal confirmation → interactive build/dispense/weather/cutaway clicks → rendered output → clean exit). Do **not** add additional E2E test suites; extend or keep that single canonical user journey up to date as major user-facing milestones land.

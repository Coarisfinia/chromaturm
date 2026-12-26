# Chromaturm — Project Agent Instructions

## Workflow & Autonomy

- **No manual code review:** The user does not review code for this project. Do **not** pause or wait for the user to approve PRs, diffs, or implementations.
- **Single subagent review gate:** Before merging a milestone worktree into `main`, run **one** independent reviewer subagent pass checking architecture alignment, correctness, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`. Address any findings, then merge into `main` autonomously.
- **Visual updates every step of the way:** Produce and display a rendered screenshot (inline visual in chat when available) at each milestone so the user can steer by visuals rather than code diffs.
- **Unattended-safe rendering:** The user may be away from their PC. Never launch a GUI window that waits indefinitely for manual closing — always support headless rendering and/or `--screenshot <path>` + `--auto-close-frames <N>` auto-exit flags.
- **Local-only Git (for now):** Keep all commits and branches local unless the user explicitly asks to publish to GitHub or another remote.

## Repo Layout & Worktree Conventions

- **Always use Orca-managed Git worktrees** under `/home/felix/_dev/workspaces/chromaturm/` for implementation work; merge verified milestones into `main` at `/home/felix/_dev/chromaturm`.
- **Keep the repo root tidy** (`Cargo.toml`, `Cargo.lock`, `README.md`, `AGENTS.md`, `docs/`, `crates/`):
  - Reusable host/shared crates live under `crates/package-*` (`package-core`, `package-slice-sdk`, `package-shell`).
  - WIT protocol definitions live inside `crates/package-slice-sdk/wit/core-protocol.wit`.
  - Uniform vertical slices live under `crates/slice-*`.

## Architecture Guardrails

- Source of truth: [docs/architecture.md](docs/architecture.md).
- **100% Pure Rust** (`unsafe_code = "forbid"`), zero scripting languages, strict compile-time typing across the slice boundary.
- **Zero rendering/GPU/windowing dependencies in `package-core`:** Keep the Thin Core completely headless and deterministic.
- **One way for all:** Every gameplay feature is a uniform slice under `crates/slice-*` with its own `manifest.toml`.

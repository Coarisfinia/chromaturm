pub fn print_usage() {
    eprintln!(
        "Usage: chromaturm-cli <subcommand> [options]

Subcommands:
  inspect-glb <path> [--json]
      Inspect a GLB 2.0 asset (SHA-256, bounds, ground, footprint, shells, materials, textures, clips).

  check-glb <path> [options]
      Run automated zero-slop quality gates (exits non-zero on failure).
      Options:
        --max-tris <N>          Maximum triangle budget (default: 20000)
        --min-height <F>        Minimum height (default: 0.05)
        --max-height <F>        Maximum height (default: 4.0)
        --min-width <F>         Minimum width (default: 0.05)
        --max-width <F>         Maximum width (default: 4.0)
        --min-depth <F>         Minimum depth (default: 0.05)
        --max-depth <F>         Maximum depth (default: 4.0)
        --ground-eps <F>        Max |min_y| ground tolerance (default: 0.05)
        --max-footprint <F>     Max horizontal XZ footprint radius (default: 2.0)
        --max-texture-bytes <N> Max embedded texture size in bytes (default: 4194304)
        --require-clips <a,b>   Comma-separated required animation clip names
        --json                  Emit machine-readable JSON

  import-asset <path> --slice <slice-id> [--name <stem>] [--assets-root <dir>] [--skip-checks] [check options]
      Validate a GLB, copy into <slice-dir>/assets/<name>.glb, and update assets.toml.

  list-slices [--workspace-root <dir>] [--json]
      Scan crates/slice-* manifests and display IDs, versions, capabilities, and asset counts.

  check-assets [--workspace-root <dir>] [--json]
      Validate every slice assets.toml catalog, SHA-256, provenance/license, and GLB quality gates.

  check-determinism [--workspace-root <dir>] [--json]
      Scan core-sim, slice-*, and lib-* for nondeterministic APIs and undocumented #[allow(...)].

  check-ui-hygiene [--workspace-root <dir>] [--json]
      Scan slice UI and egui_hud for raw Color32 literals, Unicode emojis, and bloated labels.

  check-supply-chain [--workspace-root <dir>] [--json]
      Verify SHA-pinned Actions, read-only permissions, 7-day cooldowns, deny/vet/renovate, and manifests.

  check-files [--workspace-root <dir>] [--json]
      Verify every workspace file matches the strict default-deny allowlist.

  check-i18n [--workspace-root <dir>] [--json]
      Validate locale catalogs and named arguments.
  check-no-slice-lists [--workspace-root <dir>] [--json]
      Reject hardcoded component lists and concrete dependencies in hosts.
  check-all [--workspace-root <dir>] [--json]
      Run check-assets, check-determinism, check-ui-hygiene, check-supply-chain, check-no-slice-lists, check-i18n, and check-files.

  build-slices-wasi [--out <dir>] [--release | --debug] [--offline] [--dry-run] [--workspace-root <dir>]
      Build WASI 0.3 slice components and stage the runtime slice layout.

  changelog [--from <ref>] [--to <ref>] [--tag <name>] [--repo-url <url>] [--checksums <path>] [--output <path>]
      Generate clean Markdown release notes from git history and optional SHA256SUMS.txt."
    );
}

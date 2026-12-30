//! `chromaturm-cli` entrypoint.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use app_cli::changelog;
use app_cli::checks::{CheckConfig, format_check_suite, run_all_checks};
use app_cli::commands::{ImportAssetOptions, format_slices_table, import_asset, list_slices};
use app_cli::determinism::check_determinism;
use app_cli::file_allowlist::check_files;
use app_cli::glb::{format_inspection_report, inspect_glb_file};
use app_cli::guardrails::{check_assets, format_check_all, format_guardrail_report, run_check_all};
use app_cli::supply_chain::check_supply_chain;
use app_cli::ui_hygiene::check_ui_hygiene;
use app_cli::wasi_build;

fn print_usage() {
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

  check-all [--workspace-root <dir>] [--json]
      Run check-assets, check-determinism, check-ui-hygiene, check-supply-chain, and check-files.

  build-slices-wasi [--out <dir>] [--release | --debug] [--offline] [--dry-run] [--workspace-root <dir>]
      Build WASI 0.3 slice components and stage the runtime slice layout.

  changelog [--from <ref>] [--to <ref>] [--tag <name>] [--repo-url <url>] [--checksums <path>] [--output <path>]
      Generate clean Markdown release notes from git history and optional SHA256SUMS.txt."
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }

    match args[0].as_str() {
        "inspect-glb" => cmd_inspect_glb(&args[1..]),
        "check-glb" => cmd_check_glb(&args[1..]),
        "import-asset" => cmd_import_asset(&args[1..]),
        "list-slices" => cmd_list_slices(&args[1..]),
        "check-assets" => cmd_guardrail(&args[1..], "check-assets"),
        "check-determinism" => cmd_guardrail(&args[1..], "check-determinism"),
        "check-ui-hygiene" => cmd_guardrail(&args[1..], "check-ui-hygiene"),
        "check-supply-chain" => cmd_guardrail(&args[1..], "check-supply-chain"),
        "check-files" => cmd_guardrail(&args[1..], "check-files"),
        "check-all" => cmd_guardrail(&args[1..], "check-all"),
        "build-slices-wasi" => wasi_build::run_cli(&args[1..]),
        "changelog" => changelog::run_cli(&args[1..]),
        other => {
            eprintln!("error: unknown subcommand '{other}'");
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn cmd_inspect_glb(args: &[String]) -> ExitCode {
    let mut path: Option<PathBuf> = None;
    let mut json = false;

    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            flag if flag.starts_with('-') => {
                eprintln!("error: unknown option '{flag}' for inspect-glb");
                return ExitCode::from(2);
            }
            val if path.is_none() => path = Some(PathBuf::from(val)),
            extra => {
                eprintln!("error: unexpected positional argument '{extra}'");
                return ExitCode::from(2);
            }
        }
    }

    let Some(path) = path else {
        eprintln!("error: inspect-glb requires <path>");
        return ExitCode::from(2);
    };

    match inspect_glb_file(&path) {
        Ok(report) => {
            if json {
                match serde_json::to_string_pretty(&report) {
                    Ok(s) => println!("{s}"),
                    Err(e) => {
                        eprintln!("error: failed to serialize JSON: {e}");
                        return ExitCode::from(1);
                    }
                }
            } else {
                print!("{}", format_inspection_report(&report));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn parse_check_flag(
    flag: &str,
    next_val: Option<&String>,
    config: &mut CheckConfig,
) -> Result<bool, String> {
    let val = || {
        next_val
            .map(String::as_str)
            .ok_or_else(|| format!("missing value for {flag}"))
    };
    match flag {
        "--max-tris" => {
            config.max_tris = val()?
                .parse()
                .map_err(|_| format!("invalid integer for {flag}"))?;
        }
        "--min-height" => config.min_height = parse_finite_f32(flag, val()?)?,
        "--max-height" => config.max_height = parse_finite_f32(flag, val()?)?,
        "--min-width" => config.min_width = parse_finite_f32(flag, val()?)?,
        "--max-width" => config.max_width = parse_finite_f32(flag, val()?)?,
        "--min-depth" => config.min_depth = parse_finite_f32(flag, val()?)?,
        "--max-depth" => config.max_depth = parse_finite_f32(flag, val()?)?,
        "--ground-eps" => config.ground_eps = parse_finite_f32(flag, val()?)?,
        "--max-footprint" => config.max_footprint = parse_finite_f32(flag, val()?)?,
        "--max-texture-bytes" => {
            config.max_texture_bytes = val()?
                .parse()
                .map_err(|_| format!("invalid integer for {flag}"))?;
        }
        "--require-clips" => {
            config.require_clips = val()?
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_finite_f32(flag: &str, raw: &str) -> Result<f32, String> {
    let val = raw
        .parse::<f32>()
        .map_err(|_| format!("invalid float '{raw}' for {flag}"))?;
    if !val.is_finite() {
        return Err(format!("non-finite float '{raw}' for {flag}"));
    }
    Ok(val)
}

fn cmd_check_glb(args: &[String]) -> ExitCode {
    let mut path: Option<PathBuf> = None;
    let mut json = false;
    let mut config = CheckConfig::default();

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--json" => json = true,
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            flag if flag.starts_with('-') => {
                match parse_check_flag(flag, args.get(i + 1), &mut config) {
                    Ok(true) => i += 1,
                    Ok(false) => {
                        eprintln!("error: unknown option '{flag}' for check-glb");
                        return ExitCode::from(2);
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                }
            }
            val if path.is_none() => path = Some(PathBuf::from(val)),
            extra => {
                eprintln!("error: unexpected positional argument '{extra}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let Some(path) = path else {
        eprintln!("error: check-glb requires <path>");
        return ExitCode::from(2);
    };

    let report = match inspect_glb_file(&path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let suite = run_all_checks(&report, &config);
    if json {
        match serde_json::to_string_pretty(&suite) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("error: failed to serialize JSON: {e}");
                return ExitCode::from(1);
            }
        }
    } else {
        print!("{}", format_check_suite(&suite));
    }

    if suite.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn next_flag_val<'a>(
    args: &'a [String],
    i: &mut usize,
    flag: &str,
) -> Result<&'a String, ExitCode> {
    let Some(val) = args.get(*i + 1) else {
        eprintln!("error: missing value for {flag}");
        return Err(ExitCode::from(2));
    };
    *i += 1;
    Ok(val)
}

fn cmd_import_asset(args: &[String]) -> ExitCode {
    let mut source_glb: Option<PathBuf> = None;
    let mut slice_id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut assets_root: Option<PathBuf> = None;
    let mut skip_checks = false;
    let mut check_config = CheckConfig::default();
    let mut provenance: Option<String> = None;
    let mut license: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--slice" => match next_flag_val(args, &mut i, "--slice") {
                Ok(v) => slice_id = Some(v.clone()),
                Err(code) => return code,
            },
            "--name" => match next_flag_val(args, &mut i, "--name") {
                Ok(v) => name = Some(v.clone()),
                Err(code) => return code,
            },
            "--assets-root" => match next_flag_val(args, &mut i, "--assets-root") {
                Ok(v) => assets_root = Some(PathBuf::from(v)),
                Err(code) => return code,
            },
            "--skip-checks" => skip_checks = true,
            "--provenance" => match next_flag_val(args, &mut i, "--provenance") {
                Ok(v) => provenance = Some(v.clone()),
                Err(code) => return code,
            },
            "--license" => match next_flag_val(args, &mut i, "--license") {
                Ok(v) => license = Some(v.clone()),
                Err(code) => return code,
            },
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            flag if flag.starts_with('-') => {
                match parse_check_flag(flag, args.get(i + 1), &mut check_config) {
                    Ok(true) => i += 1,
                    Ok(false) => {
                        eprintln!("error: unknown option '{flag}' for import-asset");
                        return ExitCode::from(2);
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                }
            }
            val if source_glb.is_none() => source_glb = Some(PathBuf::from(val)),
            extra => {
                eprintln!("error: unexpected positional argument '{extra}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let Some(source_glb) = source_glb else {
        eprintln!("error: import-asset requires <path>");
        return ExitCode::from(2);
    };
    let Some(slice_id) = slice_id else {
        eprintln!("error: import-asset requires --slice <slice-id>");
        return ExitCode::from(2);
    };

    let opts = ImportAssetOptions {
        source_glb,
        slice_id,
        name,
        assets_root,
        skip_checks,
        check_config,
        provenance,
        license,
    };

    match import_asset(&opts) {
        Ok(res) => {
            println!(
                "Imported '{}' into {} (sha256: {}, {} tris)\nUpdated catalog: {}",
                res.asset_name,
                res.dest_glb.display(),
                res.sha256,
                res.report.triangle_count,
                res.catalog_path.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_list_slices(args: &[String]) -> ExitCode {
    let Some((workspace_root, json)) = parse_workspace_args(args, "list-slices") else {
        return ExitCode::from(2);
    };
    match list_slices(&workspace_root) {
        Ok(slices) => {
            if json {
                print_json(&slices)
            } else {
                print!("{}", format_slices_table(&slices));
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_guardrail(args: &[String], cmd: &str) -> ExitCode {
    let Some((workspace_root, json)) = parse_workspace_args(args, cmd) else {
        return ExitCode::from(2);
    };
    if cmd == "check-all" {
        return match run_check_all(&workspace_root) {
            Ok(report) => {
                let ok = report.passed;
                let code = if json {
                    print_json(&report)
                } else {
                    print!("{}", format_check_all(&report));
                    ExitCode::SUCCESS
                };
                if ok { code } else { ExitCode::from(1) }
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        };
    }
    let res = match cmd {
        "check-assets" => check_assets(&workspace_root),
        "check-determinism" => check_determinism(&workspace_root),
        "check-ui-hygiene" => check_ui_hygiene(&workspace_root),
        "check-supply-chain" => check_supply_chain(&workspace_root),
        "check-files" => check_files(&workspace_root),
        _ => unreachable!(),
    };
    match res {
        Ok(report) => {
            let ok = report.passed;
            let code = if json {
                print_json(&report)
            } else {
                print!("{}", format_guardrail_report(&report));
                ExitCode::SUCCESS
            };
            if ok { code } else { ExitCode::from(1) }
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn parse_workspace_args(args: &[String], cmd: &str) -> Option<(PathBuf, bool)> {
    let mut workspace_root = PathBuf::from(".");
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--workspace-root" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: missing value for --workspace-root");
                    return None;
                };
                workspace_root = PathBuf::from(val);
                i += 1;
            }
            "--json" => json = true,
            "-h" | "--help" => {
                print_usage();
                std::process::exit(0);
            }
            other => {
                eprintln!("error: unknown argument '{other}' for {cmd}");
                return None;
            }
        }
        i += 1;
    }
    Some((workspace_root, json))
}

fn print_json<T: serde::Serialize>(val: &T) -> ExitCode {
    match serde_json::to_string_pretty(val) {
        Ok(s) => {
            println!("{s}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: failed to serialize JSON: {e}");
            ExitCode::from(1)
        }
    }
}

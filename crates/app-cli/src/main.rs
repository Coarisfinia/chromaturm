//! `chromaturm-cli` entrypoint.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use app_cli::checks::{CheckConfig, format_check_suite, run_all_checks};
use app_cli::commands::{ImportAssetOptions, format_slices_table, import_asset, list_slices};
use app_cli::glb::{format_inspection_report, inspect_glb_file};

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
      Scan crates/slice-* manifests and display IDs, versions, capabilities, and asset counts."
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
    let need_val = |name: &str| -> Result<&str, String> {
        next_val
            .map(String::as_str)
            .ok_or_else(|| format!("missing value for {name}"))
    };

    match flag {
        "--max-tris" => {
            config.max_tris = need_val(flag)?
                .parse::<usize>()
                .map_err(|_| format!("invalid integer for {flag}"))?;
            Ok(true)
        }
        "--min-height" => {
            config.min_height = parse_finite_f32(flag, need_val(flag)?)?;
            Ok(true)
        }
        "--max-height" => {
            config.max_height = parse_finite_f32(flag, need_val(flag)?)?;
            Ok(true)
        }
        "--min-width" => {
            config.min_width = parse_finite_f32(flag, need_val(flag)?)?;
            Ok(true)
        }
        "--max-width" => {
            config.max_width = parse_finite_f32(flag, need_val(flag)?)?;
            Ok(true)
        }
        "--min-depth" => {
            config.min_depth = parse_finite_f32(flag, need_val(flag)?)?;
            Ok(true)
        }
        "--max-depth" => {
            config.max_depth = parse_finite_f32(flag, need_val(flag)?)?;
            Ok(true)
        }
        "--ground-eps" => {
            config.ground_eps = parse_finite_f32(flag, need_val(flag)?)?;
            Ok(true)
        }
        "--max-footprint" => {
            config.max_footprint = parse_finite_f32(flag, need_val(flag)?)?;
            Ok(true)
        }
        "--max-texture-bytes" => {
            config.max_texture_bytes = need_val(flag)?
                .parse::<usize>()
                .map_err(|_| format!("invalid integer for {flag}"))?;
            Ok(true)
        }
        "--require-clips" => {
            let raw = need_val(flag)?;
            config.require_clips = raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            Ok(true)
        }
        _ => Ok(false),
    }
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

fn cmd_import_asset(args: &[String]) -> ExitCode {
    let mut source_glb: Option<PathBuf> = None;
    let mut slice_id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut assets_root: Option<PathBuf> = None;
    let mut skip_checks = false;
    let mut check_config = CheckConfig::default();

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--slice" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: missing value for --slice");
                    return ExitCode::from(2);
                };
                slice_id = Some(val.clone());
                i += 1;
            }
            "--name" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: missing value for --name");
                    return ExitCode::from(2);
                };
                name = Some(val.clone());
                i += 1;
            }
            "--assets-root" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: missing value for --assets-root");
                    return ExitCode::from(2);
                };
                assets_root = Some(PathBuf::from(val));
                i += 1;
            }
            "--skip-checks" => skip_checks = true,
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
    let mut workspace_root = PathBuf::from(".");
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--workspace-root" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: missing value for --workspace-root");
                    return ExitCode::from(2);
                };
                workspace_root = PathBuf::from(val);
                i += 1;
            }
            "--json" => json = true,
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown argument '{other}' for list-slices");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    match list_slices(&workspace_root) {
        Ok(slices) => {
            if json {
                match serde_json::to_string_pretty(&slices) {
                    Ok(s) => println!("{s}"),
                    Err(e) => {
                        eprintln!("error: failed to serialize JSON: {e}");
                        return ExitCode::from(1);
                    }
                }
            } else {
                print!("{}", format_slices_table(&slices));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

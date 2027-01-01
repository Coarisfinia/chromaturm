//! `chromaturm-cli` entrypoint.

mod usage;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use usage::print_usage;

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
        "check-i18n" => cmd_guardrail(&args[1..], "check-i18n"),
        "check-no-slice-lists" => cmd_guardrail(&args[1..], "check-no-slice-lists"),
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
        "check-i18n" => app_cli::i18n::check_i18n(&workspace_root),
        "check-no-slice-lists" => app_cli::slice_lists::check_no_slice_lists(&workspace_root),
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

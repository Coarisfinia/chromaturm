//! Chromaturm Thin Wrapper Shell Runner.
//!
//! Demonstrates the Thin Wrapper <-> Thin Core <-> Uniform Slices contract end-to-end:
//! 1. Parses and validates slice `manifest.toml` files and risk-tiered confirmation defaults.
//! 2. Mounts all four uniform slices (`slice-voxel-build`, `slice-movement`,
//!    `slice-needs`, `slice-faulty-vending`).
//! 3. Seeds the stepped cyberpunk rooftop voxel corner via `slice-voxel-build`, ticks the
//!    simulation, drains dirty chunks from `RenderDeltaConsumer`, and renders through
//!    [`chromaturm_shell::renderer::RendererBackend`].
//!
//! CLI flags:
//!   --screenshot <path>         Render the scene and write a PNG to <path>, then exit 0
//!   --width <u32>               Render width in pixels (default: 1280)
//!   --height <u32>              Render height in pixels (default: 720)
//!   --auto-close-frames <u32>   Number of frames to render before clean exit (default: 1)
//!   --cutaway-y <i32>           Floor cutaway plane height in voxels (default: 16)

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use chromaturm_core::{SliceManifest, assess_slice_change};
use chromaturm_shell::renderer::software::SoftwareRenderer;
use chromaturm_shell::renderer::{RenderFrameInput, RendererBackend};
use chromaturm_shell::scene::build_rooftop_demo_scene;
use chromaturm_shell::ui::SliceModalRow;
use chromaturm_shell::window::ShellWindowConfig;

#[derive(Debug, Clone)]
struct CliOptions {
    window: ShellWindowConfig,
    cutaway_y: i32,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            window: ShellWindowConfig::default(),
            cutaway_y: 16,
        }
    }
}

fn parse_cli_args() -> Result<CliOptions, String> {
    let mut opts = CliOptions::default();
    let mut args = env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screenshot" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --screenshot <path>".to_string())?;
                opts.window.screenshot_path = Some(PathBuf::from(value));
            }
            "--width" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --width <u32>".to_string())?;
                opts.window.width = value
                    .parse::<u32>()
                    .map_err(|e| format!("invalid --width '{value}': {e}"))?
                    .max(1);
            }
            "--height" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --height <u32>".to_string())?;
                opts.window.height = value
                    .parse::<u32>()
                    .map_err(|e| format!("invalid --height '{value}': {e}"))?
                    .max(1);
            }
            "--auto-close-frames" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --auto-close-frames <u32>".to_string())?;
                opts.window.auto_close_frames = Some(
                    value
                        .parse::<u32>()
                        .map_err(|e| format!("invalid --auto-close-frames '{value}': {e}"))?
                        .max(1),
                );
            }
            "--cutaway-y" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --cutaway-y <i32>".to_string())?;
                opts.cutaway_y = value
                    .parse::<i32>()
                    .map_err(|e| format!("invalid --cutaway-y '{value}': {e}"))?;
            }
            "--help" | "-h" => {
                println!(
                    "Usage: chromaturm [--screenshot <path>] [--width <u32>] [--height <u32>] [--auto-close-frames <u32>] [--cutaway-y <i32>]"
                );
                process::exit(0);
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
    }

    Ok(opts)
}

fn main() {
    let opts = match parse_cli_args() {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!(
                "Usage: chromaturm [--screenshot <path>] [--width <u32>] [--height <u32>] [--auto-close-frames <u32>] [--cutaway-y <i32>]"
            );
            process::exit(2);
        }
    };

    println!("=== Chromaturm Thin Wrapper (Milestone 1 Renderer) ===");

    inspect_workspace_slice_manifests();

    let scene = build_rooftop_demo_scene(opts.cutaway_y);
    println!("Mounted slices: {:?}", scene.sim.active_slice_ids());

    let mut backend: Box<dyn RendererBackend> =
        Box::new(SoftwareRenderer::new(opts.window.width, opts.window.height));
    backend.sync_dirty_chunks(scene.sim.voxels(), &scene.dirty_chunks_remeshed);

    let frame_count = opts.window.auto_close_frames.unwrap_or(1).max(1);
    let mut last_stats = Default::default();
    for _ in 0..frame_count {
        last_stats = backend.render_frame(&RenderFrameInput {
            camera: &scene.camera,
            lights: &scene.accent_lights,
            cutaway_y: scene.consumer.cutaway_y(),
        });
    }

    let runner_state = scene
        .consumer
        .renderable(scene.runner)
        .expect("runner renderable");
    println!(
        "Backend: {} | viewport: {}x{} | frames: {} | ticks: {}",
        backend.name(),
        last_stats.width,
        last_stats.height,
        frame_count,
        scene.sim.tick(),
    );
    println!(
        "Scene: solid_voxels={} | chunks={} | visible_faces={} | culled_faces={} | triangles_submitted={} | triangles_rasterized={} | active_lights={} | renderables={} | runner_face={:?} (atlas #{})",
        last_stats.solid_voxels,
        last_stats.active_chunks,
        last_stats.visible_faces,
        last_stats.culled_faces,
        last_stats.triangles_submitted,
        last_stats.triangles_rasterized,
        last_stats.active_lights,
        scene.consumer.renderable_count(),
        runner_state.expression,
        runner_state.expression_atlas_index,
    );

    if let Some(ref screenshot_path) = opts.window.screenshot_path {
        let fb = backend
            .framebuffer()
            .expect("software backend provides an RGBA framebuffer for PNG export");
        match fb.write_png(screenshot_path) {
            Ok(bytes_written) => {
                println!(
                    "Saved screenshot: {} ({}x{}, {} bytes)",
                    screenshot_path.display(),
                    fb.width(),
                    fb.height(),
                    bytes_written,
                );
            }
            Err(err) => {
                eprintln!(
                    "error: failed to write screenshot to {}: {err}",
                    screenshot_path.display()
                );
                process::exit(1);
            }
        }
    }
}

fn inspect_workspace_slice_manifests() {
    let manifest_paths = [
        "crates/slice-voxel-build/manifest.toml",
        "crates/slice-movement/manifest.toml",
        "crates/slice-needs/manifest.toml",
        "crates/slice-faulty-vending/manifest.toml",
    ];

    for rel in manifest_paths {
        let path = Path::new(rel);
        if let Ok(raw) = fs::read_to_string(path) {
            match SliceManifest::parse_toml(&raw) {
                Ok(manifest) => {
                    let assessment = assess_slice_change(&manifest, "dev-local-sha256", None);
                    let row = SliceModalRow::from_assessment(&assessment);
                    println!(
                        "  [manifest] {} v{} -> default_checked={} ({:?}), elements={}",
                        row.slice_id,
                        manifest.version,
                        row.checked,
                        row.badge.unwrap_or("none"),
                        manifest.elements.len(),
                    );
                }
                Err(err) => {
                    eprintln!("  [manifest] FAILED to parse {rel}: {err}");
                }
            }
        }
    }
}

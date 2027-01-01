//! Chromaturm Thin Binary Composition Root (`chromaturm`).
//!
//! Wires `core-sim` + `core-shell` + `lib-render-desc` + discovered WASI components.
//! Consumes voxel chunks exclusively through `RenderDeltaConsumer::chunks()` (never reading
//! `Simulation::voxels()` directly).
//!
//! CLI flags:
//!   --backend <wgpu|software>   Renderer backend (default: software; wgpu uses real GPU)
//!   --windowed                  Open a real `winit` + `wgpu::Surface` window (auto-closes via --auto-close-frames)
//!   --screenshot <path>         Render the scene and write a PNG to <path>, then exit 0
//!   --width <u32>               Render width in pixels (default: 1280)
//!   --height <u32>              Render height in pixels (default: 720)
//!   --auto-close-frames <u32>   Number of frames to render before clean exit (default: 1)
//!   --cutaway-y <i32>           Floor cutaway plane height in voxels (default: 16, or 24 with --tower-25d)
//!   --camera <tactical|closeup|side-macro|side-room> Camera framing preset (default: tactical, or side-macro with --tower-25d)
//!   --acid-rain                 Run live AcidDownpour via Event Bus
//!   --stress-city               Profile the 500-component synthetic city and exit
//!   --stress-200                Launch 200+ pawn multi-story cyberpunk enclave & print PerfSnapshot
//!   --tower-25d                 Launch 4-story 2.5D side-view cross-section cyberpunk tower diorama
//!   --pseudo-l10n               Deterministically expand HUD strings by ~40% to catch layout clipping

use std::env;
use std::ops::Sub;
use std::path::PathBuf;
use std::process;

use app_chromaturm::scene::{
    build_rooftop_demo_scene, build_stress_200_enclave_scene, build_tower_25d_scene, project_hud,
};
use chromaturm_shell::renderer::software::SoftwareRenderer;
use chromaturm_shell::renderer::wgpu_backend::WgpuBackend;
use chromaturm_shell::renderer::{CameraPreset, RenderFrameInput, RendererBackend};
use chromaturm_shell::window::{ShellWindowConfig, WindowSceneData, run_windowed_wgpu};

const CLI_USAGE: &str = "Usage: chromaturm [--backend <wgpu|software>] [--windowed] [--screenshot <path>] [--width <u32>] [--height <u32>] [--auto-close-frames <u32>] [--cutaway-y <i32>] [--camera <tactical|closeup|side-macro|side-room>] [--acid-rain] [--stress-city] [--stress-200] [--tower-25d] [--pseudo-l10n]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BackendChoice {
    #[default]
    Software,
    Wgpu,
}

impl BackendChoice {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.to_ascii_lowercase().as_str() {
            "software" | "cpu" => Ok(Self::Software),
            "wgpu" | "gpu" => Ok(Self::Wgpu),
            other => Err(format!(
                "invalid --backend '{other}': expected 'wgpu' or 'software'"
            )),
        }
    }
}

#[derive(Debug, Clone)]
struct CliOptions {
    window: ShellWindowConfig,
    backend: BackendChoice,
    backend_explicit: bool,
    windowed: bool,
    cutaway_y: i32,
    cutaway_y_explicit: bool,
    camera_preset: CameraPreset,
    camera_explicit: bool,
    acid_rain: bool,
    stress_city: bool,
    stress_200: bool,
    tower_25d: bool,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            window: ShellWindowConfig::default(),
            backend: BackendChoice::Software,
            backend_explicit: false,
            windowed: false,
            cutaway_y: 16,
            cutaway_y_explicit: false,
            camera_preset: CameraPreset::Tactical,
            camera_explicit: false,
            acid_rain: false,
            stress_city: false,
            stress_200: false,
            tower_25d: false,
        }
    }
}

fn parse_cli_args() -> Result<CliOptions, String> {
    parse_cli_args_from(env::args().skip(1))
}

fn parse_cli_args_from<I>(args: I) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = String>,
{
    let mut opts = CliOptions::default();
    let mut explicit_frames = false;
    let mut args = args.into_iter();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--backend" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --backend <wgpu|software>".to_string())?;
                opts.backend = BackendChoice::parse(&value)?;
                opts.backend_explicit = true;
            }
            "--windowed" => {
                opts.windowed = true;
            }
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
                explicit_frames = true;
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
                opts.cutaway_y_explicit = true;
            }
            "--camera" => {
                let value = args.next().ok_or_else(|| {
                    "missing value for --camera <tactical|closeup|side-macro|side-room>".to_string()
                })?;
                opts.camera_preset = CameraPreset::parse(&value)?;
                opts.camera_explicit = true;
            }
            "--acid-rain" => {
                opts.acid_rain = true;
            }
            "--stress-city" => opts.stress_city = true,
            "--stress-200" => {
                opts.stress_200 = true;
            }
            "--tower-25d" => {
                opts.tower_25d = true;
            }
            "--pseudo-l10n" => {
                opts.window.pseudo_l10n = true;
            }
            "--help" | "-h" => {
                println!("{CLI_USAGE}");
                process::exit(0);
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
    }

    if opts.stress_city {
        if !explicit_frames {
            opts.window.auto_close_frames = Some(11);
        }
        if opts.windowed
            || opts.tower_25d
            || opts.stress_200
            || opts.cutaway_y_explicit
            || opts.camera_explicit
            || opts.acid_rain
        {
            return Err("--stress-city uses a fixed headless scenario and camera".into());
        }
        if !opts.backend_explicit {
            opts.backend = BackendChoice::Wgpu;
        }
    }
    if opts.tower_25d {
        if !opts.cutaway_y_explicit {
            opts.cutaway_y = 24;
        }
        if !opts.camera_explicit {
            opts.camera_preset = CameraPreset::SideMacro;
        }
    }

    if opts.windowed {
        if !opts.backend_explicit {
            opts.backend = BackendChoice::Wgpu;
        } else if opts.backend != BackendChoice::Wgpu {
            return Err("--windowed mode requires --backend wgpu".to_string());
        }
    }

    Ok(opts)
}

fn main() {
    let opts = match parse_cli_args() {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!("{CLI_USAGE}");
            process::exit(2);
        }
    };

    println!("=== Chromaturm Thin Wrapper (Step 2 v1 Real GPU wgpu + Software Renderer) ===");

    let scene = if opts.stress_city {
        app_chromaturm::scene::build_stress_city(opts.cutaway_y)
    } else if opts.tower_25d {
        build_tower_25d_scene(opts.cutaway_y, opts.camera_preset, opts.acid_rain)
    } else if opts.stress_200 {
        build_stress_200_enclave_scene(opts.cutaway_y, opts.camera_preset, opts.acid_rain)
    } else {
        build_rooftop_demo_scene(opts.cutaway_y, opts.camera_preset, opts.acid_rain)
    };
    let mut scene = scene.unwrap_or_else(|err| {
        eprintln!("error: scenario startup failed: {err}");
        process::exit(1)
    });
    if !opts.stress_city {
        println!("Mounted slices: {:?}", scene.sim.active_slice_ids());
    }

    let camera_dist = scene.camera.position.sub(scene.camera.target).length();
    let visual_scale = opts.window.scale_for_camera_distance(camera_dist);
    let dynamic_mesh = scene.build_dynamic_mesh(Some(camera_dist));

    if opts.windowed {
        let report = match run_windowed_wgpu(
            &opts.window,
            WindowSceneData {
                chunks: scene.consumer.chunks(),
                dirty_chunks: &scene.dirty_chunks_remeshed,
                palette: scene.palette.clone(),
                camera: &scene.camera,
                lights: &scene.accent_lights,
                cutaway_y: scene.consumer.cutaway_y(),
                front_cutaway_z: scene.consumer.front_cutaway_z(),
                dynamic_mesh: Some(&dynamic_mesh),
                weather: scene.weather,
                ui_tree: scene.ui_tree.clone(),
                project: &mut |cmd| project_hud(&mut scene.sim, Some(cmd)).ok().flatten(),
            },
        ) {
            Ok(report) => report,
            Err(err) => {
                eprintln!("error: windowed wgpu run failed: {err}");
                process::exit(1);
            }
        };

        println!("GPU Adapter: {}", report.adapter_summary);
        print_scene_telemetry(
            "wgpu-gpu-renderer (windowed)",
            report.last_stats,
            &scene,
            visual_scale,
            camera_dist,
            report.frames_rendered,
        );
        if let (Some(path), Some(bytes)) = (&opts.window.screenshot_path, report.screenshot_bytes) {
            println!(
                "Saved screenshot: {} ({}x{}, {} bytes)",
                path.display(),
                report.last_stats.width,
                report.last_stats.height,
                bytes,
            );
        }
        return;
    }

    let mut backend: Box<dyn RendererBackend> = match opts.backend {
        BackendChoice::Software => Box::new(SoftwareRenderer::with_palette(
            opts.window.width,
            opts.window.height,
            scene.palette.clone(),
        )),
        BackendChoice::Wgpu => match WgpuBackend::with_palette(
            opts.window.width,
            opts.window.height,
            scene.palette.clone(),
        ) {
            Ok(gpu) => {
                println!("GPU Adapter: {}", gpu.adapter_summary());
                Box::new(gpu)
            }
            Err(err) => {
                eprintln!("error: failed to initialize wgpu backend: {err}");
                process::exit(1);
            }
        },
    };

    backend.set_cutaway_y(scene.consumer.cutaway_y());
    backend.set_front_cutaway_z(scene.consumer.front_cutaway_z());
    backend.set_pseudo_l10n(opts.window.pseudo_l10n);
    backend.sync_dirty_chunks(scene.consumer.chunks(), &scene.dirty_chunks_remeshed);

    let frame_count = opts.window.auto_close_frames.unwrap_or(1).max(1);
    let mut last_stats = Default::default();
    let mut warm_frames = Vec::new();
    for frame in 0..frame_count {
        if opts.stress_city {
            for (i, light) in scene.accent_lights.iter_mut().enumerate() {
                light.intensity = 1.6 + ((frame as usize + i) % 10) as f32 * 0.1;
            }
        }
        last_stats = backend.render_frame(&RenderFrameInput {
            camera: &scene.camera,
            lights: &scene.accent_lights,
            cutaway_y: scene.consumer.cutaway_y(),
            front_cutaway_z: scene.consumer.front_cutaway_z(),
            dynamic_mesh: Some(&dynamic_mesh),
            weather: scene.weather,
            ui_tree: scene.ui_tree.as_ref(),
        });
        if opts.stress_city && (frame > 0 || frame_count == 1) {
            warm_frames.push(last_stats.render_us);
        }
    }
    if opts.stress_city {
        warm_frames.sort_unstable();
        let median = warm_frames[(warm_frames.len() - 1) / 2] as f64 / 1000.;
        println!(
            "city frames={} frame_ms_p50={median:.3} (including readback)",
            warm_frames.len()
        );
        if last_stats.active_lights < 64
            || last_stats.dynamic_entities < 600
            || last_stats.visible_faces == 0
            || last_stats.triangles_submitted == 0
            || (!cfg!(debug_assertions)
                && median
                    > match opts.backend {
                        BackendChoice::Software => 5000.,
                        BackendChoice::Wgpu => 1000.,
                    })
        {
            eprintln!("city frame budget or render workload failed");
            process::exit(1);
        }
    }

    print_scene_telemetry(
        backend.name(),
        last_stats,
        &scene,
        visual_scale,
        camera_dist,
        frame_count,
    );

    if let Some(ref screenshot_path) = opts.window.screenshot_path {
        let fb = backend
            .framebuffer()
            .expect("renderer backend provides an RGBA framebuffer for PNG export");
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

fn print_scene_telemetry(
    backend_name: &str,
    last_stats: chromaturm_shell::renderer::FrameStats,
    scene: &app_chromaturm::scene::RooftopDemoScene,
    visual_scale: chromaturm_shell::window::VisualScale,
    camera_dist: f32,
    frame_count: u32,
) {
    let runner_vending_state = scene
        .consumer
        .renderable(scene.runner_vending)
        .expect("vending runner renderable");
    let runner_rooftop_state = scene
        .consumer
        .renderable(scene.runner_rooftop)
        .expect("rooftop runner renderable");

    println!(
        "Backend: {} | viewport: {}x{} | camera: {} ({:?}, dist={:.1}) | cutaway_y: {} | frames: {} | ticks: {}",
        backend_name,
        last_stats.width,
        last_stats.height,
        scene.camera_preset.as_str(),
        visual_scale,
        camera_dist,
        scene.consumer.cutaway_y(),
        frame_count,
        scene.sim.tick(),
    );
    if let Some(w) = scene.weather {
        println!(
            "Weather (lib-render-desc): phase={:?} | intensity={:.2} | tick_in_phase={}/{} | rain_streaks={}",
            w.phase, w.intensity, w.phase_tick, w.phase_duration, last_stats.rain_streaks
        );
    }
    println!(
        "Scene: cached_solid_voxels={} | visible_voxels={} | chunks={} | visible_faces={} | culled_faces={} | entities_drawn={}/{} | sparks={} | triangles_submitted={} | triangles_rasterized={} | active_lights={}",
        scene.consumer.solid_voxel_count(),
        last_stats.solid_voxels,
        last_stats.active_chunks,
        last_stats.visible_faces,
        last_stats.culled_faces,
        last_stats.dynamic_entities,
        scene.consumer.renderable_count(),
        last_stats.spark_bursts,
        last_stats.triangles_submitted,
        last_stats.triangles_rasterized,
        last_stats.active_lights,
    );
    println!(
        "Runners: ground_sheltered={:?} (atlas #{}) | rooftop_exposed={:?} (atlas #{})",
        runner_vending_state.expression,
        runner_vending_state.expression_atlas_index,
        runner_rooftop_state.expression,
        runner_rooftop_state.expression_atlas_index,
    );

    let perf = scene.sim.perf_snapshot();
    let hottest = perf.hottest_slice().map_or("none".to_string(), |s| {
        format!("{} (p95={}us, max={}us)", s.slice_id, s.p95_us, s.max_us)
    });
    println!(
        "PerfSnapshot: samples={} | entities={} | tick_us(p50={}, p95={}, max={}, last={}) | hottest={} | remesh_us={} | render_us={}",
        perf.sample_count,
        perf.active_entities(),
        perf.p50_us,
        perf.p95_us,
        perf.max_us,
        perf.last_us,
        hottest,
        last_stats.remesh_us,
        last_stats.render_us,
    );
    for slice in perf.slices.iter().take(30) {
        println!(
            "  [perf-slice] {:22} last={:5}us p95={:5}us max={:5}us soft_overruns={} warn={}",
            slice.slice_id,
            slice.last_us,
            slice.p95_us,
            slice.max_us,
            slice.soft_overrun_count,
            slice.soft_warning,
        );
    }
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;

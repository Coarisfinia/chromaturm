//! Step 2 `winit` + `wgpu` windowing and presentation runner (Architecture Section 5).
//!
//! Provides:
//! - [`ShellWindowConfig`] and [`VisualScale`] shared by headless and windowed runs.
//! - [`run_windowed_wgpu`]: a real `winit 0.30` + `wgpu::Surface` windowed runner that
//!   renders frames directly to Wayland / X11 / Windows / macOS swapchains and cleanly
//!   auto-exits once [`ShellWindowConfig::auto_close_frames`] is reached (never hanging
//!   unattended sessions).

use std::error::Error;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use chromaturm_core::ChunkCoord;
use lib_render_desc::{MaterialPalette, WeatherVisualState};
use lib_ui_contract::UiTree;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::render_consumer::ChunkSnapshotCache;
use crate::renderer::entities::DynamicVoxelMesh;
use crate::renderer::wgpu_backend::{WgpuBackend, WgpuInitError};
use crate::renderer::{Camera, FrameStats, PointLight, RenderFrameInput, RendererBackend};

/// Window and presentation configuration for Shell startup (`SoftwareRenderer` or `winit`/`wgpu`).
#[derive(Debug, Clone, PartialEq)]
pub struct ShellWindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub optical_zoom_threshold: f32,
    /// Optional automated frame budget so non-interactive runs always exit cleanly.
    pub auto_close_frames: Option<u32>,
    /// Optional PNG export path triggered after rendering the scene.
    pub screenshot_path: Option<PathBuf>,
    /// When `true`, deterministically expands HUD strings by ~40% to surface layout clipping.
    pub pseudo_l10n: bool,
}

impl Default for ShellWindowConfig {
    fn default() -> Self {
        Self {
            title: "Chromaturm".to_string(),
            width: 1280,
            height: 720,
            optical_zoom_threshold: 18.0,
            auto_close_frames: Some(1),
            screenshot_path: None,
            pseudo_l10n: false,
        }
    }
}

/// Active visual scale selected by camera zoom distance (Section 5.B).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualScale {
    /// Zoomed-out Tactical Netrunner View (crisp voxel silhouettes + data overlays).
    TacticalVoxel,
    /// Zoomed-in Live Optical Feed (smooth Stylized PBR colonists + wet neon interiors).
    OpticalPbr,
}

impl ShellWindowConfig {
    pub fn scale_for_camera_distance(&self, distance: f32) -> VisualScale {
        if distance >= self.optical_zoom_threshold {
            VisualScale::TacticalVoxel
        } else {
            VisualScale::OpticalPbr
        }
    }
}

pub type SceneUpdate<'a> = dyn FnMut(
        Vec<lib_ui_contract::UiAction>,
        &mut WgpuBackend,
        &mut Camera,
        &mut Option<DynamicVoxelMesh>,
        &mut Option<UiTree>,
    ) + 'a;
/// Immutable scene snapshot handed to [`run_windowed_wgpu`] for windowed presentation.
pub struct WindowSceneData<'a> {
    pub chunks: &'a ChunkSnapshotCache,
    pub dirty_chunks: &'a [ChunkCoord],
    pub palette: MaterialPalette,
    pub camera: Camera,
    pub lights: &'a [PointLight],
    pub cutaway_y: i32,
    pub front_cutaway_z: Option<i32>,
    pub dynamic_mesh: Option<DynamicVoxelMesh>,
    pub weather: Option<WeatherVisualState>,
    pub ui_tree: Option<UiTree>,
    pub update: &'a mut SceneUpdate<'a>,
}

impl std::fmt::Debug for WindowSceneData<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowSceneData")
            .field("ui_tree", &self.ui_tree)
            .finish_non_exhaustive()
    }
}

/// Summary returned after [`run_windowed_wgpu`] exits cleanly.
#[derive(Debug, Clone)]
pub struct WindowRunReport {
    pub adapter_summary: String,
    pub frames_rendered: u32,
    pub last_stats: FrameStats,
    pub screenshot_bytes: Option<usize>,
}

/// Error returned if creating a `winit` window, `wgpu::Surface`, or saving a screenshot fails.
#[derive(Debug)]
pub enum WindowRunError {
    EventLoop(String),
    WindowCreation(String),
    SurfaceCreation(String),
    GpuInit(WgpuInitError),
    ScreenshotIo(String),
}

impl fmt::Display for WindowRunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EventLoop(e) => write!(f, "failed to create winit event loop: {e}"),
            Self::WindowCreation(e) => write!(f, "failed to create OS window: {e}"),
            Self::SurfaceCreation(e) => write!(f, "failed to create wgpu surface: {e}"),
            Self::GpuInit(e) => write!(f, "{e}"),
            Self::ScreenshotIo(e) => write!(f, "failed to write screenshot: {e}"),
        }
    }
}

impl Error for WindowRunError {}

/// Upper bound on consecutive recoverable swapchain acquire retries so an
/// unattended `--windowed --auto-close-frames` run can never livelock.
const MAX_CONSECUTIVE_SURFACE_RETRIES: u32 = 16;

struct ActiveWindowState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    backend: WgpuBackend,
    egui_state: egui_winit::State,
}

struct WindowedApp<'a> {
    config: &'a ShellWindowConfig,
    scene: WindowSceneData<'a>,
    target_frames: Option<u32>,
    state: Option<ActiveWindowState>,
    frames_rendered: u32,
    consecutive_surface_retries: u32,
    last_stats: FrameStats,
    adapter_summary: String,
    screenshot_bytes: Option<usize>,
    fatal_error: Option<WindowRunError>,
}

impl<'a> WindowedApp<'a> {
    fn initialize_window(&mut self, event_loop: &ActiveEventLoop) -> Result<(), WindowRunError> {
        let attrs = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_inner_size(LogicalSize::new(
                self.config.width.max(1),
                self.config.height.max(1),
            ));
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| WindowRunError::WindowCreation(e.to_string()))?,
        );

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..Default::default()
        });
        let surface = instance
            .create_surface(Arc::clone(&window))
            .map_err(|e| WindowRunError::SurfaceCreation(e.to_string()))?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or(WindowRunError::GpuInit(WgpuInitError::NoAdapterFound))?;

        let adapter_info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("chromaturm-windowed-device"),
                required_features: wgpu::Features::empty(),
                required_limits:
                    wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| WindowRunError::GpuInit(WgpuInitError::RequestDeviceFailed(e.to_string())))?;

        let physical_size = window.inner_size();
        let width = physical_size.width.max(1);
        let height = physical_size.height.max(1);

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| {
                WindowRunError::SurfaceCreation(
                    "wgpu surface reported zero supported texture formats".to_string(),
                )
            })?;
        let alpha_mode = caps.alpha_modes.first().copied().ok_or_else(|| {
            WindowRunError::SurfaceCreation(
                "wgpu surface reported zero supported alpha modes".to_string(),
            )
        })?;

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: Vec::new(),
        };
        surface.configure(&device, &surface_config);

        let mut backend = WgpuBackend::from_device(
            device,
            queue,
            adapter_info,
            width,
            height,
            self.scene.palette.clone(),
        );
        backend.set_cutaway_y(self.scene.cutaway_y);
        backend.set_front_cutaway_z(self.scene.front_cutaway_z);
        backend.set_pseudo_l10n(self.config.pseudo_l10n);
        backend.sync_dirty_chunks(self.scene.chunks, self.scene.dirty_chunks);
        self.adapter_summary = backend.adapter_summary();

        let egui_state = egui_winit::State::new(
            backend.surface_egui_context(surface_config.format),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        window.request_redraw();
        self.state = Some(ActiveWindowState {
            window,
            surface,
            surface_config,
            backend,
            egui_state,
        });
        Ok(())
    }

    fn render_one_frame(&mut self, event_loop: &ActiveEventLoop) {
        let Some(state) = self.state.as_mut() else {
            return;
        };

        let frame_input = RenderFrameInput {
            camera: &self.scene.camera,
            lights: self.scene.lights,
            cutaway_y: self.scene.cutaway_y,
            front_cutaway_z: self.scene.front_cutaway_z,
            dynamic_mesh: self.scene.dynamic_mesh.as_ref(),
            weather: self.scene.weather,
            ui_tree: self.scene.ui_tree.as_ref(),
        };

        let output = match state.surface.get_current_texture() {
            Ok(tex) => {
                self.consecutive_surface_retries = 0;
                tex
            }
            Err(err @ (wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated)) => {
                self.consecutive_surface_retries += 1;
                if self.consecutive_surface_retries > MAX_CONSECUTIVE_SURFACE_RETRIES {
                    self.fatal_error = Some(WindowRunError::SurfaceCreation(format!(
                        "exceeded {MAX_CONSECUTIVE_SURFACE_RETRIES} consecutive surface retries: {err}"
                    )));
                    event_loop.exit();
                    return;
                }
                state
                    .surface
                    .configure(state.backend.device(), &state.surface_config);
                state.window.request_redraw();
                return;
            }
            Err(err @ wgpu::SurfaceError::Timeout) => {
                self.consecutive_surface_retries += 1;
                if self.consecutive_surface_retries > MAX_CONSECUTIVE_SURFACE_RETRIES {
                    self.fatal_error = Some(WindowRunError::SurfaceCreation(format!(
                        "exceeded {MAX_CONSECUTIVE_SURFACE_RETRIES} consecutive surface timeouts: {err}"
                    )));
                    event_loop.exit();
                    return;
                }
                state.window.request_redraw();
                return;
            }
            Err(err) => {
                self.fatal_error = Some(WindowRunError::SurfaceCreation(err.to_string()));
                event_loop.exit();
                return;
            }
        };

        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let raw_input = state.egui_state.take_egui_input(&state.window);
        self.last_stats = state.backend.render_to_surface_with_egui_input(
            &frame_input,
            &view,
            state.surface_config.format,
            Some(raw_input),
        );
        output.present();
        self.frames_rendered += 1;

        let should_exit = self
            .target_frames
            .is_some_and(|limit| self.frames_rendered >= limit);
        if should_exit {
            if let Some(ref screenshot_path) = self.config.screenshot_path {
                self.last_stats = state.backend.render_frame(&frame_input);
                if let Some(fb) = state.backend.framebuffer() {
                    match fb.write_png(screenshot_path) {
                        Ok(bytes) => self.screenshot_bytes = Some(bytes),
                        Err(err) => {
                            self.fatal_error = Some(WindowRunError::ScreenshotIo(format!(
                                "{}: {err}",
                                screenshot_path.display()
                            )));
                        }
                    }
                }
            }
            event_loop.exit();
        } else {
            let actions = state.backend.drain_ui_actions();
            (self.scene.update)(
                actions,
                &mut state.backend,
                &mut self.scene.camera,
                &mut self.scene.dynamic_mesh,
                &mut self.scene.ui_tree,
            );
            state.window.request_redraw();
        }
    }
}

impl ApplicationHandler for WindowedApp<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_none()
            && let Err(err) = self.initialize_window(event_loop)
        {
            self.fatal_error = Some(err);
            event_loop.exit();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if let Some(state) = self.state.as_mut() {
            let _ = state.egui_state.on_window_event(&state.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key: Key::Named(NamedKey::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => {
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                if let Some(state) = self.state.as_mut()
                    && new_size.width > 0
                    && new_size.height > 0
                {
                    state.surface_config.width = new_size.width;
                    state.surface_config.height = new_size.height;
                    state
                        .surface
                        .configure(state.backend.device(), &state.surface_config);
                    state.backend.resize(new_size.width, new_size.height);
                    state.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                self.render_one_frame(event_loop);
            }
            _ => {}
        }
    }
}

/// Opens a real OS window via `winit`, renders with [`WgpuBackend`] onto a `wgpu::Surface`,
/// optionally captures a PNG screenshot, and auto-exits cleanly after `config.auto_close_frames`.
pub fn run_windowed_wgpu<'a>(
    config: &'a ShellWindowConfig,
    scene: WindowSceneData<'a>,
) -> Result<WindowRunReport, WindowRunError> {
    let event_loop = EventLoop::new().map_err(|e| WindowRunError::EventLoop(e.to_string()))?;
    event_loop.set_control_flow(ControlFlow::Poll);

    // Guarantee `--screenshot` runs never hang waiting for manual closing.
    let target_frames = match (config.auto_close_frames, config.screenshot_path.is_some()) {
        (Some(n), _) => Some(n.max(1)),
        (None, true) => Some(1),
        (None, false) => None,
    };

    let mut app = WindowedApp {
        config,
        scene,
        target_frames,
        state: None,
        frames_rendered: 0,
        consecutive_surface_retries: 0,
        last_stats: FrameStats::default(),
        adapter_summary: String::new(),
        screenshot_bytes: None,
        fatal_error: None,
    };

    event_loop
        .run_app(&mut app)
        .map_err(|e| WindowRunError::EventLoop(e.to_string()))?;

    if let Some(err) = app.fatal_error {
        return Err(err);
    }

    Ok(WindowRunReport {
        adapter_summary: app.adapter_summary,
        frames_rendered: app.frames_rendered,
        last_stats: app.last_stats,
        screenshot_bytes: app.screenshot_bytes,
    })
}

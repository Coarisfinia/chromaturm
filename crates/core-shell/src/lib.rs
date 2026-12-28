//! Chromaturm Thin Wrapper (`chromaturm-shell`).
//!
//! Consumes the Thin Core's strictly typed [`chromaturm_core::RenderDelta`] stream
//! (including copy-on-write voxel chunk snapshots) and data-driven visual descriptors
//! from [`lib_render_desc`], dispatching player/UI input back onto the Core event bus
//! as typed [`chromaturm_core::CoreCommand`]s.
//!
//! Has zero compile-time knowledge of any concrete `slice-*` crate.

pub mod app_session;
pub mod catalog;
pub mod egui_hud;
pub mod render_consumer;
pub mod renderer;
pub mod ui;
pub mod window;

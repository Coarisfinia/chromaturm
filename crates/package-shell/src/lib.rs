//! Chromaturm Thin Wrapper (`chromaturm-shell`).
//!
//! Consumes the Thin Core's strictly typed [`chromaturm_core::RenderDelta`] stream
//! and dispatches player/UI input back onto the Core event bus as typed
//! [`chromaturm_core::CoreCommand`]s.

pub mod app_session;
pub mod render_consumer;
pub mod renderer;
pub mod scene;
pub mod ui;
pub mod window;

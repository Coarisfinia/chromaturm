//! Chromaturm CLI library: pure-Rust GLB 2.0 inspection, zero-slop quality gates,
//! asset importing, workspace slice discovery, and CI anti-slop guardrails.

pub mod changelog;
pub mod checks;
pub mod commands;
pub mod determinism;
pub mod file_allowlist;
pub mod glb;
pub mod guardrails;
pub mod i18n;
pub mod slice_lists;
pub mod supply_chain;
pub mod ui_hygiene;
pub mod wasi_build;

//! Shared egui interface of Syncthing Tray (Rust).
//!
//! This step provides the first-run wizard and the settings screen. The shell
//! (`st-desktop`) owns the window and runs the network actions off the UI
//! thread; this crate only draws the screens and keeps the state.

pub mod app;
pub mod theme;
pub mod wizard;

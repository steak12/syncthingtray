//! Shared egui interface of Syncthing Tray (Rust).
//!
//! It contains the main desktop interface (summary bar, overview, folders,
//! devices, traffic, journal), the settings page, the first-run wizard and the
//! background session that talks to Syncthing. The shell (`st-desktop`) owns
//! the window and the runtime; this crate only draws the screens and keeps
//! the state.

pub mod app;
pub mod dashboard;
pub mod session;
pub mod theme;
pub mod wizard;

//! Core library of Syncthing Tray (Rust).
//!
//! This crate has no UI dependency. It contains:
//!
//! - [`client`]: REST client for the Syncthing v1 and v2 APIs (including long polling events);
//! - [`model`]: data model (folders, devices, statistics, completion, statuses);
//! - [`events`]: typed parsing of the event stream;
//! - [`state`]: applies config, status, connections and events to build the current state;
//! - [`settings`]: application settings stored as TOML;
//! - [`syncthing_config`]: reads Syncthing's own `config.xml` (URL and API key);
//! - [`launcher`]: starts and stops an external Syncthing binary;
//! - [`autostart`]: enables or disables autostart on Windows, Linux and macOS;
//! - [`notifier`]: turns state changes into high-level notifications.
//!
//! Syncthing Tray (Rust) is a rewrite of Syncthing Tray by Martchus and is
//! distributed under the GNU General Public License v2.0 or later.

pub mod autostart;
pub mod client;
pub mod error;
pub mod events;
pub mod launcher;
pub mod model;
pub mod notifier;
pub mod settings;
pub mod state;
pub mod syncthing_config;

pub use client::{ApiFlavor, ClientConfig, SyncthingClient};
pub use error::{Error, Result};
pub use events::{Event, RawEvent};
pub use model::{
    compute_percentage, format_rate, format_size, parse_time, Completion, Dev, DevStatus, Dir,
    DirStatus, DirType, EventId, FolderSummary, ItemError, Need, OverallStatus, Statistics,
    SystemError,
};
pub use notifier::{Notification, NotificationKind, Notifier};
pub use settings::{AppSettings, ConnectionSettings, NotificationSettings, ThemeMode};
pub use state::{LastFile, OverallDirStatistics, StateChange, SyncthingState};

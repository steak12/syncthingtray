//! Application settings, stored as TOML in the user configuration directory.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::client::{
    ClientConfig, SyncthingClient, DEFAULT_LONG_POLL_TIMEOUT, DEFAULT_REQUEST_TIMEOUT,
};
use crate::error::{Error, Result};

/// Directory name used for the settings and autostart entries.
pub const APP_DIR: &str = "syncthingtray-rs";
/// Name shown to the user.
pub const APP_NAME: &str = "Syncthing Tray";

/// User interface theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// Settings of the connection to Syncthing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionSettings {
    /// GUI address, for example `http://localhost:8384`.
    pub url: String,
    /// API key of the Syncthing GUI.
    pub api_key: String,
    /// True when basic auth credentials are sent in addition to the API key.
    pub auth_enabled: bool,
    pub username: String,
    pub password: String,
    /// True when the built-in launcher starts Syncthing with the application.
    pub launch_syncthing: bool,
    /// True when the built-in Syncthing is stopped when the application closes.
    pub stop_syncthing_on_exit: bool,
    /// Path of the Syncthing binary; empty means auto-detection.
    pub syncthing_binary: String,
    /// Extra command line arguments for Syncthing.
    pub syncthing_args: String,
    /// Syncthing home directory (`STHOMEDIR`); empty means the Syncthing default.
    pub syncthing_home: String,
    /// Interval between two `system/connections` requests (traffic statistics).
    pub traffic_poll_interval_ms: u64,
    /// Interval between two `stats/device` requests.
    pub dev_stats_poll_interval_ms: u64,
    /// Interval between two `system/error` requests.
    pub errors_poll_interval_ms: u64,
    /// Delay before reconnecting after a lost connection.
    pub reconnect_interval_ms: u64,
    /// Timeout of normal API requests.
    pub request_timeout_ms: u64,
    /// Timeout of long polling event requests.
    pub long_polling_timeout_ms: u64,
    /// Limit of disk events returned per request.
    pub disk_event_limit: u32,
}

impl Default for ConnectionSettings {
    fn default() -> Self {
        Self {
            url: "http://localhost:8384".to_string(),
            api_key: String::new(),
            auth_enabled: false,
            username: String::new(),
            password: String::new(),
            launch_syncthing: false,
            stop_syncthing_on_exit: false,
            syncthing_binary: String::new(),
            syncthing_args: String::new(),
            syncthing_home: String::new(),
            traffic_poll_interval_ms: 5_000,
            dev_stats_poll_interval_ms: 60_000,
            errors_poll_interval_ms: 30_000,
            reconnect_interval_ms: 30_000,
            request_timeout_ms: DEFAULT_REQUEST_TIMEOUT.as_millis() as u64,
            long_polling_timeout_ms: DEFAULT_LONG_POLL_TIMEOUT.as_millis() as u64,
            disk_event_limit: 200,
        }
    }
}

impl ConnectionSettings {
    /// Builds the configuration of a [`SyncthingClient`] from these settings.
    pub fn client_config(&self) -> ClientConfig {
        ClientConfig {
            base_url: self.url.clone(),
            api_key: self.api_key.clone(),
            username: self
                .auth_enabled
                .then(|| self.username.clone())
                .filter(|name| !name.is_empty()),
            password: self.auth_enabled.then(|| self.password.clone()),
            https_cert: None,
            request_timeout: Duration::from_millis(self.request_timeout_ms.max(1_000)),
            long_poll_timeout: Duration::from_millis(self.long_polling_timeout_ms.max(1_000)),
        }
    }

    /// Builds a client from these settings.
    pub fn build_client(&self) -> Result<SyncthingClient> {
        SyncthingClient::new(self.client_config())
    }
}

/// Which notifications are shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    pub connected_disconnected: bool,
    pub local_sync_complete: bool,
    pub remote_sync_complete: bool,
    pub new_device: bool,
    pub new_folder: bool,
    pub syncthing_errors: bool,
    pub syncthing_process_error: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            connected_disconnected: true,
            local_sync_complete: true,
            remote_sync_complete: false,
            new_device: true,
            new_folder: true,
            syncthing_errors: true,
            syncthing_process_error: true,
        }
    }
}

/// All settings of the application.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub connection: ConnectionSettings,
    pub notifications: NotificationSettings,
    pub theme: ThemeMode,
    /// Accent color as `#rrggbb`; empty means the default color of the theme.
    pub accent: String,
    /// True when the application registers itself for autostart.
    pub autostart: bool,
    /// True when the window starts hidden in the tray area.
    pub start_minimized: bool,
    /// True once the first-run wizard has been completed.
    pub wizard_completed: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            connection: ConnectionSettings::default(),
            notifications: NotificationSettings::default(),
            theme: ThemeMode::System,
            accent: String::new(),
            autostart: false,
            start_minimized: false,
            wizard_completed: false,
        }
    }
}

impl AppSettings {
    /// Loads the settings from a TOML file. A missing or invalid file yields
    /// the default settings, so a broken file never prevents the app from
    /// starting.
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Saves the settings as TOML, creating the parent directory if needed.
    ///
    /// The file holds the API key and the password: it is written as a private
    /// temporary file and renamed, so it stays complete and readable only by
    /// its owner.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|err| {
                    Error::Settings(format!("cannot create {}: {err}", parent.display()))
                })?;
            }
        }
        let text = toml::to_string_pretty(self).map_err(|err| Error::Settings(err.to_string()))?;
        let mut tmp = path.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let write_error = |err: std::io::Error| {
            Error::Settings(format!("cannot write {}: {err}", tmp.display()))
        };
        {
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&tmp).map_err(write_error)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                // Also fix the mode when an older temp file already exists.
                file.set_permissions(fs::Permissions::from_mode(0o600))
                    .map_err(write_error)?;
            }
            file.write_all(text.as_bytes()).map_err(write_error)?;
            file.sync_all().map_err(write_error)?;
        }
        fs::rename(&tmp, path)
            .map_err(|err| Error::Settings(format!("cannot write {}: {err}", path.display())))
    }

    /// Default location of the settings file.
    pub fn default_path() -> PathBuf {
        config_dir().join("settings.toml")
    }
}

/// Home directory of the current user, when it is known.
pub fn home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("USERPROFILE")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                let drive = std::env::var_os("HOMEDRIVE")?;
                let path = std::env::var_os("HOMEPATH")?;
                let mut home = PathBuf::from(drive);
                home.push(path);
                Some(home)
            })
    } else {
        std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }
}

/// Per-user configuration directory of the application.
///
/// `SYNCTHINGTRAY_CONFIG_DIR` overrides the default location.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SYNCTHINGTRAY_CONFIG_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join(APP_DIR);
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library/Application Support")
                .join(APP_DIR);
        }
    } else {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join(APP_DIR);
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join(APP_DIR);
        }
    }
    PathBuf::from(APP_DIR)
}

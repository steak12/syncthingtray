//! Reads Syncthing's own `config.xml` to find the GUI address and the API key.
//!
//! This is how the first-run wizard detects a running Syncthing: it locates
//! `config.xml`, extracts the GUI URL and the API key and tries to connect.

use std::path::{Path, PathBuf};

use crate::client::is_local_host;

/// The parts of Syncthing's `config.xml` the application needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncthingConfig {
    pub version: String,
    pub gui_enabled: bool,
    pub gui_tls: bool,
    pub gui_address: String,
    pub gui_user: String,
    pub gui_password_hash: String,
    pub gui_api_key: String,
}

impl SyncthingConfig {
    /// Parses the XML. Returns `None` when the document is invalid or has no
    /// `<gui>` element.
    pub fn parse(xml: &str) -> Option<Self> {
        let document = roxmltree::Document::parse(xml).ok()?;
        let root = document.root_element();
        let gui = root
            .children()
            .find(|node| node.is_element() && node.tag_name().name() == "gui")?;

        let mut config = SyncthingConfig {
            version: root.attribute("version").unwrap_or_default().to_string(),
            ..Default::default()
        };
        config.gui_enabled = attr_bool(gui, "enabled");
        config.gui_tls = attr_bool(gui, "tls");
        for child in gui.children().filter(|node| node.is_element()) {
            let text = child.text().unwrap_or_default().trim().to_string();
            match child.tag_name().name() {
                "address" => config.gui_address = text,
                "user" => config.gui_user = text,
                "password" => config.gui_password_hash = text,
                "apikey" => config.gui_api_key = text,
                _ => {}
            }
        }
        Some(config)
    }

    /// Reads and parses a `config.xml` file.
    pub fn restore(path: &Path) -> Option<Self> {
        let xml = std::fs::read_to_string(path).ok()?;
        Self::parse(&xml)
    }

    /// GUI URL built from the GUI address, for example `http://127.0.0.1:8384`.
    ///
    /// A Unix domain socket address (`/path/to/gui.sock`) yields
    /// `unix+http://localhost`; the REST client does not support sockets yet.
    pub fn syncthing_url(&self) -> String {
        let address = self.gui_address.trim();
        if address.starts_with('/') {
            let scheme = if self.gui_tls { "https" } else { "http" };
            return format!("unix+{scheme}://localhost");
        }
        let (raw_host, port) = split_host_port(address);
        let host = match raw_host.as_str() {
            "" | "0.0.0.0" => "127.0.0.1".to_string(),
            "::" | "[::]" => "[::1]".to_string(),
            other if other.contains(':') && !other.starts_with('[') => format!("[{other}]"),
            other => other.to_string(),
        };
        let local = is_local_host(&host);
        let scheme = if self.gui_tls || !local { "https" } else { "http" };
        format!("{scheme}://{host}{port}")
    }

}

fn attr_bool(node: roxmltree::Node<'_, '_>, name: &str) -> bool {
    matches!(
        node.attribute(name).map(|value| value.trim().to_ascii_lowercase()),
        Some(value) if value == "true" || value == "1" || value == "yes"
    )
}

/// Splits `host:port`, `[v6]:port` or a bare host into host and `:port`.
fn split_host_port(address: &str) -> (String, String) {
    if address == "::" {
        return ("::".to_string(), String::new());
    }
    if let Some(rest) = address.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            let host = format!("[{}]", &rest[..end]);
            let port = rest[end + 1..].trim();
            let port = if port.starts_with(':') {
                port.to_string()
            } else {
                String::new()
            };
            return (host, port);
        }
    }
    match address.rfind(':') {
        Some(index) if !address[..index].contains(':') => {
            (address[..index].to_string(), address[index..].to_string())
        }
        _ => (address.to_string(), String::new()),
    }
}

/// Locates Syncthing's `config.xml`.
///
/// Order: `SYNCTHINGTRAY_SYNCTHING_CONFIG_DIR` or `STCONFDIR`, then the usual
/// locations of Syncthing on Windows, macOS and Linux (XDG config and state).
pub fn locate_config_file() -> Option<PathBuf> {
    locate_file("config.xml")
}

/// Locates Syncthing's HTTPS certificate `https-cert.pem`, next to `config.xml`.
pub fn locate_https_certificate() -> Option<PathBuf> {
    locate_file("https-cert.pem")
}

fn locate_file(file_name: &str) -> Option<PathBuf> {
    for var in ["SYNCTHINGTRAY_SYNCTHING_CONFIG_DIR", "STCONFDIR"] {
        if let Some(dir) = std::env::var_os(var) {
            if !dir.is_empty() {
                let path = PathBuf::from(dir).join(file_name);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            for name in ["Syncthing", "syncthing"] {
                candidates.push(PathBuf::from(&local).join(name).join(file_name));
            }
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            candidates.push(PathBuf::from(appdata).join("Syncthing").join(file_name));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            for base in ["Library/Application Support", "Library/Preferences"] {
                for name in ["Syncthing", "syncthing"] {
                    candidates.push(PathBuf::from(&home).join(base).join(name).join(file_name));
                }
            }
        }
    } else {
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
        if let Some(base) = &config_home {
            for name in ["syncthing", "Syncthing"] {
                candidates.push(base.join(name).join(file_name));
            }
        }
        // Syncthing moved its state to XDG_STATE_HOME in v1.27.
        let state_home = std::env::var_os("XDG_STATE_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            });
        if let Some(base) = &state_home {
            for name in ["syncthing", "Syncthing"] {
                candidates.push(base.join(name).join(file_name));
            }
        }
    }

    candidates.into_iter().find(|path| path.is_file())
}

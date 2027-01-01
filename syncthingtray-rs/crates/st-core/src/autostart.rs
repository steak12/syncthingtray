//! Autostart integration.
//!
//! - Linux: `~/.config/autostart/<app>.desktop`
//! - macOS: `~/Library/LaunchAgents/<app>.plist`
//! - Windows: value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
//!
//! The platform specific text builders are pure functions so they can be
//! tested on any system.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// Registry key that Windows uses for per-user autostart.
pub const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Path of the autostart entry for the current platform, when it is a file.
pub fn entry_path(app_name: &str) -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    if cfg!(target_os = "macos") {
        Some(
            home.join("Library/LaunchAgents")
                .join(format!("{app_name}.plist")),
        )
    } else {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        Some(base.join("autostart").join(format!("{app_name}.desktop")))
    }
}

/// Content of the Linux `.desktop` entry.
pub fn desktop_entry(display_name: &str, exec: &Path) -> String {
    let exec = exec.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "[Desktop Entry]\nType=Application\nName={display_name}\nComment=Syncthing Tray (Rust)\nExec=\"{exec}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    )
}

/// Content of the macOS launch agent property list.
pub fn launch_agent_plist(label: &str, exec: &Path) -> String {
    let exec = escape_xml(&exec.display().to_string());
    let label = escape_xml(label);
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n");
    out.push_str("<plist version=\"1.0\">\n");
    out.push_str("<dict>\n");
    out.push_str(&format!("    <key>Label</key>\n    <string>{label}</string>\n"));
    out.push_str("    <key>ProgramArguments</key>\n");
    out.push_str("    <array>\n");
    out.push_str(&format!("        <string>{exec}</string>\n"));
    out.push_str("    </array>\n");
    out.push_str("    <key>RunAtLoad</key>\n");
    out.push_str("    <true/>\n");
    out.push_str("</dict>\n");
    out.push_str("</plist>\n");
    out
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Arguments for `reg.exe` that add the Run entry (Windows).
pub fn windows_add_args(value_name: &str, exec: &Path) -> Vec<String> {
    vec![
        "add".to_string(),
        WINDOWS_RUN_KEY.to_string(),
        "/v".to_string(),
        value_name.to_string(),
        "/t".to_string(),
        "REG_SZ".to_string(),
        "/d".to_string(),
        format!("\"{}\"", exec.display()),
        "/f".to_string(),
    ]
}

/// Arguments for `reg.exe` that delete the Run entry (Windows).
pub fn windows_delete_args(value_name: &str) -> Vec<String> {
    vec![
        "delete".to_string(),
        WINDOWS_RUN_KEY.to_string(),
        "/v".to_string(),
        value_name.to_string(),
        "/f".to_string(),
    ]
}

/// Enables autostart for the current user.
pub fn enable(app_name: &str, display_name: &str, exec: &Path) -> Result<()> {
    if cfg!(windows) {
        let status = std::process::Command::new("reg")
            .args(windows_add_args(display_name, exec))
            .status()?;
        if !status.success() {
            return Err(Error::Settings(format!("reg add failed ({status})")));
        }
        return Ok(());
    }
    let path = entry_path(app_name)
        .ok_or_else(|| Error::Settings("no home directory for the autostart entry".into()))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let content = if cfg!(target_os = "macos") {
        launch_agent_plist(app_name, exec)
    } else {
        desktop_entry(display_name, exec)
    };
    std::fs::write(&path, content)?;
    Ok(())
}

/// Disables autostart for the current user. Does nothing when it is not enabled.
pub fn disable(app_name: &str, display_name: &str) -> Result<()> {
    if cfg!(windows) {
        // A missing value makes reg.exe fail; that is fine here.
        let _ = std::process::Command::new("reg")
            .args(windows_delete_args(display_name))
            .status();
        return Ok(());
    }
    let Some(path) = entry_path(app_name) else {
        return Ok(());
    };
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

/// True when autostart is enabled for the current user.
pub fn is_enabled(app_name: &str, display_name: &str) -> bool {
    if cfg!(windows) {
        return std::process::Command::new("reg")
            .args(["query", WINDOWS_RUN_KEY, "/v", display_name])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
    }
    entry_path(app_name)
        .map(|path| path.is_file())
        .unwrap_or(false)
}

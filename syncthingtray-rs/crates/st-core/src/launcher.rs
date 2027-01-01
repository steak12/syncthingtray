//! Starts and stops an external Syncthing binary ("built-in Syncthing launch").
//!
//! Syncthing itself is not embedded: the application runs the `syncthing`
//! binary as a child process, like the original Syncthing Tray does.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::process::{Child, Command};

use crate::error::{Error, Result};

/// File name of the Syncthing executable on this platform.
pub fn binary_name() -> &'static str {
    if cfg!(windows) {
        "syncthing.exe"
    } else {
        "syncthing"
    }
}

/// Finds the Syncthing executable in `PATH` or at a usual install location.
pub fn find_binary() -> Option<PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(binary_name());
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    usual_locations()
        .into_iter()
        .find(|candidate| candidate.is_file())
}

fn usual_locations() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "LOCALAPPDATA", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                out.push(base.join("Syncthing").join("syncthing.exe"));
                out.push(base.join("Programs").join("Syncthing").join("syncthing.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        out.push(PathBuf::from(
            "/Applications/Syncthing.app/Contents/MacOS/Syncthing",
        ));
        out.push(PathBuf::from("/opt/homebrew/bin/syncthing"));
        out.push(PathBuf::from("/usr/local/bin/syncthing"));
    } else {
        out.push(PathBuf::from("/usr/bin/syncthing"));
        out.push(PathBuf::from("/usr/local/bin/syncthing"));
        out.push(PathBuf::from("/snap/bin/syncthing"));
        if let Some(home) = std::env::var_os("HOME") {
            out.push(PathBuf::from(home).join(".local/bin/syncthing"));
        }
    }
    out
}

/// Default arguments: run the server without opening a browser.
pub fn default_args() -> Vec<String> {
    vec!["serve".to_string(), "--no-browser".to_string()]
}

/// Splits a string of extra arguments. Double quotes group words with spaces.
pub fn split_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for ch in input.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

/// A Syncthing child process started by the application.
#[derive(Debug, Default)]
pub struct SyncthingLauncher {
    child: Option<Child>,
    started_at: Option<Instant>,
    manually_stopped: bool,
}

impl SyncthingLauncher {
    /// New launcher, no process running.
    pub fn new() -> Self {
        Self::default()
    }

    /// True while the child process is alive. Reaps the process when it exited.
    pub fn is_running(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(None) => true,
            Ok(Some(_)) | Err(_) => {
                self.child = None;
                self.started_at = None;
                false
            }
        }
    }

    /// True when the last stop was requested by the user or the application.
    pub fn is_manually_stopped(&self) -> bool {
        self.manually_stopped
    }

    /// Process ID of the running Syncthing, if any.
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().and_then(Child::id)
    }

    /// When the current process was started.
    pub fn started_at(&self) -> Option<Instant> {
        self.started_at
    }

    /// Starts Syncthing. `home` sets `STHOMEDIR` when not empty.
    ///
    /// The child runs without console output; Syncthing writes its log to its
    /// own log file and the application reads it via `system/log`.
    pub fn start(&mut self, program: &Path, args: &[String], home: Option<&Path>) -> Result<()> {
        if self.is_running() {
            return Ok(());
        }
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(home) = home.filter(|home| !home.as_os_str().is_empty()) {
            command.env("STHOMEDIR", home);
        }
        let child = command
            .spawn()
            .map_err(|err| Error::Launcher(format!("cannot start {}: {err}", program.display())))?;
        self.child = Some(child);
        self.started_at = Some(Instant::now());
        self.manually_stopped = false;
        Ok(())
    }

    /// Stops Syncthing: asks it to terminate, waits up to `grace`, then kills it.
    pub async fn stop(&mut self, grace: Duration) -> Result<()> {
        self.manually_stopped = true;
        let Some(mut child) = self.child.take() else {
            self.started_at = None;
            return Ok(());
        };
        request_terminate(&mut child);
        match tokio::time::timeout(grace, child.wait()).await {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => {
                self.started_at = None;
                return Err(Error::Launcher(err.to_string()));
            }
            Err(_) => {
                // Still running after the grace period: kill it.
                let _ = child.start_kill();
                let _ = child.wait().await;
            }
        }
        self.started_at = None;
        Ok(())
    }

    /// Stops Syncthing at once, without waiting. Used by the "Arrêter" button.
    pub fn kill(&mut self) -> Result<()> {
        self.manually_stopped = true;
        let Some(mut child) = self.child.take() else {
            self.started_at = None;
            return Ok(());
        };
        let result = child.start_kill();
        self.started_at = None;
        result.map_err(|err| Error::Launcher(err.to_string()))
    }

    /// Stops and starts Syncthing again.
    pub async fn restart(
        &mut self,
        program: &Path,
        args: &[String],
        home: Option<&Path>,
        grace: Duration,
    ) -> Result<()> {
        self.stop(grace).await?;
        self.start(program, args, home)
    }
}

#[cfg(unix)]
fn request_terminate(child: &mut Child) {
    if let Some(pid) = child.id() {
        // SIGTERM lets Syncthing shut down cleanly.
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
    }
}

#[cfg(not(unix))]
fn request_terminate(child: &mut Child) {
    let _ = child.start_kill();
}

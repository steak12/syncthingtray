//! High-level notifications derived from state changes.
//!
//! The original connector has `SyncthingNotifier`; this is its Rust
//! counterpart. The notifier only decides *what* to notify; the UI layer turns
//! [`Notification`] into a desktop, tray or Android notification.

use std::time::{Duration, Instant};

use crate::model::OverallStatus;
use crate::settings::NotificationSettings;
use crate::state::{StateChange, SyncthingState};

/// Category of a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Connected,
    Disconnected,
    SyncComplete,
    NewDevice,
    NewFolder,
    SyncthingError,
    ProcessError,
}

/// A notification ready to be shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
}

/// Turns connection status changes and state changes into notifications.
#[derive(Debug)]
pub struct Notifier {
    settings: NotificationSettings,
    initialized: bool,
    previous_status: OverallStatus,
    started_at: Instant,
    ignore_inavailability_after_start: Duration,
    local: bool,
}

impl Notifier {
    /// Creates a notifier; the first status is only recorded, never notified.
    pub fn new(settings: NotificationSettings) -> Self {
        Self {
            settings,
            initialized: false,
            previous_status: OverallStatus::Disconnected,
            started_at: Instant::now(),
            ignore_inavailability_after_start: Duration::from_secs(15),
            local: true,
        }
    }

    /// Tells whether Syncthing runs on this machine. The startup window only
    /// suppresses disconnects of a local Syncthing; a remote server is reported
    /// at once, like in the original notifier.
    pub fn set_local(&mut self, local: bool) {
        self.local = local;
    }

    /// Replaces the notification settings.
    pub fn set_settings(&mut self, settings: NotificationSettings) {
        self.settings = settings;
    }

    /// Changes how long disconnect notifications are suppressed after startup.
    pub fn set_ignore_inavailability_after_start(&mut self, duration: Duration) {
        self.ignore_inavailability_after_start = duration;
    }

    /// Call when the overall status changes.
    ///
    /// `manually_stopped` is true when Syncthing was stopped on purpose, for
    /// example by the built-in launcher. A missing connection in the first
    /// seconds after startup is not notified either.
    pub fn on_status(
        &mut self,
        status: OverallStatus,
        manually_stopped: bool,
    ) -> Option<Notification> {
        if !self.initialized {
            self.initialized = true;
            self.previous_status = status;
            return None;
        }
        if self.previous_status == status {
            return None;
        }
        let previous = self.previous_status;
        self.previous_status = status;
        if !self.settings.connected_disconnected {
            return None;
        }
        match status {
            OverallStatus::Disconnected => {
                let recent_start =
                    self.local && self.started_at.elapsed() < self.ignore_inavailability_after_start;
                if previous.is_connected() && !manually_stopped && !recent_start {
                    Some(Notification {
                        kind: NotificationKind::Disconnected,
                        title: "Syncthing Tray".to_string(),
                        body: "Connexion à Syncthing perdue.".to_string(),
                    })
                } else {
                    None
                }
            }
            OverallStatus::Reconnecting => None,
            new_status => {
                if matches!(
                    previous,
                    OverallStatus::Disconnected | OverallStatus::Reconnecting
                ) && new_status.is_connected()
                {
                    Some(Notification {
                        kind: NotificationKind::Connected,
                        title: "Syncthing Tray".to_string(),
                        body: "Connecté à Syncthing.".to_string(),
                    })
                } else {
                    None
                }
            }
        }
    }

    /// Turns state changes into notifications, according to the settings.
    pub fn process(
        &mut self,
        state: &SyncthingState,
        changes: &[StateChange],
    ) -> Vec<Notification> {
        let mut notifications = Vec::new();
        if !self.initialized {
            return notifications;
        }
        for change in changes {
            match change {
                StateChange::NewDevice {
                    device_id,
                    address,
                } if self.settings.new_device => {
                    notifications.push(Notification {
                        kind: NotificationKind::NewDevice,
                        title: "Nouvel appareil".to_string(),
                        body: format!("L'appareil {device_id} ({address}) veut se connecter."),
                    });
                }
                StateChange::NewFolder {
                    device_id,
                    folder_id,
                    folder_label,
                } if self.settings.new_folder => {
                    let device = state.device_name(device_id);
                    let folder = if folder_label.is_empty() {
                        folder_id.as_str()
                    } else {
                        folder_label.as_str()
                    };
                    notifications.push(Notification {
                        kind: NotificationKind::NewFolder,
                        title: "Nouveau dossier partagé".to_string(),
                        body: format!(
                            "L'appareil {device} veut partager le dossier « {folder} »."
                        ),
                    });
                }
                StateChange::LocalSyncComplete { folder_id }
                    if self.settings.local_sync_complete =>
                {
                    let Some(dir) = state.dir(folder_id) else {
                        continue;
                    };
                    if dir.paused {
                        continue;
                    }
                    notifications.push(Notification {
                        kind: NotificationKind::SyncComplete,
                        title: "Synchronisation terminée".to_string(),
                        body: format!("Le dossier « {} » est à jour.", dir.display_name()),
                    });
                }
                StateChange::RemoteSyncComplete {
                    folder_id,
                    device_id,
                } if self.settings.remote_sync_complete => {
                    let Some(dir) = state.dir(folder_id) else {
                        continue;
                    };
                    let Some(dev) = state.dev(device_id) else {
                        continue;
                    };
                    if dir.paused || dev.paused {
                        continue;
                    }
                    notifications.push(Notification {
                        kind: NotificationKind::SyncComplete,
                        title: "Synchronisation terminée".to_string(),
                        body: format!(
                            "L'appareil {} a terminé la synchronisation du dossier « {} ».",
                            dev.display_name(),
                            dir.display_name()
                        ),
                    });
                }
                StateChange::NewError { message, .. } if self.settings.syncthing_errors => {
                    notifications.push(Notification {
                        kind: NotificationKind::SyncthingError,
                        title: "Erreur Syncthing".to_string(),
                        body: message.clone(),
                    });
                }
                _ => {}
            }
        }
        notifications
    }

    /// Notification for a launcher problem (binary missing, crash, ...).
    pub fn process_error(&self, title: &str, detail: &str) -> Option<Notification> {
        if !self.settings.syncthing_process_error {
            return None;
        }
        Some(Notification {
            kind: NotificationKind::ProcessError,
            title: title.to_string(),
            body: detail.to_string(),
        })
    }
}

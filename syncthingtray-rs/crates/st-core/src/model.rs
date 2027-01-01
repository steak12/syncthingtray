//! Data model: folders, devices, statistics, completion and statuses.
//!
//! The structures mirror the ones of the original C++ connector
//! (`SyncthingDir`, `SyncthingDev`, `SyncthingCompletion`, ...) so the UI gets
//! the same information.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Deserialize;

/// Identifier of an event in the Syncthing event stream.
pub type EventId = u64;

/// Maximum number of recent file changes kept per folder.
pub const MAX_RECENT_CHANGES: usize = 100;

/// Parses a timestamp sent by Syncthing (RFC 3339, often with nanoseconds).
pub fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(parsed) = DateTime::parse_from_rfc3339(value) {
        return Some(parsed.with_timezone(&Utc));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f") {
        return Some(DateTime::from_naive_utc_and_offset(naive, Utc));
    }
    None
}

/// Completion in percent, like the original `computeCompletionPercentage`.
pub fn compute_percentage(global_bytes: u64, needed_bytes: u64) -> u8 {
    if global_bytes == 0 {
        return 100;
    }
    let done = global_bytes.saturating_sub(needed_bytes) as u128 * 100 / global_bytes as u128;
    done.min(100) as u8
}

/// Formats a byte count with binary units, for example `10.2 GiB`, like
/// `dataSizeToString` in the original code.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Formats a transfer rate in bytes per second, for example `1.5 MiB/s`.
pub fn format_rate(bytes_per_sec: f64) -> String {
    format!("{}/s", format_size(bytes_per_sec.max(0.0).round() as u64))
}

// ---------------------------------------------------------------------------
// Folder status and type
// ---------------------------------------------------------------------------

/// State of a folder, as defined by `lib/model/folderstate.go` in Syncthing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DirStatus {
    #[default]
    Unknown,
    Idle,
    Scanning,
    WaitingToScan,
    WaitingToSync,
    PreparingToSync,
    Synchronizing,
    Cleaning,
    WaitingToClean,
    OutOfSync,
}

impl DirStatus {
    /// Maps the string sent by Syncthing to a status.
    pub fn from_api(state: &str) -> Self {
        match state {
            "idle" => DirStatus::Idle,
            "scanning" => DirStatus::Scanning,
            "scan-waiting" => DirStatus::WaitingToScan,
            "sync-waiting" => DirStatus::WaitingToSync,
            "sync-preparing" => DirStatus::PreparingToSync,
            "syncing" => DirStatus::Synchronizing,
            "cleaning" => DirStatus::Cleaning,
            "clean-waiting" => DirStatus::WaitingToClean,
            "error" => DirStatus::OutOfSync,
            _ => DirStatus::Unknown,
        }
    }

    /// English label, same wording as the original connector.
    pub fn label(self) -> &'static str {
        match self {
            DirStatus::Unknown => "Unknown",
            DirStatus::Idle => "Up to Date",
            DirStatus::Scanning => "Scanning",
            DirStatus::WaitingToScan => "Waiting to Scan",
            DirStatus::WaitingToSync => "Waiting to Sync",
            DirStatus::PreparingToSync => "Preparing to Sync",
            DirStatus::Synchronizing => "Syncing",
            DirStatus::Cleaning => "Cleaning Versions",
            DirStatus::WaitingToClean => "Waiting to Clean",
            DirStatus::OutOfSync => "Out of Sync",
        }
    }
}

/// Folder type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DirType {
    #[default]
    Unknown,
    SendReceive,
    SendOnly,
    ReceiveOnly,
    ReceiveEncrypted,
}

impl DirType {
    /// Maps the type string of the Syncthing config (including old names).
    pub fn from_api(value: &str) -> Self {
        match value {
            "sendreceive" | "readwrite" => DirType::SendReceive,
            "sendonly" | "readonly" => DirType::SendOnly,
            "receiveonly" => DirType::ReceiveOnly,
            "receiveencrypted" => DirType::ReceiveEncrypted,
            _ => DirType::Unknown,
        }
    }

    /// English label, same wording as the original connector.
    pub fn label(self) -> &'static str {
        match self {
            DirType::Unknown => "Unknown",
            DirType::SendReceive => "Send & Receive",
            DirType::SendOnly => "Send Only",
            DirType::ReceiveOnly => "Receive Only",
            DirType::ReceiveEncrypted => "Receive Encrypted",
        }
    }

    /// Folder type stored in the Syncthing config.
    pub fn api_value(self) -> &'static str {
        match self {
            DirType::SendOnly => "sendonly",
            DirType::ReceiveOnly => "receiveonly",
            DirType::ReceiveEncrypted => "receiveencrypted",
            DirType::Unknown | DirType::SendReceive => "sendreceive",
        }
    }
}

/// Status of a remote device. Syncthing does not send it directly: it is
/// deduced from connections, events and completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DevStatus {
    #[default]
    Unknown,
    Disconnected,
    ThisDevice,
    Idle,
    Synchronizing,
    Rejected,
}

impl DevStatus {
    /// English label, same wording as the original connector.
    pub fn label(self) -> &'static str {
        match self {
            DevStatus::Unknown => "Unknown",
            DevStatus::Disconnected => "Disconnected",
            DevStatus::ThisDevice => "This Device",
            DevStatus::Idle => "Idle",
            DevStatus::Synchronizing => "Synchronizing",
            DevStatus::Rejected => "Rejected",
        }
    }
}

/// Overall status of the connection, computed from folders and devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverallStatus {
    #[default]
    Disconnected,
    Reconnecting,
    Idle,
    Scanning,
    Paused,
    Synchronizing,
    RemoteNotInSync,
    NoRemoteConnected,
}

impl OverallStatus {
    /// True when Syncthing answers (any state except disconnected/reconnecting).
    pub fn is_connected(self) -> bool {
        !matches!(self, OverallStatus::Disconnected | OverallStatus::Reconnecting)
    }

    /// English label, same wording as the original connector.
    pub fn label(self) -> &'static str {
        match self {
            OverallStatus::Disconnected => "Disconnected",
            OverallStatus::Reconnecting => "Reconnecting",
            OverallStatus::Idle => "Connected",
            OverallStatus::Scanning => "Connected, scanning",
            OverallStatus::Paused => "Connected, paused",
            OverallStatus::Synchronizing => "Connected, synchronizing",
            OverallStatus::RemoteNotInSync => "Connected, remote not in sync",
            OverallStatus::NoRemoteConnected => "Connected, no remote device",
        }
    }
}

// ---------------------------------------------------------------------------
// Statistics, completion, errors, changes
// ---------------------------------------------------------------------------

/// Item and byte counters of a folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Statistics {
    pub bytes: u64,
    pub deletes: u64,
    pub dirs: u64,
    pub files: u64,
    pub symlinks: u64,
    pub total: u64,
}

impl Statistics {
    /// True when no item and no byte is counted.
    pub fn is_null(&self) -> bool {
        self.bytes == 0
            && self.deletes == 0
            && self.dirs == 0
            && self.files == 0
            && self.symlinks == 0
            && self.total == 0
    }

    /// Adds another counter set.
    pub fn add_assign(&mut self, other: &Statistics) {
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.deletes = self.deletes.saturating_add(other.deletes);
        self.dirs = self.dirs.saturating_add(other.dirs);
        self.files = self.files.saturating_add(other.files);
        self.symlinks = self.symlinks.saturating_add(other.symlinks);
        self.total = self.total.saturating_add(other.total);
    }
}

/// What a remote device still needs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Need {
    pub bytes: u64,
    pub items: u64,
    pub deletes: u64,
}

impl Need {
    /// True when the remote device needs nothing.
    pub fn is_null(&self) -> bool {
        self.bytes == 0 && self.items == 0 && self.deletes == 0
    }

    /// Adds the need of another completion.
    pub fn add_assign(&mut self, other: &Need) {
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.items = self.items.saturating_add(other.items);
        self.deletes = self.deletes.saturating_add(other.deletes);
    }

    /// Subtracts the need of another completion.
    pub fn sub_assign(&mut self, other: &Need) {
        self.bytes = self.bytes.saturating_sub(other.bytes);
        self.items = self.items.saturating_sub(other.items);
        self.deletes = self.deletes.saturating_sub(other.deletes);
    }
}

/// Completion of a folder on a remote device (or summed over folders).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completion {
    pub percentage: f64,
    pub global_bytes: u64,
    pub needed: Need,
    pub last_update: Option<DateTime<Utc>>,
    /// Event for which a fresh completion was requested; avoids duplicates.
    pub requested_for_event_id: EventId,
}

impl Completion {
    /// Recomputes the percentage from the global and needed bytes.
    pub fn recompute_percentage(&mut self) {
        self.percentage = if self.global_bytes == 0 {
            100.0
        } else {
            self.global_bytes.saturating_sub(self.needed.bytes) as f64 / self.global_bytes as f64
                * 100.0
        };
    }

    /// Adds the completion of another folder to an overall completion.
    pub fn add_assign(&mut self, other: &Completion) {
        if other.last_update > self.last_update {
            self.last_update = other.last_update;
        }
        self.global_bytes = self.global_bytes.saturating_add(other.global_bytes);
        self.needed.add_assign(&other.needed);
    }

    /// Removes the completion of another folder from an overall completion.
    pub fn sub_assign(&mut self, other: &Completion) {
        self.global_bytes = self.global_bytes.saturating_sub(other.global_bytes);
        self.needed.sub_assign(&other.needed);
    }
}

/// A file that Syncthing could not pull, with the error message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ItemError {
    #[serde(default, rename = "error")]
    pub message: String,
    #[serde(default)]
    pub path: String,
}

/// A recent file change recorded from the disk events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileChange {
    /// True for a local change, false for a remote change.
    pub local: bool,
    pub action: String,
    /// File, directory or symlink (`type` in the event).
    pub kind: String,
    pub modified_by: String,
    pub path: String,
    pub time: Option<DateTime<Utc>>,
}

/// Progress of one file being downloaded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DownloadItem {
    pub relative_path: String,
    pub blocks_pulling: u64,
    pub blocks_pulled: u64,
    pub total_blocks: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

/// A system error as reported by `/rest/system/error` or by an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemError {
    pub when: Option<DateTime<Utc>>,
    pub message: String,
}

/// The summary of a folder, as returned by `/rest/db/status` and by the
/// `FolderSummary` event. Field names follow the JSON of Syncthing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FolderSummary {
    pub global_bytes: u64,
    pub global_deleted: u64,
    pub global_files: u64,
    pub global_directories: u64,
    pub global_symlinks: u64,
    pub global_total_items: u64,
    pub local_bytes: u64,
    pub local_deleted: u64,
    pub local_files: u64,
    pub local_directories: u64,
    pub local_symlinks: u64,
    pub local_total_items: u64,
    pub need_bytes: u64,
    pub need_deletes: u64,
    pub need_files: u64,
    pub need_directories: u64,
    pub need_symlinks: u64,
    pub need_total_items: u64,
    pub receive_only_changed_bytes: u64,
    pub receive_only_changed_deletes: u64,
    pub receive_only_changed_files: u64,
    pub receive_only_changed_directories: u64,
    pub receive_only_changed_symlinks: u64,
    pub receive_only_total_items: u64,
    pub pull_errors: u64,
    pub ignore_patterns: bool,
    pub state: String,
    pub state_changed: String,
}

// ---------------------------------------------------------------------------
// Folder
// ---------------------------------------------------------------------------

/// Runtime state of a Syncthing folder.
#[derive(Debug, Clone, Default)]
pub struct Dir {
    pub id: String,
    pub label: String,
    pub group: String,
    pub path: String,
    /// Devices sharing this folder, without the local device.
    pub device_ids: Vec<String>,
    pub dir_type: DirType,
    pub rescan_interval_s: i64,
    pub paused: bool,
    pub status: DirStatus,
    /// Raw status string when it is not known to [`DirStatus`].
    pub raw_status: String,
    pub global_error: String,
    pub scanning_percentage: u8,
    pub scanning_rate_bps: f64,
    pub pull_error_count: u64,
    pub item_errors: Vec<ItemError>,
    pub recent_changes: Vec<FileChange>,
    pub global_stats: Statistics,
    pub local_stats: Statistics,
    pub needed_stats: Statistics,
    pub receive_only_stats: Statistics,
    pub completion_by_device: HashMap<String, Completion>,
    pub last_status_update_event: EventId,
    pub last_status_update_time: Option<DateTime<Utc>>,
    pub last_sync_started_event: EventId,
    pub last_sync_started_time: Option<DateTime<Utc>>,
    pub last_statistics_update_event: EventId,
    pub last_statistics_update_time: Option<DateTime<Utc>>,
    pub last_scan_time: Option<DateTime<Utc>>,
    pub last_file_event: EventId,
    pub last_file_time: Option<DateTime<Utc>>,
    pub last_file_name: String,
    pub last_file_deleted: bool,
    pub downloading_items: Vec<DownloadItem>,
    pub blocks_already_downloaded: u64,
    pub blocks_to_be_downloaded: u64,
    pub ignore_patterns: bool,
    pub ignore_delete: bool,
    pub ignore_permissions: bool,
    pub block_indexing: bool,
    pub auto_normalize: bool,
    pub file_system_watcher_enabled: bool,
    pub file_system_watcher_delay_s: f64,
    pub min_disk_free_pct: i64,
}

impl Dir {
    /// Label if set, otherwise the folder ID.
    pub fn display_name(&self) -> &str {
        if self.label.is_empty() {
            &self.id
        } else {
            &self.label
        }
    }

    /// Completion in percent derived from the global and needed bytes.
    pub fn completion_percentage(&self) -> u8 {
        compute_percentage(self.global_stats.bytes, self.needed_stats.bytes)
    }

    /// True when nothing is needed locally.
    pub fn is_locally_up_to_date(&self) -> bool {
        self.needed_stats.is_null()
    }

    /// True when the folder is shared with no other device.
    pub fn is_unshared(&self) -> bool {
        self.device_ids.is_empty()
            && matches!(self.status, DirStatus::Idle | DirStatus::Unknown)
    }

    /// True when the folder is out of sync and not paused.
    pub fn is_out_of_sync(&self) -> bool {
        !self.paused && self.status == DirStatus::OutOfSync
    }

    /// True when at least one connected remote device is not up to date.
    pub fn are_remotes_up_to_date(&self) -> bool {
        self.completion_by_device.values().all(|c| c.needed.is_null())
    }

    /// Download progress in percent of the current sync (0 when nothing is downloading).
    pub fn download_percentage(&self) -> u8 {
        if self.blocks_to_be_downloaded == 0 {
            return 0;
        }
        let done = self.blocks_already_downloaded.min(self.blocks_to_be_downloaded) as u128 * 100
            / self.blocks_to_be_downloaded as u128;
        done as u8
    }

    /// Label for the current state, like `SyncthingDir::statusString()`.
    pub fn status_label(&self) -> String {
        if self.paused {
            return "Paused".to_string();
        }
        if self.is_unshared() {
            return "Unshared".to_string();
        }
        match self.status {
            DirStatus::Unknown => {
                if !self.raw_status.is_empty() {
                    return self.raw_status.clone();
                }
            }
            DirStatus::Idle => {
                if self.receive_only_stats.total > 0 {
                    match self.dir_type {
                        DirType::ReceiveOnly => return "Local Additions".to_string(),
                        DirType::ReceiveEncrypted => return "Unexpected Items".to_string(),
                        _ => {}
                    }
                }
            }
            DirStatus::Scanning => {
                if self.scanning_percentage > 0 {
                    if self.scanning_rate_bps != 0.0 {
                        return format!(
                            "Scanning ({} %, {})",
                            self.scanning_percentage,
                            format_rate(self.scanning_rate_bps)
                        );
                    }
                    return format!("Scanning ({} %)", self.scanning_percentage);
                }
            }
            DirStatus::Synchronizing => {
                let percentage = self.completion_percentage();
                if percentage > 0 {
                    return format!(
                        "Syncing ({} %, {})",
                        percentage,
                        format_size(self.needed_stats.bytes)
                    );
                }
            }
            _ => {}
        }
        self.status.label().to_string()
    }

    fn check_status_update_relevant(&mut self, event_id: EventId, time: DateTime<Utc>) -> bool {
        if self.last_status_update_event > event_id {
            return false;
        }
        self.last_status_update_event = event_id;
        self.last_status_update_time = Some(time);
        true
    }

    fn finalize_status_update(&mut self, mut new_status: DirStatus, event_id: EventId, time: DateTime<Utc>) -> bool {
        if matches!(new_status, DirStatus::PreparingToSync | DirStatus::Synchronizing) {
            // A sync started: older errors are obsolete.
            self.last_sync_started_event = event_id;
            self.last_sync_started_time = Some(time);
            self.item_errors.clear();
            self.pull_error_count = 0;
        } else if self.last_sync_started_time.is_none() && new_status != DirStatus::OutOfSync {
            self.last_sync_started_event = event_id;
            self.last_sync_started_time = Some(time);
        }

        if new_status != DirStatus::OutOfSync {
            self.global_error.clear();
        }

        // Syncthing reports "idle" even when pull errors remain.
        if self.pull_error_count > 0
            && matches!(new_status, DirStatus::Unknown | DirStatus::Idle)
        {
            new_status = DirStatus::OutOfSync;
        }

        if new_status != DirStatus::Scanning {
            self.scanning_percentage = 0;
            self.scanning_rate_bps = 0.0;
        }

        if new_status == self.status {
            return false;
        }
        // The last scan time comes from `stats/folder`; the connector only
        // approximates it here, so there is nothing to update.
        self.status = new_status;
        true
    }

    /// Assigns a status with an event ID and time; older events are ignored.
    pub fn assign_status(&mut self, new_status: DirStatus, event_id: EventId, time: DateTime<Utc>) -> bool {
        if !self.check_status_update_relevant(event_id, time) {
            return false;
        }
        self.raw_status.clear();
        self.finalize_status_update(new_status, event_id, time)
    }

    /// Assigns a status from the Syncthing state string.
    pub fn assign_status_str(&mut self, state: &str, event_id: EventId, time: DateTime<Utc>) -> bool {
        if !self.check_status_update_relevant(event_id, time) {
            return false;
        }
        let new_status = DirStatus::from_api(state);
        if matches!(new_status, DirStatus::WaitingToSync | DirStatus::PreparingToSync)
            && !self.item_errors.is_empty()
        {
            // Force a status change so the UI drops the error state.
            self.status = DirStatus::Unknown;
        }
        self.raw_status = state.to_string();
        self.finalize_status_update(new_status, event_id, time)
    }

    /// Assigns scan progress (in percent) and scan rate (bytes per second).
    pub fn assign_scan_progress(
        &mut self,
        percentage: u8,
        rate_bps: f64,
        event_id: EventId,
        time: DateTime<Utc>,
    ) -> bool {
        if !self.check_status_update_relevant(event_id, time) {
            return false;
        }
        let progress_changed =
            self.scanning_percentage != percentage || self.scanning_rate_bps != rate_bps;
        self.scanning_percentage = percentage;
        self.scanning_rate_bps = rate_bps;
        let status_changed = self.finalize_status_update(DirStatus::Scanning, event_id, time);
        status_changed || progress_changed
    }

    /// Applies the folder part of the Syncthing config, keeping runtime data.
    pub(crate) fn apply_config(&mut self, folder: &serde_json::Value, my_id: &str) {
        self.label = str_field(folder, "label");
        self.group = str_field(folder, "group");
        self.path = str_field(folder, "path");
        self.dir_type = DirType::from_api(&str_field(folder, "type"));
        self.rescan_interval_s = folder
            .get("rescanIntervalS")
            .and_then(|v| v.as_i64())
            .unwrap_or(-1);
        self.paused = folder
            .get("paused")
            .and_then(|v| v.as_bool())
            .unwrap_or(self.paused);
        self.block_indexing = bool_field(folder, "blockIndexing");
        self.ignore_permissions = bool_field(folder, "ignorePerms");
        self.ignore_delete = bool_field(folder, "ignoreDelete");
        self.auto_normalize = bool_field(folder, "autoNormalize");
        self.file_system_watcher_enabled = bool_field(folder, "fsWatcherEnabled");
        self.file_system_watcher_delay_s = folder
            .get("fsWatcherDelayS")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        self.min_disk_free_pct = folder
            .get("minDiskFreePct")
            .and_then(|v| v.as_i64())
            .unwrap_or(-1);

        self.device_ids.clear();
        if let Some(devices) = folder.get("devices").and_then(|v| v.as_array()) {
            for device in devices {
                let device_id = str_field(device, "deviceID");
                if device_id.is_empty() || device_id == my_id {
                    continue;
                }
                if !self.device_ids.contains(&device_id) {
                    self.device_ids.push(device_id);
                }
            }
        }
    }
}

fn str_field(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

fn bool_field(value: &serde_json::Value, key: &str) -> bool {
    value.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Device
// ---------------------------------------------------------------------------

/// Runtime state of a Syncthing device.
#[derive(Debug, Clone, Default)]
pub struct Dev {
    pub id: String,
    pub name: String,
    pub group: String,
    pub addresses: Vec<String>,
    pub compression: String,
    pub cert_name: String,
    pub introducer: bool,
    pub paused: bool,
    pub status: DevStatus,
    pub total_incoming_traffic: u64,
    pub total_outgoing_traffic: u64,
    pub connection_address: String,
    pub connection_type: String,
    pub connection_local: bool,
    pub client_version: String,
    pub disconnect_reason: String,
    pub last_seen: Option<DateTime<Utc>>,
    pub completion_by_dir: HashMap<String, Completion>,
    pub overall_completion: Completion,
}

impl Dev {
    /// Name if set, otherwise the device ID.
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    /// True when the device is connected (idle or syncing).
    pub fn is_connected(&self) -> bool {
        matches!(self.status, DevStatus::Idle | DevStatus::Synchronizing)
    }

    /// Connected state derived from the overall completion.
    pub fn compute_connected_state(&self) -> DevStatus {
        if self.overall_completion.needed.is_null() {
            DevStatus::Idle
        } else {
            DevStatus::Synchronizing
        }
    }

    /// Applies the device part of the Syncthing config, keeping runtime data.
    pub(crate) fn apply_config(&mut self, device: &serde_json::Value, is_this_device: bool, has_events: bool) {
        self.name = str_field(device, "name");
        self.group = str_field(device, "group");
        self.compression = str_field(device, "compression");
        self.cert_name = str_field(device, "certName");
        self.introducer = bool_field(device, "introducer");
        self.addresses = device
            .get("addresses")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if is_this_device {
            self.status = DevStatus::ThisDevice;
            self.paused = false;
        } else {
            if !has_events {
                self.status = DevStatus::Unknown;
            }
            self.paused = device
                .get("paused")
                .and_then(|v| v.as_bool())
                .unwrap_or(self.paused);
        }
    }
}

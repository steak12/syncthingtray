//! Current state of a Syncthing instance.
//!
//! [`SyncthingState`] receives the answers of the REST API and the parsed
//! events, keeps folders/devices up to date and reports what the connection
//! loop has to do next as a list of [`StateChange`]. It does no I/O, so it is
//! easy to test.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::client::{
    CompletionResponse, ConnectionsResponse, DeviceStats, FolderStats, SystemErrorResponse,
    SystemStatus, VersionInfo,
};
use crate::events::*;
use crate::model::*;

/// The newest file seen by Syncthing, across all folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastFile {
    pub folder_id: String,
    pub folder_name: String,
    pub path: String,
    pub time: Option<DateTime<Utc>>,
    pub deleted: bool,
}

/// Overall statistics summed over all folders.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverallDirStatistics {
    pub local: Statistics,
    pub global: Statistics,
    pub needed: Statistics,
}

impl OverallDirStatistics {
    /// Completion in percent derived from the global and needed bytes.
    pub fn completion_percentage(&self) -> u8 {
        compute_percentage(self.global.bytes, self.needed.bytes)
    }
}

/// A side effect the connection loop or the UI has to handle after a state change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateChange {
    /// Syncthing was restarted (event IDs went backwards or start time changed);
    /// event tracking was reset.
    Restarted,
    /// The config must be fetched again.
    ConfigChanged,
    /// Folder statistics (`stats/folder`) must be fetched again.
    RefreshFolderStats,
    /// Connections (`system/connections`) must be fetched again.
    RefreshConnections,
    /// A device asked to connect.
    NewDevice { device_id: String, address: String },
    /// A device asked to share a folder.
    NewFolder {
        device_id: String,
        folder_id: String,
        folder_label: String,
    },
    /// A local folder finished syncing.
    LocalSyncComplete { folder_id: String },
    /// A remote device finished syncing a folder.
    RemoteSyncComplete {
        folder_id: String,
        device_id: String,
    },
    /// A new system error was reported.
    NewError {
        when: DateTime<Utc>,
        message: String,
    },
    /// Completion must be fetched for this folder and device.
    RequestCompletion {
        folder_id: String,
        device_id: String,
    },
    /// Folder status (`db/status`) must be fetched for this folder.
    RequestFolderStatus { folder_id: String },
    /// Download progress changed.
    DownloadProgress,
}

/// Snapshot of the statistics before new values are applied. It detects the
/// end of a local sync: something was needed before and nothing is needed now.
struct SyncCheck {
    updated: bool,
    needed: bool,
    global: Statistics,
}

impl SyncCheck {
    fn new(dir: &Dir) -> Self {
        Self {
            updated: dir.last_statistics_update_time.is_some(),
            needed: !dir.needed_stats.is_null(),
            global: dir.global_stats,
        }
    }

    fn completed(&self, dir: &Dir) -> bool {
        dir.needed_stats.is_null() && self.updated && (self.needed || dir.global_stats != self.global)
    }
}

/// State of the connection to one Syncthing instance.
#[derive(Debug, Clone, Default)]
pub struct SyncthingState {
    /// True while Syncthing answers.
    pub connected: bool,
    /// Overall status computed from folders and devices.
    pub overall_status: OverallStatus,
    pub has_config: bool,
    pub has_events: bool,
    /// Raw config of the last `config` answer, used to build pause/resume requests.
    pub raw_config: Value,
    pub my_id: String,
    pub config_dir: String,
    pub version: String,
    pub start_time: Option<DateTime<Utc>>,
    pub tilde: String,
    pub path_separator: String,
    pub dirs: Vec<Dir>,
    pub devs: Vec<Dev>,
    pub total_incoming_bytes: u64,
    pub total_outgoing_bytes: u64,
    /// Incoming traffic rate in bytes per second.
    pub incoming_rate_bps: f64,
    /// Outgoing traffic rate in bytes per second.
    pub outgoing_rate_bps: f64,
    pub errors: Vec<SystemError>,
    pub last_event_id: EventId,
    pub last_connections_update_event: EventId,
    /// Time of the last error that was already seen or notified.
    pub last_error_time: Option<DateTime<Utc>>,
    traffic_sample: Option<(DateTime<Utc>, u64, u64)>,
}

impl SyncthingState {
    /// Empty state, not connected.
    pub fn new() -> Self {
        Self::default()
    }

    // --- lookups --------------------------------------------------------

    /// Folder with the given ID.
    pub fn dir(&self, id: &str) -> Option<&Dir> {
        self.dirs.iter().find(|dir| dir.id == id)
    }

    /// Index of the folder with the given ID.
    pub fn dir_index(&self, id: &str) -> Option<usize> {
        self.dirs.iter().position(|dir| dir.id == id)
    }

    /// Device with the given ID.
    pub fn dev(&self, id: &str) -> Option<&Dev> {
        self.devs.iter().find(|dev| dev.id == id)
    }

    /// Index of the device with the given ID.
    pub fn dev_index(&self, id: &str) -> Option<usize> {
        self.devs.iter().position(|dev| dev.id == id)
    }

    /// Display name of a device, or the ID when the device is unknown.
    pub fn device_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.dev(id).map(Dev::display_name).unwrap_or(id)
    }

    /// True when at least one folder is out of sync and not paused.
    pub fn has_out_of_sync_dirs(&self) -> bool {
        self.dirs.iter().any(Dir::is_out_of_sync)
    }

    /// Statistics summed over all folders.
    pub fn overall_dir_statistics(&self) -> OverallDirStatistics {
        let mut stats = OverallDirStatistics::default();
        for dir in &self.dirs {
            stats.local.add_assign(&dir.local_stats);
            stats.global.add_assign(&dir.global_stats);
            stats.needed.add_assign(&dir.needed_stats);
        }
        stats
    }

    /// Completion summed over all connected devices.
    pub fn overall_remote_completion(&self) -> Completion {
        let mut completion = Completion::default();
        for dev in &self.devs {
            if dev.is_connected() {
                completion.add_assign(&dev.overall_completion);
            }
        }
        completion.recompute_percentage();
        completion
    }

    /// The newest file seen by Syncthing across all folders.
    pub fn last_file(&self) -> Option<LastFile> {
        self.dirs
            .iter()
            .filter(|dir| !dir.last_file_name.is_empty())
            .max_by_key(|dir| dir.last_file_time)
            .map(|dir| LastFile {
                folder_id: dir.id.clone(),
                folder_name: dir.display_name().to_string(),
                path: dir.last_file_name.clone(),
                time: dir.last_file_time,
                deleted: dir.last_file_deleted,
            })
    }

    // --- connection state -----------------------------------------------

    /// Marks the state as connected and recomputes the overall status.
    pub fn set_connected(&mut self) {
        self.connected = true;
        self.recompute_overall_status();
    }

    /// Marks the state as disconnected or reconnecting.
    pub fn set_disconnected(&mut self, status: OverallStatus) {
        self.connected = false;
        self.overall_status = status;
        self.incoming_rate_bps = 0.0;
        self.outgoing_rate_bps = 0.0;
        self.traffic_sample = None;
    }

    /// Recomputes the overall status from the folders and devices, with the
    /// same precedence as the original connector: synchronizing, remote not in
    /// sync, scanning, paused, no remote connected, idle.
    pub fn recompute_overall_status(&mut self) {
        if !self.connected {
            return;
        }
        let mut scanning = false;
        let mut synchronizing = false;
        for dir in &self.dirs {
            match dir.status {
                DirStatus::WaitingToSync | DirStatus::PreparingToSync | DirStatus::Synchronizing => {
                    synchronizing = true;
                }
                DirStatus::WaitingToScan | DirStatus::Scanning => scanning = true,
                _ => {}
            }
            if synchronizing {
                break;
            }
        }

        let mut remote_synchronizing = false;
        let mut no_remote_connected = true;
        let mut dev_paused = false;
        if !synchronizing {
            for dev in &self.devs {
                if dev.status == DevStatus::Synchronizing {
                    remote_synchronizing = true;
                }
                if dev.is_connected() {
                    no_remote_connected = false;
                }
                if dev.paused && dev.status != DevStatus::ThisDevice {
                    dev_paused = true;
                }
            }
        }

        self.overall_status = if synchronizing {
            OverallStatus::Synchronizing
        } else if remote_synchronizing {
            OverallStatus::RemoteNotInSync
        } else if scanning {
            OverallStatus::Scanning
        } else if dev_paused {
            OverallStatus::Paused
        } else if no_remote_connected {
            OverallStatus::NoRemoteConnected
        } else {
            OverallStatus::Idle
        };
    }

    /// Resets event tracking after Syncthing restarted.
    pub fn reset_event_tracking(&mut self) {
        self.last_event_id = 0;
        self.last_connections_update_event = 0;
        self.has_events = false;
        for dir in &mut self.dirs {
            dir.last_status_update_event = 0;
            dir.last_sync_started_event = 0;
            dir.last_statistics_update_event = 0;
            dir.last_file_event = 0;
            dir.scanning_percentage = 0;
            dir.scanning_rate_bps = 0.0;
            if dir.status == DirStatus::Scanning {
                dir.status = DirStatus::Unknown;
            }
        }
    }

    // --- REST answers ---------------------------------------------------

    /// Applies `system/status`.
    pub fn apply_status(&mut self, status: &SystemStatus) -> Vec<StateChange> {
        let mut changes = Vec::new();
        if !status.my_id.is_empty() {
            self.my_id = status.my_id.clone();
        }
        if !status.tilde.is_empty() {
            self.tilde = status.tilde.clone();
        }
        if !status.path_separator.is_empty() {
            self.path_separator = status.path_separator.clone();
        }
        let new_start = parse_time(&status.start_time);
        if let (Some(previous), Some(new_start)) = (self.start_time, new_start) {
            if previous != new_start {
                self.reset_event_tracking();
                changes.push(StateChange::Restarted);
            }
        }
        if new_start.is_some() {
            self.start_time = new_start;
        }
        changes
    }

    /// Applies `system/version`.
    pub fn apply_version(&mut self, version: &VersionInfo) {
        self.version = if version.long_version.is_empty() {
            version.version.clone()
        } else {
            version.long_version.clone()
        };
    }

    /// Applies the Syncthing config (folders and devices), keeping runtime
    /// data of folders and devices that already exist.
    pub fn apply_config(&mut self, config: &Value) {
        let my_id = self.my_id.clone();
        let has_events = self.has_events;

        let config_devices = config
            .get("devices")
            .and_then(|value| value.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        // The own device is always the first device, like in the original connector.
        let mut new_devs: Vec<Dev> = Vec::new();
        if !my_id.is_empty() {
            let mut dev = self
                .devs
                .iter()
                .find(|dev| dev.id == my_id)
                .cloned()
                .unwrap_or_else(|| Dev {
                    id: my_id.clone(),
                    ..Default::default()
                });
            match config_devices
                .iter()
                .find(|d| d.get("deviceID").and_then(|v| v.as_str()) == Some(my_id.as_str()))
            {
                Some(cfg_dev) => dev.apply_config(cfg_dev, true, has_events),
                None => {
                    dev.status = DevStatus::ThisDevice;
                    dev.paused = false;
                }
            }
            new_devs.push(dev);
        }
        for cfg_dev in config_devices {
            let id = cfg_dev
                .get("deviceID")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if id.is_empty() || id == my_id {
                continue;
            }
            let mut dev = self
                .devs
                .iter()
                .find(|dev| dev.id == id)
                .cloned()
                .unwrap_or_else(|| Dev {
                    id: id.clone(),
                    ..Default::default()
                });
            dev.apply_config(cfg_dev, false, has_events);
            new_devs.push(dev);
        }
        self.devs = new_devs;

        let mut new_dirs: Vec<Dir> = Vec::new();
        if let Some(folders) = config.get("folders").and_then(|value| value.as_array()) {
            for cfg_dir in folders {
                let id = cfg_dir
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                let mut dir = self
                    .dirs
                    .iter()
                    .find(|dir| dir.id == id)
                    .cloned()
                    .unwrap_or_else(|| Dir {
                        id: id.clone(),
                        ..Default::default()
                    });
                dir.apply_config(cfg_dir, &my_id);
                new_dirs.push(dir);
            }
        }
        self.dirs = new_dirs;
        self.raw_config = config.clone();
        self.has_config = true;
        self.recompute_overall_status();
    }

    /// Applies `system/connections` and updates traffic rates.
    ///
    /// `request_event_id` is the value of [`Self::last_event_id`] when the
    /// request was sent (the `lastEventId` property in the original connector):
    /// device events up to that ID are already covered by the answer.
    pub fn apply_connections(
        &mut self,
        response: &ConnectionsResponse,
        now: DateTime<Utc>,
        request_event_id: EventId,
    ) {
        let total_in = response.total.in_bytes_total;
        let total_out = response.total.out_bytes_total;
        if let Some((previous_at, previous_in, previous_out)) = self.traffic_sample {
            let seconds = (now - previous_at).num_milliseconds() as f64 / 1000.0;
            if seconds > 0.0 {
                self.incoming_rate_bps = if total_in >= previous_in {
                    (total_in - previous_in) as f64 / seconds
                } else {
                    0.0
                };
                self.outgoing_rate_bps = if total_out >= previous_out {
                    (total_out - previous_out) as f64 / seconds
                } else {
                    0.0
                };
            }
        }
        self.traffic_sample = Some((now, total_in, total_out));
        self.total_incoming_bytes = total_in;
        self.total_outgoing_bytes = total_out;

        for dev in &mut self.devs {
            let Some(conn) = response.connections.get(&dev.id) else {
                continue;
            };
            if dev.status == DevStatus::ThisDevice {
                // The own device keeps its status and is never paused, but its
                // traffic and connection data are filled like in the original
                // connector.
                dev.paused = false;
            } else {
                if !conn.connected {
                    dev.status = DevStatus::Disconnected;
                } else if matches!(dev.status, DevStatus::Disconnected | DevStatus::Unknown) {
                    dev.status = DevStatus::Idle;
                }
                dev.paused = conn.paused;
            }
            dev.total_incoming_traffic = conn.in_bytes_total;
            dev.total_outgoing_traffic = conn.out_bytes_total;
            dev.connection_address = conn.address.clone();
            dev.connection_type = conn.connection_type.clone();
            dev.connection_local = conn.is_local;
            dev.client_version = conn.client_version.clone();
        }
        self.last_connections_update_event = request_event_id;
        self.recompute_overall_status();
    }

    /// Applies `stats/folder` (last scan, last file).
    pub fn apply_folder_stats(&mut self, stats: &HashMap<String, FolderStats>, last_event_id: EventId) {
        for dir in &mut self.dirs {
            let Some(folder) = stats.get(&dir.id) else {
                continue;
            };
            if let Some(time) = parse_time(&folder.last_scan) {
                dir.last_scan_time = Some(time);
            }
            if let Some(last_file) = &folder.last_file {
                if !last_file.filename.is_empty() {
                    dir.last_file_event = last_event_id;
                    dir.last_file_name = last_file.filename.clone();
                    dir.last_file_deleted = last_file.deleted;
                    dir.last_file_time = parse_time(&last_file.at);
                }
            }
        }
    }

    /// Applies `stats/device` (last seen).
    pub fn apply_device_stats(&mut self, stats: &HashMap<String, DeviceStats>) {
        for dev in &mut self.devs {
            let Some(entry) = stats.get(&dev.id) else {
                continue;
            };
            dev.last_seen = parse_time(&entry.last_seen).filter(|time| time.timestamp() > 0);
        }
    }

    /// Applies `system/error`. Errors newer than the previous call are reported
    /// as [`StateChange::NewError`].
    pub fn apply_errors(
        &mut self,
        errors: &[SystemErrorResponse],
        now: DateTime<Utc>,
    ) -> Vec<StateChange> {
        let mut changes = Vec::new();
        let parsed: Vec<SystemError> = errors
            .iter()
            .map(|error| SystemError {
                when: parse_time(&error.when),
                message: error.message.clone(),
            })
            .collect();
        let mut latest = *self.last_error_time.get_or_insert(now);
        for error in &parsed {
            if let Some(when) = error.when {
                if when > latest {
                    latest = when;
                    changes.push(StateChange::NewError {
                        when,
                        message: error.message.clone(),
                    });
                }
            }
        }
        self.last_error_time = Some(latest);
        self.errors = parsed;
        changes
    }

    /// Applies `db/completion` for a folder/device pair.
    pub fn apply_completion(
        &mut self,
        folder_id: &str,
        device_id: &str,
        response: &CompletionResponse,
        now: DateTime<Utc>,
    ) {
        let mut completion = response.to_completion();
        completion.last_update = Some(now);
        self.store_remote_completion(folder_id, device_id, completion);
    }

    /// Stores a remote completion in the folder and in the device. Returns
    /// true when the device just finished syncing the folder.
    fn store_remote_completion(
        &mut self,
        folder_id: &str,
        device_id: &str,
        completion: Completion,
    ) -> bool {
        let completed = match self.dir_index(folder_id) {
            Some(index) => {
                let previous = self.dirs[index]
                    .completion_by_device
                    .insert(device_id.to_string(), completion.clone())
                    .unwrap_or_default();
                completion.needed.is_null()
                    && previous.last_update.is_some()
                    && (!previous.needed.is_null()
                        || previous.global_bytes != completion.global_bytes)
            }
            None => false,
        };
        if let Some(index) = self.dev_index(device_id) {
            let dev = &mut self.devs[index];
            let previous = dev
                .completion_by_dir
                .insert(folder_id.to_string(), completion.clone())
                .unwrap_or_default();
            dev.overall_completion.sub_assign(&previous);
            dev.overall_completion.add_assign(&completion);
            dev.overall_completion.recompute_percentage();
            if dev.is_connected() {
                dev.status = dev.compute_connected_state();
            }
        }
        self.recompute_overall_status();
        completed
    }

    // --- events ---------------------------------------------------------

    /// Applies a batch of raw events and reports what the caller should do next.
    ///
    /// Call this after a successful `/rest/events` (or `/rest/events/disk`)
    /// request. `last_event_id` tracks the newest main event; reset it through
    /// the [`StateChange::Restarted`] result when the stream goes backwards.
    pub fn apply_events(&mut self, raw_events: &[RawEvent]) -> Vec<StateChange> {
        let mut changes = Vec::new();
        let mut restarted = false;
        for raw in raw_events {
            if raw.id > 0 {
                if raw.id < self.last_event_id {
                    // Event IDs only increase; going backwards means Syncthing restarted.
                    self.reset_event_tracking();
                    changes.push(StateChange::Restarted);
                    restarted = true;
                    break;
                }
                if raw.id > self.last_event_id {
                    self.last_event_id = raw.id;
                }
            }
            let Some(event) = raw.parse() else {
                continue;
            };
            let time = raw.parsed_time().unwrap_or_else(Utc::now);
            self.apply_event(raw.id, time, event, &mut changes);
        }
        if !restarted {
            self.has_events = true;
        }
        self.recompute_overall_status();
        changes
    }

    /// Applies disk events (`LocalChangeDetected`, `RemoteChangeDetected`)
    /// without touching the main event stream IDs. The original connector
    /// tracks the disk stream with its own ID (`m_lastDiskEventId`).
    pub fn apply_disk_events(&mut self, raw_events: &[RawEvent]) {
        for raw in raw_events {
            let time = raw.parsed_time().unwrap_or_else(Utc::now);
            match raw.parse() {
                Some(Event::LocalChangeDetected(data)) => self.record_change(true, time, data),
                Some(Event::RemoteChangeDetected(data)) => self.record_change(false, time, data),
                _ => {}
            }
        }
    }

    fn apply_event(
        &mut self,
        event_id: EventId,
        time: DateTime<Utc>,
        event: Event,
        changes: &mut Vec<StateChange>,
    ) {
        // Device events up to the last connections answer are already covered.
        if matches!(
            event,
            Event::DeviceConnected(_)
                | Event::DeviceDisconnected(_)
                | Event::DevicePaused(_)
                | Event::DeviceResumed(_)
                | Event::DeviceRejected(_)
        ) && event_id < self.last_connections_update_event
        {
            return;
        }

        match event {
            Event::Starting(data) => {
                if !data.home.is_empty() {
                    self.config_dir = data.home;
                }
                if !data.my_id.is_empty() {
                    self.my_id = data.my_id;
                }
            }
            Event::StateChanged(data) => {
                if data.folder.is_empty() {
                    return;
                }
                let Some(index) = self.dir_index(&data.folder) else {
                    // New folder: take the status now, the config follows.
                    let mut dir = Dir {
                        id: data.folder.clone(),
                        ..Default::default()
                    };
                    dir.assign_status_str(&data.to, event_id, time);
                    if dir.status == DirStatus::OutOfSync && !data.error.is_empty() {
                        dir.global_error = data.error.clone();
                    }
                    self.dirs.push(dir);
                    changes.push(StateChange::ConfigChanged);
                    return;
                };
                let previous = self.dirs[index].status;
                let dir = &mut self.dirs[index];
                dir.assign_status_str(&data.to, event_id, time);
                if dir.status == DirStatus::OutOfSync && !data.error.is_empty() {
                    dir.global_error = data.error.clone();
                }
                if dir.status == DirStatus::Idle && previous == DirStatus::Scanning {
                    changes.push(StateChange::RefreshFolderStats);
                }
            }
            Event::FolderSummary(data) => {
                if let Some(summary) = data.summary.as_ref() {
                    if let Some(change) = self.apply_folder_summary(&data.folder, event_id, time, summary) {
                        changes.push(change);
                    }
                }
            }
            Event::FolderCompletion(data) => self.apply_folder_completion(event_id, time, &data, changes),
            Event::FolderErrors(data) => {
                let Some(index) = self.dir_index(&data.folder) else {
                    return;
                };
                let dir = &mut self.dirs[index];
                if dir.last_sync_started_event > event_id {
                    return;
                }
                dir.item_errors = data.errors.clone();
                if dir.pull_error_count < dir.item_errors.len() as u64 {
                    dir.pull_error_count = dir.item_errors.len() as u64;
                }
                if dir.pull_error_count > 0 {
                    dir.assign_status(DirStatus::OutOfSync, event_id, time);
                }
            }
            Event::FolderScanProgress(data) => {
                if data.current > 0.0 && data.total > 0.0 {
                    let percentage = (data.current * 100.0 / data.total).clamp(0.0, 100.0) as u8;
                    if let Some(index) = self.dir_index(&data.folder) {
                        self.dirs[index].assign_scan_progress(percentage, data.rate, event_id, time);
                    }
                }
            }
            Event::FolderPaused(data) => {
                if let Some(index) = self.dir_index(&data.folder) {
                    self.dirs[index].paused = true;
                }
            }
            Event::FolderResumed(data) => {
                let Some(index) = self.dir_index(&data.folder) else {
                    return;
                };
                if self.dirs[index].paused {
                    self.dirs[index].paused = false;
                    changes.push(StateChange::RequestFolderStatus {
                        folder_id: data.folder.clone(),
                    });
                    let devices = self.dirs[index].device_ids.clone();
                    for device_id in devices {
                        changes.push(StateChange::RequestCompletion {
                            folder_id: data.folder.clone(),
                            device_id,
                        });
                    }
                }
            }
            Event::FolderRejected(data) => {
                if !data.folder.is_empty() && self.dir_index(&data.folder).is_none() {
                    changes.push(StateChange::NewFolder {
                        device_id: data.device,
                        folder_id: data.folder,
                        folder_label: data.folder_label,
                    });
                }
            }
            Event::DeviceConnected(data) => {
                // Fetch the address and traffic of the new connection, like the
                // original connector does.
                changes.push(StateChange::RefreshConnections);
                if let Some(index) = self.dev_index(&data.device) {
                    if self.devs[index].status != DevStatus::ThisDevice {
                        self.devs[index].status = self.devs[index].compute_connected_state();
                        self.devs[index].disconnect_reason.clear();
                    }
                }
            }
            Event::DeviceDisconnected(data) => {
                if let Some(index) = self.dev_index(&data.device) {
                    if self.devs[index].status != DevStatus::ThisDevice {
                        self.devs[index].status = DevStatus::Disconnected;
                        self.devs[index].disconnect_reason = data.error;
                    }
                }
            }
            Event::DevicePaused(data) => {
                if let Some(index) = self.dev_index(&data.device) {
                    if self.devs[index].status != DevStatus::ThisDevice {
                        self.devs[index].paused = true;
                    }
                }
            }
            Event::DeviceResumed(data) => {
                if let Some(index) = self.dev_index(&data.device) {
                    if self.devs[index].status != DevStatus::ThisDevice {
                        self.devs[index].paused = false;
                    }
                }
            }
            Event::DeviceRejected(data) => {
                if !data.device.is_empty() && self.dev_index(&data.device).is_none() {
                    changes.push(StateChange::NewDevice {
                        device_id: data.device,
                        address: data.address,
                    });
                }
            }
            Event::ConfigSaved => changes.push(StateChange::ConfigChanged),
            Event::LocalIndexUpdated => changes.push(StateChange::RefreshFolderStats),
            Event::RemoteIndexUpdated(data) => {
                self.apply_remote_index_updated(event_id, &data, changes)
            }
            Event::ItemFinished(data) => self.apply_item_finished(event_id, time, &data, changes),
            Event::LocalChangeDetected(data) => self.record_change(true, time, data),
            Event::RemoteChangeDetected(data) => self.record_change(false, time, data),
            Event::DownloadProgress(data) => self.apply_download_progress(&data.0, changes),
        }
    }

    fn apply_folder_summary(
        &mut self,
        folder_id: &str,
        event_id: EventId,
        time: DateTime<Utc>,
        summary: &FolderSummary,
    ) -> Option<StateChange> {
        if summary == &FolderSummary::default() {
            // An empty summary carries no information.
            return None;
        }
        let index = self.dir_index(folder_id)?;
        let dir = &mut self.dirs[index];
        if dir.last_statistics_update_event > event_id {
            return None;
        }

        let check = SyncCheck::new(dir);

        dir.global_stats = Statistics {
            bytes: summary.global_bytes,
            deletes: summary.global_deleted,
            dirs: summary.global_directories,
            files: summary.global_files,
            symlinks: summary.global_symlinks,
            total: summary.global_total_items,
        };
        dir.local_stats = Statistics {
            bytes: summary.local_bytes,
            deletes: summary.local_deleted,
            dirs: summary.local_directories,
            files: summary.local_files,
            symlinks: summary.local_symlinks,
            total: summary.local_total_items,
        };
        dir.needed_stats = Statistics {
            bytes: summary.need_bytes,
            deletes: summary.need_deletes,
            dirs: summary.need_directories,
            files: summary.need_files,
            symlinks: summary.need_symlinks,
            total: summary.need_total_items,
        };
        dir.receive_only_stats = Statistics {
            bytes: summary.receive_only_changed_bytes,
            deletes: summary.receive_only_changed_deletes,
            dirs: summary.receive_only_changed_directories,
            files: summary.receive_only_changed_files,
            symlinks: summary.receive_only_changed_symlinks,
            total: summary.receive_only_total_items,
        };
        dir.pull_error_count = summary.pull_errors;
        dir.ignore_patterns = summary.ignore_patterns;
        dir.last_statistics_update_event = event_id;
        dir.last_statistics_update_time = Some(time);

        let last_status_update = parse_time(&summary.state_changed)
            .or(dir.last_status_update_time)
            .unwrap_or(time);
        if dir.pull_error_count > 0 {
            // Syncthing reports "idle" even when pull errors remain.
            dir.status = DirStatus::OutOfSync;
            dir.last_status_update_time = dir.last_status_update_time.max(Some(last_status_update));
        } else if !summary.state.is_empty() {
            dir.assign_status_str(&summary.state, event_id, last_status_update);
        }

        let completed = check.completed(dir);
        self.recompute_overall_status();
        completed.then(|| StateChange::LocalSyncComplete {
            folder_id: folder_id.to_string(),
        })
    }

    /// Applies `db/status` for a folder.
    pub fn apply_dir_status(
        &mut self,
        folder_id: &str,
        summary: &FolderSummary,
        event_id: EventId,
        time: DateTime<Utc>,
    ) -> Option<StateChange> {
        self.apply_folder_summary(folder_id, event_id, time, summary)
    }

    fn apply_folder_completion(
        &mut self,
        event_id: EventId,
        time: DateTime<Utc>,
        data: &FolderCompletionData,
        changes: &mut Vec<StateChange>,
    ) {
        if data.folder.is_empty() {
            return;
        }
        let dev_index = if data.device.is_empty() {
            None
        } else {
            self.dev_index(&data.device)
        };
        let is_remote = dev_index.is_some() && data.device != self.my_id;

        if is_remote {
            let completion = Completion {
                percentage: data.completion.unwrap_or(0.0),
                global_bytes: data.global_bytes.unwrap_or(0),
                needed: Need {
                    bytes: data.need_bytes.unwrap_or(0),
                    items: data.need_items.unwrap_or(0),
                    deletes: data.need_deletes.unwrap_or(0),
                },
                last_update: Some(time),
                requested_for_event_id: 0,
            };
            if self.store_remote_completion(&data.folder, &data.device, completion) {
                changes.push(StateChange::RemoteSyncComplete {
                    folder_id: data.folder.clone(),
                    device_id: data.device.clone(),
                });
            }
            return;
        }

        let Some(index) = self.dir_index(&data.folder) else {
            return;
        };
        let dir = &mut self.dirs[index];
        let check = SyncCheck::new(dir);

        if let Some(value) = data.global_bytes {
            dir.global_stats.bytes = value;
        }
        if let Some(value) = data.need_bytes {
            dir.needed_stats.bytes = value;
        }
        if let Some(value) = data.need_deletes {
            dir.needed_stats.deletes = value;
        }
        if let Some(value) = data.need_items {
            dir.needed_stats.total = value;
        }
        dir.last_statistics_update_event = event_id;
        dir.last_statistics_update_time = Some(time);

        let completed = check.completed(dir)
            && !matches!(dir.status, DirStatus::WaitingToScan | DirStatus::Scanning);
        if completed {
            changes.push(StateChange::LocalSyncComplete {
                folder_id: data.folder.clone(),
            });
        }
    }

    fn apply_remote_index_updated(
        &mut self,
        event_id: EventId,
        data: &RemoteIndexUpdatedData,
        changes: &mut Vec<StateChange>,
    ) {
        if data.device.is_empty() || data.folder.is_empty() {
            return;
        }
        let dev_index = self.dev_index(&data.device);
        let dir_index = self.dir_index(&data.folder);
        if dev_index.is_none() && dir_index.is_none() {
            return;
        }
        if dev_index.is_none() {
            if let Some(index) = dir_index {
                if !self.dirs[index].device_ids.contains(&data.device) {
                    return;
                }
            }
        }

        // Do not request the completion twice for the same event.
        let requested_by_dir = dir_index
            .and_then(|index| self.dirs[index].completion_by_device.get(&data.device))
            .map_or(0, |completion| completion.requested_for_event_id);
        let requested_by_dev = dev_index
            .and_then(|index| self.devs[index].completion_by_dir.get(&data.folder))
            .map_or(0, |completion| completion.requested_for_event_id);
        if requested_by_dir >= event_id || requested_by_dev >= event_id {
            return;
        }

        if let Some(index) = dir_index {
            self.dirs[index]
                .completion_by_device
                .entry(data.device.clone())
                .or_default()
                .requested_for_event_id = event_id;
        }
        if let Some(index) = dev_index {
            self.devs[index]
                .completion_by_dir
                .entry(data.folder.clone())
                .or_default()
                .requested_for_event_id = event_id;
        }

        let (Some(dir_index), Some(dev_index)) = (dir_index, dev_index) else {
            return;
        };
        if !self.devs[dev_index].paused && !self.dirs[dir_index].paused {
            changes.push(StateChange::RequestCompletion {
                folder_id: data.folder.clone(),
                device_id: data.device.clone(),
            });
        }
    }

    fn apply_item_finished(
        &mut self,
        event_id: EventId,
        time: DateTime<Utc>,
        data: &ItemFinishedData,
        changes: &mut Vec<StateChange>,
    ) {
        let Some(index) = self.dir_index(&data.folder) else {
            return;
        };
        let dir = &mut self.dirs[index];
        if !data.error.is_empty() {
            if dir.status != DirStatus::OutOfSync {
                return;
            }
            if dir
                .item_errors
                .iter()
                .any(|item| item.message == data.error && item.path == data.item)
            {
                return;
            }
            dir.item_errors.push(ItemError {
                message: data.error.clone(),
                path: data.item.clone(),
            });
            if dir.pull_error_count < dir.item_errors.len() as u64 {
                dir.pull_error_count = dir.item_errors.len() as u64;
            }
            changes.push(StateChange::NewError {
                when: time,
                message: data.error.clone(),
            });
            return;
        }
        if dir.last_file_time.is_none() || event_id >= dir.last_file_event {
            dir.last_file_event = event_id;
            dir.last_file_time = Some(time);
            dir.last_file_name = data.item.clone();
            dir.last_file_deleted = data.action == "delete";
        }
    }

    fn record_change(&mut self, local: bool, time: DateTime<Utc>, data: ChangeDetectedData) {
        let key = data.folder_key().to_string();
        let Some(index) = self.dir_index(&key) else {
            return;
        };
        let dir = &mut self.dirs[index];
        dir.recent_changes
            .push(data.into_file_change(local, Some(time)));
        if dir.recent_changes.len() > MAX_RECENT_CHANGES {
            let excess = dir.recent_changes.len() - MAX_RECENT_CHANGES;
            dir.recent_changes.drain(..excess);
        }
    }

    fn apply_download_progress(
        &mut self,
        data: &HashMap<String, HashMap<String, DownloadProgressItem>>,
        changes: &mut Vec<StateChange>,
    ) {
        for dir in &mut self.dirs {
            dir.downloading_items.clear();
            dir.blocks_already_downloaded = 0;
            dir.blocks_to_be_downloaded = 0;
            if let Some(files) = data.get(&dir.id) {
                for (path, item) in files {
                    dir.downloading_items.push(DownloadItem {
                        relative_path: path.clone(),
                        blocks_pulling: item.pulling,
                        blocks_pulled: item.pulled,
                        total_blocks: item.total,
                        bytes_done: item.bytes_done,
                        bytes_total: item.bytes_total,
                    });
                    dir.blocks_already_downloaded += item.pulled;
                    dir.blocks_to_be_downloaded += item.total;
                }
            }
        }
        changes.push(StateChange::DownloadProgress);
    }

    // --- pause/resume ---------------------------------------------------

    /// Copy of the raw config with `paused` set on the folders with the given
    /// IDs, or on all folders when `ids` is empty. Returns `None` when nothing
    /// changes (unknown IDs or already in that state), so no request is sent.
    pub fn config_with_dirs_paused(&self, dir_ids: &[&str], paused: bool) -> Option<Value> {
        self.config_with_paused("folders", "id", dir_ids, paused)
    }

    /// Same as [`Self::config_with_dirs_paused`] for devices.
    pub fn config_with_devs_paused(&self, dev_ids: &[&str], paused: bool) -> Option<Value> {
        self.config_with_paused("devices", "deviceID", dev_ids, paused)
    }

    /// Copy of the raw config with `paused` set on all folders and all remote
    /// devices (the own device is never paused). Returns `None` when nothing
    /// changes.
    pub fn config_with_all_paused(&self, paused: bool) -> Option<Value> {
        let mut config = self
            .config_with_dirs_paused(&[], paused)
            .unwrap_or_else(|| self.raw_config.clone());
        let mut altered = config != self.raw_config;
        if let Some(entries) = config.get_mut("devices").and_then(Value::as_array_mut) {
            for entry in entries {
                let Some(object) = entry.as_object_mut() else {
                    continue;
                };
                if !self.my_id.is_empty()
                    && object.get("deviceID").and_then(Value::as_str) == Some(self.my_id.as_str())
                {
                    continue;
                }
                if object.get("paused") == Some(&Value::Bool(paused)) {
                    continue;
                }
                object.insert("paused".to_string(), Value::Bool(paused));
                altered = true;
            }
        }
        altered.then_some(config)
    }

    fn config_with_paused(
        &self,
        list: &str,
        id_key: &str,
        ids: &[&str],
        paused: bool,
    ) -> Option<Value> {
        let mut config = self.raw_config.clone();
        let entries = config.get_mut(list)?.as_array_mut()?;
        let mut altered = false;
        for entry in entries {
            let Some(object) = entry.as_object_mut() else {
                continue;
            };
            if !ids.is_empty()
                && !object
                    .get(id_key)
                    .and_then(Value::as_str)
                    .is_some_and(|id| ids.contains(&id))
            {
                continue;
            }
            if object.get("paused") == Some(&Value::Bool(paused)) {
                continue;
            }
            object.insert("paused".to_string(), Value::Bool(paused));
            altered = true;
        }
        altered.then_some(config)
    }
}


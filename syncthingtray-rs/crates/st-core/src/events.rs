//! Typed events of the Syncthing event stream (`/rest/events` and `/rest/events/disk`).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use crate::model::{parse_time, EventId, FileChange, FolderSummary, ItemError};

/// One raw event as sent by Syncthing.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RawEvent {
    pub id: EventId,
    #[serde(rename = "globalID", alias = "globalId")]
    pub global_id: EventId,
    pub time: String,
    #[serde(rename = "type")]
    pub event_type: String,
    pub data: Value,
}

impl RawEvent {
    /// Event time, when Syncthing sent a valid timestamp.
    pub fn parsed_time(&self) -> Option<DateTime<Utc>> {
        parse_time(&self.time)
    }

    /// Parses the payload into a typed [`Event`]. Unknown or malformed events
    /// return `None` and are ignored by the state.
    pub fn parse(&self) -> Option<Event> {
        let data = &self.data;
        let event = match self.event_type.as_str() {
            "Starting" => Event::Starting(parse(data)?),
            "StateChanged" => Event::StateChanged(parse(data)?),
            "FolderSummary" => Event::FolderSummary(parse(data)?),
            "FolderCompletion" => Event::FolderCompletion(parse(data)?),
            "FolderErrors" => Event::FolderErrors(parse(data)?),
            "FolderScanProgress" => Event::FolderScanProgress(parse(data)?),
            "FolderPaused" => Event::FolderPaused(parse(data)?),
            "FolderResumed" => Event::FolderResumed(parse(data)?),
            "FolderRejected" => Event::FolderRejected(parse(data)?),
            "DeviceConnected" => Event::DeviceConnected(parse(data)?),
            "DeviceDisconnected" => Event::DeviceDisconnected(parse(data)?),
            "DevicePaused" => Event::DevicePaused(parse(data)?),
            "DeviceResumed" => Event::DeviceResumed(parse(data)?),
            "DeviceRejected" => Event::DeviceRejected(parse(data)?),
            "ConfigSaved" => Event::ConfigSaved,
            "LocalIndexUpdated" => Event::LocalIndexUpdated,
            "RemoteIndexUpdated" => Event::RemoteIndexUpdated(parse(data)?),
            "ItemFinished" => Event::ItemFinished(parse(data)?),
            "LocalChangeDetected" => Event::LocalChangeDetected(parse(data)?),
            "RemoteChangeDetected" => Event::RemoteChangeDetected(parse(data)?),
            "DownloadProgress" => Event::DownloadProgress(parse(data)?),
            _ => return None,
        };
        Some(event)
    }
}

fn parse<T: DeserializeOwned>(data: &Value) -> Option<T> {
    serde_json::from_value(data.clone()).ok()
}

/// Typed event.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Starting(StartingData),
    StateChanged(StateChangedData),
    FolderSummary(FolderSummaryData),
    FolderCompletion(FolderCompletionData),
    FolderErrors(FolderErrorsData),
    FolderScanProgress(FolderScanProgressData),
    FolderPaused(FolderRef),
    FolderResumed(FolderRef),
    FolderRejected(FolderRejectedData),
    DeviceConnected(DeviceData),
    DeviceDisconnected(DeviceData),
    DevicePaused(DeviceRef),
    DeviceResumed(DeviceRef),
    DeviceRejected(DeviceRejectedData),
    ConfigSaved,
    LocalIndexUpdated,
    RemoteIndexUpdated(RemoteIndexUpdatedData),
    ItemFinished(ItemFinishedData),
    LocalChangeDetected(ChangeDetectedData),
    RemoteChangeDetected(ChangeDetectedData),
    DownloadProgress(DownloadProgressData),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct StartingData {
    pub home: String,
    #[serde(rename = "myID", alias = "myId")]
    pub my_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct StateChangedData {
    #[serde(alias = "id")]
    pub folder: String,
    pub to: String,
    pub error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FolderSummaryData {
    #[serde(alias = "id")]
    pub folder: String,
    pub summary: Option<FolderSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FolderCompletionData {
    #[serde(alias = "id")]
    pub folder: String,
    pub device: String,
    pub completion: Option<f64>,
    pub global_bytes: Option<u64>,
    pub need_bytes: Option<u64>,
    pub need_items: Option<u64>,
    pub need_deletes: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FolderErrorsData {
    #[serde(alias = "id")]
    pub folder: String,
    pub errors: Vec<ItemError>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct FolderScanProgressData {
    #[serde(alias = "id")]
    pub folder: String,
    pub current: f64,
    pub total: f64,
    pub rate: f64,
}

/// Common payload of folder events that only carry the folder ID.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FolderRef {
    #[serde(alias = "id")]
    pub folder: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FolderRejectedData {
    #[serde(alias = "id")]
    pub folder: String,
    pub folder_label: String,
    pub device: String,
}

/// Common payload of device events.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DeviceData {
    #[serde(alias = "id")]
    pub device: String,
    pub error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DeviceRef {
    #[serde(alias = "id")]
    pub device: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DeviceRejectedData {
    #[serde(alias = "id")]
    pub device: String,
    pub address: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RemoteIndexUpdatedData {
    pub device: String,
    pub folder: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ItemFinishedData {
    pub folder: String,
    pub item: String,
    pub action: String,
    pub error: String,
}

/// Payload of `LocalChangeDetected` and `RemoteChangeDetected`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChangeDetectedData {
    #[serde(rename = "folder")]
    pub folder: String,
    #[serde(rename = "folderID", alias = "folderId")]
    pub folder_id: String,
    pub action: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub path: String,
    pub modified_by: String,
}

impl ChangeDetectedData {
    /// Folder ID from `folder` with fallback to the deprecated `folderID`.
    pub fn folder_key(&self) -> &str {
        if self.folder.is_empty() {
            &self.folder_id
        } else {
            &self.folder
        }
    }

    /// Converts the event payload into a recorded file change.
    pub fn into_file_change(self, local: bool, time: Option<DateTime<Utc>>) -> FileChange {
        FileChange {
            local,
            action: self.action,
            kind: self.kind,
            modified_by: self.modified_by,
            path: self.path,
            time,
        }
    }
}

/// One file being downloaded (fields of the `DownloadProgress` event).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DownloadProgressItem {
    #[serde(rename = "Pulling")]
    pub pulling: u64,
    #[serde(rename = "Pulled")]
    pub pulled: u64,
    #[serde(rename = "Total")]
    pub total: u64,
    #[serde(rename = "BytesDone")]
    pub bytes_done: u64,
    #[serde(rename = "BytesTotal")]
    pub bytes_total: u64,
}

/// `DownloadProgress` payload: folder ID -> file path -> progress.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DownloadProgressData(pub HashMap<String, HashMap<String, DownloadProgressItem>>);

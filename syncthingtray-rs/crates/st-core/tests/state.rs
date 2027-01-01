//! Tests for the state model: config, connections, summaries, events.

use chrono::{TimeZone, Utc};
use serde_json::{json, Value};
use st_core::client::{
    CompletionResponse, ConnectionsResponse, DeviceStats, FolderStats, LastFileStats,
    SystemErrorResponse, SystemStatus,
};
use st_core::events::{Event, RawEvent};
use st_core::{DevStatus, DirStatus, FolderSummary, OverallStatus, StateChange, SyncthingState};

fn event(id: u64, event_type: &str, data: Value) -> RawEvent {
    serde_json::from_value(json!({
        "id": id,
        "globalID": id,
        "time": "2024-05-01T10:00:00Z",
        "type": event_type,
        "data": data
    }))
    .unwrap()
}

fn config() -> Value {
    json!({
        "folders": [
            {
                "id": "docs",
                "label": "Documents",
                "path": "/home/user/Documents",
                "type": "sendreceive",
                "rescanIntervalS": 3600,
                "paused": false,
                "fsWatcherEnabled": true,
                "devices": [
                    { "deviceID": "LOCAL" },
                    { "deviceID": "REMOTE1" }
                ]
            },
            {
                "id": "photos",
                "label": "",
                "path": "/home/user/Photos",
                "type": "sendonly",
                "paused": true,
                "devices": [ { "deviceID": "LOCAL" } ]
            }
        ],
        "devices": [
            { "deviceID": "LOCAL", "name": "Bureau Windows", "addresses": ["dynamic"], "paused": false },
            { "deviceID": "REMOTE1", "name": "Portable Linux", "addresses": ["dynamic"], "paused": false }
        ]
    })
}

fn status() -> SystemStatus {
    SystemStatus {
        my_id: "LOCAL".to_string(),
        tilde: "/home/user".to_string(),
        path_separator: "/".to_string(),
        start_time: "2024-05-01T09:00:00Z".to_string(),
        ..Default::default()
    }
}

fn connected_state() -> SyncthingState {
    let mut state = SyncthingState::new();
    assert!(state.apply_status(&status()).is_empty());
    state.apply_config(&config());
    state.set_connected();
    state
}

fn connections(remote_connected: bool, remote_paused: bool, total_in: u64, total_out: u64) -> ConnectionsResponse {
    serde_json::from_value(json!({
        "connections": {
            "REMOTE1": {
                "connected": remote_connected,
                "paused": remote_paused,
                "address": "192.168.1.2:22000",
                "type": "tcp-client",
                "isLocal": false,
                "inBytesTotal": 100,
                "outBytesTotal": 200,
                "clientVersion": "v2.0.3"
            }
        },
        "total": { "inBytesTotal": total_in, "outBytesTotal": total_out }
    }))
    .unwrap()
}

#[test]
fn config_builds_dirs_and_devs_with_own_device_first() {
    let state = connected_state();

    assert_eq!(state.my_id, "LOCAL");
    assert_eq!(state.devs.len(), 2);
    assert_eq!(state.devs[0].id, "LOCAL");
    assert_eq!(state.devs[0].status, DevStatus::ThisDevice);
    assert_eq!(state.devs[0].name, "Bureau Windows");
    assert_eq!(state.devs[1].id, "REMOTE1");
    assert_eq!(state.devs[1].status, DevStatus::Unknown);
    assert_eq!(state.device_name("REMOTE1"), "Portable Linux");
    assert_eq!(state.device_name("UNKNOWN-ID"), "UNKNOWN-ID");

    assert_eq!(state.dirs.len(), 2);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.display_name(), "Documents");
    assert_eq!(docs.dir_type, st_core::DirType::SendReceive);
    assert_eq!(docs.device_ids, vec!["REMOTE1".to_string()]);
    assert_eq!(docs.rescan_interval_s, 3600);
    assert!(docs.file_system_watcher_enabled);
    let photos = state.dir("photos").unwrap();
    assert_eq!(photos.display_name(), "photos");
    assert!(photos.paused);
    assert_eq!(photos.dir_type, st_core::DirType::SendOnly);

    // No remote device connected yet.
    assert_eq!(state.overall_status, OverallStatus::NoRemoteConnected);
}

#[test]
fn connections_update_status_and_traffic_rates() {
    let mut state = connected_state();
    let t0 = Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 0).unwrap();
    let t1 = Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 2).unwrap();

    state.apply_connections(&connections(true, false, 1_000, 2_000), t0, 0);
    assert_eq!(state.overall_status, OverallStatus::Idle);
    assert_eq!(state.total_incoming_bytes, 1_000);
    assert_eq!(state.total_outgoing_bytes, 2_000);
    assert_eq!(state.incoming_rate_bps, 0.0);
    let remote = state.dev("REMOTE1").unwrap();
    assert_eq!(remote.status, DevStatus::Idle);
    assert!(remote.is_connected());
    assert_eq!(remote.connection_address, "192.168.1.2:22000");
    assert_eq!(remote.connection_type, "tcp-client");
    assert_eq!(remote.client_version, "v2.0.3");
    assert!(!remote.connection_local);

    // 1000 more incoming bytes and 400 more outgoing bytes in 2 seconds.
    state.apply_connections(&connections(true, false, 2_000, 2_400), t1, 0);
    assert_eq!(state.incoming_rate_bps, 500.0);
    assert_eq!(state.outgoing_rate_bps, 200.0);

    // Pausing a device gives the "Paused" overall status.
    let changes = state.apply_events(&[event(1, "DevicePaused", json!({ "device": "REMOTE1" }))]);
    assert!(changes.is_empty());
    assert!(state.dev("REMOTE1").unwrap().paused);
    assert_eq!(state.overall_status, OverallStatus::Paused);

    state.apply_events(&[event(2, "DeviceResumed", json!({ "device": "REMOTE1" }))]);
    assert!(!state.dev("REMOTE1").unwrap().paused);
    assert_eq!(state.overall_status, OverallStatus::Idle);

    // A disconnect after the last connections update is applied.
    state.apply_connections(&connections(true, false, 3_000, 2_800), t1, 2);
    state.apply_events(&[event(
        3,
        "DeviceDisconnected",
        json!({ "device": "REMOTE1", "error": "read tcp: connection reset" }),
    )]);
    let remote = state.dev("REMOTE1").unwrap();
    assert_eq!(remote.status, DevStatus::Disconnected);
    assert_eq!(remote.disconnect_reason, "read tcp: connection reset");
    assert_eq!(state.overall_status, OverallStatus::NoRemoteConnected);

    // DeviceConnected does not override the completion-based state: the
    // completion is empty, so the device becomes idle.
    let changes = state.apply_events(&[event(4, "DeviceConnected", json!({ "device": "REMOTE1" }))]);
    assert_eq!(changes, vec![StateChange::RefreshConnections]);
    assert_eq!(state.dev("REMOTE1").unwrap().status, DevStatus::Idle);
    assert_eq!(state.overall_status, OverallStatus::Idle);
}

#[test]
fn folder_states_drive_the_overall_status() {
    let mut state = connected_state();
    let t0 = Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 0).unwrap();
    state.apply_connections(&connections(true, false, 0, 0), t0, 0);

    state.apply_events(&[event(
        1,
        "StateChanged",
        json!({ "folder": "docs", "from": "idle", "to": "scanning" }),
    )]);
    assert_eq!(state.dir("docs").unwrap().status, DirStatus::Scanning);
    assert_eq!(state.overall_status, OverallStatus::Scanning);

    // Scan progress.
    state.apply_events(&[event(
        2,
        "FolderScanProgress",
        json!({ "folder": "docs", "current": 250, "total": 1000, "rate": 4096.0 }),
    )]);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.scanning_percentage, 25);
    assert_eq!(docs.scanning_rate_bps, 4096.0);
    assert_eq!(docs.status_label(), "Scanning (25 %, 4.0 KiB/s)");

    state.apply_events(&[event(
        3,
        "StateChanged",
        json!({ "folder": "docs", "from": "scanning", "to": "syncing" }),
    )]);
    assert_eq!(state.overall_status, OverallStatus::Synchronizing);
    assert_eq!(state.dir("docs").unwrap().scanning_percentage, 0);

    state.apply_events(&[event(
        4,
        "StateChanged",
        json!({ "folder": "docs", "from": "syncing", "to": "error", "error": "delete: permission denied" }),
    )]);
    assert_eq!(state.dir("docs").unwrap().status, DirStatus::OutOfSync);
    assert_eq!(state.dir("docs").unwrap().global_error, "delete: permission denied");
    assert!(state.has_out_of_sync_dirs());
    // Out of sync alone does not change the overall status.
    assert_eq!(state.overall_status, OverallStatus::Idle);

    // An unknown folder creates a placeholder and asks for a config refresh.
    let changes = state.apply_events(&[event(
        5,
        "StateChanged",
        json!({ "folder": "new-folder", "from": "", "to": "idle" }),
    )]);
    assert_eq!(changes, vec![StateChange::ConfigChanged]);
    assert!(state.dir("new-folder").is_some());
}

#[test]
fn folder_summary_tracks_completion_and_errors() {
    let mut state = connected_state();

    // First summary: progress is recorded, no "sync complete" yet.
    let changes = state.apply_events(&[event(
        1,
        "FolderSummary",
        json!({
            "folder": "docs",
            "summary": {
                "state": "syncing", "stateChanged": "2024-05-01T10:00:00Z",
                "globalBytes": 1000, "globalFiles": 10, "globalDirectories": 1, "globalTotalItems": 11,
                "localBytes": 400, "localFiles": 4, "localDirectories": 1, "localTotalItems": 5,
                "needBytes": 600, "needFiles": 6, "needDirectories": 0, "needTotalItems": 6,
                "pullErrors": 0, "ignorePatterns": true
            }
        }),
    )]);
    assert!(changes.is_empty());
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.status, DirStatus::Synchronizing);
    assert_eq!(docs.global_stats.bytes, 1000);
    assert_eq!(docs.local_stats.files, 4);
    assert_eq!(docs.needed_stats.bytes, 600);
    assert_eq!(docs.completion_percentage(), 40);
    assert!(!docs.is_locally_up_to_date());
    assert!(docs.ignore_patterns);
    assert_eq!(docs.status_label(), "Syncing (40 %, 600 B)");

    let overall = state.overall_dir_statistics();
    assert_eq!(overall.global.bytes, 1000);
    assert_eq!(overall.needed.bytes, 600);
    assert_eq!(overall.completion_percentage(), 40);

    // Second summary: nothing needed anymore, still in sync state -> complete.
    let changes = state.apply_events(&[event(
        2,
        "FolderSummary",
        json!({
            "folder": "docs",
            "summary": {
                "state": "idle", "stateChanged": "2024-05-01T10:00:10Z",
                "globalBytes": 1000, "globalTotalItems": 11, "localBytes": 1000, "localTotalItems": 11,
                "needBytes": 0, "needTotalItems": 0
            }
        }),
    )]);
    assert_eq!(
        changes,
        vec![StateChange::LocalSyncComplete {
            folder_id: "docs".to_string()
        }]
    );
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.status, DirStatus::Idle);
    assert_eq!(docs.completion_percentage(), 100);
    assert!(docs.is_locally_up_to_date());
    assert_eq!(docs.status_label(), "Up to Date");

    // Pull errors keep the folder out of sync, even with "idle".
    let changes = state.apply_events(&[event(
        3,
        "FolderSummary",
        json!({
            "folder": "docs",
            "summary": {
                "state": "idle", "stateChanged": "2024-05-01T10:00:20Z", "pullErrors": 2,
                "globalBytes": 1000, "globalTotalItems": 11, "needBytes": 0, "needTotalItems": 0
            }
        }),
    )]);
    assert!(changes.is_empty());
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.status, DirStatus::OutOfSync);
    assert_eq!(docs.pull_error_count, 2);
    assert!(docs.is_out_of_sync());

    // Folder errors event gives the item list.
    state.apply_events(&[event(
        4,
        "FolderErrors",
        json!({
            "folder": "docs",
            "errors": [
                { "error": "permission denied", "path": "secret.txt" },
                { "error": "no space left on device", "path": "big.bin" }
            ]
        }),
    )]);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.item_errors.len(), 2);
    assert_eq!(docs.item_errors[0].path, "secret.txt");
    assert_eq!(docs.item_errors[0].message, "permission denied");

    // A clean summary clears the errors and returns to idle.
    state.apply_events(&[event(
        5,
        "FolderSummary",
        json!({
            "folder": "docs",
            "summary": {
                "state": "idle", "stateChanged": "2024-05-01T10:00:30Z", "pullErrors": 0,
                "globalBytes": 1000, "globalTotalItems": 11, "needBytes": 0, "needTotalItems": 0
            }
        }),
    )]);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.status, DirStatus::Idle);
    assert_eq!(docs.pull_error_count, 0);
    // Item errors are cleared when a sync starts; they may remain until then.
    assert!(!state.has_out_of_sync_dirs());
}

#[test]
fn item_finished_records_errors_and_last_file() {
    let mut state = connected_state();

    // Mark the folder out of sync so item errors are accepted.
    state.apply_events(&[event(
        1,
        "StateChanged",
        json!({ "folder": "docs", "from": "syncing", "to": "error" }),
    )]);

    let changes = state.apply_events(&[event(
        2,
        "ItemFinished",
        json!({ "folder": "docs", "item": "big.bin", "action": "update", "type": "file", "error": "no space left on device" }),
    )]);
    assert_eq!(
        changes,
        vec![StateChange::NewError {
            when: Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 0).unwrap(),
            message: "no space left on device".to_string()
        }]
    );
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.item_errors.len(), 1);
    assert_eq!(docs.item_errors[0].path, "big.bin");

    // The same error again is not reported twice.
    let changes = state.apply_events(&[event(
        3,
        "ItemFinished",
        json!({ "folder": "docs", "item": "big.bin", "action": "update", "type": "file", "error": "no space left on device" }),
    )]);
    assert!(changes.is_empty());
    assert_eq!(state.dir("docs").unwrap().item_errors.len(), 1);

    // Successful items update the last file.
    let changes = state.apply_events(&[event(
        4,
        "ItemFinished",
        json!({ "folder": "docs", "item": "lettre.txt", "action": "update", "type": "file" }),
    )]);
    assert!(changes.is_empty());
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.last_file_name, "lettre.txt");
    assert!(!docs.last_file_deleted);
    let last = state.last_file().unwrap();
    assert_eq!(last.folder_id, "docs");
    assert_eq!(last.folder_name, "Documents");
    assert_eq!(last.path, "lettre.txt");

    state.apply_events(&[event(
        5,
        "ItemFinished",
        json!({ "folder": "docs", "item": "ancienne.txt", "action": "delete", "type": "file" }),
    )]);
    assert!(state.dir("docs").unwrap().last_file_deleted);
}

#[test]
fn remote_index_and_completion_events() {
    let mut state = connected_state();
    let t0 = Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 0).unwrap();
    state.apply_connections(&connections(true, false, 0, 0), t0, 0);

    // Remote index update asks for the completion once.
    let events = [
        event(1, "RemoteIndexUpdated", json!({ "device": "REMOTE1", "folder": "docs", "items": 3, "sequence": 1 })),
        event(1, "RemoteIndexUpdated", json!({ "device": "REMOTE1", "folder": "docs", "items": 3, "sequence": 1 })),
    ];
    let changes = state.apply_events(&events[..1]);
    assert_eq!(
        changes,
        vec![StateChange::RequestCompletion {
            folder_id: "docs".to_string(),
            device_id: "REMOTE1".to_string()
        }]
    );
    // Same event again (already requested): nothing.
    assert!(state.apply_events(&events[1..]).is_empty());

    // Unknown device/folder pairs are ignored.
    let changes = state.apply_events(&[event(
        2,
        "RemoteIndexUpdated",
        json!({ "device": "UNKNOWN", "folder": "docs", "items": 1, "sequence": 1 }),
    )]);
    assert!(changes.is_empty());

    // Remote completion: the device is connected but not up to date.
    let changes = state.apply_events(&[event(
        3,
        "FolderCompletion",
        json!({
            "folder": "docs", "device": "REMOTE1", "completion": 50.0,
            "globalBytes": 1000, "needBytes": 500, "needItems": 2, "needDeletes": 0
        }),
    )]);
    assert!(changes.is_empty());
    let remote = state.dev("REMOTE1").unwrap();
    assert_eq!(remote.status, DevStatus::Synchronizing);
    assert_eq!(remote.overall_completion.needed.bytes, 500);
    assert_eq!(remote.overall_completion.percentage, 50.0);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.completion_by_device["REMOTE1"].percentage, 50.0);
    assert!(!docs.are_remotes_up_to_date());
    assert_eq!(state.overall_status, OverallStatus::RemoteNotInSync);
    assert_eq!(state.overall_remote_completion().needed.bytes, 500);

    // Remote completion reaches 100 %: sync complete notification.
    let changes = state.apply_events(&[event(
        4,
        "FolderCompletion",
        json!({
            "folder": "docs", "device": "REMOTE1", "completion": 100.0,
            "globalBytes": 1000, "needBytes": 0, "needItems": 0, "needDeletes": 0
        }),
    )]);
    assert_eq!(
        changes,
        vec![StateChange::RemoteSyncComplete {
            folder_id: "docs".to_string(),
            device_id: "REMOTE1".to_string()
        }]
    );
    let remote = state.dev("REMOTE1").unwrap();
    assert_eq!(remote.status, DevStatus::Idle);
    assert!(remote.overall_completion.needed.is_null());
    assert_eq!(state.overall_status, OverallStatus::Idle);
    assert!(state.dir("docs").unwrap().are_remotes_up_to_date());

    // Local completion event (device = own ID) updates the needed bytes.
    let changes = state.apply_events(&[event(
        5,
        "FolderCompletion",
        json!({ "folder": "docs", "device": "LOCAL", "completion": 60.0, "globalBytes": 1000, "needBytes": 400, "needItems": 4, "needDeletes": 1 }),
    )]);
    assert!(changes.is_empty());
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.needed_stats.bytes, 400);
    assert_eq!(docs.needed_stats.deletes, 1);
    assert_eq!(docs.completion_percentage(), 60);
}

#[test]
fn download_progress_and_recent_changes() {
    let mut state = connected_state();

    let changes = state.apply_events(&[event(
        1,
        "DownloadProgress",
        json!({
            "docs": {
                "gros-fichier.zip": { "Pulling": 2, "Pulled": 6, "Total": 10, "BytesDone": 600, "BytesTotal": 1000 }
            }
        }),
    )]);
    assert_eq!(changes, vec![StateChange::DownloadProgress]);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.downloading_items.len(), 1);
    assert_eq!(docs.downloading_items[0].relative_path, "gros-fichier.zip");
    assert_eq!(docs.blocks_already_downloaded, 6);
    assert_eq!(docs.blocks_to_be_downloaded, 10);
    assert_eq!(docs.download_percentage(), 60);

    // An empty progress map clears the list.
    state.apply_events(&[event(2, "DownloadProgress", json!({}))]);
    assert!(state.dir("docs").unwrap().downloading_items.is_empty());
    assert_eq!(state.dir("docs").unwrap().download_percentage(), 0);

    // Local change, with the new "folder" field.
    state.apply_events(&[event(
        3,
        "LocalChangeDetected",
        json!({ "folder": "docs", "action": "modified", "type": "file", "path": "lettre.txt", "modifiedBy": "LOCAL" }),
    )]);
    // Remote change, with the deprecated "folderID" field.
    state.apply_events(&[event(
        4,
        "RemoteChangeDetected",
        json!({ "folderID": "docs", "action": "added", "type": "dir", "path": "Dossier/photo.jpg", "modifiedBy": "REMOTE1" }),
    )]);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.recent_changes.len(), 2);
    assert!(docs.recent_changes[0].local);
    assert_eq!(docs.recent_changes[0].path, "lettre.txt");
    assert!(!docs.recent_changes[1].local);
    assert_eq!(docs.recent_changes[1].path, "Dossier/photo.jpg");
    assert_eq!(docs.recent_changes[1].modified_by, "REMOTE1");

    // Changes for unknown folders are ignored.
    state.apply_events(&[event(
        5,
        "LocalChangeDetected",
        json!({ "folder": "inconnu", "action": "modified", "type": "file", "path": "x" }),
    )]);
    assert!(state.dir("inconnu").is_none());
}

#[test]
fn rejections_pause_resume_and_config_events() {
    let mut state = connected_state();

    let changes = state.apply_events(&[
        event(1, "DeviceRejected", json!({ "device": "NEWDEV", "address": "192.168.1.50:22000" })),
        event(2, "FolderRejected", json!({ "folder": "share", "folderLabel": "Partagé", "device": "REMOTE1" })),
        event(3, "ConfigSaved", json!({})),
        event(4, "LocalIndexUpdated", json!({ "folder": "docs", "items": 1 })),
    ]);
    assert_eq!(
        changes,
        vec![
            StateChange::NewDevice {
                device_id: "NEWDEV".to_string(),
                address: "192.168.1.50:22000".to_string()
            },
            StateChange::NewFolder {
                device_id: "REMOTE1".to_string(),
                folder_id: "share".to_string(),
                folder_label: "Partagé".to_string()
            },
            StateChange::ConfigChanged,
            StateChange::RefreshFolderStats,
        ]
    );

    // Known devices/folders are not reported as new.
    let changes = state.apply_events(&[
        event(5, "DeviceRejected", json!({ "device": "REMOTE1", "address": "x" })),
        event(6, "FolderRejected", json!({ "folder": "docs", "folderLabel": "Documents", "device": "REMOTE1" })),
    ]);
    assert!(changes.is_empty());

    // Pause and resume.
    state.apply_events(&[event(7, "FolderPaused", json!({ "folder": "docs" }))]);
    assert!(state.dir("docs").unwrap().paused);
    assert_eq!(state.dir("docs").unwrap().status_label(), "Paused");

    let changes = state.apply_events(&[event(8, "FolderResumed", json!({ "folder": "docs" }))]);
    assert_eq!(
        changes,
        vec![
            StateChange::RequestFolderStatus {
                folder_id: "docs".to_string()
            },
            StateChange::RequestCompletion {
                folder_id: "docs".to_string(),
                device_id: "REMOTE1".to_string()
            },
        ]
    );
    assert!(!state.dir("docs").unwrap().paused);

    // Resuming a folder that is not paused changes nothing.
    assert!(state.apply_events(&[event(9, "FolderResumed", json!({ "folder": "docs" }))]).is_empty());
}

#[test]
fn restart_is_detected_by_event_ids_and_start_time() {
    let mut state = connected_state();

    // The connections answer remembers up to which event it is valid.
    state.apply_events(&[event(1, "LocalIndexUpdated", json!({}))]);
    state.apply_connections(&connections(true, false, 0, 0), Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 0).unwrap(), 1);
    assert_eq!(state.last_connections_update_event, 1);
    assert_eq!(state.dev("REMOTE1").unwrap().status, DevStatus::Idle);

    state.apply_events(&[event(10, "LocalIndexUpdated", json!({}))]);
    assert_eq!(state.last_event_id, 10);
    assert!(state.has_events);

    // Event IDs go backwards: Syncthing restarted.
    let changes = state.apply_events(&[event(3, "LocalIndexUpdated", json!({}))]);
    assert_eq!(changes, vec![StateChange::Restarted]);
    assert_eq!(state.last_event_id, 0);
    assert!(!state.has_events);
    // The state is kept: folders and devices are still there.
    assert_eq!(state.dirs.len(), 2);
    assert!(state.dir("docs").unwrap().status != DirStatus::Scanning);

    // A new start time in system/status is also a restart.
    state.apply_events(&[event(11, "LocalIndexUpdated", json!({}))]);
    let mut new_status = status();
    new_status.start_time = "2024-05-01T10:30:00Z".to_string();
    let changes = state.apply_status(&new_status);
    assert_eq!(changes, vec![StateChange::Restarted]);
    assert_eq!(state.last_event_id, 0);

    // The same start time is not a restart.
    assert!(state.apply_status(&new_status).is_empty());
}

#[test]
fn system_errors_report_only_new_entries() {
    let mut state = connected_state();
    let now = Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 0).unwrap();
    let old = SystemErrorResponse {
        when: "2024-05-01T09:00:00Z".to_string(),
        message: "old error".to_string(),
    };
    let fresh = SystemErrorResponse {
        when: "2024-05-01T10:05:00Z".to_string(),
        message: "new error".to_string(),
    };

    // Existing errors at connect time are not notified.
    assert!(state.apply_errors(std::slice::from_ref(&old), now).is_empty());
    assert_eq!(state.errors.len(), 1);

    // A newer error is reported once.
    let changes = state.apply_errors(&[old.clone(), fresh.clone()], now);
    assert_eq!(
        changes,
        vec![StateChange::NewError {
            when: Utc.with_ymd_and_hms(2024, 5, 1, 10, 5, 0).unwrap(),
            message: "new error".to_string()
        }]
    );
    assert_eq!(state.errors.len(), 2);
    assert!(state.apply_errors(&[old, fresh], now).is_empty());

    // Clearing on the Syncthing side empties the list.
    assert!(state.apply_errors(&[], now).is_empty());
    assert!(state.errors.is_empty());
}

#[test]
fn rest_answers_update_stats_and_completions() {
    let mut state = connected_state();

    // db/completion: first with a need, then complete.
    let pending: CompletionResponse = serde_json::from_value(json!({
        "completion": 25.0, "globalBytes": 2000, "needBytes": 1500, "needItems": 3, "needDeletes": 1
    }))
    .unwrap();
    state.apply_completion("docs", "REMOTE1", &pending, Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 0).unwrap());
    assert_eq!(state.dev("REMOTE1").unwrap().overall_completion.needed.bytes, 1500);
    assert_eq!(state.dir("docs").unwrap().completion_by_device["REMOTE1"].percentage, 25.0);

    let done: CompletionResponse = serde_json::from_value(json!({
        "completion": 100.0, "globalBytes": 2000, "needBytes": 0, "needItems": 0, "needDeletes": 0
    }))
    .unwrap();
    state.apply_completion("docs", "REMOTE1", &done, Utc.with_ymd_and_hms(2024, 5, 1, 10, 1, 0).unwrap());
    let remote = state.dev("REMOTE1").unwrap();
    assert!(remote.overall_completion.needed.is_null());
    assert_eq!(remote.overall_completion.percentage, 100.0);
    assert!(state.dir("docs").unwrap().are_remotes_up_to_date());

    // stats/folder.
    let mut folder_stats = std::collections::HashMap::new();
    folder_stats.insert(
        "docs".to_string(),
        FolderStats {
            last_scan: "2024-05-01T10:02:00Z".to_string(),
            last_file: Some(LastFileStats {
                at: "2024-05-01T10:01:00Z".to_string(),
                filename: "rapport.pdf".to_string(),
                deleted: false,
            }),
        },
    );
    folder_stats.insert(
        "photos".to_string(),
        FolderStats {
            last_scan: "2024-05-01T09:00:00Z".to_string(),
            last_file: None,
        },
    );
    state.apply_folder_stats(&folder_stats, 12);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.last_scan_time, Some(Utc.with_ymd_and_hms(2024, 5, 1, 10, 2, 0).unwrap()));
    assert_eq!(docs.last_file_name, "rapport.pdf");
    assert_eq!(docs.last_file_event, 12);
    assert_eq!(state.last_file().unwrap().path, "rapport.pdf");
    assert!(state.dir("photos").unwrap().last_file_time.is_none());

    // stats/device: zero time means "never seen".
    let mut device_stats = std::collections::HashMap::new();
    device_stats.insert(
        "LOCAL".to_string(),
        DeviceStats {
            last_seen: "2024-05-01T10:03:00Z".to_string(),
        },
    );
    device_stats.insert(
        "REMOTE1".to_string(),
        DeviceStats {
            last_seen: "0001-01-01T00:00:00Z".to_string(),
        },
    );
    state.apply_device_stats(&device_stats);
    assert_eq!(
        state.dev("LOCAL").unwrap().last_seen,
        Some(Utc.with_ymd_and_hms(2024, 5, 1, 10, 3, 0).unwrap())
    );
    assert_eq!(state.dev("REMOTE1").unwrap().last_seen, None);

    // db/status reuses the summary logic.
    let summary: FolderSummary = serde_json::from_value(json!({
        "state": "idle", "stateChanged": "2024-05-01T10:04:00Z", "globalBytes": 2000, "needBytes": 0, "pullErrors": 0
    }))
    .unwrap();
    state.apply_dir_status("docs", &summary, 13, Utc.with_ymd_and_hms(2024, 5, 1, 10, 4, 0).unwrap());
    assert_eq!(state.dir("docs").unwrap().status, DirStatus::Idle);
    assert_eq!(state.dir("docs").unwrap().last_statistics_update_event, 13);
    // Unknown folder: ignored.
    assert!(state
        .apply_dir_status("inconnu", &summary, 14, Utc.with_ymd_and_hms(2024, 5, 1, 10, 4, 0).unwrap())
        .is_none());
}

#[test]
fn applying_config_again_keeps_runtime_state() {
    let mut state = connected_state();
    state.apply_events(&[
        event(1, "StateChanged", json!({ "folder": "docs", "from": "idle", "to": "syncing" })),
        event(2, "FolderSummary", json!({
            "folder": "docs",
            "summary": { "state": "syncing", "globalBytes": 1000, "needBytes": 600, "needItems": 6 }
        })),
    ]);
    assert_eq!(state.dir("docs").unwrap().status, DirStatus::Synchronizing);
    assert_eq!(state.dir("docs").unwrap().needed_stats.bytes, 600);

    // Syncthing sends a new config: the docs folder is relabelled and removed
    // from "photos" is not possible here; add a folder and drop "photos".
    let mut new_config = config();
    new_config["folders"][0]["label"] = json!("Documents partagés");
    new_config["folders"].as_array_mut().unwrap().pop();
    state.has_events = true;
    state.apply_config(&new_config);

    assert_eq!(state.dirs.len(), 1);
    let docs = state.dir("docs").unwrap();
    assert_eq!(docs.label, "Documents partagés");
    assert_eq!(docs.status, DirStatus::Synchronizing);
    assert_eq!(docs.needed_stats.bytes, 600);
    // Event 2 is the FolderSummary, which also carries the folder state.
    assert_eq!(docs.last_status_update_event, 2);
    assert!(state.dir("photos").is_none());
    assert_eq!(state.devs[0].id, "LOCAL");
    assert_eq!(state.devs[0].status, DevStatus::ThisDevice);
    assert_eq!(state.devs[1].id, "REMOTE1");
    // With events enabled, the device status is not reset by a config update.
    assert_eq!(state.devs[1].status, DevStatus::Unknown);
}

#[test]
fn version_and_event_parsing_helpers() {
    let mut state = connected_state();
    let version: st_core::client::VersionInfo = serde_json::from_value(json!({
        "version": "v2.0.3", "longVersion": "syncthing v2.0.3 \"Gold Grasshopper\" (go1.23) linux/amd64"
    }))
    .unwrap();
    state.apply_version(&version);
    assert!(state.version.contains("v2.0.3"));

    let starting = event(1, "Starting", json!({ "home": "/home/user/.local/state/syncthing", "myID": "LOCAL" }));
    assert_eq!(
        starting.parse(),
        Some(Event::Starting(st_core::events::StartingData {
            home: "/home/user/.local/state/syncthing".to_string(),
            my_id: "LOCAL".to_string()
        }))
    );

    // Events with a broken payload are ignored, not fatal.
    let broken = RawEvent {
        id: 2,
        event_type: "FolderSummary".to_string(),
        data: json!("not an object"),
        ..Default::default()
    };
    assert!(broken.parse().is_none());
    assert!(state.apply_events(&[broken]).is_empty());
    assert_eq!(state.last_event_id, 2);

    // Malformed timestamps do not break the batch either.
    let mut raw = serde_json::from_value::<RawEvent>(json!({
        "id": 3, "time": "not-a-date", "type": "LocalIndexUpdated", "data": {}
    }))
    .unwrap();
    raw.time = "not-a-date".to_string();
    assert!(raw.parsed_time().is_none());
    let changes = state.apply_events(&[raw]);
    assert_eq!(changes, vec![StateChange::RefreshFolderStats]);
}

#[test]
fn own_device_gets_connection_data_and_pause_helpers_edit_raw_config() {
    let mut state = connected_state();
    let t0 = Utc.with_ymd_and_hms(2024, 5, 1, 10, 0, 0).unwrap();
    let response: ConnectionsResponse = serde_json::from_value(json!({
        "connections": {
            "LOCAL": {
                "connected": true, "paused": true, "address": "127.0.0.1:8384",
                "type": "tcp-server", "isLocal": true, "inBytesTotal": 11,
                "outBytesTotal": 22, "clientVersion": "v2.0.3"
            },
            "REMOTE1": {
                "connected": true, "paused": false, "address": "192.168.1.2:22000",
                "type": "tcp-client", "isLocal": false, "inBytesTotal": 100,
                "outBytesTotal": 200, "clientVersion": "v2.0.3"
            }
        },
        "total": { "inBytesTotal": 100, "outBytesTotal": 200 }
    }))
    .unwrap();
    state.apply_connections(&response, t0, 0);
    // The own device keeps its status and is never paused, but gets its data.
    let local = state.dev("LOCAL").unwrap();
    assert_eq!(local.status, DevStatus::ThisDevice);
    assert!(!local.paused);
    assert_eq!(local.total_incoming_traffic, 11);
    assert_eq!(local.total_outgoing_traffic, 22);
    assert_eq!(local.connection_address, "127.0.0.1:8384");
    assert!(local.connection_local);
    assert_eq!(local.client_version, "v2.0.3");

    // The raw config is kept and pause/resume build a modified copy.
    assert_eq!(state.raw_config["folders"][0]["id"], "docs");
    let config = state.config_with_dirs_paused(&["photos"], false).unwrap();
    assert_eq!(config["folders"][1]["paused"], false);
    assert_eq!(config["folders"][0]["paused"], false);
    // The state itself is not changed before Syncthing accepted the config.
    assert_eq!(state.raw_config["folders"][1]["paused"], true);
    assert!(state.config_with_dirs_paused(&["inconnu"], true).is_none());
    let all = state.config_with_dirs_paused(&[], true).unwrap();
    assert!(all["folders"]
        .as_array()
        .unwrap()
        .iter()
        .all(|folder| folder["paused"] == true));
    // Once the new config is applied, the same request changes nothing.
    state.apply_config(&all);
    assert!(state.config_with_dirs_paused(&["photos"], true).is_none());

    let config = state.config_with_devs_paused(&["LOCAL"], true).unwrap();
    assert_eq!(config["devices"][0]["paused"], true);
    assert_eq!(config["devices"][1]["paused"], false);
    // Once the new config is applied, the same request changes nothing.
    state.apply_config(&config);
    assert!(state.config_with_devs_paused(&["LOCAL"], true).is_none());
    assert_eq!(state.dev("LOCAL").unwrap().status, DevStatus::ThisDevice);
    assert!(!state.dev("LOCAL").unwrap().paused);
}

#[test]
fn empty_summary_is_ignored_and_new_folder_takes_its_status() {
    let mut state = connected_state();
    state.apply_events(&[event(
        1,
        "FolderSummary",
        json!({
            "folder": "docs",
            "summary": { "state": "syncing", "globalBytes": 1000, "needBytes": 600 }
        }),
    )]);
    assert_eq!(state.dir("docs").unwrap().global_stats.bytes, 1000);

    // An empty summary does not erase the statistics.
    let changes = state.apply_events(&[event(
        2,
        "FolderSummary",
        json!({ "folder": "docs", "summary": {} }),
    )]);
    assert!(changes.is_empty());
    assert_eq!(state.dir("docs").unwrap().global_stats.bytes, 1000);
    assert_eq!(state.dir("docs").unwrap().needed_stats.bytes, 600);

    // A StateChanged event for an unknown folder assigns the status to the
    // placeholder before the config refresh.
    let changes = state.apply_events(&[event(
        3,
        "StateChanged",
        json!({ "folder": "new", "from": "", "to": "syncing" }),
    )]);
    assert_eq!(changes, vec![StateChange::ConfigChanged]);
    assert_eq!(state.dir("new").unwrap().status, DirStatus::Synchronizing);
}

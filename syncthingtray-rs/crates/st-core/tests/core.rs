//! Tests for settings, Syncthing config.xml parsing, autostart, launcher and notifier.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use st_core::autostart;
use st_core::launcher::{default_args, split_args, SyncthingLauncher};
use st_core::notifier::{NotificationKind, Notifier};
use st_core::settings::{AppSettings, ConnectionSettings, NotificationSettings, ThemeMode};
use st_core::state::SyncthingState;
use st_core::syncthing_config::SyncthingConfig;
use st_core::{OverallStatus, StateChange};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("st-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn settings_roundtrip_and_defaults() {
    let dir = temp_dir("settings");
    let path = dir.join("nested").join("settings.toml");

    // Missing file: defaults.
    let defaults = AppSettings::load(&path);
    assert_eq!(defaults, AppSettings::default());
    assert_eq!(defaults.connection.url, "http://localhost:8384");
    assert!(!defaults.connection.auth_enabled);
    assert_eq!(defaults.connection.traffic_poll_interval_ms, 5_000);
    assert_eq!(defaults.connection.long_polling_timeout_ms, 60_000);
    assert_eq!(defaults.connection.disk_event_limit, 200);
    assert!(!defaults.connection.launch_syncthing);
    assert_eq!(defaults.theme, ThemeMode::System);
    assert!(!defaults.autostart);
    assert!(!defaults.wizard_completed);
    assert!(defaults.notifications.local_sync_complete);
    assert!(!defaults.notifications.remote_sync_complete);

    // Custom values survive a save/load round trip.
    let mut settings = AppSettings::default();
    settings.connection.url = "http://192.168.1.10:8384".to_string();
    settings.connection.api_key = "abc-123".to_string();
    settings.connection.auth_enabled = true;
    settings.connection.username = "admin".to_string();
    settings.connection.password = "secret".to_string();
    settings.connection.launch_syncthing = true;
    settings.connection.syncthing_binary = "/usr/bin/syncthing".to_string();
    settings.connection.syncthing_args = "serve --no-browser".to_string();
    settings.connection.traffic_poll_interval_ms = 2_000;
    settings.notifications.remote_sync_complete = true;
    settings.notifications.connected_disconnected = false;
    settings.theme = ThemeMode::Dark;
    settings.accent = "#5b5bd6".to_string();
    settings.autostart = true;
    settings.start_minimized = true;
    settings.wizard_completed = true;
    settings.save(&path).unwrap();

    // The file contains the API key and the password: private to the owner,
    // and no temporary file is left behind.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    assert!(!PathBuf::from(format!("{}.tmp", path.display())).exists());

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("abc-123"));
    assert!(text.contains("[connection]"));
    assert!(text.contains("theme = \"dark\""));

    let loaded = AppSettings::load(&path);
    assert_eq!(loaded, settings);

    // A broken file falls back to defaults instead of failing to start.
    std::fs::write(&path, "this is = [not toml").unwrap();
    assert_eq!(AppSettings::load(&path), AppSettings::default());

    // Unknown keys are ignored (forward compatibility).
    std::fs::write(&path, "future_option = 42\n[connection]\nurl = \"http://localhost:8385\"\n").unwrap();
    let loaded = AppSettings::load(&path);
    assert_eq!(loaded.connection.url, "http://localhost:8385");
    assert_eq!(loaded.connection.api_key, "");

    // Client config: basic auth only when enabled and the user is set.
    let mut connection = ConnectionSettings {
        url: "http://localhost:8384".to_string(),
        api_key: "key".to_string(),
        username: "admin".to_string(),
        password: "pw".to_string(),
        auth_enabled: false,
        ..Default::default()
    };
    let config = connection.client_config();
    assert_eq!(config.username, None);
    assert_eq!(config.password, None);
    connection.auth_enabled = true;
    let config = connection.client_config();
    assert_eq!(config.username.as_deref(), Some("admin"));
    assert_eq!(config.password.as_deref(), Some("pw"));
    assert!(connection.build_client().is_ok());

    connection.url = "ftp://localhost".to_string();
    assert!(connection.build_client().is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

const CONFIG_XML: &str = r#"<configuration version="37">
    <folder id="docs" label="Documents" path="/home/user/Documents" type="sendreceive" rescanIntervalS="3600">
        <device id="LOCAL" introducedBy=""></device>
    </folder>
    <device id="LOCAL" name="Bureau Windows" compression="metadata" introducer="false" paused="false">
        <address>dynamic</address>
    </device>
    <gui enabled="true" tls="false" debugging="false">
        <address>127.0.0.1:8384</address>
        <user>admin</user>
        <password>$2a$10$hash</password>
        <apikey>secret-api-key</apikey>
        <theme>default</theme>
    </gui>
    <options>
        <listenAddress>default</listenAddress>
    </options>
</configuration>
"#;

#[test]
fn syncthing_config_parses_and_builds_urls() {
    let config = SyncthingConfig::parse(CONFIG_XML).expect("config parsed");
    assert_eq!(config.version, "37");
    assert!(config.gui_enabled);
    assert!(!config.gui_tls);
    assert_eq!(config.gui_address, "127.0.0.1:8384");
    assert_eq!(config.gui_user, "admin");
    assert_eq!(config.gui_password_hash, "$2a$10$hash");
    assert_eq!(config.gui_api_key, "secret-api-key");
    assert_eq!(config.syncthing_url(), "http://127.0.0.1:8384");

    let with_address = |address: &str, tls: bool| {
        let mut config = config.clone();
        config.gui_address = address.to_string();
        config.gui_tls = tls;
        config.syncthing_url()
    };
    // "any" addresses are mapped to loopback.
    assert_eq!(with_address("0.0.0.0:8384", false), "http://127.0.0.1:8384");
    assert_eq!(with_address("::", false), "http://[::1]");
    assert_eq!(with_address("[::1]:8384", false), "http://[::1]:8384");
    // TLS is used when enabled or when the address is not local.
    assert_eq!(with_address("127.0.0.1:8384", true), "https://127.0.0.1:8384");
    assert_eq!(with_address("192.168.1.10:8384", false), "https://192.168.1.10:8384");
    assert_eq!(with_address("localhost:8384", false), "http://localhost:8384");
    // A Unix socket path is marked as unsupported.
    assert_eq!(
        with_address("/run/user/1000/syncthing/gui.sock", false),
        "unix+http://localhost"
    );

    // Files without <gui> or invalid XML are rejected.
    assert!(SyncthingConfig::parse("<configuration version=\"1\"></configuration>").is_none());
    assert!(SyncthingConfig::parse("not xml").is_none());

    // restore() reads a file.
    let dir = temp_dir("syncthing-config");
    let path = dir.join("config.xml");
    std::fs::write(&path, CONFIG_XML).unwrap();
    assert_eq!(SyncthingConfig::restore(&path).unwrap(), config);
    assert!(SyncthingConfig::restore(&dir.join("missing.xml")).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autostart_entries_for_each_platform() {
    // Linux: .desktop entry.
    let desktop = autostart::desktop_entry("Syncthing Tray", Path::new("/opt/Syncthing Tray/st"));
    assert!(desktop.starts_with("[Desktop Entry]\n"));
    assert!(desktop.contains("Type=Application\n"));
    assert!(desktop.contains("Name=Syncthing Tray\n"));
    assert!(desktop.contains("Exec=\"/opt/Syncthing Tray/st\"\n"));
    assert!(desktop.contains("Terminal=false\n"));
    assert!(desktop.contains("X-GNOME-Autostart-enabled=true\n"));

    // Quotes in the path are escaped.
    let desktop = autostart::desktop_entry("Syncthing Tray", Path::new("/opt/a\"b/st"));
    assert!(desktop.contains("Exec=\"/opt/a\\\"b/st\"\n"));

    // macOS: launch agent plist.
    let plist = autostart::launch_agent_plist("syncthingtray-rs", Path::new("/Applications/st.app/Contents/MacOS/st"));
    assert!(plist.contains("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(plist.contains("<key>Label</key>\n    <string>syncthingtray-rs</string>"));
    assert!(plist.contains("<string>/Applications/st.app/Contents/MacOS/st</string>"));
    assert!(plist.contains("<key>RunAtLoad</key>\n    <true/>"));

    // Windows: reg.exe arguments for the Run key.
    let add = autostart::windows_add_args("Syncthing Tray", Path::new(r"C:\Program Files\Syncthing Tray\syncthingtray-rs.exe"));
    assert_eq!(
        add,
        vec![
            "add".to_string(),
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
            "/v".to_string(),
            "Syncthing Tray".to_string(),
            "/t".to_string(),
            "REG_SZ".to_string(),
            "/d".to_string(),
            r#""C:\Program Files\Syncthing Tray\syncthingtray-rs.exe""#.to_string(),
            "/f".to_string(),
        ]
    );
    let delete = autostart::windows_delete_args("Syncthing Tray");
    assert_eq!(
        delete,
        vec![
            "delete".to_string(),
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
            "/v".to_string(),
            "Syncthing Tray".to_string(),
            "/f".to_string(),
        ]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn autostart_enable_disable_on_linux() {
    const APP: &str = "syncthingtray-rs-test-entry";
    let Some(path) = autostart::entry_path(APP) else {
        return;
    };
    // Start from a clean state in case a previous run left the file.
    let _ = std::fs::remove_file(&path);
    assert!(!autostart::is_enabled(APP, "Syncthing Tray"));

    autostart::enable(APP, "Syncthing Tray", Path::new("/usr/bin/syncthingtray-rs")).unwrap();
    assert!(path.is_file());
    assert!(autostart::is_enabled(APP, "Syncthing Tray"));
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("Exec=\"/usr/bin/syncthingtray-rs\""));

    autostart::disable(APP, "Syncthing Tray").unwrap();
    assert!(!path.exists());
    assert!(!autostart::is_enabled(APP, "Syncthing Tray"));
    // Disabling twice is fine.
    autostart::disable(APP, "Syncthing Tray").unwrap();
}

#[test]
fn launcher_argument_handling() {
    assert_eq!(
        split_args(r#"serve --no-browser "mon dossier" -x"#),
        vec!["serve", "--no-browser", "mon dossier", "-x"]
    );
    assert!(split_args("   ").is_empty());
    let defaults = default_args();
    assert!(defaults.iter().any(|arg| arg == "--no-browser"));
    assert!(st_core::launcher::binary_name().starts_with("syncthing"));
}

#[cfg(unix)]
#[tokio::test]
async fn launcher_starts_and_stops_a_process() {
    let mut launcher = SyncthingLauncher::new();
    assert!(!launcher.is_running());
    assert!(launcher.pid().is_none());

    // A missing binary gives a launcher error.
    let err = launcher.start(Path::new("/nonexistent/syncthing"), &[], None);
    assert!(matches!(err, Err(st_core::Error::Launcher(_))));

    // Run a stand-in process.
    let args = vec!["-c".to_string(), "sleep 30".to_string()];
    launcher.start(Path::new("/bin/sh"), &args, None).unwrap();
    assert!(launcher.is_running());
    assert!(launcher.pid().is_some());
    assert!(launcher.started_at().is_some());
    assert!(!launcher.is_manually_stopped());

    // Starting again while running is a no-op.
    let pid = launcher.pid();
    launcher.start(Path::new("/bin/sh"), &args, None).unwrap();
    assert_eq!(launcher.pid(), pid);

    launcher.stop(Duration::from_millis(500)).await.unwrap();
    assert!(!launcher.is_running());
    assert!(launcher.is_manually_stopped());

    // Stopping when nothing runs is fine.
    launcher.stop(Duration::from_millis(100)).await.unwrap();
}

fn state_with_docs() -> SyncthingState {
    let mut state = SyncthingState::new();
    state.apply_status(&st_core::client::SystemStatus {
        my_id: "LOCAL".to_string(),
        start_time: "2024-05-01T09:00:00Z".to_string(),
        ..Default::default()
    });
    state.apply_config(&json!({
        "folders": [
            { "id": "docs", "label": "Documents", "path": "/home/user/Documents", "type": "sendreceive", "paused": false, "devices": [ { "deviceID": "LOCAL" }, { "deviceID": "REMOTE1" } ] }
        ],
        "devices": [
            { "deviceID": "LOCAL", "name": "Bureau Windows" },
            { "deviceID": "REMOTE1", "name": "Portable Linux" }
        ]
    }));
    state.set_connected();
    state
}

#[test]
fn notifier_connected_and_disconnected() {
    let settings = NotificationSettings::default();
    let mut notifier = Notifier::new(settings.clone());

    // The first status is only recorded.
    assert!(notifier.on_status(OverallStatus::Disconnected, false).is_none());
    // Connecting is notified.
    let notification = notifier.on_status(OverallStatus::Idle, false).unwrap();
    assert_eq!(notification.kind, NotificationKind::Connected);
    assert!(notification.body.contains("Connecté"));
    // Same status again: nothing.
    assert!(notifier.on_status(OverallStatus::Idle, false).is_none());
    // Status refinements while connected are not "connected" notifications.
    assert!(notifier.on_status(OverallStatus::Synchronizing, false).is_none());
    assert!(notifier.on_status(OverallStatus::Idle, false).is_none());

    // A disconnect right after startup is suppressed (15 s window).
    assert!(notifier.on_status(OverallStatus::Disconnected, false).is_none());
    assert!(notifier.on_status(OverallStatus::Idle, false).is_some());

    // After the startup window, a disconnect is notified.
    notifier.set_ignore_inavailability_after_start(Duration::ZERO);
    let notification = notifier.on_status(OverallStatus::Disconnected, false).unwrap();
    assert_eq!(notification.kind, NotificationKind::Disconnected);
    assert!(notification.body.contains("perdue"));
    assert!(notifier.on_status(OverallStatus::Disconnected, false).is_none());

    // Reconnecting then connected: notified once connected.
    assert!(notifier.on_status(OverallStatus::Reconnecting, false).is_none());
    let notification = notifier.on_status(OverallStatus::Idle, false).unwrap();
    assert_eq!(notification.kind, NotificationKind::Connected);

    // A manual stop is not notified as an unexpected disconnect.
    notifier.set_ignore_inavailability_after_start(Duration::ZERO);
    assert!(notifier.on_status(OverallStatus::Disconnected, true).is_none());

    // A remote Syncthing is reported at once, even right after startup.
    let mut remote_notifier = Notifier::new(NotificationSettings::default());
    remote_notifier.set_local(false);
    remote_notifier.on_status(OverallStatus::Idle, false);
    let notification = remote_notifier.on_status(OverallStatus::Disconnected, false).unwrap();
    assert_eq!(notification.kind, NotificationKind::Disconnected);

    // Disabled notifications stay silent.
    let mut notifier = Notifier::new(NotificationSettings {
        connected_disconnected: false,
        ..settings
    });
    notifier.set_ignore_inavailability_after_start(Duration::ZERO);
    notifier.on_status(OverallStatus::Disconnected, false);
    assert!(notifier.on_status(OverallStatus::Idle, false).is_none());
    assert!(notifier.on_status(OverallStatus::Disconnected, false).is_none());
}

#[test]
fn notifier_turns_state_changes_into_notifications() {
    let mut state = state_with_docs();
    let mut notifier = Notifier::new(NotificationSettings::default());

    let changes = vec![
        StateChange::NewDevice {
            device_id: "NEWDEV".to_string(),
            address: "192.168.1.50:22000".to_string(),
        },
        StateChange::NewFolder {
            device_id: "REMOTE1".to_string(),
            folder_id: "docs".to_string(),
            folder_label: "Documents".to_string(),
        },
        StateChange::LocalSyncComplete {
            folder_id: "docs".to_string(),
        },
        StateChange::RemoteSyncComplete {
            folder_id: "docs".to_string(),
            device_id: "REMOTE1".to_string(),
        },
        StateChange::NewError {
            when: chrono::Utc::now(),
            message: "permission denied".to_string(),
        },
        StateChange::ConfigChanged,
        StateChange::RefreshFolderStats,
    ];
    // Nothing is notified before the first status is recorded.
    assert!(notifier.process(&state, &changes).is_empty());
    notifier.on_status(OverallStatus::Disconnected, false);
    let notifications = notifier.process(&state, &changes);

    // Remote sync complete is disabled by default.
    assert_eq!(notifications.len(), 4);
    assert_eq!(notifications[0].kind, NotificationKind::NewDevice);
    assert!(notifications[0].body.contains("NEWDEV"));
    assert!(notifications[0].body.contains("192.168.1.50:22000"));
    assert_eq!(notifications[1].kind, NotificationKind::NewFolder);
    assert!(notifications[1].body.contains("Portable Linux"));
    assert!(notifications[1].body.contains("Documents"));
    assert_eq!(notifications[2].kind, NotificationKind::SyncComplete);
    assert!(notifications[2].body.contains("« Documents »"));
    assert_eq!(notifications[3].kind, NotificationKind::SyncthingError);
    assert_eq!(notifications[3].body, "permission denied");

    // Enable remote sync complete and all notifications.
    notifier.set_settings(NotificationSettings {
        remote_sync_complete: true,
        ..NotificationSettings::default()
    });
    let notifications = notifier.process(
        &state,
        &[StateChange::RemoteSyncComplete {
            folder_id: "docs".to_string(),
            device_id: "REMOTE1".to_string(),
        }],
    );
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].kind, NotificationKind::SyncComplete);
    assert!(notifications[0].body.contains("Portable Linux"));
    assert!(notifications[0].body.contains("Documents"));

    // Paused folders are not reported as "sync complete".
    state.apply_events(&[serde_json::from_value(json!({
        "id": 1, "time": "2024-05-01T10:00:00Z", "type": "FolderPaused", "data": { "folder": "docs" }
    }))
    .unwrap()]);
    assert!(state.dir("docs").unwrap().paused);
    assert!(notifier
        .process(
            &state,
            &[StateChange::LocalSyncComplete {
                folder_id: "docs".to_string()
            }]
        )
        .is_empty());

    // Everything disabled: no notifications at all.
    notifier.set_settings(NotificationSettings {
        connected_disconnected: false,
        local_sync_complete: false,
        remote_sync_complete: false,
        new_device: false,
        new_folder: false,
        syncthing_errors: false,
        syncthing_process_error: false,
    });
    assert!(notifier.process(&state, &changes).is_empty());
    assert!(notifier.process_error("Syncthing introuvable", "détail").is_none());

    // Launcher errors.
    let notifier = Notifier::new(NotificationSettings::default());
    let notification = notifier
        .process_error("Syncthing introuvable", "Le binaire configuré est introuvable.")
        .unwrap();
    assert_eq!(notification.kind, NotificationKind::ProcessError);
    assert_eq!(notification.title, "Syncthing introuvable");
    assert!(notification.body.contains("introuvable"));
}

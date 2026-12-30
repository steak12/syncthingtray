//! Background session: talks to Syncthing (REST requests and long polling
//! event streams) and sends snapshots to the interface.
//!
//! The session runs on a Tokio runtime, never on the UI thread. The interface
//! sends [`Command`] values to it; the session sends [`SessionUpdate`] values
//! back and calls the wake callback so the window redraws.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use st_core::client::{LogEntry, SyncthingClient};
use st_core::events::RawEvent;
use st_core::settings::ConnectionSettings;
use st_core::state::{StateChange, SyncthingState};
use st_core::{Dev, Dir, Error, OverallStatus, SystemError};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::MissedTickBehavior;

/// Work the interface asks the session to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Refresh everything and try to reconnect when offline.
    Refresh,
    /// Start a scan of a folder.
    Rescan { folder: String },
    /// Pause or resume a folder.
    SetFolderPaused { folder: String, paused: bool },
    /// Pause or resume a remote device.
    SetDevicePaused { device: String, paused: bool },
    /// Pause or resume all folders and remote devices.
    PauseAll { paused: bool },
    /// Clear the system errors of Syncthing.
    ClearErrors,
    /// Fetch the Syncthing log.
    FetchLog,
}

/// What the interface shows of the session.
#[derive(Debug, Clone)]
pub struct SessionSnapshot {
    pub connected: bool,
    pub has_config: bool,
    pub status: OverallStatus,
    pub url: String,
    pub my_id: String,
    pub version: String,
    /// Last connection problem, in French.
    pub error: Option<String>,
    pub dirs: Vec<Dir>,
    pub devs: Vec<Dev>,
    pub incoming_rate_bps: f64,
    pub outgoing_rate_bps: f64,
    pub total_incoming_bytes: u64,
    pub total_outgoing_bytes: u64,
    pub errors: Vec<SystemError>,
}

impl SessionSnapshot {
    /// Snapshot built from the current state.
    pub fn from_state(state: &SyncthingState, url: &str, error: Option<String>) -> Self {
        Self {
            connected: state.connected,
            has_config: state.has_config,
            status: state.overall_status,
            url: url.to_string(),
            my_id: state.my_id.clone(),
            version: state.version.clone(),
            error,
            dirs: state.dirs.clone(),
            devs: state.devs.clone(),
            incoming_rate_bps: state.incoming_rate_bps,
            outgoing_rate_bps: state.outgoing_rate_bps,
            total_incoming_bytes: state.total_incoming_bytes,
            total_outgoing_bytes: state.total_outgoing_bytes,
            errors: state.errors.clone(),
        }
    }
}

/// Message of the session to the interface.
#[derive(Debug)]
pub enum SessionUpdate {
    /// New state to display.
    Snapshot(Box<SessionSnapshot>),
    /// Answer of a [`Command::FetchLog`].
    Log(Vec<LogEntry>),
    /// Short feedback about a command.
    Notice { text: String, ok: bool },
}

/// Receives the session messages and wakes the window.
#[derive(Clone)]
pub struct Emitter {
    emit: Arc<dyn Fn(SessionUpdate) + Send + Sync>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Emitter {
    pub fn new(
        emit: impl Fn(SessionUpdate) + Send + Sync + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            emit: Arc::new(emit),
            wake: Arc::new(wake),
        }
    }

    fn send(&self, update: SessionUpdate) {
        (self.emit)(update);
        (self.wake)();
    }
}

/// Why the connected session ended.
enum End {
    /// The interface side closed the command channel.
    Closed,
    /// Connection lost or refused; the text is shown in the window.
    Lost(String),
}

type EventsFuture<'a> = Pin<Box<dyn Future<Output = st_core::Result<Vec<RawEvent>>> + Send + 'a>>;

/// Runs until the command channel is closed. Reconnects by itself.
pub async fn run(
    settings: ConnectionSettings,
    mut commands: UnboundedReceiver<Command>,
    emitter: Emitter,
) {
    let url = settings.url.clone();
    let reconnect = Duration::from_millis(settings.reconnect_interval_ms.max(1_000));
    loop {
        let end = match SyncthingClient::new(settings.client_config()) {
            Ok(client) => run_connected(&client, &settings, &mut commands, &emitter, &url).await,
            Err(err) => End::Lost(crate::wizard::friendly_error(&err, &url)),
        };
        match end {
            End::Closed => return,
            End::Lost(message) => {
                let mut state = SyncthingState::new();
                state.set_disconnected(OverallStatus::Disconnected);
                emitter.send(SessionUpdate::Snapshot(Box::new(SessionSnapshot::from_state(
                    &state,
                    &url,
                    Some(message),
                ))));
                // Wait for the reconnect delay, or sooner when the user clicks
                // "Réessayer".
                let sleep = tokio::time::sleep(reconnect);
                tokio::pin!(sleep);
                loop {
                    tokio::select! {
                        _ = &mut sleep => break,
                        cmd = commands.recv() => match cmd {
                            Some(Command::Refresh) => break,
                            Some(Command::FetchLog) => {}
                            None => return,
                            Some(_) => {
                                emitter.send(SessionUpdate::Notice {
                                    text: "Syncthing n'est pas joignable. Vérifie l'adresse et que Syncthing est démarré.".to_string(),
                                    ok: false,
                                });
                            }
                        },
                    }
                }
            }
        }
    }
}

async fn run_connected(
    client: &SyncthingClient,
    settings: &ConnectionSettings,
    commands: &mut UnboundedReceiver<Command>,
    emitter: &Emitter,
    url: &str,
) -> End {
    if let Err(err) = client.detect_flavor().await {
        return End::Lost(crate::wizard::friendly_error(&err, url));
    }
    let mut state = SyncthingState::new();
    if let Err(err) = initial_sync(client, &mut state).await {
        return End::Lost(crate::wizard::friendly_error(&err, url));
    }
    state.set_connected();
    publish(&state, url, None, emitter);

    let timeout_secs = (settings.long_polling_timeout_ms / 1000).max(1);
    let traffic_every = Duration::from_millis(settings.traffic_poll_interval_ms.max(500));
    let dev_stats_every = Duration::from_millis(settings.dev_stats_poll_interval_ms.max(1_000));
    let errors_every = Duration::from_millis(settings.errors_poll_interval_ms.max(1_000));
    let disk_limit = settings.disk_event_limit;
    let mut since_main: Option<u64> = (state.last_event_id > 0).then_some(state.last_event_id);
    let mut since_disk: Option<u64> = None;

    let mut traffic_tick =
        tokio::time::interval_at(tokio::time::Instant::now() + traffic_every, traffic_every);
    traffic_tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut dev_stats_tick =
        tokio::time::interval_at(tokio::time::Instant::now() + dev_stats_every, dev_stats_every);
    dev_stats_tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut errors_tick =
        tokio::time::interval_at(tokio::time::Instant::now() + errors_every, errors_every);
    errors_tick.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let mut main_inflight: Option<EventsFuture<'_>> = None;
    let mut disk_inflight: Option<EventsFuture<'_>> = None;
    // Set after a resync: recreate the event requests with the current IDs.
    let mut restart_events = false;

    enum Step {
        Main(st_core::Result<Vec<RawEvent>>),
        Disk(st_core::Result<Vec<RawEvent>>),
        Command(Option<Command>),
        Traffic,
        DeviceStats,
        Errors,
    }

    loop {
        if restart_events {
            restart_events = false;
            main_inflight = None;
            disk_inflight = None;
        }
        if main_inflight.is_none() {
            main_inflight = Some(Box::pin(client.events(since_main, timeout_secs, None)));
        }
        if disk_inflight.is_none() {
            disk_inflight = Some(Box::pin(delayed_disk_events(
                client,
                since_disk,
                timeout_secs,
                disk_limit,
                false,
            )));
        }
        let step = {
            let main_fut = main_inflight.as_mut().expect("main events future");
            let disk_fut = disk_inflight.as_mut().expect("disk events future");
            tokio::select! {
                res = main_fut => Step::Main(res),
                res = disk_fut => Step::Disk(res),
                cmd = commands.recv() => Step::Command(cmd),
                _ = traffic_tick.tick() => Step::Traffic,
                _ = dev_stats_tick.tick() => Step::DeviceStats,
                _ = errors_tick.tick() => Step::Errors,
            }
        };

        match step {
            Step::Main(result) => {
                main_inflight = None;
                let events = match result {
                    Ok(events) => events,
                    Err(err) => return End::Lost(crate::wizard::friendly_error(&err, url)),
                };
                let changes = state.apply_events(&events);
                since_main = (state.last_event_id > 0).then_some(state.last_event_id);
                match process_changes(client, &mut state, changes).await {
                    Ok(true) => {
                        // Syncthing restarted: event IDs start again from 1.
                        since_main = None;
                        since_disk = None;
                        restart_events = true;
                    }
                    Ok(false) => {}
                    Err(err) => return End::Lost(crate::wizard::friendly_error(&err, url)),
                }
                publish(&state, url, None, emitter);
            }
            Step::Disk(result) => {
                disk_inflight = None;
                match result {
                    Ok(events) => {
                        if let Some(max) = events.iter().map(|event| event.id).max() {
                            since_disk = Some(since_disk.map_or(max, |since| since.max(max)));
                        }
                        state.apply_disk_events(&events);
                        publish(&state, url, None, emitter);
                    }
                    Err(_) => {
                        // Disk events are optional: retry after a short pause and
                        // keep the main event stream running.
                        disk_inflight = Some(Box::pin(delayed_disk_events(
                            client,
                            since_disk,
                            timeout_secs,
                            disk_limit,
                            true,
                        )));
                    }
                }
            }
            Step::Command(None) => return End::Closed,
            Step::Command(Some(command)) => {
                let refresh_all = matches!(command, Command::Refresh);
                if let Err(err) = handle_command(client, &mut state, command, emitter).await {
                    if connection_lost(&err) {
                        return End::Lost(crate::wizard::friendly_error(&err, url));
                    }
                    emitter.send(SessionUpdate::Notice {
                        text: crate::wizard::friendly_error(&err, url),
                        ok: false,
                    });
                }
                if refresh_all {
                    since_main = (state.last_event_id > 0).then_some(state.last_event_id);
                    restart_events = true;
                }
                publish(&state, url, None, emitter);
            }
            Step::Traffic => match client.system_connections().await {
                Ok(response) => {
                    state.apply_connections(&response, Utc::now(), state.last_event_id);
                    publish(&state, url, None, emitter);
                }
                Err(err) if connection_lost(&err) => {
                    return End::Lost(crate::wizard::friendly_error(&err, url));
                }
                Err(_) => {}
            },
            Step::DeviceStats => {
                if let Ok(stats) = client.device_stats().await {
                    state.apply_device_stats(&stats);
                    publish(&state, url, None, emitter);
                }
            }
            Step::Errors => {
                if let Ok(errors) = client.system_errors().await {
                    let _ = state.apply_errors(&errors, Utc::now());
                    publish(&state, url, None, emitter);
                }
            }
        }
    }
}

/// A disk event request. With `pause` set it waits before trying again.
async fn delayed_disk_events(
    client: &SyncthingClient,
    since: Option<u64>,
    timeout_secs: u64,
    limit: u32,
    pause: bool,
) -> st_core::Result<Vec<RawEvent>> {
    if pause {
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    client.disk_events(since, timeout_secs, Some(limit)).await
}

/// Fetches status, version, config, connections, statistics, errors and per
/// folder details. Used on connect and for a manual refresh.
async fn initial_sync(client: &SyncthingClient, state: &mut SyncthingState) -> st_core::Result<()> {
    let status = client.system_status().await?;
    let _ = state.apply_status(&status);
    if let Ok(version) = client.system_version().await {
        state.apply_version(&version);
    }
    let config = client.config().await?;
    state.apply_config(&config);
    refresh_connections(client, state).await?;
    refresh_folder_stats(client, state).await;
    if let Ok(stats) = client.device_stats().await {
        state.apply_device_stats(&stats);
    }
    if let Ok(errors) = client.system_errors().await {
        let _ = state.apply_errors(&errors, Utc::now());
    }
    refresh_folder_statuses(client, state).await;
    Ok(())
}

async fn refresh_connections(
    client: &SyncthingClient,
    state: &mut SyncthingState,
) -> st_core::Result<()> {
    let response = client.system_connections().await?;
    state.apply_connections(&response, Utc::now(), state.last_event_id);
    Ok(())
}

async fn refresh_folder_stats(client: &SyncthingClient, state: &mut SyncthingState) {
    if let Ok(stats) = client.folder_stats().await {
        state.apply_folder_stats(&stats, state.last_event_id);
    }
}

/// Fetches `db/status` for every folder and `db/completion` for every folder
/// and remote device.
async fn refresh_folder_statuses(client: &SyncthingClient, state: &mut SyncthingState) {
    let now = Utc::now();
    let event_id = state.last_event_id;
    let folder_ids: Vec<String> = state.dirs.iter().map(|dir| dir.id.clone()).collect();
    for folder_id in folder_ids {
        if let Ok(summary) = client.db_status(&folder_id).await {
            let _ = state.apply_dir_status(&folder_id, &summary, event_id, now);
        }
    }
    let my_id = state.my_id.clone();
    let pairs: Vec<(String, String)> = state
        .dirs
        .iter()
        .flat_map(|dir| {
            dir.device_ids
                .iter()
                .map(move |device| (dir.id.clone(), device.clone()))
        })
        .filter(|(_, device)| *device != my_id)
        .collect();
    for (folder_id, device_id) in pairs {
        if let Ok(response) = client.db_completion(&folder_id, &device_id).await {
            state.apply_completion(&folder_id, &device_id, &response, now);
        }
    }
}

/// Handles the follow-up requests reported by the state. Returns `true` when
/// Syncthing restarted and everything was fetched again.
async fn process_changes(
    client: &SyncthingClient,
    state: &mut SyncthingState,
    changes: Vec<StateChange>,
) -> st_core::Result<bool> {
    let mut restarted = false;
    let mut config_changed = false;
    for change in changes {
        match change {
            StateChange::Restarted => restarted = true,
            StateChange::ConfigChanged => config_changed = true,
            StateChange::RefreshFolderStats => refresh_folder_stats(client, state).await,
            StateChange::RefreshConnections => refresh_connections(client, state).await?,
            StateChange::RequestCompletion {
                folder_id,
                device_id,
            } => {
                if let Ok(response) = client.db_completion(&folder_id, &device_id).await {
                    state.apply_completion(&folder_id, &device_id, &response, Utc::now());
                }
            }
            StateChange::RequestFolderStatus { folder_id } => {
                if let Ok(summary) = client.db_status(&folder_id).await {
                    let _ = state.apply_dir_status(
                        &folder_id,
                        &summary,
                        state.last_event_id,
                        Utc::now(),
                    );
                }
            }
            StateChange::NewError { when, message } => {
                let known = state
                    .errors
                    .iter()
                    .any(|error| error.when == Some(when) && error.message == message);
                if !known {
                    state.errors.push(SystemError {
                        when: Some(when),
                        message,
                    });
                }
            }
            StateChange::DownloadProgress
            | StateChange::NewDevice { .. }
            | StateChange::NewFolder { .. }
            | StateChange::LocalSyncComplete { .. }
            | StateChange::RemoteSyncComplete { .. } => {}
        }
    }
    if restarted {
        initial_sync(client, state).await?;
    } else if config_changed {
        let config = client.config().await?;
        state.apply_config(&config);
        refresh_connections(client, state).await?;
        refresh_folder_stats(client, state).await;
        refresh_folder_statuses(client, state).await;
    }
    Ok(restarted)
}

async fn handle_command(
    client: &SyncthingClient,
    state: &mut SyncthingState,
    command: Command,
    emitter: &Emitter,
) -> st_core::Result<()> {
    let url = client.base_url();
    match command {
        Command::Refresh => {
            initial_sync(client, state).await?;
            notice(emitter, "Actualisation effectuée.".to_string(), true);
        }
        Command::Rescan { folder } => {
            let name = folder_name(state, &folder);
            match client.scan(&folder, None).await {
                Ok(()) => notice(
                    emitter,
                    format!("Analyse du dossier « {name} » demandée."),
                    true,
                ),
                Err(err) => notice(
                    emitter,
                    format!("Analyse impossible : {}", crate::wizard::friendly_error(&err, url)),
                    false,
                ),
            }
        }
        Command::SetFolderPaused { folder, paused } => {
            let name = folder_name(state, &folder);
            let config = state.config_with_dirs_paused(&[&folder], paused);
            apply_pause(
                client,
                state,
                config,
                paused,
                &format!("Dossier « {name} »"),
                emitter,
            )
            .await?;
        }
        Command::SetDevicePaused { device, paused } => {
            let name = state.device_name(&device).to_string();
            let config = state.config_with_devs_paused(&[&device], paused);
            apply_pause(
                client,
                state,
                config,
                paused,
                &format!("Appareil « {name} »"),
                emitter,
            )
            .await?;
        }
        Command::PauseAll { paused } => {
            let config = state.config_with_all_paused(paused);
            apply_pause(
                client,
                state,
                config,
                paused,
                "Tous les dossiers et appareils",
                emitter,
            )
            .await?;
        }
        Command::ClearErrors => match client.clear_system_errors().await {
            Ok(()) => {
                if let Ok(errors) = client.system_errors().await {
                    let _ = state.apply_errors(&errors, Utc::now());
                }
                notice(emitter, "Erreurs effacées.".to_string(), true);
            }
            Err(err) => notice(
                emitter,
                format!(
                    "Effacement impossible : {}",
                    crate::wizard::friendly_error(&err, url)
                ),
                false,
            ),
        },
        Command::FetchLog => match client.system_log().await {
            Ok(log) => emitter.send(SessionUpdate::Log(log)),
            Err(err) => notice(
                emitter,
                format!(
                    "Journal indisponible : {}",
                    crate::wizard::friendly_error(&err, url)
                ),
                false,
            ),
        },
    }
    Ok(())
}

async fn apply_pause(
    client: &SyncthingClient,
    state: &mut SyncthingState,
    config: Option<serde_json::Value>,
    paused: bool,
    subject: &str,
    emitter: &Emitter,
) -> st_core::Result<()> {
    let Some(config) = config else {
        return Ok(());
    };
    match client.put_config(&config).await {
        Ok(()) => {
            if let Ok(config) = client.config().await {
                state.apply_config(&config);
            }
            refresh_connections(client, state).await?;
            notice(
                emitter,
                format!(
                    "Pause {} pour {subject}.",
                    if paused { "activée" } else { "désactivée" }
                ),
                true,
            );
        }
        Err(err) => notice(
            emitter,
            format!(
                "Modification impossible : {}",
                crate::wizard::friendly_error(&err, client.base_url())
            ),
            false,
        ),
    }
    Ok(())
}

fn folder_name(state: &SyncthingState, folder_id: &str) -> String {
    state
        .dir(folder_id)
        .map(|dir| dir.display_name().to_string())
        .unwrap_or_else(|| folder_id.to_string())
}

fn connection_lost(err: &Error) -> bool {
    matches!(err, Error::Transport(_) | Error::Url(_) | Error::Tls(_)) || err.is_unauthorized()
}

fn notice(emitter: &Emitter, text: String, ok: bool) {
    emitter.send(SessionUpdate::Notice { text, ok });
}

fn publish(state: &SyncthingState, url: &str, error: Option<String>, emitter: &Emitter) {
    emitter.send(SessionUpdate::Snapshot(Box::new(SessionSnapshot::from_state(
        state, url, error,
    ))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;
    use tokio::sync::mpsc::unbounded_channel;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn config_json() -> serde_json::Value {
        json!({
            "folders": [{
                "id": "f1",
                "label": "Docs",
                "path": "/tmp/docs",
                "type": "sendreceive",
                "paused": false,
                "devices": [{"deviceID": "LOCAL-ID"}, {"deviceID": "REMOTE-ID"}]
            }],
            "devices": [
                {"deviceID": "LOCAL-ID", "name": "Moi", "paused": false},
                {"deviceID": "REMOTE-ID", "name": "Autre", "paused": false}
            ]
        })
    }

    async fn mock_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/system/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "myID": "LOCAL-ID", "startTime": "2026-01-01T10:00:00Z",
                "tilde": "/home", "pathSeparator": "/"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/system/version"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "version": "v2.0.3", "longVersion": "syncthing v2.0.3 \"Gold Grasshopper\""
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(config_json()))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/config"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/system/connections"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "connections": {
                    "LOCAL-ID": {"connected": true, "address": "", "inBytesTotal": 0, "outBytesTotal": 0},
                    "REMOTE-ID": {
                        "connected": true, "paused": false, "address": "127.0.0.1:22000",
                        "type": "tcp-client", "isLocal": true, "clientVersion": "syncthing v2.0.3",
                        "inBytesTotal": 10, "outBytesTotal": 20
                    }
                },
                "total": {"inBytesTotal": 100, "outBytesTotal": 200, "at": "2026-01-01T10:00:00Z"}
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/stats/folder"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "f1": {
                    "lastFile": {"at": "2026-01-01T10:00:00Z", "filename": "a.txt", "deleted": false},
                    "lastScan": "2026-01-01T10:00:00Z"
                }
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/stats/device"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "REMOTE-ID": {"lastSeen": "2026-01-01T10:00:00Z"}
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/system/error"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"errors": []})))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/system/error/clear"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        // Syncthing v2 sends the log level as text (slog).
        Mock::given(method("GET"))
            .and(path("/system/log"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "messages": [{
                    "when": "2026-01-01T10:00:00Z", "message": "bonjour",
                    "level": "INFO"
                }]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/db/status"))
            .and(query_param("folder", "f1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "globalBytes": 100, "globalFiles": 1, "localBytes": 100, "localFiles": 1,
                "needBytes": 0, "state": "idle", "stateChanged": "2026-01-01T10:00:00Z"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/db/completion"))
            .and(query_param("folder", "f1"))
            .and(query_param("device", "REMOTE-ID"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "completion": 100.0, "globalBytes": 100, "needBytes": 0, "needItems": 0
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/db/scan"))
            .and(query_param("folder", "f1"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        // Long polling: the mock answers after a short delay, like an idle
        // Syncthing would after its timeout.
        Mock::given(method("GET"))
            .and(path("/events"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([]))
                    .set_delay(Duration::from_millis(150)),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/events/disk"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([]))
                    .set_delay(Duration::from_millis(150)),
            )
            .mount(&server)
            .await;
        server
    }

    fn settings_for(url: &str) -> ConnectionSettings {
        ConnectionSettings {
            url: url.to_string(),
            api_key: "good-key".to_string(),
            traffic_poll_interval_ms: 300,
            long_polling_timeout_ms: 1_000,
            ..Default::default()
        }
    }

    async fn wait_for(
        rx: &mut UnboundedReceiver<SessionUpdate>,
        mut matches: impl FnMut(&SessionUpdate) -> bool,
    ) -> SessionUpdate {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let update = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .expect("session timeout")
                .expect("session closed");
            if matches(&update) {
                return update;
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn session_connects_and_handles_commands() {
        let server = mock_server().await;
        let (cmd_tx, cmd_rx) = unbounded_channel();
        let (update_tx, mut update_rx) = unbounded_channel();
        let emitter = Emitter::new(
            move |update| {
                let _ = update_tx.send(update);
            },
            || {},
        );
        let handle = tokio::spawn(run(settings_for(&server.uri()), cmd_rx, emitter));

        // First connected snapshot: folder, devices, traffic and last file.
        let update = wait_for(&mut update_rx, |update| {
            matches!(update, SessionUpdate::Snapshot(snapshot) if snapshot.connected && snapshot.has_config)
        })
        .await;
        let SessionUpdate::Snapshot(snapshot) = update else {
            unreachable!()
        };
        assert_eq!(snapshot.status, OverallStatus::Idle);
        assert_eq!(snapshot.my_id, "LOCAL-ID");
        assert!(snapshot.version.contains("v2.0.3"));
        assert_eq!(snapshot.dirs.len(), 1);
        let dir = &snapshot.dirs[0];
        assert_eq!(dir.display_name(), "Docs");
        assert_eq!(dir.status, st_core::DirStatus::Idle);
        assert_eq!(dir.global_stats.bytes, 100);
        assert_eq!(dir.last_file_name, "a.txt");
        assert_eq!(dir.last_scan_time, st_core::parse_time("2026-01-01T10:00:00Z"));
        assert_eq!(snapshot.devs.len(), 2);
        let remote = snapshot
            .devs
            .iter()
            .find(|dev| dev.id == "REMOTE-ID")
            .unwrap();
        assert!(remote.is_connected());
        assert_eq!(remote.connection_address, "127.0.0.1:22000");
        assert_eq!(snapshot.total_incoming_bytes, 100);
        assert_eq!(dir.completion_by_device["REMOTE-ID"].percentage, 100.0);

        // Rescan of a folder.
        cmd_tx.send(Command::Rescan { folder: "f1".into() }).unwrap();
        wait_for(&mut update_rx, |update| {
            matches!(update, SessionUpdate::Notice { text, ok: true } if text.contains("Docs"))
        })
        .await;

        // Pause all folders and remote devices: the config is sent back paused.
        cmd_tx.send(Command::PauseAll { paused: true }).unwrap();
        wait_for(&mut update_rx, |update| {
            matches!(update, SessionUpdate::Notice { text, ok: true } if text.contains("Pause activée"))
        })
        .await;
        let requests = server.received_requests().await.unwrap();
        let put = requests
            .iter()
            .find(|request| request.method.as_str() == "PUT" && request.url.path() == "/config")
            .expect("config sent back");
        let sent: serde_json::Value = serde_json::from_slice(&put.body).unwrap();
        assert_eq!(sent["folders"][0]["paused"], json!(true));
        assert_eq!(sent["devices"][1]["paused"], json!(true));
        assert_eq!(sent["devices"][0]["paused"], json!(false));

        // Clear errors and fetch the log.
        cmd_tx.send(Command::ClearErrors).unwrap();
        wait_for(&mut update_rx, |update| {
            matches!(update, SessionUpdate::Notice { text, ok: true } if text.contains("Erreurs effacées"))
        })
        .await;
        cmd_tx.send(Command::FetchLog).unwrap();
        let update = wait_for(&mut update_rx, |update| {
            matches!(update, SessionUpdate::Log(_))
        })
        .await;
        let SessionUpdate::Log(log) = update else {
            unreachable!()
        };
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].message, "bonjour");
        assert_eq!(log[0].level, 1);
        assert!(log[0].logger_name.is_empty());

        // Closing the command channel stops the session.
        drop(cmd_tx);
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("session did not stop")
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn session_reports_an_offline_state_and_stops() {
        let (cmd_tx, cmd_rx) = unbounded_channel();
        let (update_tx, mut update_rx) = unbounded_channel();
        let emitter = Emitter::new(
            move |update| {
                let _ = update_tx.send(update);
            },
            || {},
        );
        let mut settings = settings_for("http://127.0.0.1:1");
        settings.reconnect_interval_ms = 60_000;
        let handle = tokio::spawn(run(settings, cmd_rx, emitter));

        let update = wait_for(&mut update_rx, |update| {
            matches!(update, SessionUpdate::Snapshot(snapshot) if !snapshot.connected && snapshot.error.is_some())
        })
        .await;
        let SessionUpdate::Snapshot(snapshot) = update else {
            unreachable!()
        };
        assert!(!snapshot.connected);
        assert_eq!(snapshot.status, OverallStatus::Disconnected);
        let error = snapshot.error.clone().unwrap();
        assert!(error.contains("Impossible de joindre Syncthing"), "{error}");

        // A command while offline gives a notice, the channel still closes.
        cmd_tx.send(Command::Rescan { folder: "f1".into() }).unwrap();
        wait_for(&mut update_rx, |update| {
            matches!(update, SessionUpdate::Notice { ok: false, .. })
        })
        .await;
        drop(cmd_tx);
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("session did not stop")
            .unwrap();
    }
}

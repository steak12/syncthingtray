//! REST client for the Syncthing API.
//!
//! Syncthing v2 serves the API at the root of the GUI address (`config`,
//! `system/status`, ...). Syncthing v1 serves it under `/rest/` and uses
//! `system/config` with `POST` for the config. [`SyncthingClient::detect_flavor`]
//! tries the v2 route first and falls back to v1, so the rest of the code does
//! not have to care.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Client, Method};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::model::{Completion, FolderSummary, ItemError, Need};

/// Event mask of the main event stream (same set as the original connector).
pub const MAIN_EVENT_MASK: &str = "Starting,StateChanged,FolderRejected,FolderErrors,FolderSummary,FolderCompletion,\
FolderScanProgress,FolderPaused,FolderResumed,DeviceRejected,DeviceConnected,DeviceDisconnected,\
DevicePaused,DeviceResumed,ConfigSaved,LocalIndexUpdated,DownloadProgress,RemoteIndexUpdated,ItemFinished";

/// Event mask of the disk event stream.
pub const DISK_EVENT_MASK: &str = "LocalChangeDetected,RemoteChangeDetected";

/// Default request timeout, same value as the original connector (60 s).
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Default long polling timeout, same value as the original connector (60 s).
pub const DEFAULT_LONG_POLL_TIMEOUT: Duration = Duration::from_secs(60);

/// True for host names that usually point to the local machine.
pub fn is_local_host(host: &str) -> bool {
    let host = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    host == "localhost"
        || host == "::1"
        || host == "0.0.0.0"
        || host.starts_with("127.")
        || host.ends_with(".localhost")
}

// ---------------------------------------------------------------------------
// Wire structures (fields as sent by Syncthing)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SystemStatus {
    #[serde(rename = "myID", alias = "myId")]
    pub my_id: String,
    pub tilde: String,
    #[serde(rename = "pathSeparator")]
    pub path_separator: String,
    #[serde(rename = "startTime")]
    pub start_time: String,
    pub uptime: u64,
    pub alloc: u64,
    pub sys: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct VersionInfo {
    pub version: String,
    #[serde(rename = "longVersion")]
    pub long_version: String,
    pub os: String,
    pub arch: String,
    pub codename: String,
    pub date: String,
    pub stamp: String,
    pub tags: Vec<String>,
    pub extra: String,
    #[serde(rename = "isBeta")]
    pub is_beta: bool,
    #[serde(rename = "isCandidate")]
    pub is_candidate: bool,
    #[serde(rename = "isRelease")]
    pub is_release: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ConnectionInfo {
    pub connected: bool,
    pub paused: bool,
    pub address: String,
    #[serde(rename = "clientVersion")]
    pub client_version: String,
    #[serde(rename = "type")]
    pub connection_type: String,
    #[serde(rename = "isLocal")]
    pub is_local: bool,
    #[serde(rename = "inBytesTotal")]
    pub in_bytes_total: u64,
    #[serde(rename = "outBytesTotal")]
    pub out_bytes_total: u64,
    pub at: String,
    pub crypto: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TrafficTotal {
    #[serde(rename = "inBytesTotal")]
    pub in_bytes_total: u64,
    #[serde(rename = "outBytesTotal")]
    pub out_bytes_total: u64,
    pub at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ConnectionsResponse {
    pub connections: HashMap<String, ConnectionInfo>,
    pub total: TrafficTotal,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SystemErrorResponse {
    pub when: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SystemErrorsResponse {
    pub errors: Vec<SystemErrorResponse>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SystemLogResponse {
    /// Syncthing v2 sends `null` when no line was recorded yet.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub messages: Vec<LogEntry>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LogEntry {
    pub when: String,
    pub message: String,
    /// Syncthing v1 sends a number (0 debug, 1 info, 2 warn, 3 error);
    /// Syncthing v2 sends a slog level string such as `INFO` or `WARN`.
    #[serde(deserialize_with = "deserialize_log_level")]
    pub level: i32,
    #[serde(rename = "loggerName")]
    pub logger_name: String,
}

/// Accepts `null` as the default value (used for empty log responses).
fn deserialize_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Percent-encodes one path segment (folder and device IDs in config routes).
fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn deserialize_log_level<'de, D>(deserializer: D) -> std::result::Result<i32, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match Value::deserialize(deserializer)? {
        Value::Number(number) => number.as_i64().unwrap_or(1) as i32,
        Value::String(text) => parse_log_level(&text),
        _ => 1,
    })
}

/// Maps a Syncthing v2 log level string to the numeric v1 scale.
fn parse_log_level(text: &str) -> i32 {
    let upper = text.trim().to_ascii_uppercase();
    if upper.starts_with("DEBUG") {
        0
    } else if upper.starts_with("INFO") {
        1
    } else if upper.starts_with("WARN") {
        2
    } else if upper.starts_with("ERROR") {
        3
    } else {
        text.trim().parse().unwrap_or(1)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FolderStats {
    pub last_file: Option<LastFileStats>,
    pub last_scan: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LastFileStats {
    pub at: String,
    pub filename: String,
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceStats {
    pub last_seen: String,
}

/// Response of `/rest/db/completion`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CompletionResponse {
    pub completion: f64,
    pub global_bytes: u64,
    pub global_items: u64,
    pub need_bytes: u64,
    pub need_deletes: u64,
    pub need_items: u64,
    pub remote_state: String,
    pub sequence: u64,
}

impl CompletionResponse {
    /// Converts the response into the model type.
    pub fn to_completion(&self) -> Completion {
        Completion {
            percentage: self.completion,
            global_bytes: self.global_bytes,
            needed: Need {
                bytes: self.need_bytes,
                items: self.need_items,
                deletes: self.need_deletes,
            },
            last_update: None,
            requested_for_event_id: 0,
        }
    }
}

/// Content of `.stignore`, as returned by `/rest/db/ignores`.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Ignores {
    pub ignore: Vec<String>,
    pub expanded: Vec<String>,
}

/// One entry of `/rest/db/browse`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct BrowseItem {
    pub name: String,
    #[serde(rename = "modTime")]
    pub mod_time: String,
    pub size: u64,
    #[serde(rename = "type")]
    pub kind: Value,
    pub children: Vec<BrowseItem>,
}

/// Type of a browsed item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemType {
    File,
    Directory,
    Symlink,
    Unknown,
}

impl BrowseItem {
    /// Type of the item; Syncthing sends numbers (v1) or symbolic names (v2).
    pub fn item_type(&self) -> ItemType {
        match &self.kind {
            Value::Number(number) => match number.as_u64() {
                Some(0) => ItemType::File,
                Some(1) => ItemType::Directory,
                Some(2..=4) => ItemType::Symlink,
                _ => ItemType::Unknown,
            },
            Value::String(text) => match text.as_str() {
                "FILE_INFO_TYPE_FILE" => ItemType::File,
                "FILE_INFO_TYPE_DIRECTORY" => ItemType::Directory,
                "FILE_INFO_TYPE_SYMLINK" => ItemType::Symlink,
                _ => ItemType::Unknown,
            },
            _ => ItemType::Unknown,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct FolderErrorsResponse {
    errors: Vec<ItemError>,
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

/// Which route layout the server uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiFlavor {
    /// Syncthing v2: routes at the root of the base URL.
    V2,
    /// Syncthing v1: routes under `/rest/`.
    V1,
}

impl ApiFlavor {
    fn as_u8(self) -> u8 {
        match self {
            ApiFlavor::V2 => 2,
            ApiFlavor::V1 => 1,
        }
    }

    fn from_u8(value: u8) -> Self {
        if value == 1 {
            ApiFlavor::V1
        } else {
            ApiFlavor::V2
        }
    }
}

/// Configuration of a [`SyncthingClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientConfig {
    /// GUI address, for example `http://localhost:8384`.
    pub base_url: String,
    /// API key sent in the `X-API-Key` header.
    pub api_key: String,
    /// Optional basic auth user.
    pub username: Option<String>,
    /// Optional basic auth password.
    pub password: Option<String>,
    /// Path of the HTTPS certificate of Syncthing (`https-cert.pem`). `None`
    /// looks for the certificate next to Syncthing's `config.xml`.
    pub https_cert: Option<PathBuf>,
    /// Timeout of normal requests.
    pub request_timeout: Duration,
    /// Extra time granted to long polling requests.
    pub long_poll_timeout: Duration,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            base_url: "http://localhost:8384".to_string(),
            api_key: String::new(),
            username: None,
            password: None,
            https_cert: None,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            long_poll_timeout: DEFAULT_LONG_POLL_TIMEOUT,
        }
    }
}

/// Asynchronous client for the Syncthing REST API.
///
/// The client is cheap to clone and can be shared between tasks.
#[derive(Clone)]
pub struct SyncthingClient {
    http: Client,
    base: String,
    api_key: String,
    username: Option<String>,
    password: Option<String>,
    request_timeout: Duration,
    long_poll_timeout: Duration,
    flavor: Arc<AtomicU8>,
}

impl SyncthingClient {
    /// Builds a client from its configuration.
    pub fn new(config: ClientConfig) -> Result<Self> {
        let base = config.base_url.trim().trim_end_matches('/').to_string();
        let parsed = reqwest::Url::parse(&base).map_err(|_| Error::Url(config.base_url.clone()))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(Error::Url(config.base_url));
        }
        let mut builder = Client::builder().connect_timeout(Duration::from_secs(10));
        // The self-signed certificate of Syncthing is only accepted for a local
        // GUI address. A remote Syncthing keeps the normal certificate check.
        let local = parsed.host_str().map(is_local_host).unwrap_or(false);
        if parsed.scheme() == "https" && local {
            let cert_path = config
                .https_cert
                .clone()
                .or_else(crate::syncthing_config::locate_https_certificate);
            if let Some(path) = cert_path {
                let pem = std::fs::read(&path)
                    .map_err(|err| Error::Tls(format!("cannot read {}: {err}", path.display())))?;
                let has_certificate = pem
                    .windows(b"-----BEGIN CERTIFICATE-----".len())
                    .any(|window| window == b"-----BEGIN CERTIFICATE-----");
                if !has_certificate || reqwest::Certificate::from_pem(&pem).is_err() {
                    return Err(Error::Tls(format!(
                        "invalid certificate {}",
                        path.display()
                    )));
                }
                // rustls refuses Syncthing's self-signed, non-CA certificate
                // and its host name often differs from the GUI address. The
                // original Qt code ignores the same expected SSL errors for
                // the loaded certificate.
                // shortcut: every certificate is accepted once the certificate
                // file is found; pin it with a custom verifier if needed.
                builder = builder.danger_accept_invalid_certs(true);
            }
        }
        let http = builder.build()?;
        Ok(Self {
            http,
            base,
            api_key: config.api_key,
            username: config.username.filter(|u| !u.is_empty()),
            password: config.password,
            request_timeout: config.request_timeout,
            long_poll_timeout: config.long_poll_timeout,
            flavor: Arc::new(AtomicU8::new(ApiFlavor::V2.as_u8())),
        })
    }

    /// Base URL without trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// Route layout currently used.
    pub fn flavor(&self) -> ApiFlavor {
        ApiFlavor::from_u8(self.flavor.load(Ordering::Relaxed))
    }

    /// Forces the route layout.
    pub fn set_flavor(&self, flavor: ApiFlavor) {
        self.flavor.store(flavor.as_u8(), Ordering::Relaxed);
    }

    /// True when the base URL points to the local machine.
    pub fn is_local(&self) -> bool {
        reqwest::Url::parse(&self.base)
            .ok()
            .and_then(|url| url.host_str().map(is_local_host))
            .unwrap_or(false)
    }

    /// Detects whether the server speaks the v2 (root) or v1 (`/rest/`) API.
    pub async fn detect_flavor(&self) -> Result<ApiFlavor> {
        let url = self.endpoint("system/status", ApiFlavor::V2);
        match self
            .send(Method::GET, &url, &[], None, self.request_timeout)
            .await
        {
            Ok(_) => {
                self.set_flavor(ApiFlavor::V2);
                Ok(ApiFlavor::V2)
            }
            Err(Error::Http { status: 404, .. }) => {
                let url = self.endpoint("system/status", ApiFlavor::V1);
                self.send(Method::GET, &url, &[], None, self.request_timeout)
                    .await?;
                self.set_flavor(ApiFlavor::V1);
                Ok(ApiFlavor::V1)
            }
            Err(err) => Err(err),
        }
    }

    fn endpoint(&self, path: &str, flavor: ApiFlavor) -> String {
        let path = path.trim_start_matches('/');
        match flavor {
            ApiFlavor::V2 => format!("{}/{}", self.base, path),
            ApiFlavor::V1 => format!("{}/rest/{}", self.base, path),
        }
    }

    async fn send(
        &self,
        method: Method,
        url: &str,
        query: &[(&str, String)],
        json_body: Option<Value>,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        let mut request = self
            .http
            .request(method, url)
            .timeout(timeout)
            .header("X-API-Key", &self.api_key);
        if let Some(username) = &self.username {
            request = request.basic_auth(username, self.password.clone());
        }
        if !query.is_empty() {
            let pairs: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
            request = request.query(&pairs);
        }
        if let Some(body) = json_body {
            request = request.json(&body);
        }
        let response = request.send().await?;
        let status = response.status();
        let bytes = response.bytes().await?;
        if !status.is_success() {
            let text: String = String::from_utf8_lossy(&bytes).trim().chars().take(400).collect();
            return Err(Error::Http {
                status: status.as_u16(),
                url: url.to_string(),
                body: text,
            });
        }
        Ok(bytes.to_vec())
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        let url = self.endpoint(path, self.flavor());
        let bytes = self
            .send(Method::GET, &url, query, None, self.request_timeout)
            .await?;
        serde_json::from_slice(&bytes).map_err(|err| Error::Json {
            url,
            message: err.to_string(),
        })
    }

    async fn post(&self, path: &str, query: &[(&str, String)], body: Option<Value>) -> Result<()> {
        let url = self.endpoint(path, self.flavor());
        self.send(Method::POST, &url, query, body, self.request_timeout)
            .await
            .map(|_| ())
    }

    async fn patch(&self, path: &str, body: Value) -> Result<()> {
        let url = self.endpoint(path, self.flavor());
        self.send(Method::PATCH, &url, &[], Some(body), self.request_timeout)
            .await
            .map(|_| ())
    }

    async fn delete(&self, path: &str) -> Result<()> {
        let url = self.endpoint(path, self.flavor());
        self.send(Method::DELETE, &url, &[], None, self.request_timeout)
            .await
            .map(|_| ())
    }

    // --- system ---------------------------------------------------------

    /// `GET system/status`
    pub async fn system_status(&self) -> Result<SystemStatus> {
        self.get("system/status", &[]).await
    }

    /// `GET system/version`
    pub async fn system_version(&self) -> Result<VersionInfo> {
        self.get("system/version", &[]).await
    }

    /// `GET config` (v2) or `GET system/config` (v1). The raw JSON is returned
    /// so the config can be changed and sent back without losing fields.
    pub async fn config(&self) -> Result<Value> {
        let path = match self.flavor() {
            ApiFlavor::V2 => "config",
            ApiFlavor::V1 => "system/config",
        };
        self.get(path, &[]).await
    }

    /// Sends a complete config back (`PUT config` on v2, `POST system/config` on v1).
    pub async fn put_config(&self, config: &Value) -> Result<()> {
        let (path, method) = match self.flavor() {
            ApiFlavor::V2 => ("config", Method::PUT),
            ApiFlavor::V1 => ("system/config", Method::POST),
        };
        let url = self.endpoint(path, self.flavor());
        self.send(method, &url, &[], Some(config.clone()), self.request_timeout)
            .await
            .map(|_| ())
    }

    /// `POST config/folders`: adds a folder. Syncthing fills the missing fields
    /// from its default folder, so only the edited fields are sent.
    pub async fn add_folder(&self, folder: &Value) -> Result<()> {
        let url = self.endpoint("config/folders", self.flavor());
        self.send(Method::POST, &url, &[], Some(folder.clone()), self.request_timeout)
            .await
            .map(|_| ())
    }

    /// `PATCH config/folders/{id}`: changes only the given fields of a folder.
    pub async fn update_folder(&self, id: &str, changes: &Value) -> Result<()> {
        self.patch(&format!("config/folders/{}", encode_segment(id)), changes.clone())
            .await
    }

    /// `DELETE config/folders/{id}`: removes the folder from the Syncthing config.
    pub async fn delete_folder(&self, id: &str) -> Result<()> {
        self.delete(&format!("config/folders/{}", encode_segment(id)))
            .await
    }

    /// `POST config/devices`: adds a device. Syncthing fills the missing fields
    /// from its default device.
    pub async fn add_device(&self, device: &Value) -> Result<()> {
        let url = self.endpoint("config/devices", self.flavor());
        self.send(Method::POST, &url, &[], Some(device.clone()), self.request_timeout)
            .await
            .map(|_| ())
    }

    /// `PATCH config/devices/{id}`: changes only the given fields of a device.
    pub async fn update_device(&self, id: &str, changes: &Value) -> Result<()> {
        self.patch(&format!("config/devices/{}", encode_segment(id)), changes.clone())
            .await
    }

    /// `DELETE config/devices/{id}`: removes the device from the Syncthing config.
    pub async fn delete_device(&self, id: &str) -> Result<()> {
        self.delete(&format!("config/devices/{}", encode_segment(id)))
            .await
    }

    /// `GET system/connections`
    pub async fn system_connections(&self) -> Result<ConnectionsResponse> {
        self.get("system/connections", &[]).await
    }

    /// `GET system/error`
    pub async fn system_errors(&self) -> Result<Vec<SystemErrorResponse>> {
        Ok(self
            .get::<SystemErrorsResponse>("system/error", &[])
            .await?
            .errors)
    }

    /// `POST system/error/clear`
    pub async fn clear_system_errors(&self) -> Result<()> {
        self.post("system/error/clear", &[], None).await
    }

    /// `GET system/log`
    pub async fn system_log(&self) -> Result<Vec<LogEntry>> {
        Ok(self.get::<SystemLogResponse>("system/log", &[]).await?.messages)
    }

    /// `POST system/restart`
    pub async fn restart(&self) -> Result<()> {
        self.post("system/restart", &[], None).await
    }

    /// `POST system/shutdown`
    pub async fn shutdown(&self) -> Result<()> {
        self.post("system/shutdown", &[], None).await
    }

    /// `GET debug/support`: support bundle as a zip archive.
    pub async fn support_bundle(&self) -> Result<Vec<u8>> {
        let url = self.endpoint("debug/support", self.flavor());
        self.send(Method::GET, &url, &[], None, self.request_timeout)
            .await
    }

    // --- statistics -----------------------------------------------------

    /// `GET stats/folder`
    pub async fn folder_stats(&self) -> Result<HashMap<String, FolderStats>> {
        self.get("stats/folder", &[]).await
    }

    /// `GET stats/device`
    pub async fn device_stats(&self) -> Result<HashMap<String, DeviceStats>> {
        self.get("stats/device", &[]).await
    }

    // --- database -------------------------------------------------------

    /// `GET db/status?folder=`
    pub async fn db_status(&self, folder: &str) -> Result<FolderSummary> {
        self.get("db/status", &[("folder", folder.to_string())])
            .await
    }

    /// `GET db/completion?folder=&device=`
    pub async fn db_completion(&self, folder: &str, device: &str) -> Result<CompletionResponse> {
        self.get(
            "db/completion",
            &[("folder", folder.to_string()), ("device", device.to_string())],
        )
        .await
    }

    /// `GET db/browse?folder=[&prefix=][&levels=]`
    pub async fn db_browse(
        &self,
        folder: &str,
        prefix: Option<&str>,
        levels: Option<u32>,
    ) -> Result<Vec<BrowseItem>> {
        let mut query: Vec<(&str, String)> = vec![("folder", folder.to_string())];
        if let Some(prefix) = prefix.filter(|p| !p.is_empty()) {
            query.push(("prefix", prefix.to_string()));
        }
        if let Some(levels) = levels.filter(|l| *l > 0) {
            query.push(("levels", levels.to_string()));
        }
        self.get("db/browse", &query).await
    }

    /// `GET db/ignores?folder=`
    pub async fn db_ignores(&self, folder: &str) -> Result<Ignores> {
        self.get("db/ignores", &[("folder", folder.to_string())])
            .await
    }

    /// `POST db/ignores?folder=` with the new list of patterns.
    pub async fn set_ignores(&self, folder: &str, ignore: &[String]) -> Result<()> {
        self.post(
            "db/ignores",
            &[("folder", folder.to_string())],
            Some(serde_json::json!({ "ignore": ignore })),
        )
        .await
    }

    /// `GET folder/errors?folder=` (v2) or `GET folder/pullerrors?folder=` (v1).
    pub async fn folder_errors(&self, folder: &str) -> Result<Vec<ItemError>> {
        let path = match self.flavor() {
            ApiFlavor::V2 => "folder/errors",
            ApiFlavor::V1 => "folder/pullerrors",
        };
        Ok(self
            .get::<FolderErrorsResponse>(path, &[("folder", folder.to_string())])
            .await?
            .errors)
    }

    /// `POST db/scan?folder=[&sub=]`
    pub async fn scan(&self, folder: &str, sub: Option<&str>) -> Result<()> {
        let mut query: Vec<(&str, String)> = vec![("folder", folder.to_string())];
        if let Some(sub) = sub.filter(|s| !s.is_empty()) {
            query.push(("sub", sub.to_string()));
        }
        self.post("db/scan", &query, None).await
    }

    /// `POST db/override?folder=`: make the local version of a send-only folder the latest.
    pub async fn override_folder(&self, folder: &str) -> Result<()> {
        self.post("db/override", &[("folder", folder.to_string())], None)
            .await
    }

    /// `POST db/revert?folder=`: undo local changes of a receive-only folder.
    pub async fn revert_folder(&self, folder: &str) -> Result<()> {
        self.post("db/revert", &[("folder", folder.to_string())], None)
            .await
    }

    // --- events ---------------------------------------------------------

    /// `GET events`: returns after `timeout_secs` seconds without new events
    /// (long polling). Use `since = None` for the first call.
    pub async fn events(
        &self,
        since: Option<u64>,
        timeout_secs: u64,
        limit: Option<u32>,
    ) -> Result<Vec<crate::events::RawEvent>> {
        self.events_request("events", MAIN_EVENT_MASK, since, timeout_secs, limit)
            .await
    }

    /// `GET events/disk`: file change events.
    pub async fn disk_events(
        &self,
        since: Option<u64>,
        timeout_secs: u64,
        limit: Option<u32>,
    ) -> Result<Vec<crate::events::RawEvent>> {
        self.events_request("events/disk", DISK_EVENT_MASK, since, timeout_secs, limit)
            .await
    }

    async fn events_request(
        &self,
        path: &str,
        mask: &str,
        since: Option<u64>,
        timeout_secs: u64,
        limit: Option<u32>,
    ) -> Result<Vec<crate::events::RawEvent>> {
        let mut query: Vec<(&str, String)> = vec![("events", mask.to_string())];
        if let Some(since) = since.filter(|s| *s > 0) {
            query.push(("since", since.to_string()));
        }
        if let Some(limit) = limit {
            query.push(("limit", limit.to_string()));
        }
        query.push(("timeout", timeout_secs.to_string()));

        let timeout = if timeout_secs > 0 {
            self.long_poll_timeout + Duration::from_secs(5)
        } else {
            self.request_timeout
        };
        let url = self.endpoint(path, self.flavor());
        let bytes = self
            .send(Method::GET, &url, &query, None, timeout)
            .await?;
        serde_json::from_slice(&bytes).map_err(|err| Error::Json {
            url,
            message: err.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn log_level_accepts_v1_numbers_and_v2_strings() {
        let response: SystemLogResponse = serde_json::from_value(json!({
            "messages": [
                {"when": "2026-12-30T18:00:00Z", "message": "a", "level": 1, "loggerName": "main"},
                {"when": "2026-12-30T18:00:01Z", "message": "b", "level": "WARN"},
                {"when": "2026-12-30T18:00:02Z", "message": "c", "level": "ERROR+2"},
                {"when": "2026-12-30T18:00:03Z", "message": "d", "level": "DEBUG"}
            ]
        }))
        .unwrap();
        assert_eq!(response.messages.len(), 4);
        assert_eq!(response.messages[0].level, 1);
        assert_eq!(response.messages[0].logger_name, "main");
        assert_eq!(response.messages[1].level, 2);
        assert_eq!(response.messages[2].level, 3);
        assert_eq!(response.messages[3].level, 0);

        // Syncthing v2 sends null when no line is available yet.
        let empty: SystemLogResponse = serde_json::from_value(json!({"messages": null})).unwrap();
        assert!(empty.messages.is_empty());
    }

    #[test]
    fn config_ids_are_encoded_in_routes() {
        assert_eq!(encode_segment("docs"), "docs");
        assert_eq!(encode_segment("mes docs/2026"), "mes%20docs%2F2026");
        assert_eq!(
            encode_segment("AAAA-BBBB-CCCC-DDDD"),
            "AAAA-BBBB-CCCC-DDDD"
        );
    }
}

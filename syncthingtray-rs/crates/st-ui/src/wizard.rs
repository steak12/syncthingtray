//! Logic of the first-run wizard: detect Syncthing, test a connection.
//!
//! The functions here do no UI work, so they can be tested without a screen.

use std::path::PathBuf;

use st_core::client::{ApiFlavor, ClientConfig, SystemStatus};
use st_core::error::Error;
use st_core::launcher;
use st_core::settings::ConnectionSettings;
use st_core::syncthing_config::{self, SyncthingConfig};
use st_core::SyncthingClient;

/// What was found on this machine for the first-run wizard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Detection {
    /// `config.xml` of Syncthing, when found.
    pub config_file: Option<PathBuf>,
    /// Suggested GUI address.
    pub url: String,
    /// Suggested API key.
    pub api_key: String,
    /// Syncthing binary, when found.
    pub binary: Option<PathBuf>,
}

/// Result of a successful connection test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionInfo {
    pub url: String,
    pub flavor: ApiFlavor,
    /// Device ID of the Syncthing instance.
    pub my_id: String,
    /// Version text, empty when Syncthing did not send it.
    pub version: String,
}

/// Looks for Syncthing's `config.xml` and for the Syncthing binary.
pub fn detect() -> Detection {
    detect_with(
        syncthing_config::locate_config_file(),
        launcher::find_binary(),
    )
}

fn detect_with(config_file: Option<PathBuf>, binary: Option<PathBuf>) -> Detection {
    let config = config_file
        .as_deref()
        .and_then(SyncthingConfig::restore);
    let (url, api_key) = match config {
        Some(config) => (config.syncthing_url(), config.gui_api_key),
        None => (ConnectionSettings::default().url, String::new()),
    };
    Detection {
        config_file,
        url,
        api_key,
        binary,
    }
}

/// Tries to reach Syncthing with these client settings.
pub async fn test_connection(config: &ClientConfig) -> Result<ConnectionInfo, String> {
    let url = config.base_url.clone();
    let client = SyncthingClient::new(config.clone()).map_err(|err| friendly_error(&err, &url))?;
    let flavor = client
        .detect_flavor()
        .await
        .map_err(|err| friendly_error(&err, &url))?;
    let status: SystemStatus = client
        .system_status()
        .await
        .map_err(|err| friendly_error(&err, &url))?;
    let version = client
        .system_version()
        .await
        .map(|info| {
            if info.long_version.is_empty() {
                info.version
            } else {
                info.long_version
            }
        })
        .unwrap_or_default();
    Ok(ConnectionInfo {
        url,
        flavor,
        my_id: status.my_id,
        version,
    })
}

/// Short French message for a failed connection attempt.
pub fn friendly_error(err: &Error, url: &str) -> String {
    match err {
        Error::Url(value) => format!(
            "L'adresse « {value} » n'est pas valide. Exemple : http://localhost:8384"
        ),
        _ if err.is_unauthorized() => {
            "Clé API refusée. Vérifie la clé dans Syncthing : Actions → Réglages → GUI.".to_string()
        }
        _ if err.is_not_found() => {
            "Cette adresse ne semble pas être une interface Syncthing (route introuvable)."
                .to_string()
        }
        Error::Http { status, .. } => {
            format!("Syncthing a répondu avec une erreur (HTTP {status}).")
        }
        Error::Transport(_) => format!(
            "Impossible de joindre Syncthing à {url}. Vérifie l'adresse et que Syncthing est démarré."
        ),
        Error::Json { .. } => {
            "Réponse inattendue de Syncthing. Vérifie que l'adresse pointe vers l'interface graphique."
                .to_string()
        }
        Error::Tls(message) => format!("Erreur du certificat HTTPS : {message}"),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const CONFIG_XML: &str = r#"<configuration version="37">
        <gui enabled="true" tls="false">
            <address>127.0.0.1:8384</address>
            <apikey>secret-key</apikey>
        </gui>
    </configuration>"#;

    #[test]
    fn detect_reads_config_xml_and_keeps_binary() {
        let dir = std::env::temp_dir().join(format!("st-ui-detect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config_file = dir.join("config.xml");
        std::fs::write(&config_file, CONFIG_XML).unwrap();
        let binary = dir.join("syncthing");
        std::fs::write(&binary, b"#!/bin/sh\n").unwrap();

        let found = detect_with(Some(config_file.clone()), Some(binary.clone()));
        assert_eq!(found.config_file, Some(config_file.clone()));
        assert_eq!(found.url, "http://127.0.0.1:8384");
        assert_eq!(found.api_key, "secret-key");
        assert_eq!(found.binary, Some(binary));

        // No Syncthing installed: default URL, empty key, no binary.
        let empty = detect_with(None, None);
        assert_eq!(empty.url, "http://localhost:8384");
        assert_eq!(empty.api_key, "");
        assert_eq!(empty.binary, None);
        assert_eq!(empty.config_file, None);

        // Broken config.xml: same defaults.
        std::fs::write(&config_file, "pas du xml").unwrap();
        let broken = detect_with(Some(config_file.clone()), None);
        assert_eq!(broken.url, "http://localhost:8384");
        assert_eq!(broken.api_key, "");

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn config_for(url: &str) -> ClientConfig {
        ClientConfig {
            base_url: url.to_string(),
            api_key: "good-key".to_string(),
            request_timeout: Duration::from_secs(5),
            long_poll_timeout: Duration::from_secs(5),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn connection_test_reports_version_and_device() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/system/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "myID": "AAAA-BBBB-CCCC", "startTime": "2024-05-01T10:00:00Z"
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

        let info = test_connection(&config_for(&server.uri())).await.unwrap();
        assert_eq!(info.flavor, ApiFlavor::V2);
        assert_eq!(info.my_id, "AAAA-BBBB-CCCC");
        assert!(info.version.contains("v2.0.3"));
        assert_eq!(info.url, server.uri());
    }

    #[tokio::test]
    async fn connection_test_explains_failures() {
        // Wrong API key.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/system/status"))
            .respond_with(ResponseTemplate::new(403).set_body_string("CSRF Error"))
            .mount(&server)
            .await;
        let err = test_connection(&config_for(&server.uri())).await.unwrap_err();
        assert!(err.contains("Clé API refusée"));

        // Not a Syncthing address.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/system/status"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let err = test_connection(&config_for(&server.uri())).await.unwrap_err();
        assert!(err.contains("interface Syncthing"));

        // Invalid URL.
        let err = test_connection(&config_for("not a url")).await.unwrap_err();
        assert!(err.contains("n'est pas valide"));

        // Nothing listens on this port.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let err = test_connection(&config_for(&format!("http://127.0.0.1:{port}")))
            .await
            .unwrap_err();
        assert!(err.contains("Impossible de joindre Syncthing"));
    }
}

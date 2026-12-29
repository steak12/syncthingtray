//! Wiremock tests for the Syncthing REST client.

use std::time::Duration;

use serde_json::json;
use st_core::client::{DISK_EVENT_MASK, MAIN_EVENT_MASK};
use st_core::events::Event;
use st_core::{ApiFlavor, ClientConfig, SyncthingClient};
use wiremock::matchers::{body_json, header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn config(server: &MockServer, api_key: &str) -> ClientConfig {
    ClientConfig {
        base_url: server.uri(),
        api_key: api_key.to_string(),
        username: None,
        password: None,
        https_cert: None,
        request_timeout: Duration::from_secs(5),
        long_poll_timeout: Duration::from_secs(5),
    }
}

fn client(server: &MockServer) -> SyncthingClient {
    SyncthingClient::new(config(server, "test-key")).unwrap()
}

#[tokio::test]
async fn v2_flavor_uses_root_paths_and_sends_api_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/system/status"))
        .and(header("X-API-Key", "secret-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "myID": "AAAA-BBBB",
            "tilde": "/home/user",
            "pathSeparator": "/",
            "startTime": "2024-05-01T10:00:00Z",
            "uptime": 42
        })))
        .expect(2)
        .mount(&server)
        .await;

    let client = SyncthingClient::new(config(&server, "secret-key")).unwrap();
    assert!(client.is_local());
    assert_eq!(client.detect_flavor().await.unwrap(), ApiFlavor::V2);
    assert_eq!(client.flavor(), ApiFlavor::V2);

    let status = client.system_status().await.unwrap();
    assert_eq!(status.my_id, "AAAA-BBBB");
    assert_eq!(status.tilde, "/home/user");
    assert_eq!(status.path_separator, "/");
    assert_eq!(status.uptime, 42);
}

#[tokio::test]
async fn v1_fallback_uses_rest_prefix_and_posts_config() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/system/status"))
        .respond_with(ResponseTemplate::new(404).set_body_string("404 page not found"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/rest/system/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "myID": "V1-DEVICE" })))
        // Once for detect_flavor(), once for system_status().
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/rest/system/config"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "folders": [], "devices": [] })),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/rest/system/config"))
        .and(body_json(json!({ "version": 37 })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    assert_eq!(client.detect_flavor().await.unwrap(), ApiFlavor::V1);

    let status = client.system_status().await.unwrap();
    assert_eq!(status.my_id, "V1-DEVICE");

    let config = client.config().await.unwrap();
    assert_eq!(config["folders"], json!([]));

    client.put_config(&json!({ "version": 37 })).await.unwrap();
}

#[tokio::test]
async fn v2_config_uses_put() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/system/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "myID": "V2" })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/config"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "version": 52, "folders": [], "devices": [] })),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/config"))
        .and(body_json(json!({ "version": 52, "folders": [] })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    assert_eq!(client.detect_flavor().await.unwrap(), ApiFlavor::V2);

    let config = client.config().await.unwrap();
    assert_eq!(config["version"], 52);

    client
        .put_config(&json!({ "version": 52, "folders": [] }))
        .await
        .unwrap();
}

#[tokio::test]
async fn queries_are_percent_encoded() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/db/scan"))
        .and(query_param("folder", "Mon dossier + été"))
        .and(query_param("sub", "sous/dossier"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/db/browse"))
        .and(query_param("folder", "photos"))
        .and(query_param("prefix", "2024/été"))
        .and(query_param("levels", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "name": "plage.jpg", "modTime": "2024-07-01T12:00:00Z", "size": 1234, "type": 0 },
            { "name": "album", "modTime": "2024-07-01T12:00:00Z", "size": 0, "type": "FILE_INFO_TYPE_DIRECTORY", "children": [] }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    client
        .scan("Mon dossier + été", Some("sous/dossier"))
        .await
        .unwrap();

    let items = client
        .db_browse("photos", Some("2024/été"), Some(2))
        .await
        .unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].name, "plage.jpg");
    assert_eq!(items[0].size, 1234);
    assert_eq!(items[0].item_type(), st_core::client::ItemType::File);
    assert_eq!(items[1].item_type(), st_core::client::ItemType::Directory);
}

#[tokio::test]
async fn reports_http_and_auth_errors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/system/error"))
        .and(header("X-API-Key", "good-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "errors": [] })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/system/error"))
        .respond_with(
            ResponseTemplate::new(403).set_body_json(json!({ "error": "CSRF Error" })),
        )
        .mount(&server)
        .await;

    let good = SyncthingClient::new(config(&server, "good-key")).unwrap();
    assert!(good.system_errors().await.unwrap().is_empty());

    let bad = SyncthingClient::new(config(&server, "bad-key")).unwrap();
    let err = bad.system_errors().await.unwrap_err();
    assert!(err.is_unauthorized());
    assert_eq!(err.status(), Some(403));
    assert!(err.to_string().contains("CSRF Error"));

    let invalid = SyncthingClient::new(ClientConfig {
        base_url: "not a url".to_string(),
        ..Default::default()
    });
    assert!(matches!(invalid, Err(st_core::Error::Url(_))));
}

#[tokio::test]
async fn long_polling_events_are_parsed() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/events"))
        .and(query_param("events", MAIN_EVENT_MASK))
        .and(query_param("since", "7"))
        .and(query_param("timeout", "1"))
        .and(query_param_is_missing("limit"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "id": 8,
                "globalID": 5,
                "time": "2024-05-01T10:00:00.123456789Z",
                "type": "StateChanged",
                "data": { "folder": "docs", "from": "idle", "to": "scanning" }
            },
            {
                "id": 9,
                "globalID": 6,
                "time": "2024-05-01T10:00:01Z",
                "type": "FolderSummary",
                "data": { "folder": "docs", "summary": { "state": "idle", "globalBytes": 10 } }
            },
            {
                "id": 10,
                "globalID": 7,
                "time": "2024-05-01T10:00:02Z",
                "type": "SomeFutureEvent",
                "data": {}
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    // First call: no "since", limit 1, short timeout.
    Mock::given(method("GET"))
        .and(path("/events"))
        .and(query_param("events", MAIN_EVENT_MASK))
        .and(query_param("limit", "1"))
        .and(query_param("timeout", "0"))
        .and(query_param_is_missing("since"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;

    // Disk events.
    Mock::given(method("GET"))
        .and(path("/events/disk"))
        .and(query_param("events", DISK_EVENT_MASK))
        .and(query_param("limit", "25"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "id": 3,
                "globalID": 1,
                "time": "2024-05-01T10:00:00Z",
                "type": "LocalChangeDetected",
                "data": { "folderID": "docs", "action": "modified", "type": "file", "path": "a.txt", "modifiedBy": "LOCAL" }
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);

    let first = client.events(None, 0, Some(1)).await.unwrap();
    assert!(first.is_empty());

    let events = client.events(Some(7), 1, None).await.unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].id, 8);
    assert_eq!(events[0].global_id, 5);
    assert!(events[0].parsed_time().is_some());
    match events[0].parse() {
        Some(Event::StateChanged(data)) => {
            assert_eq!(data.folder, "docs");
            assert_eq!(data.to, "scanning");
        }
        other => panic!("unexpected event: {other:?}"),
    }
    match events[1].parse() {
        Some(Event::FolderSummary(data)) => {
            let summary = data.summary.expect("summary present");
            assert_eq!(summary.state, "idle");
            assert_eq!(summary.global_bytes, 10);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(events[2].parse().is_none());

    let disk = client.disk_events(None, 0, Some(25)).await.unwrap();
    match disk[0].parse() {
        Some(Event::LocalChangeDetected(data)) => {
            assert_eq!(data.folder_key(), "docs");
            assert_eq!(data.path, "a.txt");
            assert_eq!(data.modified_by, "LOCAL");
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[tokio::test]
async fn folder_errors_route_depends_on_flavor() {
    let server = MockServer::start().await;
    let errors = json!({ "errors": [ { "path": "a/b.txt", "error": "permission denied" } ] });
    Mock::given(method("GET"))
        .and(path("/folder/errors"))
        .and(query_param("folder", "docs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(errors.clone()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/rest/folder/pullerrors"))
        .and(query_param("folder", "docs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(errors))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    client.set_flavor(ApiFlavor::V2);
    let v2 = client.folder_errors("docs").await.unwrap();
    assert_eq!(v2.len(), 1);
    assert_eq!(v2[0].path, "a/b.txt");
    assert_eq!(v2[0].message, "permission denied");

    client.set_flavor(ApiFlavor::V1);
    let v1 = client.folder_errors("docs").await.unwrap();
    assert_eq!(v1, v2);
}

#[tokio::test]
async fn misc_endpoints() {
    let server = MockServer::start().await;
    let client = client(&server);

    Mock::given(method("GET"))
        .and(path("/system/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version": "v2.0.3",
            "longVersion": "syncthing v2.0.3 \"Gold Grasshopper\" (go1.23) linux/amd64",
            "os": "linux",
            "arch": "amd64"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/system/connections"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "connections": {
                "REMOTE": { "connected": true, "paused": false, "address": "192.168.1.2:22000", "type": "tcp-client", "isLocal": false, "inBytesTotal": 1000, "outBytesTotal": 2000, "clientVersion": "v2.0.3" }
            },
            "total": { "inBytesTotal": 5000, "outBytesTotal": 6000 }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/stats/folder"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "docs": { "lastScan": "2024-05-01T10:00:00Z", "lastFile": { "at": "2024-05-01T09:59:00Z", "filename": "a.txt", "deleted": false } }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/stats/device"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "REMOTE": { "lastSeen": "2024-05-01T09:58:00Z" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/db/status"))
        .and(query_param("folder", "docs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "idle", "stateChanged": "2024-05-01T10:00:00Z", "globalBytes": 1000, "localBytes": 1000, "needBytes": 0, "pullErrors": 0, "ignorePatterns": true
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/db/completion"))
        .and(query_param("folder", "docs"))
        .and(query_param("device", "REMOTE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "completion": 50.0, "globalBytes": 1000, "needBytes": 500, "needItems": 2, "needDeletes": 0
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/db/ignores"))
        .and(query_param("folder", "docs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ignore": ["*.tmp"], "expanded": ["*.tmp"] })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/db/ignores"))
        .and(query_param("folder", "docs"))
        .and(body_json(json!({ "ignore": ["*.tmp", "secret"] })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/system/error/clear"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/system/restart"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/system/shutdown"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/db/override"))
        .and(query_param("folder", "docs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/db/revert"))
        .and(query_param("folder", "docs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/debug/support"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"PK\x03\x04zip".to_vec()))
        .expect(1)
        .mount(&server)
        .await;

    let version = client.system_version().await.unwrap();
    assert_eq!(version.version, "v2.0.3");
    assert!(version.long_version.contains("Gold Grasshopper"));

    let connections = client.system_connections().await.unwrap();
    assert_eq!(connections.total.in_bytes_total, 5000);
    let remote = &connections.connections["REMOTE"];
    assert!(remote.connected);
    assert_eq!(remote.connection_type, "tcp-client");
    assert_eq!(remote.client_version, "v2.0.3");
    assert!(!remote.is_local);

    let stats = client.folder_stats().await.unwrap();
    assert_eq!(stats["docs"].last_file.as_ref().unwrap().filename, "a.txt");

    let dev_stats = client.device_stats().await.unwrap();
    assert_eq!(dev_stats["REMOTE"].last_seen, "2024-05-01T09:58:00Z");

    let summary = client.db_status("docs").await.unwrap();
    assert_eq!(summary.state, "idle");
    assert_eq!(summary.global_bytes, 1000);
    assert!(summary.ignore_patterns);

    let completion = client.db_completion("docs", "REMOTE").await.unwrap().to_completion();
    assert_eq!(completion.percentage, 50.0);
    assert_eq!(completion.needed.bytes, 500);
    assert_eq!(completion.needed.items, 2);

    let ignores = client.db_ignores("docs").await.unwrap();
    assert_eq!(ignores.ignore, vec!["*.tmp".to_string()]);
    client
        .set_ignores("docs", &["*.tmp".to_string(), "secret".to_string()])
        .await
        .unwrap();

    client.clear_system_errors().await.unwrap();
    client.restart().await.unwrap();
    client.shutdown().await.unwrap();
    client.override_folder("docs").await.unwrap();
    client.revert_folder("docs").await.unwrap();

    let bundle = client.support_bundle().await.unwrap();
    assert!(bundle.starts_with(b"PK\x03\x04"));

    // Unmounted route: the client reports the 404.
    let err = client.system_log().await.unwrap_err();
    assert!(err.is_not_found());
}

/// Self-signed certificate shaped like Syncthing's `https-cert.pem`.
const TEST_CERT_PEM: &str = "-----BEGIN CERTIFICATE-----\n\
MIIDiDCCAnCgAwIBAgIUDkNtsofN8X/cX0rqJZUU/fXAqV4wDQYJKoZIhvcNAQEL\n\
BQAwSjESMBAGA1UEAwwJc3luY3RoaW5nMRIwEAYDVQQKDAlTeW5jdGhpbmcxIDAe\n\
BgNVBAsMF0F1dG9tYXRpY2FsbHkgR2VuZXJhdGVkMB4XDTI2MTIyOTE1MTAyNVoX\n\
DTM2MTIyNjE1MTAyNVowSjESMBAGA1UEAwwJc3luY3RoaW5nMRIwEAYDVQQKDAlT\n\
eW5jdGhpbmcxIDAeBgNVBAsMF0F1dG9tYXRpY2FsbHkgR2VuZXJhdGVkMIIBIjAN\n\
BgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqGQaNpKxdsnM04zBXZ7BLNiYJ6m0\n\
KD3/emeR5U25YIfXGO1/Duw3CpqLWW6ytq7dbwJXm/+pfXCqRHI68LRyEaZjZkvm\n\
8+yKjVPM31sqMIfnhYIYdzySS86Ha+2OijXoGwSv1Q0TYaGXXzyWxKf6STc4egJX\n\
DVvIoyVvUbN8z/P53aM0F3KOcGV0f1UtTsLP8MMKhixSNbB82P2q3e93YKVB5nXp\n\
nAxfHPJHWHXbK5E3vy1vOjZTfMkiMv4WnaTt6Uzn77zPl9dJbLbVoZiNfGN/Dd0v\n\
Ik+C4vZmPBHlBwMCtVfnTBYNJWrfT0C7Udy2d4+mhtifHbZKxtTERZUagQIDAQAB\n\
o2YwZDAdBgNVHQ4EFgQUEo1nGNVXolzyxjibGnuQA8eRvm8wHwYDVR0jBBgwFoAU\n\
Eo1nGNVXolzyxjibGnuQA8eRvm8wDAYDVR0TAQH/BAIwADAUBgNVHREEDTALgglz\n\
eW5jdGhpbmcwDQYJKoZIhvcNAQELBQADggEBAA51oWYG8zg5bLFnN1fE6mSjL9kR\n\
L475OLj/BDHdwWbZn8eogUPdKNLf3O+dQNlx190diTMgZS38YhwcQ/F0nu2f4Mdn\n\
Hjqpw4xv/L4y4MTlPdT+gDr2kfqMjsc+oDTsLSf7ZPp3PSrl1W7vcc/KICezp5DB\n\
c/Syk+hjnlN/gsrbUVBYSYASRyx8OI05RFX7lWNTN3fx7L5XF/r8hjMH+A/Rg055\n\
XOSQ3XK24Wxa4pESWu9PA3MU1HCIGAOFnDqJNH5i9mP0bH2ygmGUvKN1CsqEEsIQ\n\
c6LpaDBIgRUgzoihdUxxWey6s3crl15FpNdeoVyx6CTs+4MW6yov/oyGYmo=\n\
-----END CERTIFICATE-----\n";

#[test]
fn https_with_syncthing_certificate_is_accepted() {
    let dir = std::env::temp_dir().join(format!("st-core-cert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cert_path = dir.join("https-cert.pem");
    std::fs::write(&cert_path, TEST_CERT_PEM).unwrap();

    // Explicit certificate path.
    let client = SyncthingClient::new(ClientConfig {
        base_url: "https://localhost:8384".to_string(),
        api_key: "key".to_string(),
        https_cert: Some(cert_path.clone()),
        ..Default::default()
    });
    assert!(client.is_ok());

    // A broken certificate file is reported, not ignored.
    let bad_path = dir.join("bad.pem");
    std::fs::write(&bad_path, "not a certificate").unwrap();
    let err = SyncthingClient::new(ClientConfig {
        base_url: "https://localhost:8384".to_string(),
        https_cert: Some(bad_path.clone()),
        ..Default::default()
    });
    assert!(matches!(err, Err(st_core::Error::Tls(_))));

    // Without an explicit path, the certificate next to Syncthing's config.xml
    // is used.
    std::env::set_var("SYNCTHINGTRAY_SYNCTHING_CONFIG_DIR", &dir);
    let client = SyncthingClient::new(ClientConfig {
        base_url: "https://127.0.0.1:8384".to_string(),
        ..Default::default()
    });
    std::env::remove_var("SYNCTHINGTRAY_SYNCTHING_CONFIG_DIR");
    assert!(client.is_ok());

    // A remote GUI address keeps the normal certificate check: the
    // self-signed certificate file is not loaded, nor even read.
    let remote = SyncthingClient::new(ClientConfig {
        base_url: "https://syncthing.example.com:8384".to_string(),
        api_key: "key".to_string(),
        https_cert: Some(bad_path.clone()),
        ..Default::default()
    });
    assert!(remote.is_ok());
    std::env::set_var("SYNCTHINGTRAY_SYNCTHING_CONFIG_DIR", &dir);
    let remote = SyncthingClient::new(ClientConfig {
        base_url: "https://syncthing.example.com:8384".to_string(),
        https_cert: None,
        ..Default::default()
    });
    std::env::remove_var("SYNCTHINGTRAY_SYNCTHING_CONFIG_DIR");
    assert!(remote.is_ok());

    let _ = std::fs::remove_dir_all(&dir);
}

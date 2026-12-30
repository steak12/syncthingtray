# Syncthing Tray (Rust)

Rust rewrite of [Syncthing Tray](https://github.com/Martchus/syncthingtray) with a
modern UI for Windows, Linux and Android.

This project is a fork of `steak12/syncthingtray`. Syncthing Tray was created by
Martchus; all credits for the original design, the Qt/C++ implementation and the
Android application go to him and the other contributors of the original project.

## License

GNU General Public License v2.0 or later, same as the original Syncthing Tray.
See the `LICENSE` file in the repository root.

## Layout

```
syncthingtray-rs/
  Cargo.toml            workspace
  crates/
    st-core/            REST client, state model, events, settings, launcher,
                        autostart, notifications (no UI dependency)
    st-ui/              shared egui screens: main interface, wizard, settings,
                        background session (REST + long polling events)
    st-desktop/         desktop window (eframe): window, runtime and actions
```

The `st-android` crate is added in step 5.

## Status

| Step | Content                                                   | State      |
| ---- | --------------------------------------------------------- | ---------- |
| 1    | `st-core`: Syncthing client, state model and desktop glue  | done       |
| 2    | Settings and first-run wizard                              | done       |
| 3    | Desktop UI (egui)                                          | done       |
| 4    | Tray icon, notifications, background loop                  | not started |
| 5    | Android UI, launcher and debug APK                         | not started |
| 6    | README, credits, licenses and final builds                 | not started |

## `st-core`

- `client`: Syncthing REST client. It detects the API layout: Syncthing v2 serves
  the routes at the root, Syncthing v1 under `/rest/`. It covers status, config,
  connections, errors, log, statistics, `db/*`, folder errors, restart/shutdown,
  support bundle and the long polling event streams (`events`, `events/disk`).
  For a local HTTPS address, the self-signed certificate of Syncthing
  (`https-cert.pem` next to `config.xml`) is accepted; a remote address keeps
  the normal certificate check.
- `model`: folders, devices, statistics, completion and statuses, mirroring the
  original `SyncthingDir`, `SyncthingDev` and `SyncthingCompletion`.
- `events`: typed parsing of the event stream.
- `state`: builds the current state from the REST answers and the events, computes
  the overall status and reports what to fetch next as `StateChange` values.
  It keeps the raw config to build pause/resume requests.
- `settings`: application settings stored as TOML.
- `syncthing_config`: reads Syncthing's `config.xml` (GUI URL, API key).
- `launcher`: starts and stops an external `syncthing` binary.
- `autostart`: autostart entry for Windows, Linux and macOS.
- `notifier`: turns state changes into user notifications.

## `st-ui` and `st-desktop`

- Main desktop interface:
  - summary bar at the top: connection state, completion, folders, connected
    devices, traffic and needed bytes; the connection error with "Réessayer"
    when offline;
  - sidebar: overview, folders, devices, journal and settings;
  - overview: quick actions (scan all, pause/resume all, refresh, web GUI),
    errors with "Effacer les erreurs", compact folders and devices, a compact
    traffic line (rates and totals), downloads and recent changes;
  - folders: status, progress, sizes, last scan, last file, shared devices,
    remote completions, item errors, and actions (scan, pause/resume, open the
    folder in the file manager);
  - devices: status, connection, version, traffic, completion and pause/resume;
  - journal: Syncthing log with levels and a refresh button. It reads both
    the numeric levels of Syncthing v1 and the text levels of Syncthing v2
    (`INFO`, `WARN`, ...), and null answers are shown as an empty log;
  - settings page made of stacked cards with label / control rows: connection
    (HTTP/HTTPS checkbox), built-in Syncthing, startup, interface (theme,
    accent swatches), notifications and the button to restart the wizard. The
    save button writes `settings.toml` and applies the autostart entry.
  - cards take the full page width; the summary bar shows the state on one row
    and fixed-width key figures below it.
- First-run wizard (four steps): welcome, connection (detect `config.xml`,
  test the connection), built-in Syncthing launcher and autostart, summary.
  "Terminer" goes back to the main interface (overview).
- Background session (`st-ui::session`): long polls the main and disk event
  streams, refreshes connections, device statistics and errors on their
  configured intervals, runs the follow-up requests reported by the state
  (folder status, completions, statistics, config) and sends snapshots to the
  window. It reconnects by itself and can be woken by "Réessayer".
- `st-desktop` owns the window and the Tokio runtime; the session, the
  connection test, the Syncthing launch and opening folders or the web GUI run
  off the UI thread.

Run it from `syncthingtray-rs/`:

```sh
cargo run -p st-desktop
```

## Build and test

```sh
cd syncthingtray-rs
cargo build
cargo test
```

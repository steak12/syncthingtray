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

- `client`: Syncthing REST client. It detects the API layout (v2 routes at the
  root, v1 under `/rest/`). It covers status, config, connections, errors, log,
  statistics, `db/*`, folder errors, restart/shutdown, support bundle and the
  long polling event streams (`events`, `events/disk`). Folders and devices are
  added, edited and removed with the `config/folders` and `config/devices`
  routes (`POST`, `PATCH`, `DELETE`), so Syncthing keeps its default fields and
  checks the answer. The log parser accepts the numeric levels of Syncthing v1
  and the text levels of Syncthing v2 (`INFO`, `WARN`, ...).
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
  - design taken from the "Course Sync" reference: pale `#f4f6fb` background,
    white rounded cards with a thin `#e6eaf2` border, soft accent `#2f6bf5`,
    pill buttons, pastel icon tiles and a 216 px left sidebar; the dark theme
    uses the same layout with dark tokens;
  - left sidebar: painted logo and "Syncthing Tray", white "Ouvrir Syncthing"
    button (web GUI), navigation pills (Vue d'ensemble, Dossiers, Appareils,
    Journal), and connection state with the Syncthing version at the bottom;
  - global header above every page: "Bonjour" / "Bonsoir" greeting with a
    subtitle on the overview, simple page titles elsewhere; round buttons for
    pause/resume, settings (gear) and an avatar with the initials of this
    device, which opens the device ID window (ID of this device, QR code, copy
    and close buttons, Escape also closes it, like the Syncthing web
    interface); the page action ("Ajouter un dossier", "Ajouter un appareil")
    sits at the right of the title on the list pages;
  - overview: two columns when the window is at least 660 px wide, stacked
    otherwise. Left: main status card ("À jour", "Synchronisation en cours",
    …) with completion, traffic (reçu / envoyé) and bytes still to receive,
    the folder list with progress, "Tout analyser" and "Voir tout"; downloads
    in progress; "Actions rapides" (scan all, pause/resume all, refresh, web
    GUI). Right: "Appareils" and "Changements récents". Errors with "Effacer
    les erreurs" stay at the top; when offline the status card shows the
    connection error with "Réessayer";
  - folders: one white card with a row per folder: pause switch on the left
    (like the course switches of the reference design), name, path, status and
    type tags, progress, sizes, last scan, last file, shared devices, remote
    completions, item errors, and a "Modifier" button on the right; the
    right-click menu stays available on the whole row. A rounded search
    field above the list filters folders by name, ID or path. "Ajouter un dossier"
    opens a large modal
    window (generated share ID, label, path, type and devices to share with)
    over a darkened interface. The window takes most of the available width and
    shows the sharing checkboxes in two columns to avoid scrolling. Escape acts
    like "Annuler": it cancels the open deletion or creation confirmation
    first, otherwise it closes the window. The modal stays open until the user
    saves, cancels or deletes. The folder ID is the share ID and is generated
    automatically; the user does not type it. The path must be a full path; a
    leading `~` is replaced by the home directory of the user (for example
    `~/Sync/Test` becomes `C:\Users\<user>\Sync\Test` on Windows) and a relative
    path or forbidden characters (`< > " | ? *`) are refused with a message.
    If the folder does not exist on disk yet, the window asks before creating
    it ("Créer et enregistrer"); nothing is created on disk directly. The
    editor also deletes a folder after a confirmation; files on disk are kept;
  - devices: one white card with a row per device: pause switch on the left
    (the current device shows a device tile instead), name, ID, status tag,
    connection, version and traffic, completion, and "Modifier" on the right.
    A rounded search field above the list filters devices by name, ID or address.
    "Ajouter un appareil" opens a modal window (device ID, name,
    addresses and folders to share with) over a darkened interface; the ID is
    the ID of the other device, obtained when the two devices are paired, and
    Escape acts like "Annuler". It also deletes a device after a confirmation;
    the device is removed from all shares first;
  - right-click menus on folders and devices (overview, folders and devices
    pages): scan, pause/resume, open folder, edit, delete, open the web GUI and
    copy the name, ID, path or address. Log lines have copy actions too;
  - journal: one white card with a row per log line: a pill with the time, a
    level tag (INFO, AVERT., ERREUR), the logger name and the message, with
    "Copier tout" and "Actualiser" at the top. It
    reads both the numeric levels of Syncthing v1 and the text levels of
    Syncthing v2 (`INFO`, `WARN`, ...), and null answers are shown as an empty
    log. Times are shown in the time zone of the user;
  - settings page (gear button in the header): every setting is on one
    scrolling page. Shortcut pills at the top ("Connexion", "Syncthing
    intégré", "Démarrage", "Apparence", "Notifications", "Assistant")
    scroll the page to the matching section and follow the section at the top
    of the view. Section captions sit above white cards with the label and its
    explanation on the left and the control on the right: connection (address,
    HTTPS switch, API key with its "Afficher / Masquer" button beside the
    field), built-in Syncthing, startup, interface (a three-segment theme
    selector "Système / Clair / Sombre" and accent swatches), notifications
    and the button to restart the wizard. The
    fields edit a buffer: typing never restarts the session or tries a
    connection. There is no "Enregistrer" button: appearance, notification,
    launcher and startup changes are written to `settings.toml` at once;
    connection changes (address, API key, username, password) are written when
    the field loses focus, when the user clicks "Tester la connexion", or when
    the user leaves the settings page; the session then restarts once with
    the new connection. The autostart entry follows the startup setting;
  - about page ("À propos" in the sidebar): logo, version, licence
    GPL-2.0-or-later, links to the GitHub repository, the bug tracker, the
    Syncthing site and the original project, and a button to copy the version;
  - text can be selected with the mouse and copied with Ctrl+C; the right-click
    menus of the pages also provide "Copier" actions;
  - cards take the full page width of the page area; the first-run wizard
    keeps its own layout but uses the same theme.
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

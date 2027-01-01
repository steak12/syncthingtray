//! Drawing of the main desktop interface: summary bar, quick actions and the
//! pages (overview, folders, devices, journal).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Timelike, Utc};
use egui::{Color32, CornerRadius, Frame, Margin, RichText};
use st_core::client::LogEntry;
use st_core::model::{Completion, DownloadItem, FileChange};
use st_core::{
    compute_percentage, format_rate, format_size, parse_time, Dev, DevStatus, Dir, DirStatus,
    DirType, OverallStatus, SystemError,
};

use crate::app::{form_row, form_text, hint, Action, Page};
use crate::icons::{self, Icon};
use crate::session::{Command, DeviceDraft, FolderDraft, SessionSnapshot};
use crate::theme;

/// Vertical gap between two cards of a page.
const CARD_GAP: f32 = 12.0;

// ---------------------------------------------------------------------------
// Inline editors and management state
// ---------------------------------------------------------------------------

/// Inline editor of one folder (new or existing).
#[derive(Debug, Clone)]
pub struct FolderEditor {
    /// ID of the folder when editing; `None` when adding a folder.
    pub original_id: Option<String>,
    pub id: String,
    pub label: String,
    pub path: String,
    pub dir_type: DirType,
    /// IDs of the remote devices that share this folder.
    pub shared_devices: BTreeSet<String>,
    /// True while a save or delete request waits for Syncthing.
    pub saving: bool,
    /// Local validation message shown in the editor.
    pub error: Option<String>,
    /// True when the delete confirmation is shown.
    pub confirm_delete: bool,
    /// Full path that does not exist yet: the user must confirm its creation.
    pub pending_create: Option<String>,
}

impl FolderEditor {
    /// New folder: the ID is the share ID, generated automatically like the
    /// Syncthing web interface does, so the user never has to invent one.
    pub fn new() -> Self {
        Self {
            original_id: None,
            id: generate_folder_id(),
            label: String::new(),
            path: String::new(),
            dir_type: DirType::SendReceive,
            shared_devices: BTreeSet::new(),
            saving: false,
            error: None,
            confirm_delete: false,
            pending_create: None,
        }
    }

    pub fn from_dir(dir: &Dir) -> Self {
        Self {
            original_id: Some(dir.id.clone()),
            id: dir.id.clone(),
            label: dir.label.clone(),
            path: dir.path.clone(),
            dir_type: dir.dir_type,
            shared_devices: dir.device_ids.iter().cloned().collect(),
            saving: false,
            error: None,
            confirm_delete: false,
            pending_create: None,
        }
    }

    fn draft(&self, path: String) -> FolderDraft {
        FolderDraft {
            original_id: self.original_id.clone(),
            id: self.id.trim().to_string(),
            label: self.label.trim().to_string(),
            path,
            dir_type: self.dir_type.api_value().to_string(),
            shared_devices: self.shared_devices.iter().cloned().collect(),
        }
    }
}

/// Inline editor of one device (new or existing).
#[derive(Debug, Clone)]
pub struct DeviceEditor {
    pub original_id: Option<String>,
    pub id: String,
    pub name: String,
    /// Comma separated addresses, for example `dynamic` or `host:port`.
    pub addresses: String,
    /// IDs of the folders shared with this device.
    pub shared_folders: BTreeSet<String>,
    pub saving: bool,
    pub error: Option<String>,
    pub confirm_delete: bool,
}

impl DeviceEditor {
    pub fn new() -> Self {
        Self {
            original_id: None,
            id: String::new(),
            name: String::new(),
            addresses: "dynamic".to_string(),
            shared_folders: BTreeSet::new(),
            saving: false,
            error: None,
            confirm_delete: false,
        }
    }

    pub fn from_dev(dev: &Dev, dirs: &[Dir]) -> Self {
        let shared_folders = dirs
            .iter()
            .filter(|dir| dir.device_ids.iter().any(|id| id == &dev.id))
            .map(|dir| dir.id.clone())
            .collect();
        Self {
            original_id: Some(dev.id.clone()),
            id: dev.id.clone(),
            name: dev.name.clone(),
            addresses: if dev.addresses.is_empty() {
                "dynamic".to_string()
            } else {
                dev.addresses.join(", ")
            },
            shared_folders,
            saving: false,
            error: None,
            confirm_delete: false,
        }
    }

    fn draft(&self) -> DeviceDraft {
        DeviceDraft {
            original_id: self.original_id.clone(),
            id: self.id.trim().to_string(),
            name: self.name.trim().to_string(),
            addresses: split_addresses(&self.addresses),
            shared_folders: self.shared_folders.iter().cloned().collect(),
        }
    }
}

fn split_addresses(text: &str) -> Vec<String> {
    text.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|address| !address.is_empty())
        .map(str::to_string)
        .collect()
}

/// State shared by the pages that manage folders and devices: the inline
/// editors and the page to open when a context menu starts an edition.
#[derive(Default)]
pub struct Management {
    pub folder_editor: Option<FolderEditor>,
    pub device_editor: Option<DeviceEditor>,
    /// True when the "Identifiant de l'appareil" window is shown.
    pub show_device_id: bool,
    /// True after the device ID was copied to the clipboard.
    pub device_id_copied: bool,
    /// Search text of the folders page (name, ID or path).
    pub folder_filter: String,
    /// Search text of the devices page (name, ID or address).
    pub device_filter: String,
    /// Page to show on the next frame.
    pub goto: Option<Page>,
}

impl Management {
    pub fn new_folder(&mut self) {
        self.device_editor = None;
        self.folder_editor = Some(FolderEditor::new());
        self.goto = Some(Page::Folders);
    }

    pub fn edit_folder(&mut self, dir: &Dir, confirm_delete: bool) {
        self.device_editor = None;
        let mut editor = FolderEditor::from_dir(dir);
        editor.confirm_delete = confirm_delete;
        self.folder_editor = Some(editor);
        self.goto = Some(Page::Folders);
    }

    pub fn new_device(&mut self) {
        self.folder_editor = None;
        self.device_editor = Some(DeviceEditor::new());
        self.goto = Some(Page::Devices);
    }

    pub fn edit_device(&mut self, dev: &Dev, dirs: &[Dir], confirm_delete: bool) {
        self.folder_editor = None;
        let mut editor = DeviceEditor::from_dev(dev, dirs);
        editor.confirm_delete = confirm_delete;
        self.device_editor = Some(editor);
        self.goto = Some(Page::Devices);
    }

    /// A command was refused: the open editor shows the reason and can be
    /// corrected and saved again.
    pub fn editor_failed(&mut self, message: &str) {
        if let Some(editor) = &mut self.folder_editor {
            editor.saving = false;
            editor.error = Some(message.to_string());
        }
        if let Some(editor) = &mut self.device_editor {
            editor.saving = false;
            editor.error = Some(message.to_string());
        }
    }

    /// Closes the open editor after a successful change.
    pub fn editor_done(&mut self) {
        self.folder_editor = None;
        self.device_editor = None;
    }
}

// ---------------------------------------------------------------------------
// Top bar
// ---------------------------------------------------------------------------

/// Header shown above every main page, in the style of the reference design:
/// the page title (or greeting on the overview) with a short status line on the
/// left, and round icon buttons on the right: pause/resume all, settings and
/// the device ID avatar. The folders and devices pages also get their "add"
/// button here. Returns `Some(Page::Settings)` when the gear was clicked.
pub fn header_ui(
    ui: &mut egui::Ui,
    page: Page,
    snapshot: Option<&SessionSnapshot>,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) -> Option<Page> {
    let mut requested = None;
    let online = snapshot.map(|s| s.connected).unwrap_or(false);
    let muted = theme::muted_text(ui);
    let (title, subtitle) = header_text(page, snapshot);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(RichText::new(title).size(26.0).strong());
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).size(13.0).color(muted));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // Avatar with the initials of this device: opens the device ID.
            if avatar_button(ui, snapshot, accent).clicked() {
                mgmt.show_device_id = true;
                mgmt.device_id_copied = false;
            }
            // Gear: the settings live behind this round button, like in the
            // reference design, instead of taking a row in the sidebar.
            if icons::round_button(ui, Icon::Settings, "Réglages", true, accent).clicked() {
                requested = Some(Page::Settings);
            }
            // Pause / resume everything, mirroring the round pause control of
            // the reference header.
            if let Some(snapshot) = snapshot {
                let can_pause = online && can_pause_all(snapshot);
                let all_paused = all_paused(snapshot);
                let tooltip = if all_paused {
                    "Tout reprendre"
                } else {
                    "Tout mettre en pause"
                };
                let icon = if all_paused { Icon::Play } else { Icon::Pause };
                if icons::round_button(ui, icon, tooltip, can_pause, accent).clicked() {
                    actions.push(Action::Session(Command::PauseAll {
                        paused: !all_paused,
                    }));
                }
            } else {
                icons::round_button(ui, Icon::Pause, "Tout mettre en pause", false, accent);
            }
            // Page action, left of the round controls.
            match page {
                Page::Folders => {
                    if theme::pill_button_sized(
                        ui,
                        "Ajouter un dossier",
                        theme::PillKind::Primary,
                        accent,
                        online,
                        164.0,
                    )
                    .clicked()
                    {
                        mgmt.new_folder();
                    }
                }
                Page::Devices => {
                    if theme::pill_button_sized(
                        ui,
                        "Ajouter un appareil",
                        theme::PillKind::Primary,
                        accent,
                        online,
                        170.0,
                    )
                    .clicked()
                    {
                        mgmt.new_device();
                    }
                }
                _ => {}
            }
        });
    });
    requested
}

/// Title and subtitle of each main page.
fn header_text(page: Page, snapshot: Option<&SessionSnapshot>) -> (String, String) {
    match page {
        Page::Overview => (
            greeting(chrono::Local::now().hour()).to_string(),
            overview_subtitle(snapshot),
        ),
        Page::Folders => (
            "Dossiers".to_string(),
            "Dossiers partagés par Syncthing.".to_string(),
        ),
        Page::Devices => (
            "Appareils".to_string(),
            "Appareils configurés dans Syncthing.".to_string(),
        ),
        Page::Journal => (
            "Journal".to_string(),
            "Derniers messages de Syncthing.".to_string(),
        ),
        Page::Settings => (
            "Réglages".to_string(),
            "Les modifications sont enregistrées automatiquement.".to_string(),
        ),
        Page::About => (
            "À propos".to_string(),
            "Version, licence et liens utiles.".to_string(),
        ),
    }
}

/// Morning / evening greeting of the overview, like the home screen of the
/// reference application.
fn greeting(hour: u32) -> &'static str {
    if (5..18).contains(&hour) {
        "Bonjour"
    } else {
        "Bonsoir"
    }
}

/// Status line under the overview greeting: state, folder count and connected
/// devices. It replaces the old summary bar.
fn overview_subtitle(snapshot: Option<&SessionSnapshot>) -> String {
    let Some(snapshot) = snapshot else {
        return "Connexion à Syncthing…".to_string();
    };
    let (label, _) = overall_label(snapshot, theme::ACCENT);
    if !snapshot.connected {
        return label.to_string();
    }
    let remotes = snapshot
        .devs
        .iter()
        .filter(|dev| dev.is_connected())
        .count();
    let dirs = snapshot.dirs.len();
    format!(
        "{label} · {dirs} dossier{} · {remotes} appareil{} connecté{}",
        if dirs > 1 { "s" } else { "" },
        if remotes > 1 { "s" } else { "" },
        if remotes > 1 { "s" } else { "" }
    )
}

/// Round button of the header with a QR code icon: opens the device ID window.
fn avatar_button(
    ui: &mut egui::Ui,
    _snapshot: Option<&SessionSnapshot>,
    accent: Color32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            accent.gamma_multiply(0.24)
        } else {
            accent.gamma_multiply(0.14)
        };
        let painter = ui.painter();
        painter.circle_filled(rect.center(), 18.0, fill);
        let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(18.0, 18.0));
        icons::paint(
            painter,
            icon_rect,
            Icon::Qr,
            theme::accent_text(accent, ui.visuals().dark_mode),
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Identifiant de l'appareil")
}

/// True when every folder and every remote device is paused.
fn all_paused(snapshot: &SessionSnapshot) -> bool {
    !snapshot.dirs.is_empty()
        && snapshot.dirs.iter().all(|dir| dir.paused)
        && snapshot
            .devs
            .iter()
            .filter(|dev| dev.status != DevStatus::ThisDevice)
            .all(|dev| dev.paused)
}

/// True when there is something to pause or resume.
fn can_pause_all(snapshot: &SessionSnapshot) -> bool {
    !snapshot.dirs.is_empty()
        || snapshot
            .devs
            .iter()
            .any(|dev| dev.status != DevStatus::ThisDevice && dev.id != snapshot.my_id)
}

pub(crate) fn overall_label(
    snapshot: &SessionSnapshot,
    accent: Color32,
) -> (&'static str, Color32) {
    if !snapshot.connected {
        return (
            match snapshot.status {
                OverallStatus::Reconnecting => "Reconnexion…",
                _ => "Déconnecté",
            },
            theme::ERROR,
        );
    }
    match snapshot.status {
        OverallStatus::Idle => ("Connecté", theme::SECONDARY),
        OverallStatus::Scanning => ("Analyse en cours", accent),
        OverallStatus::Paused => ("En pause", theme::WARNING),
        OverallStatus::Synchronizing => ("Synchronisation…", accent),
        OverallStatus::RemoteNotInSync => ("Appareil distant pas à jour", theme::WARNING),
        OverallStatus::NoRemoteConnected => ("Aucun appareil distant connecté", theme::WARNING),
        OverallStatus::Reconnecting => ("Reconnexion…", theme::ERROR),
        OverallStatus::Disconnected => ("Déconnecté", theme::ERROR),
    }
}

/// Title of a card, smaller than the page heading.
fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(18.0).strong());
}

// ---------------------------------------------------------------------------
// Overview page
// ---------------------------------------------------------------------------

pub fn overview_ui(
    ui: &mut egui::Ui,
    snapshot: Option<&SessionSnapshot>,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let Some(snapshot) = snapshot else {
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label(RichText::new("Connexion à Syncthing…").strong());
            });
        });
        return;
    };
    if !snapshot.connected {
        offline_card(ui, snapshot, accent, actions);
        if !snapshot.errors.is_empty() {
            ui.add_space(CARD_GAP);
            errors_card(ui, &snapshot.errors, false, actions);
        }
        return;
    }
    if !snapshot.errors.is_empty() {
        errors_card(ui, &snapshot.errors, true, actions);
        ui.add_space(CARD_GAP);
    }
    // Two columns when the window is wide enough, stacked otherwise.
    if let Some((left, right)) = overview_columns(ui.available_width()) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.vertical(|ui| {
                ui.set_width(left);
                ui.spacing_mut().item_spacing.y = 0.0;
                overview_left_column(ui, snapshot, accent, actions, mgmt);
            });
            ui.vertical(|ui| {
                ui.set_width(right);
                ui.spacing_mut().item_spacing.y = 0.0;
                overview_right_column(ui, snapshot, accent, actions, mgmt);
            });
        });
    } else {
        ui.spacing_mut().item_spacing.y = 0.0;
        overview_left_column(ui, snapshot, accent, actions, mgmt);
        ui.add_space(CARD_GAP);
        overview_right_column(ui, snapshot, accent, actions, mgmt);
    }
}

/// Widths of the two overview columns, or `None` when the page is too narrow
/// and the columns must be stacked. Left column about 2/3, right column 1/3.
fn overview_columns(available: f32) -> Option<(f32, f32)> {
    if available < 660.0 {
        return None;
    }
    let right = (available * 0.31).clamp(220.0, 272.0);
    let left = (available - right - 16.0).max(320.0);
    Some((left, right))
}

fn overview_left_column(
    ui: &mut egui::Ui,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    status_card(ui, snapshot, accent, actions, mgmt);
    ui.add_space(CARD_GAP);
    if !active_downloads(snapshot).is_empty() {
        downloads_card(ui, snapshot, accent);
        ui.add_space(CARD_GAP);
    }
    quick_actions_card(ui, snapshot, accent, actions);
}

fn overview_right_column(
    ui: &mut egui::Ui,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    devices_card(ui, snapshot, accent, actions, mgmt);
    ui.add_space(CARD_GAP);
    recent_changes_card(ui, snapshot, accent, mgmt);
}

/// Main card of the overview, like "Up to date" in the reference design:
/// overall state, key figures, folder list and a "Voir tout" link.
fn status_card(
    ui: &mut egui::Ui,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let muted = theme::muted_text(ui);
    theme::card(ui, |ui| {
        let (label, color, icon) = overall_display(snapshot, accent);
        ui.horizontal(|ui| {
            status_circle(ui, icon, color, 40.0);
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(label).size(20.0).strong());
                ui.label(
                    RichText::new(format!("{} · actualisé automatiquement", snapshot.url))
                        .size(12.5)
                        .color(muted),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::soft_button(ui, "Tout analyser", accent, !snapshot.dirs.is_empty())
                    .clicked()
                {
                    for dir in &snapshot.dirs {
                        actions.push(Action::Session(Command::Rescan {
                            folder: dir.id.clone(),
                        }));
                    }
                }
            });
        });
        ui.add_space(10.0);
        ui.label(
            RichText::new(overview_stats(snapshot))
                .size(12.5)
                .color(muted),
        );
        if snapshot.dirs.is_empty() {
            row_divider(ui);
            ui.label(RichText::new("Aucun dossier configuré dans Syncthing.").color(muted));
            return;
        }
        row_divider(ui);
        for (index, dir) in snapshot.dirs.iter().enumerate() {
            overview_folder_row(ui, index, dir, snapshot, accent, actions, mgmt);
            if index + 1 < snapshot.dirs.len() {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);
            }
        }
        row_divider(ui);
        ui.horizontal(|ui| {
            if theme::tonal_button(ui, "Voir tout", accent, true).clicked() {
                mgmt.goto = Some(Page::Folders);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} dossier{}",
                        snapshot.dirs.len(),
                        if snapshot.dirs.len() > 1 { "s" } else { "" }
                    ))
                    .size(12.5)
                    .color(muted),
                );
            });
        });
    });
}

/// State shown at the top of the overview card: title, color and icon.
fn overall_display(snapshot: &SessionSnapshot, accent: Color32) -> (&'static str, Color32, Icon) {
    if !snapshot.connected {
        return match snapshot.status {
            OverallStatus::Reconnecting => ("Reconnexion…", theme::WARNING, Icon::Refresh),
            _ => ("Déconnecté", theme::ERROR, Icon::Alert),
        };
    }
    match snapshot.status {
        OverallStatus::Idle => ("À jour", theme::SECONDARY, Icon::Check),
        OverallStatus::Scanning => ("Analyse en cours", accent, Icon::Refresh),
        OverallStatus::Paused => ("En pause", theme::WARNING, Icon::Pause),
        OverallStatus::Synchronizing => ("Synchronisation en cours", accent, Icon::Refresh),
        OverallStatus::RemoteNotInSync => {
            ("Appareil distant pas à jour", theme::WARNING, Icon::Alert)
        }
        OverallStatus::NoRemoteConnected => (
            "Aucun appareil distant connecté",
            theme::WARNING,
            Icon::Alert,
        ),
        OverallStatus::Reconnecting => ("Reconnexion…", theme::WARNING, Icon::Refresh),
        OverallStatus::Disconnected => ("Déconnecté", theme::ERROR, Icon::Alert),
    }
}

/// One compact line with the key figures of the old summary bar: completion,
/// traffic and bytes still to receive.
fn overview_stats(snapshot: &SessionSnapshot) -> String {
    let needed: u64 = snapshot.dirs.iter().map(|dir| dir.needed_stats.bytes).sum();
    let global: u64 = snapshot.dirs.iter().map(|dir| dir.global_stats.bytes).sum();
    let completion = compute_percentage(global, needed);
    format!(
        "{completion} % complété · reçu {} · envoyé {} · {} à recevoir",
        format_rate(snapshot.incoming_rate_bps),
        format_rate(snapshot.outgoing_rate_bps),
        format_size(needed)
    )
}

/// Soft colored circle with a centered line icon (status of the overview).
fn status_circle(ui: &mut egui::Ui, icon: Icon, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.circle_filled(rect.center(), size / 2.0, color.gamma_multiply(0.15));
        let inner = size * 0.5;
        let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(inner, inner));
        icons::paint(painter, icon_rect, icon, color);
    }
}

fn folder_progress(dir: &Dir) -> f32 {
    match dir.status {
        DirStatus::Scanning if dir.scanning_percentage > 0 => {
            dir.scanning_percentage as f32 / 100.0
        }
        _ => (dir.completion_percentage() as f32 / 100.0).clamp(0.0, 1.0),
    }
}

/// One folder of the overview list: pastel icon, name, type tag and size,
/// status marker on the right. A right-click opens the usual folder menu.
fn overview_folder_row(
    ui: &mut egui::Ui,
    index: usize,
    dir: &Dir,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted_text(ui);
    let (fg, bg) = Tone::cycle(index).colors(accent, dark);
    let row_id = ui.make_persistent_id(("overview_folder", &dir.id));
    ui.push_id(row_id, |ui| {
        let response = Frame::new()
            .inner_margin(Margin::symmetric(2, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    icons::icon_tile(ui, Icon::Folder, fg, bg, 36.0);
                    ui.add_space(2.0);
                    let text_width = (ui.available_width() - 86.0).max(120.0);
                    ui.vertical(|ui| {
                        ui.set_width(text_width);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(
                            egui::Label::new(RichText::new(dir.display_name()).size(14.5).strong())
                                .truncate(),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            type_tag(ui, dir.dir_type, accent);
                            let mut info = format_size(dir.global_stats.bytes);
                            if !dir.needed_stats.is_null() {
                                info.push_str(&format!(
                                    " · à recevoir {}",
                                    format_size(dir.needed_stats.bytes)
                                ));
                            }
                            if dir.pull_error_count > 0 {
                                info.push_str(&format!(" · {} erreur(s)", dir.pull_error_count));
                            }
                            ui.label(RichText::new(info).size(12.0).color(muted));
                        });
                        if !dir.needed_stats.is_null()
                            || matches!(dir.status, DirStatus::Synchronizing | DirStatus::Scanning)
                        {
                            ui.add_space(5.0);
                            progress_bar(ui, folder_progress(dir), accent);
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        folder_marker(ui, dir, accent);
                    });
                });
            });
        response.response.container_context_menu(|ui| {
            folder_context_menu(ui, dir, snapshot, actions, mgmt);
        });
    });
}

/// Right side of an overview folder row: a green check when the folder is up
/// to date, a soft colored pill otherwise.
fn folder_marker(ui: &mut egui::Ui, dir: &Dir, accent: Color32) {
    if dir.paused {
        badge(ui, "En pause", theme::WARNING);
        return;
    }
    if dir.is_unshared() {
        badge(ui, "Non partagé", theme::WARNING);
        return;
    }
    match dir.status {
        DirStatus::Unknown => {
            badge(ui, "Inconnu", Color32::GRAY);
        }
        DirStatus::Idle => {
            let local_change = matches!(
                dir.dir_type,
                DirType::ReceiveOnly | DirType::ReceiveEncrypted
            ) && dir.receive_only_stats.total > 0;
            if local_change {
                badge(ui, "À vérifier", theme::WARNING);
            } else {
                status_circle(ui, Icon::Check, theme::SECONDARY, 22.0);
            }
        }
        DirStatus::OutOfSync => {
            badge(ui, "Pas à jour", theme::ERROR);
        }
        DirStatus::Scanning => {
            if dir.scanning_percentage > 0 {
                badge(ui, &format!("{} %", dir.scanning_percentage), accent);
            } else {
                badge(ui, "Analyse", accent);
            }
        }
        DirStatus::Synchronizing => {
            if dir.needed_stats.bytes > 0 {
                badge(ui, &format!("{} %", dir.completion_percentage()), accent);
            } else {
                badge(ui, "Sync", accent);
            }
        }
        DirStatus::WaitingToScan
        | DirStatus::WaitingToSync
        | DirStatus::PreparingToSync
        | DirStatus::Cleaning
        | DirStatus::WaitingToClean => {
            badge(ui, "En attente", accent);
        }
    }
}

/// Pale pill with an icon or a short type label, like the course tags of the
/// reference design.
fn tag(ui: &mut egui::Ui, text: &str, color: Color32) {
    let dark = ui.visuals().dark_mode;
    Frame::new()
        .fill(color.gamma_multiply(if dark { 0.24 } else { 0.13 }))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(11.0)
                    .color(theme::accent_text(color, dark))
                    .strong(),
            );
        });
}

fn type_tag(ui: &mut egui::Ui, dir_type: DirType, accent: Color32) {
    let color = match dir_type {
        DirType::SendReceive => accent,
        DirType::SendOnly => theme::VIOLET,
        DirType::ReceiveOnly => theme::WARNING,
        DirType::ReceiveEncrypted => theme::ROSE,
        DirType::Unknown => Color32::GRAY,
    };
    tag(ui, dir_type_label(dir_type), color);
}

/// Card shown instead of the overview when Syncthing cannot be reached.
fn offline_card(
    ui: &mut egui::Ui,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
) {
    let muted = theme::muted_text(ui);
    let dark = ui.visuals().dark_mode;
    theme::card(ui, |ui| {
        let reconnecting = matches!(snapshot.status, OverallStatus::Reconnecting);
        let (title, icon, color) = if reconnecting {
            ("Reconnexion à Syncthing…", Icon::Refresh, theme::WARNING)
        } else {
            ("Syncthing n'est pas connecté", Icon::Alert, theme::ERROR)
        };
        ui.horizontal(|ui| {
            status_circle(ui, icon, color, 40.0);
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).size(20.0).strong());
                ui.label(RichText::new(&snapshot.url).size(12.5).color(muted));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::soft_button(ui, "Réessayer", accent, true).clicked() {
                    // Starts the built-in Syncthing again when it is enabled,
                    // then reconnects (done by the application shell).
                    actions.push(Action::Retry);
                }
            });
        });
        if let Some(error) = &snapshot.error {
            ui.add_space(12.0);
            Frame::new()
                .fill(theme::ERROR.gamma_multiply(if dark { 0.24 } else { 0.10 }))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let color = if dark {
                        theme::mix(theme::ERROR, Color32::WHITE, 0.30)
                    } else {
                        theme::ERROR
                    };
                    ui.label(RichText::new(error).size(13.0).color(color));
                });
        }
        ui.add_space(10.0);
        ui.label(
            RichText::new(
                "Les dossiers et les actions seront de retour dès que Syncthing répondra.",
            )
            .size(12.5)
            .color(muted),
        );
    });
}

/// "Actions rapides" card: pastel tool tiles like the bottom card of the
/// reference home screen. Each tile keeps one of the old quick actions.
fn quick_actions_card(
    ui: &mut egui::Ui,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
) {
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted_text(ui);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            icons::icon_tile(
                ui,
                Icon::Sparkle,
                theme::VIOLET,
                theme::VIOLET.gamma_multiply(if dark { 0.24 } else { 0.13 }),
                36.0,
            );
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new("Actions rapides").size(16.0).strong());
                ui.label(
                    RichText::new("Analyser, mettre en pause ou ouvrir l'interface web.")
                        .size(12.5)
                        .color(muted),
                );
            });
        });
        ui.add_space(12.0);
        let online = snapshot.connected;
        let paused = all_paused(snapshot);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            if action_tile(
                ui,
                Icon::Folder,
                "Tout analyser",
                accent,
                online && !snapshot.dirs.is_empty(),
            )
            .clicked()
            {
                for dir in &snapshot.dirs {
                    actions.push(Action::Session(Command::Rescan {
                        folder: dir.id.clone(),
                    }));
                }
            }
            let (pause_icon, pause_label) = if paused {
                (Icon::Play, "Reprendre")
            } else {
                (Icon::Pause, "Pause")
            };
            if action_tile(
                ui,
                pause_icon,
                pause_label,
                accent,
                online && can_pause_all(snapshot),
            )
            .clicked()
            {
                actions.push(Action::Session(Command::PauseAll { paused: !paused }));
            }
            if action_tile(ui, Icon::Refresh, "Actualiser", accent, online).clicked() {
                actions.push(Action::Session(Command::Refresh));
            }
            if action_tile(ui, Icon::Globe, "Interface web", accent, true).clicked() {
                actions.push(Action::OpenWebGui(snapshot.url.clone()));
            }
        });
    });
}

/// Rounded soft tile with an icon above a short label.
fn action_tile(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    let size = egui::vec2(92.0, 66.0);
    let (rect, response) = ui.allocate_exact_size(
        size,
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    if ui.is_rect_visible(rect) {
        let soft = theme::soft_fill(ui);
        let fill = if !enabled {
            soft.gamma_multiply(0.55)
        } else if response.is_pointer_button_down_on() {
            accent.gamma_multiply(0.20)
        } else if response.hovered() {
            accent.gamma_multiply(0.10)
        } else {
            soft
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(14), fill);
        if enabled && response.hovered() {
            painter.rect_stroke(
                rect,
                CornerRadius::same(14),
                egui::Stroke::new(1.0, accent.gamma_multiply(0.35)),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if enabled {
            ui.visuals().text_color()
        } else {
            theme::muted_text(ui)
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 24.0),
            egui::vec2(20.0, 20.0),
        );
        icons::paint(painter, icon_rect, icon, if enabled { accent } else { fg });
        painter.text(
            egui::pos2(rect.center().x, rect.bottom() - 14.0),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(11.5),
            fg,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn errors_card(ui: &mut egui::Ui, errors: &[SystemError], online: bool, actions: &mut Vec<Action>) {
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted_text(ui);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            icons::icon_tile(
                ui,
                Icon::Alert,
                theme::ERROR,
                theme::ERROR.gamma_multiply(if dark { 0.24 } else { 0.12 }),
                34.0,
            );
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(format!("Erreurs ({})", errors.len()))
                        .size(16.0)
                        .strong(),
                );
                ui.label(
                    RichText::new("Derniers incidents signalés par Syncthing.")
                        .size(12.5)
                        .color(muted),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(online, egui::Button::new("Effacer les erreurs"))
                    .clicked()
                {
                    actions.push(Action::Session(Command::ClearErrors));
                }
            });
        });
        row_divider(ui);
        let error_color = if dark {
            theme::mix(theme::ERROR, Color32::WHITE, 0.30)
        } else {
            theme::ERROR
        };
        for error in errors.iter().rev().take(20) {
            ui.horizontal_top(|ui| {
                time_pill(ui, &short_time(error.when));
                ui.label(RichText::new(&error.message).size(13.5).color(error_color));
            });
            ui.add_space(6.0);
        }
    });
}

/// One device of the right-hand "Appareils" card, styled like the
/// announcements list of the reference home screen.
fn overview_device_row(
    ui: &mut egui::Ui,
    index: usize,
    dev: &Dev,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted_text(ui);
    let (fg, bg) = Tone::cycle(index + 1).colors(accent, dark);
    let row_id = ui.make_persistent_id(("overview_device", &dev.id));
    ui.push_id(row_id, |ui| {
        let response = Frame::new()
            .inner_margin(Margin::symmetric(2, 2))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    icons::icon_tile(ui, Icon::Devices, fg, bg, 34.0);
                    ui.add_space(2.0);
                    let text_width = (ui.available_width() - 4.0).max(100.0);
                    ui.vertical(|ui| {
                        ui.set_width(text_width);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(
                            egui::Label::new(RichText::new(dev.display_name()).size(13.5).strong())
                                .truncate(),
                        );
                        let own = dev.status == DevStatus::ThisDevice || dev.id == snapshot.my_id;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            let color = dev_status_color(dev, accent);
                            tag(ui, &dev_status_label(dev), color);
                            let detail = if own {
                                format!("ID {}", short_id(&dev.id))
                            } else if dev.is_connected() {
                                if dev.connection_address.is_empty() {
                                    short_id(&dev.id)
                                } else {
                                    dev.connection_address.clone()
                                }
                            } else {
                                format!("vu {}", relative_time(dev.last_seen))
                            };
                            ui.label(RichText::new(detail).size(11.5).color(muted));
                        });
                        if dev.is_connected() && !dev.overall_completion.needed.is_null() {
                            ui.add_space(5.0);
                            progress_bar(
                                ui,
                                dev.overall_completion.percentage as f32 / 100.0,
                                accent,
                            );
                        }
                    });
                });
            });
        response.response.container_context_menu(|ui| {
            device_context_menu(ui, dev, snapshot, actions, mgmt);
        });
    });
}

/// Right-hand "Appareils" card: up to four devices, then a "Voir tous" link.
fn devices_card(
    ui: &mut egui::Ui,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let muted = theme::muted_text(ui);
    theme::card(ui, |ui| {
        section_title(ui, "Appareils");
        ui.add_space(10.0);
        if snapshot.devs.is_empty() {
            ui.label(
                RichText::new("Aucun appareil configuré.")
                    .size(13.0)
                    .color(muted),
            );
            return;
        }
        let shown = snapshot.devs.len().min(4);
        for (index, dev) in snapshot.devs.iter().take(shown).enumerate() {
            overview_device_row(ui, index, dev, snapshot, accent, actions, mgmt);
            if index + 1 < shown {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);
            }
        }
        row_divider(ui);
        ui.horizontal(|ui| {
            if theme::tonal_button(ui, "Voir tous", accent, true).clicked() {
                mgmt.goto = Some(Page::Devices);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} appareil{}",
                        snapshot.devs.len(),
                        if snapshot.devs.len() > 1 { "s" } else { "" }
                    ))
                    .size(12.5)
                    .color(muted),
                );
            });
        });
    });
}

/// Right-hand "Changements récents" card: the last five file changes with a
/// pastel file icon, folder tag and time, then a link to the journal.
fn recent_changes_card(
    ui: &mut egui::Ui,
    snapshot: &SessionSnapshot,
    accent: Color32,
    mgmt: &mut Management,
) {
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted_text(ui);
    theme::card(ui, |ui| {
        section_title(ui, "Changements récents");
        ui.add_space(10.0);
        let mut changes: Vec<(&str, &FileChange)> = snapshot
            .dirs
            .iter()
            .flat_map(|dir| {
                dir.recent_changes
                    .iter()
                    .map(move |change| (dir.display_name(), change))
            })
            .collect();
        changes.sort_by_key(|(_, change)| std::cmp::Reverse(change.time));
        if changes.is_empty() {
            ui.label(
                RichText::new("Aucun changement récent.")
                    .size(13.0)
                    .color(muted),
            );
        } else {
            let shown = changes.len().min(5);
            for (index, (folder, change)) in changes.iter().take(shown).enumerate() {
                let tone = match change.action.as_str() {
                    "added" => Tone::Green,
                    "deleted" => Tone::Rose,
                    _ => Tone::Blue,
                };
                let (fg, bg) = tone.colors(accent, dark);
                ui.push_id(("recent_change", index, &change.path), |ui| {
                    ui.horizontal_top(|ui| {
                        icons::icon_tile(ui, Icon::File, fg, bg, 32.0);
                        ui.add_space(2.0);
                        let text_width = (ui.available_width() - 4.0).max(100.0);
                        ui.vertical(|ui| {
                            ui.set_width(text_width);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(change_file_name(&change.path))
                                        .size(13.0)
                                        .strong(),
                                )
                                .truncate(),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                                tag(ui, &short_text(folder, 16), accent);
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        action_label(&change.action),
                                        short_time(change.time)
                                    ))
                                    .size(11.5)
                                    .color(muted),
                                );
                            });
                        });
                    });
                });
                if index + 1 < shown {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(8.0);
                }
            }
        }
        row_divider(ui);
        if theme::tonal_button(ui, "Ouvrir le journal", accent, true).clicked() {
            mgmt.goto = Some(Page::Journal);
        }
    });
}

// ---------------------------------------------------------------------------
// Folders page
// ---------------------------------------------------------------------------

pub fn folders_ui(
    ui: &mut egui::Ui,
    snapshot: Option<&SessionSnapshot>,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let muted = theme::muted_text(ui);
    let Some(snapshot) = snapshot else {
        placeholder_card(
            ui,
            Icon::Folder,
            "En attente de Syncthing…",
            "Les dossiers apparaîtront dès que la connexion sera établie.",
            accent,
            None,
            actions,
        );
        return;
    };
    if !snapshot.connected {
        placeholder_card(
            ui,
            Icon::Folder,
            "Syncthing n'est pas connecté",
            "Les dossiers apparaîtront dès que la connexion reviendra.",
            accent,
            Some("Réessayer"),
            actions,
        );
        return;
    }
    ui.label(
        RichText::new(
            "Cette liste reflète la configuration de Syncthing. Clic droit sur un dossier pour l'analyser, l'ouvrir, le modifier ou le supprimer.",
        )
        .size(13.0)
        .color(muted),
    );
    ui.add_space(14.0);
    if snapshot.dirs.is_empty() {
        theme::card(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                icons::icon_tile(
                    ui,
                    Icon::Folder,
                    accent,
                    accent.gamma_multiply(if ui.visuals().dark_mode { 0.24 } else { 0.13 }),
                    44.0,
                );
                ui.add_space(4.0);
                ui.label(RichText::new("Aucun dossier").size(17.0).strong());
                ui.label(
                    RichText::new(
                        "Aucun dossier configuré dans Syncthing. Utilise « Ajouter un dossier ».",
                    )
                    .size(13.0)
                    .color(muted),
                );
                ui.add_space(4.0);
                if theme::tonal_button(ui, "Ajouter un dossier", accent, true).clicked() {
                    mgmt.new_folder();
                }
                ui.add_space(8.0);
            });
        });
        return;
    }
    search_field(
        ui,
        &mut mgmt.folder_filter,
        "Rechercher un dossier (nom, ID, chemin)…",
        accent,
    );
    ui.add_space(12.0);
    let query = mgmt.folder_filter.trim().to_string();
    let dirs: Vec<&Dir> = snapshot
        .dirs
        .iter()
        .filter(|dir| folder_matches(dir, &query))
        .collect();
    if dirs.is_empty() {
        theme::card(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("Aucun résultat").size(17.0).strong());
                ui.label(
                    RichText::new(format!("Aucun dossier ne correspond à « {query} »."))
                        .size(13.0)
                        .color(muted),
                );
                ui.add_space(4.0);
                if theme::tonal_button(ui, "Effacer la recherche", accent, true).clicked() {
                    mgmt.folder_filter.clear();
                }
                ui.add_space(6.0);
            });
        });
        return;
    }
    // One big white card with the folders as rows separated by thin lines,
    // like the courses list of the reference design.
    theme::card(ui, |ui| {
        for (index, dir) in dirs.iter().enumerate() {
            folder_list_row(ui, index, dir, snapshot, accent, actions, mgmt);
            if index + 1 < dirs.len() {
                row_divider(ui);
            }
        }
    });
}

/// Rounded search field with a magnifier icon and a clear icon when it has
/// text. Used at the top of the folders and devices pages.
fn search_field(ui: &mut egui::Ui, value: &mut String, placeholder: &str, accent: Color32) {
    let border = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let input = ui.visuals().extreme_bg_color;
    let muted = theme::muted_text(ui);
    egui::Frame::new()
        .fill(input)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(egui::CornerRadius::same(theme::BUTTON_RADIUS))
        .inner_margin(egui::Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                icons::icon(ui, Icon::Search, 16.0, muted);
                let clear_width = if value.is_empty() { 0.0 } else { 26.0 };
                let width = (ui.available_width() - clear_width).max(60.0);
                ui.add(
                    egui::TextEdit::singleline(value)
                        .frame(egui::Frame::NONE)
                        .hint_text(placeholder)
                        .desired_width(width),
                );
                if !value.is_empty() {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                    if ui.is_rect_visible(rect) {
                        let color = if response.hovered() { accent } else { muted };
                        icons::paint(ui.painter(), rect, Icon::Close, color);
                    }
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Effacer la recherche")
                        .clicked()
                    {
                        value.clear();
                    }
                }
            });
        });
}

/// True when the folder matches the search text (name, ID or path).
pub(crate) fn folder_matches(dir: &Dir, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    dir.display_name().to_lowercase().contains(&query)
        || dir.id.to_lowercase().contains(&query)
        || dir.path.to_lowercase().contains(&query)
}

/// True when the device matches the search text (name, ID or address).
pub(crate) fn device_matches(dev: &Dev, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    dev.display_name().to_lowercase().contains(&query)
        || dev.id.to_lowercase().contains(&query)
        || dev.connection_address.to_lowercase().contains(&query)
        || dev
            .addresses
            .iter()
            .any(|address| address.to_lowercase().contains(&query))
}

/// Placeholder card shown while Syncthing is not available on the folders
/// and devices pages.
fn placeholder_card(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    text: &str,
    accent: Color32,
    action: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted_text(ui);
    theme::card(ui, |ui| {
        ui.horizontal_top(|ui| {
            icons::icon_tile(
                ui,
                icon,
                accent,
                accent.gamma_multiply(if dark { 0.24 } else { 0.13 }),
                38.0,
            );
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).size(16.0).strong());
                ui.label(RichText::new(text).size(13.0).color(muted));
            });
            if let Some(label) = action {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::soft_button(ui, label, accent, true).clicked() {
                        actions.push(Action::Session(Command::Refresh));
                    }
                });
            }
        });
    });
}

/// One folder row of the folders page: pause switch on the left (like the
/// course switches of the reference design), then all folder details and a
/// "Modifier" button. The right-click menu stays available on the whole row.
fn folder_list_row(
    ui: &mut egui::Ui,
    _index: usize,
    dir: &Dir,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let muted = theme::muted_text(ui);
    let dark = ui.visuals().dark_mode;
    let row_id = ui.make_persistent_id(("folder_list", &dir.id));
    ui.push_id(row_id, |ui| {
        let response = Frame::new()
            .inner_margin(Margin::symmetric(2, 2))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    let mut active = !dir.paused;
                    let toggle =
                        theme::toggle(ui, &mut active, accent, true).on_hover_text(if dir.paused {
                            "Reprendre le dossier"
                        } else {
                            "Mettre le dossier en pause"
                        });
                    if toggle.changed() {
                        actions.push(Action::Session(Command::SetFolderPaused {
                            folder: dir.id.clone(),
                            paused: !active,
                        }));
                    }
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            let title_width = (ui.available_width() - 92.0).max(80.0);
                            truncated_label(
                                ui,
                                RichText::new(dir.display_name()).size(15.5).strong(),
                                title_width,
                                22.0,
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if theme::soft_button(ui, "Modifier", accent, true).clicked() {
                                        mgmt.edit_folder(dir, false);
                                    }
                                },
                            );
                        });
                        ui.label(RichText::new(&dir.path).size(12.5).color(muted));
                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            badge(ui, &dir_status_label(dir), dir_status_color(dir, accent));
                            type_tag(ui, dir.dir_type, accent);
                        });

                        if !dir.needed_stats.is_null()
                            || matches!(
                                dir.status,
                                DirStatus::Synchronizing
                                    | DirStatus::Scanning
                                    | DirStatus::PreparingToSync
                            )
                        {
                            ui.add_space(5.0);
                            progress_bar(ui, folder_progress(dir), accent);
                        }

                        ui.add_space(3.0);
                        let mut sizes = format!(
                            "Global {} ({} fichiers, {} dossiers) · Local {} ({} fichiers)",
                            format_size(dir.global_stats.bytes),
                            dir.global_stats.files + dir.global_stats.symlinks,
                            dir.global_stats.dirs,
                            format_size(dir.local_stats.bytes),
                            dir.local_stats.files + dir.local_stats.symlinks
                        );
                        if !dir.needed_stats.is_null() {
                            sizes.push_str(&format!(
                                " · À recevoir {} ({} éléments)",
                                format_size(dir.needed_stats.bytes),
                                dir.needed_stats.total
                            ));
                        }
                        ui.label(RichText::new(sizes).size(12.0).color(muted));

                        if !dir.device_ids.is_empty() {
                            let names: Vec<&str> = dir
                                .device_ids
                                .iter()
                                .map(|id| dev_name(&snapshot.devs, id))
                                .collect();
                            ui.label(
                                RichText::new(format!("Partagé avec : {}", names.join(", ")))
                                    .size(12.0)
                                    .color(muted),
                            );
                        }
                        if !dir.completion_by_device.is_empty() {
                            let mut ids: Vec<&String> = dir.completion_by_device.keys().collect();
                            ids.sort();
                            let completions: Vec<String> = ids
                                .iter()
                                .filter_map(|id| {
                                    dir.completion_by_device.get(*id).map(|completion| {
                                        completion_text(dev_name(&snapshot.devs, id), completion)
                                    })
                                })
                                .collect();
                            ui.label(
                                RichText::new(completions.join(" · "))
                                    .size(12.0)
                                    .color(muted),
                            );
                        }
                        let mut history =
                            format!("Dernière analyse : {}", relative_time(dir.last_scan_time));
                        if !dir.last_file_name.is_empty() {
                            let mut file = format!(
                                "{} ({}",
                                dir.last_file_name,
                                relative_time(dir.last_file_time)
                            );
                            if dir.last_file_deleted {
                                file.push_str(", supprimé");
                            }
                            file.push(')');
                            history.push_str(&format!(" · Dernier fichier : {file}"));
                        }
                        ui.label(RichText::new(history).size(12.0).color(muted));

                        let error_color = if dark {
                            theme::mix(theme::ERROR, Color32::WHITE, 0.30)
                        } else {
                            theme::ERROR
                        };
                        if !dir.global_error.is_empty() {
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(&dir.global_error)
                                    .size(13.0)
                                    .color(error_color),
                            );
                        }
                        if !dir.item_errors.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "Erreurs d'éléments ({})",
                                    dir.item_errors.len()
                                ))
                                .color(error_color)
                                .strong(),
                            );
                            for error in dir.item_errors.iter().take(8) {
                                ui.label(
                                    RichText::new(format!("{} — {}", error.path, error.message))
                                        .size(13.0)
                                        .color(error_color),
                                );
                            }
                            if dir.item_errors.len() > 8 {
                                ui.label(
                                    RichText::new(format!(
                                        "… et {} autre(s)",
                                        dir.item_errors.len() - 8
                                    ))
                                    .size(12.0)
                                    .color(muted),
                                );
                            }
                        }

                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                            if theme::soft_button(ui, "Analyser", accent, true).clicked() {
                                actions.push(Action::Session(Command::Rescan {
                                    folder: dir.id.clone(),
                                }));
                            }
                            if theme::soft_button(
                                ui,
                                "Ouvrir le dossier",
                                accent,
                                !dir.path.is_empty(),
                            )
                            .clicked()
                            {
                                actions.push(Action::OpenFolder(dir.path.clone()));
                            }
                        });
                    });
                });
            });
        response.response.container_context_menu(|ui| {
            folder_context_menu(ui, dir, snapshot, actions, mgmt);
        });
    });
}

// ---------------------------------------------------------------------------
// Devices page
// ---------------------------------------------------------------------------

pub fn devices_ui(
    ui: &mut egui::Ui,
    snapshot: Option<&SessionSnapshot>,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let muted = theme::muted_text(ui);
    let Some(snapshot) = snapshot else {
        placeholder_card(
            ui,
            Icon::Devices,
            "En attente de Syncthing…",
            "Les appareils apparaîtront dès que la connexion sera établie.",
            accent,
            None,
            actions,
        );
        return;
    };
    if !snapshot.connected {
        placeholder_card(
            ui,
            Icon::Devices,
            "Syncthing n'est pas connecté",
            "Les appareils apparaîtront dès que la connexion reviendra.",
            accent,
            Some("Réessayer"),
            actions,
        );
        return;
    }
    ui.label(
        RichText::new(
            "Cette liste reflète les appareils configurés dans Syncthing. Clic droit sur un appareil pour le mettre en pause, le modifier ou le supprimer.",
        )
        .size(13.0)
        .color(muted),
    );
    ui.add_space(14.0);
    if snapshot.devs.is_empty() {
        theme::card(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                icons::icon_tile(
                    ui,
                    Icon::Devices,
                    accent,
                    accent.gamma_multiply(if ui.visuals().dark_mode { 0.24 } else { 0.13 }),
                    44.0,
                );
                ui.add_space(4.0);
                ui.label(RichText::new("Aucun appareil").size(17.0).strong());
                ui.label(
                    RichText::new(
                        "Aucun appareil configuré dans Syncthing. Utilise « Ajouter un appareil ».",
                    )
                    .size(13.0)
                    .color(muted),
                );
                ui.add_space(4.0);
                if theme::tonal_button(ui, "Ajouter un appareil", accent, true).clicked() {
                    mgmt.new_device();
                }
                ui.add_space(8.0);
            });
        });
        return;
    }
    search_field(
        ui,
        &mut mgmt.device_filter,
        "Rechercher un appareil (nom, ID, adresse)…",
        accent,
    );
    ui.add_space(12.0);
    let query = mgmt.device_filter.trim().to_string();
    let devices: Vec<&Dev> = snapshot
        .devs
        .iter()
        .filter(|dev| device_matches(dev, &query))
        .collect();
    if devices.is_empty() {
        theme::card(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("Aucun résultat").size(17.0).strong());
                ui.label(
                    RichText::new(format!("Aucun appareil ne correspond à « {query} »."))
                        .size(13.0)
                        .color(muted),
                );
                ui.add_space(4.0);
                if theme::tonal_button(ui, "Effacer la recherche", accent, true).clicked() {
                    mgmt.device_filter.clear();
                }
                ui.add_space(6.0);
            });
        });
        return;
    }
    theme::card(ui, |ui| {
        for (index, dev) in devices.iter().enumerate() {
            device_list_row(ui, index, dev, snapshot, accent, actions, mgmt);
            if index + 1 < devices.len() {
                row_divider(ui);
            }
        }
    });
}

/// One device row of the devices page. Remote devices get the pause switch on
/// the left and a "Modifier" button, like the courses list of the reference
/// design. The current device shows its icon instead of a switch.
fn device_list_row(
    ui: &mut egui::Ui,
    _index: usize,
    dev: &Dev,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let muted = theme::muted_text(ui);
    let dark = ui.visuals().dark_mode;
    let own = dev.status == DevStatus::ThisDevice || dev.id == snapshot.my_id;
    let row_id = ui.make_persistent_id(("device_list", &dev.id));
    ui.push_id(row_id, |ui| {
        let response = Frame::new()
            .inner_margin(Margin::symmetric(2, 2))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    if own {
                        icons::icon_tile(
                            ui,
                            Icon::Devices,
                            accent,
                            accent.gamma_multiply(if dark { 0.24 } else { 0.13 }),
                            38.0,
                        );
                        ui.add_space(4.0);
                    } else {
                        let mut active = !dev.paused;
                        let toggle = theme::toggle(ui, &mut active, accent, true).on_hover_text(
                            if dev.paused {
                                "Reprendre l'appareil"
                            } else {
                                "Mettre l'appareil en pause"
                            },
                        );
                        if toggle.changed() {
                            actions.push(Action::Session(Command::SetDevicePaused {
                                device: dev.id.clone(),
                                paused: !active,
                            }));
                        }
                        ui.add_space(4.0);
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            let reserve = if own { 0.0 } else { 92.0 };
                            let title_width = (ui.available_width() - reserve).max(80.0);
                            truncated_label(
                                ui,
                                RichText::new(dev.display_name()).size(15.5).strong(),
                                title_width,
                                22.0,
                            );
                            if !own {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if theme::soft_button(ui, "Modifier", accent, true)
                                            .clicked()
                                        {
                                            mgmt.edit_device(dev, &snapshot.dirs, false);
                                        }
                                    },
                                );
                            }
                        });
                        ui.add(
                            egui::Label::new(
                                RichText::new(&dev.id).size(12.0).color(muted).monospace(),
                            )
                            .wrap(),
                        );
                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            badge(ui, &dev_status_label(dev), dev_status_color(dev, accent));
                        });
                        if !own {
                            if dev.is_connected() {
                                let mut connection = if dev.connection_address.is_empty() {
                                    "adresse inconnue".to_string()
                                } else {
                                    dev.connection_address.clone()
                                };
                                if !dev.connection_type.is_empty() {
                                    connection.push_str(&format!(" ({})", dev.connection_type));
                                }
                                let mut line = format!(
                                    "{} · {connection}",
                                    if dev.connection_local {
                                        "locale"
                                    } else {
                                        "distante"
                                    }
                                );
                                if !dev.client_version.is_empty() {
                                    line.push_str(&format!(" · {}", dev.client_version));
                                }
                                ui.label(RichText::new(line).size(12.0).color(muted));
                            } else {
                                let mut line =
                                    format!("Dernière vue : {}", relative_time(dev.last_seen));
                                if !dev.disconnect_reason.is_empty() {
                                    line.push_str(&format!(" · {}", dev.disconnect_reason));
                                }
                                ui.label(RichText::new(line).size(12.0).color(muted));
                            }
                            ui.label(
                                RichText::new(format!(
                                    "Trafic reçu {} · envoyé {}",
                                    format_size(dev.total_incoming_traffic),
                                    format_size(dev.total_outgoing_traffic)
                                ))
                                .size(12.0)
                                .color(muted),
                            );
                            if dev.is_connected() && !dev.overall_completion.needed.is_null() {
                                ui.add_space(4.0);
                                progress_bar(
                                    ui,
                                    dev.overall_completion.percentage as f32 / 100.0,
                                    accent,
                                );
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(format!(
                                        "{:.0} % — reste {}",
                                        dev.overall_completion.percentage,
                                        format_size(dev.overall_completion.needed.bytes)
                                    ))
                                    .size(12.0)
                                    .color(muted),
                                );
                            }
                        }
                    });
                });
            });
        response.response.container_context_menu(|ui| {
            device_context_menu(ui, dev, snapshot, actions, mgmt);
        });
    });
}

// ---------------------------------------------------------------------------
// Folder and device editors
// ---------------------------------------------------------------------------

fn dir_type_label(dir_type: DirType) -> &'static str {
    match dir_type {
        DirType::SendReceive => "Envoyer et recevoir",
        DirType::SendOnly => "Envoyer seulement",
        DirType::ReceiveOnly => "Recevoir seulement",
        DirType::ReceiveEncrypted => "Recevoir chiffré",
        DirType::Unknown => "Inconnu",
    }
}

/// Draws the open folder or device editor as a modal window over the main
/// interface. The rest of the window is darkened and cannot be used until the
/// user saves, cancels or deletes.
pub fn editors_ui(
    ctx: &egui::Context,
    snapshot: Option<&SessionSnapshot>,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    // The device ID window only needs what the snapshot holds (or nothing when
    // Syncthing is not connected yet).
    if mgmt.show_device_id {
        device_id_ui(ctx, snapshot, accent, mgmt);
        return;
    }
    let Some(snapshot) = snapshot else {
        return;
    };
    if !snapshot.connected {
        return;
    }
    if mgmt.folder_editor.is_some() {
        folder_editor_ui(ctx, snapshot, accent, actions, mgmt);
    } else if mgmt.device_editor.is_some() {
        device_editor_ui(ctx, snapshot, accent, actions, mgmt);
    }
}

// Content height and visible height of the last modal of this kind drawn on
// this thread. Filled only in tests.
#[cfg(test)]
thread_local! {
    static MODAL_SIZES: std::cell::RefCell<Vec<(String, f32, f32, f32)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn modal_sizes() -> Vec<(String, f32, f32, f32)> {
    MODAL_SIZES.with(|sizes| sizes.borrow().clone())
}

#[cfg(test)]
pub(crate) fn clear_modal_sizes() {
    MODAL_SIZES.with(|sizes| sizes.borrow_mut().clear());
}

/// Frame and backdrop shared by the folder, device and device ID windows.
/// The window takes most of the available width and only the height its
/// content needs, up to the available height: no scrollbar unless the screen
/// is too small for the form.
/// Returns the content height and the visible height, used by the tests.
fn editor_modal(
    ctx: &egui::Context,
    id: &str,
    _accent: Color32,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> (f32, f32) {
    let style = ctx.global_style();
    let frame = egui::Frame::popup(&style)
        .inner_margin(egui::Margin::same(22))
        .corner_radius(theme::BUTTON_RADIUS)
        .stroke(egui::Stroke::new(1.0, style.visuals.window_stroke.color));
    let screen = ctx.content_rect();
    let width = (screen.width() - 120.0).clamp(360.0, 820.0);
    let max_height = (screen.height() - 40.0 - 24.0).max(200.0);
    let modal_id = egui::Id::unique(id);
    // An Area remembers the size of its last frame. Because the scroll area
    // is bounded by that remembered size, the window would stay small after
    // the main window was made smaller then bigger again, and would not grow
    // when an error message appears. Ask for a fresh sizing pass when the
    // main window settled on a new size or when the content outgrew the
    // visible height while it still fits the screen.
    let fit_key = modal_id.with("fit");
    let screen_size = screen.size();
    // (previous screen size, screen size of the last sizing, content, visible)
    let prev = ctx.data_mut(|data| data.get_temp::<(egui::Vec2, egui::Vec2, f32, f32)>(fit_key));
    let need_pass = match prev {
        Some((prev_screen, sized_screen, content, visible)) => {
            let stable = (prev_screen - screen_size).length() < 0.5;
            let resized = (sized_screen - screen_size).length() >= 0.5;
            let grew = content > visible + 0.5 && content <= max_height + 0.5;
            stable && (resized || grew)
        }
        None => false,
    };
    let area = egui::Modal::default_area(modal_id)
        .default_size(egui::vec2(width + 44.0, max_height + 44.0))
        .sizing_pass(need_pass);
    let response = egui::Modal::new(modal_id)
        .area(area)
        .backdrop_color(Color32::from_black_alpha(160))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width);
            // Tighter spacing keeps the form short and easy to read.
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .max_height(max_height)
                .show(ui, add_contents)
        });
    let result = (
        response.inner.content_size.y,
        response.inner.inner_rect.height(),
    );
    let sized_screen = match prev {
        Some((_, sized_screen, _, _)) if !need_pass => sized_screen,
        _ => screen_size,
    };
    ctx.data_mut(|data| {
        data.insert_temp(
            fit_key,
            (screen_size, sized_screen, result.0, result.1),
        );
    });
    #[cfg(test)]
    {
        let window = ctx
            .memory(|memory| memory.area_rect(modal_id))
            .map(|rect| rect.height())
            .unwrap_or(0.0);
        MODAL_SIZES.with(|sizes| {
            sizes
                .borrow_mut()
                .push((id.to_string(), result.0, result.1, window));
        });
    }
    result
}

/// Generates the ID of a new folder (the share ID), in the same style as the
/// Syncthing web interface: five letters or digits, a dash, five more.
fn generate_folder_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut state = nanos
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ 0xA5A5_5A5A_1234_5678;
    // xorshift64: the state is never zero because of the fixed constant above.
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut id = String::with_capacity(11);
    for index in 0..10 {
        if index == 5 {
            id.push('-');
        }
        let letter = ALPHABET[(next() % ALPHABET.len() as u64) as usize] as char;
        id.push(letter);
    }
    id
}

/// Turns the typed folder path into the full path sent to Syncthing.
///
/// A leading `~` is replaced by the home directory of the user. A relative
/// path is refused: Syncthing would create it inside its own working
/// directory, which is not where the user expects it.
pub fn resolve_folder_path(input: &str, home: Option<&Path>) -> Result<String, String> {
    let path = input.trim().trim_matches('"');
    if path.is_empty() {
        return Err("Le chemin du dossier est obligatoire.".to_string());
    }
    if path
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return Err(format!(
            "Le chemin contient un caractère interdit (< > \" | ? *). Indique un chemin complet, par exemple {}.",
            path_example(home)
        ));
    }
    let expanded: PathBuf = if path == "~" || path.starts_with("~/") || path.starts_with("~\\") {
        let Some(home) = home else {
            return Err(
                "Impossible de trouver ton dossier personnel pour remplacer « ~ ».".to_string(),
            );
        };
        let rest = path[1..].trim_start_matches(['/', '\\']);
        if rest.is_empty() {
            home.to_path_buf()
        } else {
            // Use the separator of the system so ~/Sync/Test becomes
            // C:\\Users\\Morgan\\Sync\\Test on Windows.
            let rest = rest.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR);
            home.join(rest)
        }
    } else if path.starts_with('~') {
        return Err(
            "« ~ » ne peut remplacer que le début du chemin, par exemple ~/Sync/Documents."
                .to_string(),
        );
    } else {
        PathBuf::from(path)
    };
    if !expanded.is_absolute() {
        return Err(format!(
            "Indique un chemin complet, par exemple {} ou ~/Sync/Documents.",
            path_example(home)
        ));
    }
    Ok(expanded.display().to_string())
}

/// Folder used in the path messages: the real home folder of the user when it
/// is known, so the example matches this machine.
fn path_example(home: Option<&Path>) -> String {
    match home {
        Some(home) if !home.as_os_str().is_empty() => {
            home.join("Documents").display().to_string()
        }
        _ if cfg!(windows) => "C:\\Users\\moi\\Documents".to_string(),
        _ => "/home/moi/Documents".to_string(),
    }
}

/// Checks the folder editor before a request is sent.
fn folder_editor_error(
    editor: &FolderEditor,
    snapshot: &SessionSnapshot,
    home: Option<&Path>,
) -> Option<String> {
    let id = editor.id.trim();
    if id.is_empty() {
        return Some("L'identifiant du dossier est obligatoire.".to_string());
    }
    if editor.path.trim().is_empty() {
        return Some("Le chemin du dossier est obligatoire.".to_string());
    }
    if editor.original_id.is_none() && snapshot.dirs.iter().any(|dir| dir.id == id) {
        return Some("Un dossier avec cet identifiant existe déjà.".to_string());
    }
    resolve_folder_path(&editor.path, home).err()
}

fn folder_editor_ui(
    ctx: &egui::Context,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let Some(editor) = mgmt.folder_editor.as_mut() else {
        return;
    };
    let home = st_core::settings::home_dir();
    let editing = editor.original_id.is_some();
    let mut save = false;
    let mut close = false;
    let mut confirm_delete = false;
    let mut cancel_delete = false;
    let mut confirm_create = false;
    let mut cancel_create = false;
    let mut delete = false;
    let mut path_changed = false;
    editor_modal(ctx, "folder_editor", accent, |ui| {
        section_title(
            ui,
            if editing {
                "Modifier le dossier"
            } else {
                "Nouveau dossier"
            },
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Un dossier est partagé avec les appareils cochés. Cet appareil en fait toujours partie.",
            )
            .size(13.0)
            .weak(),
        );
        ui.add_space(6.0);
        // The folder ID is the share ID, generated automatically like in the
        // Syncthing web interface; the user does not type it.
        form_row(ui, "Identifiant", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&editor.id).strong().monospace());
                ui.label(
                    RichText::new("ID du partage, généré automatiquement.")
                        .size(12.5)
                        .weak(),
                );
            });
        });
        form_text(ui, "Nom affiché", &mut editor.label);
        hint(ui, "Vide = l'identifiant est affiché.");
        path_changed = form_text(ui, "Chemin", &mut editor.path);
        hint(
            ui,
            &format!(
                "Chemin complet ({}) ou ~ pour ton dossier personnel (~/Sync/Documents).",
                path_example(home.as_deref())
            ),
        );
        form_row(ui, "Type", |ui| {
            egui::ComboBox::from_id_salt("folder_editor_type")
                .selected_text(dir_type_label(editor.dir_type))
                .show_ui(ui, |ui| {
                    for dir_type in [
                        DirType::SendReceive,
                        DirType::SendOnly,
                        DirType::ReceiveOnly,
                        DirType::ReceiveEncrypted,
                    ] {
                        ui.selectable_value(
                            &mut editor.dir_type,
                            dir_type,
                            dir_type_label(dir_type),
                        );
                    }
                });
        });
        form_row(ui, "Partager avec", |ui| {
            let remote: Vec<&Dev> = snapshot
                .devs
                .iter()
                .filter(|dev| dev.status != DevStatus::ThisDevice && dev.id != snapshot.my_id)
                .collect();
            if remote.is_empty() {
                ui.label(
                    RichText::new("Aucun appareil distant configuré. Ajoute un appareil dans la page Appareils.")
                        .weak(),
                );
            }
            // Two columns keep the window short: no scrollbar on a normal
            // screen when many devices are configured.
            egui::Grid::new("folder_editor_devices")
                .num_columns(2)
                .spacing([28.0, 3.0])
                .show(ui, |ui| {
                    for (index, dev) in remote.iter().enumerate() {
                        let mut checked = editor.shared_devices.contains(&dev.id);
                        if ui
                            .checkbox(
                                &mut checked,
                                format!("{} ({})", dev.display_name(), short_id(&dev.id)),
                            )
                            .changed()
                        {
                            if checked {
                                editor.shared_devices.insert(dev.id.clone());
                            } else {
                                editor.shared_devices.remove(&dev.id);
                            }
                        }
                        if index % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        });
        if let Some(error) = &editor.error {
            ui.add_space(4.0);
            ui.label(RichText::new(error).color(theme::ERROR));
        }
        if let Some(path) = &editor.pending_create {
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "Le dossier « {path} » n'existe pas sur cet appareil. Le créer maintenant ?"
                ))
                .color(theme::WARNING),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let create_button = egui::Button::new(
                    RichText::new("Créer et enregistrer")
                        .color(Color32::WHITE)
                        .strong(),
                )
                .fill(accent)
                .corner_radius(theme::BUTTON_RADIUS)
                .min_size(egui::vec2(170.0, 34.0));
                if ui.add_enabled(!editor.saving, create_button).clicked() {
                    confirm_create = true;
                }
                if ui
                    .add_enabled(!editor.saving, egui::Button::new("Annuler"))
                    .clicked()
                {
                    cancel_create = true;
                }
            });
        } else if editor.confirm_delete {
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Supprimer ce dossier de Syncthing ? Les fichiers sur le disque ne sont pas supprimés.",
                )
                .color(theme::ERROR),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !editor.saving,
                        egui::Button::new("Supprimer définitivement"),
                    )
                    .clicked()
                {
                    delete = true;
                }
                if ui.button("Annuler la suppression").clicked() {
                    cancel_delete = true;
                }
            });
        } else {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let save_button =
                    egui::Button::new(RichText::new("Enregistrer").color(Color32::WHITE).strong())
                        .fill(accent)
                        .corner_radius(theme::BUTTON_RADIUS)
                        .min_size(egui::vec2(120.0, 34.0));
                if ui.add_enabled(!editor.saving, save_button).clicked() {
                    save = true;
                }
                if ui
                    .add_enabled(!editor.saving, egui::Button::new("Annuler"))
                    .clicked()
                {
                    close = true;
                }
                if editing
                    && ui
                        .add_enabled(
                            !editor.saving,
                            egui::Button::new(
                                RichText::new("Supprimer le dossier").color(theme::ERROR),
                            ),
                        )
                        .clicked()
                {
                    confirm_delete = true;
                }
                if editor.saving {
                    ui.add(egui::Spinner::new());
                    ui.label(RichText::new("Enregistrement…").weak());
                }
            });
        }
    });
    let Some(editor) = mgmt.folder_editor.as_mut() else {
        return;
    };
    if path_changed {
        editor.pending_create = None;
    }
    // Escape acts like "Annuler": it cancels the open confirmation first,
    // otherwise it closes the window.
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if editor.confirm_delete {
            editor.confirm_delete = false;
        } else if editor.pending_create.is_some() {
            editor.pending_create = None;
        } else if !editor.saving {
            close = true;
        }
    }
    if cancel_delete {
        editor.confirm_delete = false;
    }
    if confirm_delete {
        editor.confirm_delete = true;
    }
    if cancel_create {
        editor.pending_create = None;
    }
    if save {
        match folder_editor_error(editor, snapshot, home.as_deref()) {
            Some(message) => editor.error = Some(message),
            None => {
                let path = resolve_folder_path(&editor.path, home.as_deref()).unwrap_or_default();
                editor.error = None;
                editor.path = path.clone();
                if Path::new(&path).exists() {
                    editor.saving = true;
                    actions.push(Action::Session(Command::SaveFolder(editor.draft(path))));
                } else {
                    // Never create a folder on disk before the user confirms.
                    editor.pending_create = Some(path);
                }
            }
        }
    }
    if confirm_create {
        if let Some(path) = editor.pending_create.take() {
            match std::fs::create_dir_all(&path) {
                Ok(()) => {
                    editor.error = None;
                    editor.saving = true;
                    actions.push(Action::Session(Command::SaveFolder(editor.draft(path))));
                }
                Err(err) => {
                    editor.error =
                        Some(format!("Impossible de créer le dossier « {path} » : {err}"));
                }
            }
        }
    }
    if delete {
        editor.saving = true;
        actions.push(Action::Session(Command::DeleteFolder {
            folder: editor.id.clone(),
        }));
    }
    if close {
        mgmt.folder_editor = None;
    }
}

/// Checks the shape of a Syncthing device ID: 56 characters of the base32
/// alphabet (letters A to Z and digits 2 to 7). An incomplete or invented ID
/// is refused before sending. The check digit is verified by Syncthing; its
/// refusal is shown in French by the session (`config_error`).
fn valid_device_id(id: &str) -> bool {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    id.len() == 56 && id.bytes().all(|byte| ALPHABET.contains(&byte))
}

/// Checks the device editor before a request is sent.
fn device_editor_error(
    editor: &DeviceEditor,
    snapshot: &SessionSnapshot,
) -> Option<&'static str> {
    let id = editor.id.trim();
    if id.is_empty() {
        return Some("L'identifiant de l'appareil est obligatoire.");
    }
    if id == snapshot.my_id {
        return Some("Cet identifiant est celui de cet appareil.");
    }
    if editor.original_id.is_none() {
        if !valid_device_id(id) {
            return Some(
                "Identifiant d'appareil invalide. Copie l'identifiant complet de l'autre appareil (56 caractères, lettres et chiffres de 2 à 7).",
            );
        }
        if snapshot.devs.iter().any(|dev| dev.id == id) {
            return Some("Un appareil avec cet identifiant existe déjà.");
        }
    }
    None
}

fn device_editor_ui(
    ctx: &egui::Context,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let Some(editor) = mgmt.device_editor.as_mut() else {
        return;
    };
    let editing = editor.original_id.is_some();
    let mut save = false;
    let mut close = false;
    let mut confirm_delete = false;
    let mut cancel_delete = false;
    let mut delete = false;
    editor_modal(ctx, "device_editor", accent, |ui| {
        section_title(
            ui,
            if editing {
                "Modifier l'appareil"
            } else {
                "Nouvel appareil"
            },
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new("Un appareil distant échange les dossiers cochés avec cet appareil.")
                .size(13.0)
                .weak(),
        );
        ui.add_space(6.0);
        if editing {
            form_row(ui, "Identifiant", |ui| {
                ui.label(RichText::new(&editor.id).strong().monospace());
            });
        } else {
            form_text(ui, "Identifiant", &mut editor.id);
            hint(
                ui,
                "Colle l'identifiant complet de l'autre appareil (56 caractères). Affiche le tien avec l'icône QR en haut à droite.",
            );
            // Warn at once when the pasted ID belongs to a device that is
            // already in the list: it must be fixed before saving.
            let pasted = editor.id.trim();
            if valid_device_id(pasted) && snapshot.devs.iter().any(|dev| dev.id == pasted) {
                ui.label(
                    RichText::new("Cet identifiant est déjà utilisé par un autre appareil de la liste. Corrige-le avant d'enregistrer.")
                        .size(12.5)
                        .color(theme::ERROR),
                );
            }
        }
        form_text(ui, "Nom", &mut editor.name);
        form_text(ui, "Adresses", &mut editor.addresses);
        hint(
            ui,
            "« dynamic » pour la découverte automatique, ou des adresses séparées par des virgules (host:port).",
        );
        form_row(ui, "Partager les dossiers", |ui| {
            if snapshot.dirs.is_empty() {
                ui.label(RichText::new("Aucun dossier configuré.").weak());
            }
            egui::Grid::new("device_editor_folders")
                .num_columns(2)
                .spacing([28.0, 3.0])
                .show(ui, |ui| {
                    for (index, dir) in snapshot.dirs.iter().enumerate() {
                        let mut checked = editor.shared_folders.contains(&dir.id);
                        if ui
                            .checkbox(&mut checked, format!("{} ({})", dir.display_name(), dir.id))
                            .changed()
                        {
                            if checked {
                                editor.shared_folders.insert(dir.id.clone());
                            } else {
                                editor.shared_folders.remove(&dir.id);
                            }
                        }
                        if index % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        });
        if let Some(error) = &editor.error {
            ui.add_space(4.0);
            ui.label(RichText::new(error).color(theme::ERROR));
        }
        if editor.confirm_delete {
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Supprimer cet appareil de Syncthing ? Il est retiré de tous les partages. Les fichiers locaux ne sont pas supprimés.",
                )
                .color(theme::ERROR),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !editor.saving,
                        egui::Button::new("Supprimer définitivement"),
                    )
                    .clicked()
                {
                    delete = true;
                }
                if ui.button("Annuler la suppression").clicked() {
                    cancel_delete = true;
                }
            });
        } else {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                let save_button =
                    egui::Button::new(RichText::new("Enregistrer").color(Color32::WHITE).strong())
                        .fill(accent)
                        .corner_radius(theme::BUTTON_RADIUS)
                        .min_size(egui::vec2(120.0, 34.0));
                if ui.add_enabled(!editor.saving, save_button).clicked() {
                    save = true;
                }
                if ui
                    .add_enabled(!editor.saving, egui::Button::new("Annuler"))
                    .clicked()
                {
                    close = true;
                }
                if editing
                    && ui
                        .add_enabled(
                            !editor.saving,
                            egui::Button::new(
                                RichText::new("Supprimer l'appareil").color(theme::ERROR),
                            ),
                        )
                        .clicked()
                {
                    confirm_delete = true;
                }
                if editor.saving {
                    ui.add(egui::Spinner::new());
                    ui.label(RichText::new("Enregistrement…").weak());
                }
            });
        }
    });
    let Some(editor) = mgmt.device_editor.as_mut() else {
        return;
    };
    // Escape acts like "Annuler": it cancels the delete confirmation first,
    // otherwise it closes the window.
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if editor.confirm_delete {
            editor.confirm_delete = false;
        } else if !editor.saving {
            close = true;
        }
    }
    if cancel_delete {
        editor.confirm_delete = false;
    }
    if confirm_delete {
        editor.confirm_delete = true;
    }
    if save {
        match device_editor_error(editor, snapshot) {
            Some(message) => editor.error = Some(message.to_string()),
            None => {
                editor.error = None;
                editor.saving = true;
                actions.push(Action::Session(Command::SaveDevice(editor.draft())));
            }
        }
    }
    if delete {
        editor.saving = true;
        actions.push(Action::Session(Command::DeleteDevice {
            device: editor.id.clone(),
        }));
    }
    if close {
        mgmt.device_editor = None;
    }
}

/// Shows the ID and QR code of this device, like the Syncthing web interface.
/// The user reads or copies the ID to pair another device with this one.
fn device_id_ui(
    ctx: &egui::Context,
    snapshot: Option<&SessionSnapshot>,
    accent: Color32,
    mgmt: &mut Management,
) {
    let id = snapshot.map(|s| s.my_id.clone()).unwrap_or_default();
    let name = snapshot.and_then(|s| {
        s.devs
            .iter()
            .find(|dev| dev.id == s.my_id)
            .map(|dev| dev.display_name().to_string())
    });
    let title = match name {
        Some(name) if !name.is_empty() => format!("Identifiant de l'appareil — {name}"),
        _ => "Identifiant de l'appareil".to_string(),
    };
    let copied = mgmt.device_id_copied;
    let mut close = false;
    let mut copy = false;
    editor_modal(ctx, "device_id", accent, |ui| {
        section_title(ui, &title);
        ui.add_space(8.0);
        if id.is_empty() {
            ui.label(
                RichText::new("Identifiant indisponible : Syncthing n'est pas connecté.").weak(),
            );
        } else {
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(&id).size(15.0).strong().monospace());
                });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                qr_code_ui(ui, &id);
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    let copy_button = egui::Button::new(
                        RichText::new("Copier l'identifiant")
                            .color(Color32::WHITE)
                            .strong(),
                    )
                    .fill(accent)
                    .corner_radius(theme::BUTTON_RADIUS)
                    .min_size(egui::vec2(200.0, 34.0));
                    if ui.add(copy_button).clicked() {
                        copy = true;
                    }
                    if copied {
                        ui.label(RichText::new("Identifiant copié.").color(theme::SECONDARY));
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Colle cet identifiant sur l'autre appareil, ou scanne le QR code avec son application Syncthing.",
                        )
                        .size(13.0)
                        .weak(),
                    );
                });
            });
        }
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Fermer").clicked() {
                close = true;
            }
        });
    });
    if copy {
        ctx.copy_text(id.clone());
        mgmt.device_id_copied = true;
    }
    // Escape or "Fermer" closes the window.
    if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        mgmt.show_device_id = false;
        mgmt.device_id_copied = false;
    }
}

/// Draws the QR code of a device ID with simple rectangles: no image file and
/// no texture, so it stays sharp at any size.
fn qr_code_ui(ui: &mut egui::Ui, text: &str) {
    const SIZE: f32 = 260.0;
    const QUIET: usize = 2;
    match qrcode::QrCode::new(text.as_bytes()) {
        Ok(code) => {
            let width = code.width();
            let colors = code.to_colors();
            let (rect, _) = ui.allocate_exact_size(egui::vec2(SIZE, SIZE), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, CornerRadius::same(6), Color32::WHITE);
            let modules = (width + 2 * QUIET) as f32;
            let cell = SIZE / modules;
            for y in 0..width {
                for x in 0..width {
                    if colors[y * width + x] == qrcode::Color::Dark {
                        let min = rect.min
                            + egui::vec2((x + QUIET) as f32 * cell, (y + QUIET) as f32 * cell);
                        let max = min + egui::vec2(cell, cell);
                        painter.rect_filled(
                            egui::Rect::from_min_max(min, max),
                            CornerRadius::same(0),
                            Color32::BLACK,
                        );
                    }
                }
            }
        }
        Err(_) => {
            ui.label(RichText::new("QR code indisponible.").weak());
        }
    }
}

// ---------------------------------------------------------------------------
// Traffic details
// ---------------------------------------------------------------------------

// The traffic card is not shown anymore: the summary bar at the top shows the
// rates. Only active downloads keep a block of their own.

fn active_downloads(snapshot: &SessionSnapshot) -> Vec<(&str, &DownloadItem)> {
    snapshot
        .dirs
        .iter()
        .flat_map(|dir| {
            dir.downloading_items
                .iter()
                .map(move |item| (dir.display_name(), item))
        })
        .collect()
}

fn download_fraction(item: &DownloadItem) -> f32 {
    let (done, total) = if item.bytes_total > 0 {
        (item.bytes_done, item.bytes_total)
    } else {
        (item.blocks_pulled, item.total_blocks)
    };
    if total > 0 {
        done.min(total) as f32 / total as f32
    } else {
        0.0
    }
}

fn downloads_card(ui: &mut egui::Ui, snapshot: &SessionSnapshot, accent: Color32) {
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted_text(ui);
    theme::card(ui, |ui| {
        let downloads = active_downloads(snapshot);
        ui.horizontal(|ui| {
            icons::icon_tile(
                ui,
                Icon::Download,
                theme::WARNING,
                theme::WARNING.gamma_multiply(if dark { 0.24 } else { 0.13 }),
                34.0,
            );
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new("Téléchargements en cours")
                        .size(16.0)
                        .strong(),
                );
                ui.label(
                    RichText::new(format!(
                        "{} fichier{} en cours de réception.",
                        downloads.len(),
                        if downloads.len() > 1 { "s" } else { "" }
                    ))
                    .size(12.5)
                    .color(muted),
                );
            });
        });
        ui.add_space(10.0);
        if downloads.is_empty() {
            ui.label(RichText::new("Aucun téléchargement en cours.").color(muted));
            return;
        }
        let shown = downloads.len();
        for (index, (folder, item)) in downloads.iter().enumerate() {
            let fraction = download_fraction(item);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let width = (ui.available_width() - 58.0).max(100.0);
                    truncated_label(
                        ui,
                        RichText::new(&item.relative_path).size(13.0).strong(),
                        width,
                        20.0,
                    );
                    ui.label(RichText::new(*folder).size(11.5).color(muted));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0} %", fraction * 100.0))
                            .size(12.0)
                            .color(theme::accent_text(accent, dark))
                            .strong(),
                    );
                });
            });
            ui.add_space(4.0);
            progress_bar(ui, fraction, accent);
            if index + 1 < shown {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Journal page
// ---------------------------------------------------------------------------

pub fn journal_ui(
    ui: &mut egui::Ui,
    snapshot: Option<&SessionSnapshot>,
    log: &[LogEntry],
    loading: bool,
    accent: Color32,
    actions: &mut Vec<Action>,
) {
    let online = snapshot.map(|s| s.connected).unwrap_or(false);
    let muted = theme::muted_text(ui);
    ui.label(
        RichText::new(
            "Chaque message envoyé par Syncthing, du plus récent au plus ancien. Clic droit sur une ligne pour copier son texte.",
        )
        .size(13.0)
        .color(muted),
    );
    ui.add_space(10.0);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                section_title(ui, "Messages récents");
                let summary = if log.is_empty() {
                    "Journal".to_string()
                } else {
                    format!(
                        "{} message{}",
                        log.len(),
                        if log.len() > 1 { "s" } else { "" }
                    )
                };
                ui.label(RichText::new(summary).size(12.0).color(muted));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::soft_button(ui, "Actualiser", accent, online && !loading).clicked() {
                    actions.push(Action::Session(Command::FetchLog));
                }
                if theme::soft_button(ui, "Copier tout", accent, !log.is_empty()).clicked() {
                    let text = log.iter().map(log_line_text).collect::<Vec<_>>().join("\n");
                    ui.ctx().copy_text(text);
                }
                if loading {
                    ui.add(egui::Spinner::new());
                }
            });
        });
        row_divider(ui);
        if log.is_empty() {
            let text = if loading {
                "Chargement du journal…"
            } else if online {
                "Journal vide."
            } else {
                "Syncthing n'est pas connecté."
            };
            ui.label(RichText::new(text).color(muted));
            return;
        }
        let shown = log.len().min(500);
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, entry) in log.iter().rev().take(shown).enumerate() {
            let (level, color) = log_level(entry.level);
            let line = log_line_text(entry);
            let response = Frame::new()
                .inner_margin(Margin::symmetric(2, 1))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        time_pill(ui, &log_time(&entry.when));
                        tag(ui, level, color);
                        let text_width = (ui.available_width() - 4.0).max(100.0);
                        ui.vertical(|ui| {
                            ui.set_width(text_width);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            if !entry.logger_name.is_empty() {
                                ui.label(
                                    RichText::new(&entry.logger_name)
                                        .size(11.0)
                                        .color(muted)
                                        .monospace(),
                                );
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&entry.message).size(12.5).color(if entry.level >= 3 {
                                        color
                                    } else {
                                        ui.visuals().text_color()
                                    }),
                                )
                                .wrap(),
                            );
                        });
                    });
                });
            response.response.container_context_menu(|ui| {
                copy_item(ui, "Copier le message", &entry.message);
                copy_item(ui, "Copier la ligne", &line);
            });
            if index + 1 < shown {
                ui.add_space(3.0);
                ui.separator();
                ui.add_space(3.0);
            }
        }
    });
}

/// Label and color of a log level. Each level has its own color (neutral for
/// debug, blue for info, orange for warnings, red for errors).
fn log_level(level: i32) -> (&'static str, Color32) {
    match level {
        i32::MIN..=0 => ("DEBUG", Color32::from_rgb(0x7a, 0x82, 0x8f)),
        1 => ("INFO", Color32::from_rgb(0x2f, 0x6b, 0xf5)),
        2 => ("AVERT.", theme::WARNING),
        _ => ("ERREUR", theme::ERROR),
    }
}

fn log_time(when: &str) -> String {
    match parse_time(when) {
        // Syncthing sends UTC times; show them in the time zone of the user.
        Some(time) => time
            .with_timezone(&chrono::Local)
            .format("%H:%M:%S")
            .to_string(),
        None => when.chars().take(8).collect(),
    }
}

/// One log line as plain text, for the clipboard.
fn log_line_text(entry: &LogEntry) -> String {
    let (level, _) = log_level(entry.level);
    let mut line = format!("{} {}", log_time(&entry.when), level);
    if !entry.logger_name.is_empty() {
        line.push(' ');
        line.push_str(&entry.logger_name);
    }
    line.push(' ');
    line.push_str(&entry.message);
    line
}

// ---------------------------------------------------------------------------
// Right-click menus
// ---------------------------------------------------------------------------

/// Menu entry that copies `text` and closes the menu.
fn copy_item(ui: &mut egui::Ui, label: &str, text: &str) {
    if ui.button(label).clicked() {
        ui.ctx().copy_text(text.to_string());
        ui.close();
    }
}

fn folder_context_menu(
    ui: &mut egui::Ui,
    dir: &Dir,
    snapshot: &SessionSnapshot,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    if ui.button("Analyser maintenant").clicked() {
        actions.push(Action::Session(Command::Rescan {
            folder: dir.id.clone(),
        }));
        ui.close();
    }
    let pause_label = if dir.paused {
        "Reprendre"
    } else {
        "Mettre en pause"
    };
    if ui.button(pause_label).clicked() {
        actions.push(Action::Session(Command::SetFolderPaused {
            folder: dir.id.clone(),
            paused: !dir.paused,
        }));
        ui.close();
    }
    if !dir.path.is_empty() && ui.button("Ouvrir le dossier").clicked() {
        actions.push(Action::OpenFolder(dir.path.clone()));
        ui.close();
    }
    ui.separator();
    if ui.button("Modifier le dossier…").clicked() {
        mgmt.edit_folder(dir, false);
        ui.close();
    }
    if ui.button("Supprimer le dossier…").clicked() {
        mgmt.edit_folder(dir, true);
        ui.close();
    }
    ui.separator();
    copy_item(ui, "Copier le nom", dir.display_name());
    copy_item(ui, "Copier l'ID", &dir.id);
    if !dir.path.is_empty() {
        copy_item(ui, "Copier le chemin", &dir.path);
    }
    ui.separator();
    if ui.button("Ouvrir l'interface web").clicked() {
        actions.push(Action::OpenWebGui(snapshot.url.clone()));
        ui.close();
    }
}

fn device_context_menu(
    ui: &mut egui::Ui,
    dev: &Dev,
    snapshot: &SessionSnapshot,
    actions: &mut Vec<Action>,
    mgmt: &mut Management,
) {
    let own = dev.status == DevStatus::ThisDevice || dev.id == snapshot.my_id;
    if !own {
        let pause_label = if dev.paused {
            "Reprendre"
        } else {
            "Mettre en pause"
        };
        if ui.button(pause_label).clicked() {
            actions.push(Action::Session(Command::SetDevicePaused {
                device: dev.id.clone(),
                paused: !dev.paused,
            }));
            ui.close();
        }
        ui.separator();
        if ui.button("Modifier l'appareil…").clicked() {
            mgmt.edit_device(dev, &snapshot.dirs, false);
            ui.close();
        }
        if ui.button("Supprimer l'appareil…").clicked() {
            mgmt.edit_device(dev, &snapshot.dirs, true);
            ui.close();
        }
        ui.separator();
    }
    copy_item(ui, "Copier le nom", dev.display_name());
    copy_item(ui, "Copier l'ID", &dev.id);
    if !dev.connection_address.is_empty() {
        copy_item(ui, "Copier l'adresse", &dev.connection_address);
    }
    ui.separator();
    if ui.button("Ouvrir l'interface web").clicked() {
        actions.push(Action::OpenWebGui(snapshot.url.clone()));
        ui.close();
    }
}

// ---------------------------------------------------------------------------
// Shared widgets and texts
// ---------------------------------------------------------------------------

/// Pastel tones of the icon tiles: the reference design gives each list row a
/// soft colored square (blue, green, amber, violet, rose).
#[derive(Debug, Clone, Copy)]
enum Tone {
    Blue,
    Green,
    Amber,
    Violet,
    Rose,
}

impl Tone {
    fn cycle(index: usize) -> Self {
        match index % 5 {
            0 => Tone::Blue,
            1 => Tone::Violet,
            2 => Tone::Amber,
            3 => Tone::Green,
            _ => Tone::Rose,
        }
    }

    /// Foreground icon color and soft background for the current theme, like
    /// the course badge palette of the reference design (soft background,
    /// dark ink in light mode; dark background, light ink in dark mode).
    fn colors(self, _accent: Color32, dark: bool) -> (Color32, Color32) {
        let (light_bg, light_fg, dark_bg, dark_fg) = match self {
            Tone::Blue => (0xe3edfd, 0x1a56c4, 0x1d2b42, 0x9cc0ff),
            Tone::Green => (0xe3f4e8, 0x137333, 0x1b3224, 0x7fd69a),
            Tone::Amber => (0xfeefe0, 0x9a4a00, 0x3a2b1c, 0xffb871),
            Tone::Violet => (0xf0eefa, 0x5b4bb7, 0x2a2640, 0xc2b8ff),
            Tone::Rose => (0xfdecf6, 0xa02a6e, 0x3a2232, 0xff9fd3),
        };
        let rgb =
            |value: u32| Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8);
        if dark {
            (rgb(dark_fg), rgb(dark_bg))
        } else {
            (rgb(light_fg), rgb(light_bg))
        }
    }
}

/// Soft colored status pill, like the course badges of the reference design.
fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let dark = ui.visuals().dark_mode;
    Frame::new()
        .fill(color.gamma_multiply(if dark { 0.24 } else { 0.13 }))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(11.0)
                    .color(theme::accent_text(color, dark))
                    .strong(),
            );
        });
}

fn progress_bar(ui: &mut egui::Ui, fraction: f32, color: Color32) {
    let width = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
    let radius = CornerRadius::same(3);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, theme::soft_fill(ui));
    let fraction = fraction.clamp(0.0, 1.0);
    let filled = rect.width() * fraction;
    if filled > 0.0 {
        let mut fill = rect;
        fill.set_width(filled.max(6.0).min(rect.width()));
        painter.rect_filled(fill, radius, color);
    }
}

/// Thin horizontal line between two settings, rows or sections.
fn row_divider(ui: &mut egui::Ui) {
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(12.0);
}

/// Small light pill for a time (log, errors), like the time boxes of the
/// reference calendar.
fn time_pill(ui: &mut egui::Ui, text: &str) {
    Frame::new()
        .fill(theme::subtle_fill(ui))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(11.5)
                    .color(theme::muted_text(ui))
                    .monospace(),
            );
        });
}

/// Left-aligned label truncated to `width` (unlike `add_sized`, which centers
/// the text in the given box).
fn truncated_label(ui: &mut egui::Ui, text: RichText, width: f32, height: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.add(egui::Label::new(text).truncate());
        },
    );
}

/// Shortens a label to `max_chars` characters with an ellipsis.
fn short_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut short: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    short.push('…');
    short
}

/// File name part of a changed path (Windows and Unix separators).
fn change_file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

fn short_id(id: &str) -> String {
    let short: String = id.chars().take(7).collect();
    if id.chars().count() > 7 {
        format!("{short}…")
    } else {
        short
    }
}

fn dev_name<'a>(devs: &'a [Dev], id: &'a str) -> &'a str {
    devs.iter()
        .find(|dev| dev.id == id)
        .map(Dev::display_name)
        .unwrap_or(id)
}

fn dir_status_color(dir: &Dir, accent: Color32) -> Color32 {
    if dir.paused {
        return theme::WARNING;
    }
    if dir.is_unshared() {
        return theme::WARNING;
    }
    match dir.status {
        DirStatus::OutOfSync => theme::ERROR,
        DirStatus::Idle => theme::SECONDARY,
        DirStatus::Scanning
        | DirStatus::WaitingToScan
        | DirStatus::WaitingToSync
        | DirStatus::PreparingToSync
        | DirStatus::Synchronizing
        | DirStatus::Cleaning
        | DirStatus::WaitingToClean => accent,
        DirStatus::Unknown => Color32::GRAY,
    }
}

fn dir_status_label(dir: &Dir) -> String {
    if dir.paused {
        return "En pause".to_string();
    }
    if dir.is_unshared() {
        return "Non partagé".to_string();
    }
    match dir.status {
        DirStatus::Unknown => {
            if dir.raw_status.is_empty() {
                "Inconnu".to_string()
            } else {
                dir.raw_status.clone()
            }
        }
        DirStatus::Idle => {
            if dir.receive_only_stats.total > 0 {
                match dir.dir_type {
                    DirType::ReceiveOnly => return "Ajouts locaux".to_string(),
                    DirType::ReceiveEncrypted => return "Éléments inattendus".to_string(),
                    _ => {}
                }
            }
            "À jour".to_string()
        }
        DirStatus::Scanning => {
            if dir.scanning_percentage > 0 {
                if dir.scanning_rate_bps != 0.0 {
                    format!(
                        "Analyse ({} %, {})",
                        dir.scanning_percentage,
                        format_rate(dir.scanning_rate_bps)
                    )
                } else {
                    format!("Analyse ({} %)", dir.scanning_percentage)
                }
            } else {
                "Analyse…".to_string()
            }
        }
        DirStatus::WaitingToScan => "En attente d'analyse".to_string(),
        DirStatus::WaitingToSync => "En attente de synchronisation".to_string(),
        DirStatus::PreparingToSync => "Préparation de la synchronisation".to_string(),
        DirStatus::Synchronizing => {
            if dir.needed_stats.bytes > 0 {
                format!(
                    "Synchronisation ({} %, {})",
                    dir.completion_percentage(),
                    format_size(dir.needed_stats.bytes)
                )
            } else {
                "Synchronisation…".to_string()
            }
        }
        DirStatus::Cleaning => "Nettoyage des versions".to_string(),
        DirStatus::WaitingToClean => "En attente de nettoyage".to_string(),
        DirStatus::OutOfSync => "Pas à jour".to_string(),
    }
}

fn dev_status_color(dev: &Dev, accent: Color32) -> Color32 {
    if dev.paused && dev.status != DevStatus::ThisDevice {
        return theme::WARNING;
    }
    match dev.status {
        DevStatus::Idle => theme::SECONDARY,
        DevStatus::Synchronizing => accent,
        DevStatus::ThisDevice => accent,
        DevStatus::Disconnected => Color32::GRAY,
        DevStatus::Rejected => theme::ERROR,
        DevStatus::Unknown => Color32::GRAY,
    }
}

fn dev_status_label(dev: &Dev) -> String {
    if dev.paused && dev.status != DevStatus::ThisDevice {
        return "En pause".to_string();
    }
    match dev.status {
        DevStatus::Unknown => "Inconnu".to_string(),
        DevStatus::Disconnected => "Déconnecté".to_string(),
        DevStatus::ThisDevice => "Cet appareil".to_string(),
        DevStatus::Idle => "Connecté".to_string(),
        DevStatus::Synchronizing => "Synchronisation".to_string(),
        DevStatus::Rejected => "Refusé".to_string(),
    }
}

fn completion_text(name: &str, completion: &Completion) -> String {
    if completion.needed.is_null() {
        format!("{name} : à jour")
    } else {
        format!(
            "{name} : {:.0} % (reste {})",
            completion.percentage,
            format_size(completion.needed.bytes)
        )
    }
}

fn action_label(action: &str) -> &str {
    match action {
        "added" => "ajouté",
        "modified" => "modifié",
        "deleted" => "supprimé",
        "" => "changé",
        other => other,
    }
}

fn short_time(time: Option<DateTime<Utc>>) -> String {
    match time {
        Some(time) => time.format("%H:%M:%S").to_string(),
        None => "—".to_string(),
    }
}

fn relative_time(time: Option<DateTime<Utc>>) -> String {
    let Some(time) = time else {
        return "—".to_string();
    };
    let seconds = (Utc::now() - time).num_seconds();
    if seconds < 60 {
        return "à l'instant".to_string();
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("il y a {minutes} min");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("il y a {hours} h");
    }
    let days = hours / 24;
    if days < 30 {
        return format!("il y a {days} j");
    }
    time.format("%d/%m/%Y").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn french_labels_and_time() {
        assert_eq!(action_label("added"), "ajouté");
        assert_eq!(action_label("deleted"), "supprimé");
        assert_eq!(action_label("moved"), "moved");
        assert_eq!(short_time(None), "—");
        assert_eq!(relative_time(None), "—");
        assert_eq!(
            relative_time(Some(Utc::now() - chrono::Duration::seconds(10))),
            "à l'instant"
        );
        assert_eq!(
            relative_time(Some(Utc::now() - chrono::Duration::minutes(5))),
            "il y a 5 min"
        );
        assert_eq!(short_id("AAAA-BBBB-CCCC"), "AAAA-BB…");
        assert_eq!(short_id("ABCDEFG"), "ABCDEFG");
        assert_eq!(log_level(3).0, "ERREUR");
        assert_eq!(log_level(1).0, "INFO");
        // The log time is shown in the local time zone, not in UTC.
        let local = chrono::DateTime::parse_from_rfc3339("2026-12-30T18:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%H:%M:%S")
            .to_string();
        assert_eq!(
            log_line_text(&LogEntry {
                when: "2026-12-30T18:00:00Z".to_string(),
                message: "prêt".to_string(),
                level: 2,
                logger_name: "main".to_string(),
            }),
            format!("{local} AVERT. main prêt")
        );
    }

    #[test]
    fn search_filters_folders_and_devices() {
        let dir = Dir {
            id: "docs".to_string(),
            label: "Documents".to_string(),
            path: "C:\\Users\\moi\\Documents".to_string(),
            ..Default::default()
        };
        assert!(folder_matches(&dir, ""));
        assert!(folder_matches(&dir, "  "));
        assert!(folder_matches(&dir, "docu"));
        assert!(folder_matches(&dir, "DOCS"));
        assert!(folder_matches(&dir, "users\\moi"));
        assert!(!folder_matches(&dir, "photos"));

        let dev = Dev {
            id: "REMOTE-ID".to_string(),
            name: "Portable".to_string(),
            connection_address: "192.168.1.20:22000".to_string(),
            addresses: vec!["dynamic".to_string(), "10.0.0.2:22000".to_string()],
            ..Default::default()
        };
        assert!(device_matches(&dev, ""));
        assert!(device_matches(&dev, "port"));
        assert!(device_matches(&dev, "remote-id"));
        assert!(device_matches(&dev, "192.168"));
        assert!(device_matches(&dev, "10.0.0.2"));
        assert!(!device_matches(&dev, "bureau"));
    }

    #[test]
    fn folder_and_device_editors_build_drafts() {
        let dir = Dir {
            id: "docs".to_string(),
            label: "Documents".to_string(),
            path: "/tmp/docs".to_string(),
            dir_type: DirType::SendOnly,
            device_ids: vec!["REMOTE".to_string()],
            ..Default::default()
        };
        let editor = FolderEditor::from_dir(&dir);
        let draft = editor.draft("/tmp/docs".to_string());
        assert_eq!(draft.original_id.as_deref(), Some("docs"));
        assert_eq!(draft.dir_type, "sendonly");
        assert_eq!(draft.shared_devices, vec!["REMOTE".to_string()]);

        let dev = Dev {
            id: "REMOTE".to_string(),
            name: "Portable".to_string(),
            addresses: vec!["dynamic".to_string(), "192.168.1.2:22000".to_string()],
            ..Default::default()
        };
        let editor = DeviceEditor::from_dev(&dev, &[dir]);
        let draft = editor.draft();
        assert_eq!(draft.original_id.as_deref(), Some("REMOTE"));
        assert_eq!(draft.name, "Portable");
        assert_eq!(
            draft.addresses,
            vec!["dynamic".to_string(), "192.168.1.2:22000".to_string()]
        );
        assert_eq!(draft.shared_folders, vec!["docs".to_string()]);
        assert_eq!(
            split_addresses("dynamic, 10.0.0.2:22000; localhost"),
            vec!["dynamic", "10.0.0.2:22000", "localhost"]
        );

        let new_folder = FolderEditor::new();
        assert_eq!(
            new_folder.draft("/tmp/new".to_string()).dir_type,
            "sendreceive"
        );
        assert_eq!(new_folder.draft("/tmp/new".to_string()).original_id, None);
        assert_eq!(
            DeviceEditor::new().draft().addresses,
            vec!["dynamic".to_string()]
        );
    }

    #[test]
    fn folder_path_expands_home_and_refuses_relative_paths() {
        // The home path must be absolute on the system that runs the test.
        let home = if cfg!(windows) {
            Path::new(r"C:\Users\morgan")
        } else {
            Path::new("/home/morgan")
        };
        let home_text = home.display().to_string();
        let expected = home
            .join("Sync")
            .join("Documents")
            .display()
            .to_string();
        assert_eq!(
            resolve_folder_path("~/Sync/Documents", Some(home)).unwrap(),
            expected
        );
        assert_eq!(resolve_folder_path("~", Some(home)).unwrap(), home_text);
        let absolute = home.join("var").join("sync").join("docs");
        let absolute_text = absolute.display().to_string();
        assert_eq!(
            resolve_folder_path(&format!("  {absolute_text}  "), Some(home)).unwrap(),
            absolute_text
        );
        assert_eq!(
            resolve_folder_path(&format!("\"{absolute_text}\""), Some(home)).unwrap(),
            absolute_text
        );
        // A relative path would be created inside the working directory of
        // Syncthing: it is refused with a clear message.
        let err = resolve_folder_path("test", Some(home)).unwrap_err();
        assert!(err.contains("chemin complet"), "{err}");
        // The example uses the real home folder of the user.
        assert!(
            err.contains(&home.join("Documents").display().to_string()),
            "{err}"
        );
        let err = resolve_folder_path("../Partages/Exemple", Some(home)).unwrap_err();
        assert!(err.contains("chemin complet"), "{err}");
        let err = resolve_folder_path("~moi/test", Some(home)).unwrap_err();
        assert!(err.contains('~'), "{err}");
        let err = resolve_folder_path("~/test", None).unwrap_err();
        assert!(err.contains("dossier personnel"), "{err}");
        assert!(resolve_folder_path("   ", Some(home)).is_err());
        // Non-conventional characters are refused before anything is created.
        let forbidden = format!("{}<test>", home.display());
        let err = resolve_folder_path(&forbidden, Some(home)).unwrap_err();
        assert!(err.contains("caractère interdit"), "{err}");
        let err = resolve_folder_path("~/Sync/Test*", Some(home)).unwrap_err();
        assert!(err.contains("caractère interdit"), "{err}");
    }

    #[test]
    fn editor_modal_fits_the_screen_without_scrolling() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1040.0, 720.0),
            )),
            ..Default::default()
        };
        let mut sizes = (0.0, 0.0);
        for _ in 0..3 {
            let mut output = ctx.run_ui(input.clone(), |ui| {
                let ui_ctx = ui.ctx().clone();
                sizes = editor_modal(&ui_ctx, "test_modal", Color32::GRAY, |ui| {
                    // A form as tall as the folder editor.
                    for _ in 0..30 {
                        ui.label("Ligne du formulaire");
                    }
                });
            });
            output.textures_delta.clear();
        }
        let (content, visible) = sizes;
        assert!(content > 500.0, "content too small: {content}");
        assert!(
            content <= visible + 0.5,
            "the modal scrolls: content {content} > visible {visible}"
        );
    }

    #[test]
    fn device_ids_are_checked_before_sending() {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let valid: String = (0..56)
            .map(|index| alphabet[index % alphabet.len()] as char)
            .collect();
        assert!(valid_device_id(&valid));
        assert!(!valid_device_id(&valid[..55]));
        assert!(!valid_device_id("test"));
        assert!(!valid_device_id(&valid.to_lowercase()));
        assert!(!valid_device_id("POBSXEU4PZMCJIC3RRXYOSRK7ANHYT6EGDESDKZ3D4NNQZYC2TU63VAV1"));
        // A new device starts with an empty ID: the user pastes the other one.
        assert!(DeviceEditor::new().id.is_empty());
    }

    #[test]
    fn editor_modal_recovers_its_size_after_the_window_grows() {
        let ctx = egui::Context::default();
        let run = |width: f32, height: f32| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, height),
                )),
                time: Some(0.0),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let ui_ctx = ui.ctx().clone();
                editor_modal(&ui_ctx, "resize_modal", Color32::GRAY, |ui| {
                    for _ in 0..30 {
                        ui.label("Ligne du formulaire");
                    }
                });
            });
            output.textures_delta.clear();
        };
        // Settle the window at the content size on a tall screen.
        for _ in 0..4 {
            run(1040.0, 720.0);
        }
        let full = {
            let sizes = modal_sizes();
            sizes.last().unwrap().2
        };
        // Shrink the main window: the modal is clamped to the small screen.
        for _ in 0..4 {
            run(1040.0, 300.0);
        }
        let small = modal_sizes().last().unwrap().2;
        assert!(small < full, "modal did not shrink: {small} vs {full}");
        // Grow the main window again: the modal takes its normal size back.
        for _ in 0..6 {
            run(1040.0, 720.0);
        }
        let grown = modal_sizes().last().unwrap().2;
        assert!(
            (grown - full).abs() < 2.0,
            "modal stayed small after growing: {grown} vs {full}"
        );
    }

    #[test]
    fn folder_ids_are_generated_as_share_ids() {
        let first = generate_folder_id();
        let second = generate_folder_id();
        assert_ne!(first, second);
        for id in [&first, &second] {
            assert_eq!(id.len(), 11, "{id}");
            assert_eq!(id.as_bytes()[5], b'-', "{id}");
            assert!(
                id.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{id}"
            );
        }
        // A new folder editor already has its ID: the user does not type it.
        let editor = FolderEditor::new();
        assert!(!editor.id.is_empty());
        assert_eq!(editor.draft("/tmp/new".to_string()).id, editor.id);
    }
}

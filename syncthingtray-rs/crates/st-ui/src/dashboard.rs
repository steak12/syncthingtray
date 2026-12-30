//! Drawing of the main desktop interface: summary bar, quick actions and the
//! pages (overview, folders, devices, traffic, journal).

use chrono::{DateTime, Utc};
use egui::{Color32, CornerRadius, Frame, Margin, RichText};
use st_core::client::LogEntry;
use st_core::model::{Completion, DownloadItem, FileChange};
use st_core::{
    compute_percentage, format_rate, format_size, parse_time, Dev, DevStatus, Dir, DirStatus,
    DirType, OverallStatus, SystemError,
};

use crate::app::Action;
use crate::session::{Command, SessionSnapshot};
use crate::theme;

/// Vertical gap between two cards of a page.
const CARD_GAP: f32 = 12.0;

// ---------------------------------------------------------------------------
// Summary bar
// ---------------------------------------------------------------------------

/// Top bar shown on every main page: connection state, key figures and the
/// connection error with a retry button when offline.
pub fn summary_bar(
    ui: &mut egui::Ui,
    snapshot: Option<&SessionSnapshot>,
    accent: Color32,
    actions: &mut Vec<Action>,
) {
    theme::card(ui, |ui| {
        let Some(snapshot) = snapshot else {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label(RichText::new("Connexion à Syncthing…").strong());
            });
            return;
        };
        let (label, color) = overall_label(snapshot, accent);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.add_space(4.0);
                status_dot(ui, color);
            });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(label).size(18.0).color(color).strong());
                ui.label(RichText::new(&snapshot.url).size(12.5).weak());
            });
        });
        if snapshot.connected {
            let dirs = snapshot.dirs.len();
            let remotes = snapshot
                .devs
                .iter()
                .filter(|dev| dev.is_connected())
                .count();
            let needed: u64 = snapshot.dirs.iter().map(|dir| dir.needed_stats.bytes).sum();
            let global: u64 = snapshot.dirs.iter().map(|dir| dir.global_stats.bytes).sum();
            let completion = compute_percentage(global, needed);
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(28.0, 8.0);
                kpi(ui, "Complété", format!("{completion} %"), accent, 90.0);
                kpi(
                    ui,
                    "Dossiers · appareils",
                    format!("{dirs} · {remotes} connecté{}", if remotes > 1 { "s" } else { "" }),
                    accent,
                    160.0,
                );
                kpi(
                    ui,
                    "Trafic",
                    format!(
                        "↓ {}  ↑ {}",
                        format_rate(snapshot.incoming_rate_bps),
                        format_rate(snapshot.outgoing_rate_bps)
                    ),
                    accent,
                    220.0,
                );
                kpi(ui, "À recevoir", format_size(needed), accent, 120.0);
            });
        }
        if let Some(error) = &snapshot.error {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(error).color(theme::ERROR));
                if ui.button("Réessayer").clicked() {
                    actions.push(Action::Session(Command::Refresh));
                }
            });
        }
    });
}

fn overall_label(snapshot: &SessionSnapshot, accent: Color32) -> (&'static str, Color32) {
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

/// Fixed-width key figure: a small label above a strong value. The width is
/// explicit so the text never wraps letter by letter in tight layouts.
fn kpi(ui: &mut egui::Ui, label: &str, value: String, color: Color32, width: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 44.0),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(label).size(12.0).weak());
            ui.label(RichText::new(value).size(17.0).color(color).strong());
        },
    );
}

fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 6.0, color.gamma_multiply(0.25));
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

/// Page heading with a short description, shown above the cards of a page.
fn page_title(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(24.0).strong());
    ui.label(RichText::new(subtitle).size(13.5).weak());
    ui.add_space(CARD_GAP);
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
) {
    let Some(snapshot) = snapshot else {
        ui.label(RichText::new("En attente de Syncthing…").weak());
        return;
    };
    quick_actions_ui(ui, snapshot, actions);
    if !snapshot.errors.is_empty() {
        ui.add_space(CARD_GAP);
        errors_card(ui, &snapshot.errors, snapshot.connected, actions);
    }
    if !snapshot.connected {
        return;
    }
    ui.add_space(CARD_GAP);
    theme::card(ui, |ui| {
        section_title(ui, &format!("Dossiers ({})", snapshot.dirs.len()));
        ui.add_space(6.0);
        if snapshot.dirs.is_empty() {
            ui.label(RichText::new("Aucun dossier configuré dans Syncthing.").weak());
        }
        for dir in &snapshot.dirs {
            folder_row(ui, dir, accent);
            ui.add_space(4.0);
        }
    });
    ui.add_space(CARD_GAP);
    theme::card(ui, |ui| {
        section_title(ui, "Appareils");
        ui.add_space(6.0);
        for dev in &snapshot.devs {
            device_row(ui, dev, &snapshot.my_id, accent);
            ui.add_space(4.0);
        }
    });
    ui.add_space(CARD_GAP);
    traffic_card(ui, snapshot, accent);
    if !active_downloads(snapshot).is_empty() {
        ui.add_space(CARD_GAP);
        downloads_card(ui, snapshot, accent);
    }
    ui.add_space(CARD_GAP);
    recent_changes_card(ui, snapshot, accent);
}

fn quick_actions_ui(ui: &mut egui::Ui, snapshot: &SessionSnapshot, actions: &mut Vec<Action>) {
    theme::card(ui, |ui| {
        section_title(ui, "Actions rapides");
        ui.add_space(6.0);
        let online = snapshot.connected;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    online && !snapshot.dirs.is_empty(),
                    egui::Button::new("Tout analyser"),
                )
                .clicked()
            {
                for dir in &snapshot.dirs {
                    actions.push(Action::Session(Command::Rescan {
                        folder: dir.id.clone(),
                    }));
                }
            }
            let all_paused = !snapshot.dirs.is_empty()
                && snapshot
                    .dirs
                    .iter()
                    .all(|dir| dir.paused)
                && snapshot
                    .devs
                    .iter()
                    .filter(|dev| dev.status != DevStatus::ThisDevice)
                    .all(|dev| dev.paused);
            if all_paused {
                if ui
                    .add_enabled(online, egui::Button::new("Tout reprendre"))
                    .clicked()
                {
                    actions.push(Action::Session(Command::PauseAll { paused: false }));
                }
            } else if ui
                .add_enabled(online, egui::Button::new("Tout mettre en pause"))
                .clicked()
            {
                actions.push(Action::Session(Command::PauseAll { paused: true }));
            }
            if ui
                .add_enabled(online, egui::Button::new("Actualiser"))
                .clicked()
            {
                actions.push(Action::Session(Command::Refresh));
            }
            if ui.button("Interface web").clicked() {
                actions.push(Action::OpenWebGui(snapshot.url.clone()));
            }
        });
    });
}

fn errors_card(
    ui: &mut egui::Ui,
    errors: &[SystemError],
    online: bool,
    actions: &mut Vec<Action>,
) {
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            section_title(ui, &format!("Erreurs ({})", errors.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(online, egui::Button::new("Effacer les erreurs"))
                    .clicked()
                {
                    actions.push(Action::Session(Command::ClearErrors));
                }
            });
        });
        ui.add_space(4.0);
        for error in errors.iter().rev().take(20) {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(short_time(error.when))
                        .size(12.0)
                        .weak()
                        .monospace(),
                );
                ui.label(RichText::new(&error.message).color(theme::ERROR));
            });
        }
    });
}

fn folder_row(ui: &mut egui::Ui, dir: &Dir, accent: Color32) {
    Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(dir.display_name()).size(15.5).strong());
                badge(ui, &dir_status_label(dir), dir_status_color(dir, accent));
                if dir.paused {
                    badge(ui, "En pause", theme::WARNING);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} · {}",
                            dir.dir_type_label_fr(),
                            format_size(dir.global_stats.bytes)
                        ))
                        .size(12.5)
                        .weak(),
                    );
                });
            });
            if !dir.needed_stats.is_null() || matches!(dir.status, DirStatus::Synchronizing | DirStatus::Scanning) {
                ui.add_space(4.0);
                let fraction = match dir.status {
                    DirStatus::Scanning if dir.scanning_percentage > 0 => {
                        dir.scanning_percentage as f32 / 100.0
                    }
                    _ => dir.completion_percentage() as f32 / 100.0,
                };
                progress_bar(ui, fraction, accent);
            }
            ui.add_space(2.0);
            let mut details = vec![dir.path.clone()];
            if !dir.needed_stats.is_null() {
                details.push(format!("à recevoir {}", format_size(dir.needed_stats.bytes)));
            }
            if dir.pull_error_count > 0 {
                details.push(format!("{} erreur(s)", dir.pull_error_count));
            }
            ui.label(RichText::new(details.join(" — ")).size(12.5).weak());
        });
}

fn device_row(ui: &mut egui::Ui, dev: &Dev, my_id: &str, accent: Color32) {
    Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(dev.display_name()).size(15.5).strong());
                badge(ui, &dev_status_label(dev), dev_status_color(dev, accent));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "↓ {} · ↑ {}",
                            format_size(dev.total_incoming_traffic),
                            format_size(dev.total_outgoing_traffic)
                        ))
                        .size(12.5)
                        .weak(),
                    );
                });
            });
            let mut details = Vec::new();
            if dev.id != my_id {
                details.push(short_id(&dev.id));
            }
            if dev.is_connected() && !dev.connection_address.is_empty() {
                details.push(format!(
                    "{} ({})",
                    dev.connection_address,
                    if dev.connection_local { "local" } else { "distant" }
                ));
            } else if !dev.is_connected() && dev.status != DevStatus::ThisDevice {
                details.push(format!("vu {}", relative_time(dev.last_seen)));
            }
            if !details.is_empty() {
                ui.label(RichText::new(details.join(" — ")).size(12.5).weak());
            }
            if dev.is_connected() && !dev.overall_completion.needed.is_null() {
                ui.add_space(4.0);
                progress_bar(
                    ui,
                    dev.overall_completion.percentage as f32 / 100.0,
                    accent,
                );
                ui.label(
                    RichText::new(format!(
                        "{:.0} % — reste {}",
                        dev.overall_completion.percentage,
                        format_size(dev.overall_completion.needed.bytes)
                    ))
                    .size(12.5)
                    .weak(),
                );
            }
        });
}

fn recent_changes_card(ui: &mut egui::Ui, snapshot: &SessionSnapshot, _accent: Color32) {
    theme::card(ui, |ui| {
        section_title(ui, "Changements récents");
        ui.add_space(6.0);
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
            ui.label(RichText::new("Aucun changement récent.").weak());
            return;
        }
        for (folder, change) in changes.into_iter().take(15) {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(short_time(change.time))
                        .size(12.0)
                        .weak()
                        .monospace(),
                );
                ui.label(
                    RichText::new(format!("{} — {}", folder, change.path)).size(13.5),
                );
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        action_label(&change.action),
                        if change.local { "local" } else { "distant" }
                    ))
                    .size(12.0)
                    .weak(),
                );
            });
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
) {
    page_title(ui, "Dossiers", "Dossiers partagés par Syncthing.");
    let Some(snapshot) = snapshot else {
        ui.label(RichText::new("En attente de Syncthing…").weak());
        return;
    };
    if !snapshot.connected {
        ui.label(RichText::new("Syncthing n'est pas connecté.").weak());
        return;
    }
    if snapshot.dirs.is_empty() {
        theme::card(ui, |ui| {
            section_title(ui, "Aucun dossier");
            ui.add_space(4.0);
            ui.label(RichText::new("Aucun dossier configuré dans Syncthing.").weak());
        });
        return;
    }
    for dir in &snapshot.dirs {
        folder_card(ui, dir, snapshot, accent, actions);
        ui.add_space(CARD_GAP);
    }
}

fn folder_card(
    ui: &mut egui::Ui,
    dir: &Dir,
    snapshot: &SessionSnapshot,
    accent: Color32,
    actions: &mut Vec<Action>,
) {
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(dir.display_name()).size(18.0).strong());
            badge(ui, &dir_status_label(dir), dir_status_color(dir, accent));
            if dir.paused {
                badge(ui, "En pause", theme::WARNING);
            }
            if dir.is_unshared() {
                badge(ui, "Non partagé", theme::WARNING);
            }
        });
        ui.label(RichText::new(&dir.path).size(12.5).weak());
        ui.add_space(6.0);

        if !dir.needed_stats.is_null()
            || matches!(
                dir.status,
                DirStatus::Synchronizing | DirStatus::Scanning | DirStatus::PreparingToSync
            )
        {
            let fraction = match dir.status {
                DirStatus::Scanning if dir.scanning_percentage > 0 => {
                    dir.scanning_percentage as f32 / 100.0
                }
                _ => dir.completion_percentage() as f32 / 100.0,
            };
            progress_bar(ui, fraction, accent);
            ui.add_space(4.0);
        }

        summary_row(ui, "Type", dir.dir_type_label_fr());
        summary_row(
            ui,
            "Taille globale",
            &format!(
                "{} ({} fichiers, {} dossiers)",
                format_size(dir.global_stats.bytes),
                dir.global_stats.files + dir.global_stats.symlinks,
                dir.global_stats.dirs
            ),
        );
        summary_row(
            ui,
            "Taille locale",
            &format!(
                "{} ({} fichiers)",
                format_size(dir.local_stats.bytes),
                dir.local_stats.files + dir.local_stats.symlinks
            ),
        );
        if !dir.needed_stats.is_null() {
            summary_row(
                ui,
                "À recevoir",
                &format!(
                    "{} ({} éléments)",
                    format_size(dir.needed_stats.bytes),
                    dir.needed_stats.total
                ),
            );
        }
        summary_row(ui, "Dernière analyse", &relative_time(dir.last_scan_time));
        if !dir.last_file_name.is_empty() {
            let mut text = format!(
                "{} ({})",
                dir.last_file_name,
                relative_time(dir.last_file_time)
            );
            if dir.last_file_deleted {
                text.push_str(" — supprimé");
            }
            summary_row(ui, "Dernier fichier", &text);
        }
        if !dir.device_ids.is_empty() {
            let names: Vec<&str> = dir
                .device_ids
                .iter()
                .map(|id| dev_name(&snapshot.devs, id))
                .collect();
            summary_row(ui, "Partagé avec", &names.join(", "));
        }

        if !dir.completion_by_device.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new("Appareils distants").size(12.5).weak());
            let mut ids: Vec<&String> = dir.completion_by_device.keys().collect();
            ids.sort();
            for id in ids {
                if let Some(completion) = dir.completion_by_device.get(id) {
                    ui.label(completion_text(dev_name(&snapshot.devs, id), completion));
                }
            }
        }

        if !dir.global_error.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(&dir.global_error).color(theme::ERROR));
        }
        if !dir.item_errors.is_empty() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Erreurs d'éléments ({})", dir.item_errors.len()))
                    .color(theme::ERROR)
                    .strong(),
            );
            for error in dir.item_errors.iter().take(8) {
                ui.label(
                    RichText::new(format!("{} — {}", error.path, error.message))
                        .size(13.0)
                        .color(theme::ERROR),
                );
            }
            if dir.item_errors.len() > 8 {
                ui.label(
                    RichText::new(format!("… et {} autre(s)", dir.item_errors.len() - 8)).weak(),
                );
            }
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Analyser").clicked() {
                actions.push(Action::Session(Command::Rescan {
                    folder: dir.id.clone(),
                }));
            }
            if dir.paused {
                if ui.button("Reprendre").clicked() {
                    actions.push(Action::Session(Command::SetFolderPaused {
                        folder: dir.id.clone(),
                        paused: false,
                    }));
                }
            } else if ui.button("Mettre en pause").clicked() {
                actions.push(Action::Session(Command::SetFolderPaused {
                    folder: dir.id.clone(),
                    paused: true,
                }));
            }
            if !dir.path.is_empty() && ui.button("Ouvrir le dossier").clicked() {
                actions.push(Action::OpenFolder(dir.path.clone()));
            }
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
) {
    page_title(ui, "Appareils", "Appareils configurés dans Syncthing.");
    let Some(snapshot) = snapshot else {
        ui.label(RichText::new("En attente de Syncthing…").weak());
        return;
    };
    if !snapshot.connected {
        ui.label(RichText::new("Syncthing n'est pas connecté.").weak());
        return;
    }
    if snapshot.devs.is_empty() {
        theme::card(ui, |ui| {
            section_title(ui, "Aucun appareil");
            ui.add_space(4.0);
            ui.label(RichText::new("Aucun appareil configuré dans Syncthing.").weak());
        });
        return;
    }
    for dev in &snapshot.devs {
        device_card(ui, dev, &snapshot.my_id, accent, actions);
        ui.add_space(CARD_GAP);
    }
}

fn device_card(
    ui: &mut egui::Ui,
    dev: &Dev,
    my_id: &str,
    accent: Color32,
    actions: &mut Vec<Action>,
) {
    let own = dev.status == DevStatus::ThisDevice || dev.id == my_id;
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(dev.display_name()).size(18.0).strong());
            badge(ui, &dev_status_label(dev), dev_status_color(dev, accent));
            if dev.paused && !own {
                badge(ui, "En pause", theme::WARNING);
            }
        });
        summary_row(ui, "Identifiant", &dev.id);
        if !own {
            summary_row(ui, "Statut", &dev_status_label(dev));
            if dev.is_connected() {
                let mut conn = dev.connection_address.clone();
                if !dev.connection_type.is_empty() {
                    conn.push_str(&format!(" ({})", dev.connection_type));
                }
                summary_row(
                    ui,
                    "Connexion",
                    &format!(
                        "{} — {}",
                        if dev.connection_local { "locale" } else { "distante" },
                        conn
                    ),
                );
                if !dev.client_version.is_empty() {
                    summary_row(ui, "Version", &dev.client_version);
                }
            } else {
                summary_row(ui, "Dernière vue", &relative_time(dev.last_seen));
                if !dev.disconnect_reason.is_empty() {
                    summary_row(ui, "Raison", &dev.disconnect_reason);
                }
            }
            summary_row(
                ui,
                "Trafic reçu",
                &format_size(dev.total_incoming_traffic),
            );
            summary_row(
                ui,
                "Trafic envoyé",
                &format_size(dev.total_outgoing_traffic),
            );
            if dev.is_connected() && !dev.overall_completion.needed.is_null() {
                ui.add_space(4.0);
                progress_bar(
                    ui,
                    dev.overall_completion.percentage as f32 / 100.0,
                    accent,
                );
                ui.label(
                    RichText::new(format!(
                        "{:.0} % — reste {}",
                        dev.overall_completion.percentage,
                        format_size(dev.overall_completion.needed.bytes)
                    ))
                    .size(13.0)
                    .weak(),
                );
            }
        }
        if !own {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if dev.paused {
                    if ui.button("Reprendre").clicked() {
                        actions.push(Action::Session(Command::SetDevicePaused {
                            device: dev.id.clone(),
                            paused: false,
                        }));
                    }
                } else if ui.button("Mettre en pause").clicked() {
                    actions.push(Action::Session(Command::SetDevicePaused {
                        device: dev.id.clone(),
                        paused: true,
                    }));
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Traffic page
// ---------------------------------------------------------------------------

pub fn traffic_ui(
    ui: &mut egui::Ui,
    snapshot: Option<&SessionSnapshot>,
    accent: Color32,
) {
    page_title(ui, "Trafic", "Débits et téléchargements en cours.");
    let Some(snapshot) = snapshot else {
        ui.label(RichText::new("En attente de Syncthing…").weak());
        return;
    };
    if !snapshot.connected {
        ui.label(RichText::new("Syncthing n'est pas connecté.").weak());
        return;
    }
    traffic_card(ui, snapshot, accent);
    ui.add_space(CARD_GAP);
    downloads_card(ui, snapshot, accent);
    ui.add_space(CARD_GAP);
    theme::card(ui, |ui| {
        section_title(ui, "Trafic par appareil");
        ui.add_space(6.0);
        for dev in snapshot
            .devs
            .iter()
            .filter(|dev| dev.status != DevStatus::ThisDevice)
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new(dev.display_name()).strong());
                ui.label(RichText::new(dev_status_label(dev)).weak().size(12.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!(
                        "↓ {}  ↑ {}",
                        format_size(dev.total_incoming_traffic),
                        format_size(dev.total_outgoing_traffic)
                    ));
                });
            });
        }
        if snapshot
            .devs
            .iter()
            .all(|dev| dev.status == DevStatus::ThisDevice)
        {
            ui.label(RichText::new("Aucun appareil distant configuré.").weak());
        }
    });
}

fn traffic_card(ui: &mut egui::Ui, snapshot: &SessionSnapshot, accent: Color32) {
    theme::card(ui, |ui| {
        section_title(ui, "Trafic");
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(28.0, 8.0);
            kpi(
                ui,
                "Débit entrant",
                format_rate(snapshot.incoming_rate_bps),
                accent,
                150.0,
            );
            kpi(
                ui,
                "Débit sortant",
                format_rate(snapshot.outgoing_rate_bps),
                accent,
                150.0,
            );
            kpi(
                ui,
                "Total reçu",
                format_size(snapshot.total_incoming_bytes),
                accent,
                150.0,
            );
            kpi(
                ui,
                "Total envoyé",
                format_size(snapshot.total_outgoing_bytes),
                accent,
                150.0,
            );
        });
    });
}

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

fn downloads_card(ui: &mut egui::Ui, snapshot: &SessionSnapshot, accent: Color32) {
    theme::card(ui, |ui| {
        section_title(ui, "Téléchargements en cours");
        ui.add_space(6.0);
        let downloads = active_downloads(snapshot);
        if downloads.is_empty() {
            ui.label(RichText::new("Aucun téléchargement en cours.").weak());
            return;
        }
        for (folder, item) in downloads {
            ui.horizontal(|ui| {
                ui.label(RichText::new(folder).strong());
                ui.label(RichText::new(&item.relative_path).size(13.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (done, total) = if item.bytes_total > 0 {
                        (item.bytes_done, item.bytes_total)
                    } else {
                        (item.blocks_pulled, item.total_blocks)
                    };
                    let pct = if total > 0 {
                        done.min(total) as f32 / total as f32
                    } else {
                        0.0
                    };
                    ui.label(format!("{:.0} %", pct * 100.0));
                });
            });
            let (done, total) = if item.bytes_total > 0 {
                (item.bytes_done, item.bytes_total)
            } else {
                (item.blocks_pulled, item.total_blocks)
            };
            let fraction = if total > 0 {
                done.min(total) as f32 / total as f32
            } else {
                0.0
            };
            progress_bar(ui, fraction, accent);
            ui.add_space(6.0);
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
    actions: &mut Vec<Action>,
) {
    let online = snapshot.map(|s| s.connected).unwrap_or(false);
    page_title(ui, "Journal", "Derniers messages de Syncthing.");
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            section_title(ui, "Messages récents");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(online && !loading, egui::Button::new("Actualiser"))
                    .clicked()
                {
                    actions.push(Action::Session(Command::FetchLog));
                }
                if loading {
                    ui.add(egui::Spinner::new());
                }
            });
        });
        ui.add_space(6.0);
        if log.is_empty() {
            let text = if loading {
                "Chargement du journal…"
            } else if online {
                "Journal vide."
            } else {
                "Syncthing n'est pas connecté."
            };
            ui.label(RichText::new(text).weak());
            return;
        }
        for entry in log.iter().rev().take(500) {
            let (level, color) = log_level(entry.level);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(log_time(&entry.when))
                        .size(12.0)
                        .weak()
                        .monospace(),
                );
                ui.label(
                    RichText::new(level)
                        .size(11.5)
                        .color(color)
                        .strong()
                        .monospace(),
                );
                if !entry.logger_name.is_empty() {
                    ui.label(
                        RichText::new(&entry.logger_name)
                            .size(12.0)
                            .weak()
                            .monospace(),
                    );
                }
                ui.label(RichText::new(&entry.message).size(13.5));
            });
        }
    });
}

fn log_level(level: i32) -> (&'static str, Color32) {
    match level {
        i32::MIN..=0 => ("DEBUG", Color32::GRAY),
        1 => ("INFO", Color32::GRAY),
        2 => ("AVERT.", theme::WARNING),
        _ => ("ERREUR", theme::ERROR),
    }
}

fn log_time(when: &str) -> String {
    match parse_time(when) {
        Some(time) => time.format("%H:%M:%S").to_string(),
        None => when.chars().take(8).collect(),
    }
}

// ---------------------------------------------------------------------------
// Shared widgets and texts
// ---------------------------------------------------------------------------

fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.16))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.0).color(color).strong());
        });
}

fn progress_bar(ui: &mut egui::Ui, fraction: f32, color: Color32) {
    let width = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 8.0), egui::Sense::hover());
    let radius = CornerRadius::same(4);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, ui.visuals().faint_bg_color);
    let filled = rect.width() * fraction.clamp(0.0, 1.0);
    if filled > 0.0 {
        let mut fill = rect;
        fill.set_width(filled.max(4.0).min(rect.width()));
        painter.rect_filled(fill, radius, color);
    }
}

fn summary_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [170.0, 22.0],
            egui::Label::new(RichText::new(label).size(13.5).weak()).halign(egui::Align::LEFT),
        );
        ui.label(RichText::new(value).size(14.0));
    });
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

trait DirTypeLabel {
    fn dir_type_label_fr(&self) -> &'static str;
}

impl DirTypeLabel for Dir {
    fn dir_type_label_fr(&self) -> &'static str {
        match self.dir_type {
            DirType::SendReceive => "Envoyer et recevoir",
            DirType::SendOnly => "Envoyer seulement",
            DirType::ReceiveOnly => "Recevoir seulement",
            DirType::ReceiveEncrypted => "Recevoir chiffré",
            DirType::Unknown => "Inconnu",
        }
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
    }
}

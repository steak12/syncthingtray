//! Application state and egui screens of the first-run wizard and the settings.
//!
//! The shell (`st-desktop`) owns the window and runs the actions returned by
//! [`StApp::ui`] off the UI thread, then sends the results back with
//! [`StApp::handle`].

use std::path::{Path, PathBuf};

use egui::{Color32, RichText};
use st_core::client::LogEntry;
use st_core::settings::{AppSettings, ThemeMode, APP_DIR, APP_NAME};
use st_core::{autostart, launcher, ClientConfig, ConnectionSettings};

use crate::dashboard;
use crate::session::{Command, SessionSnapshot, SessionUpdate};
use crate::theme;
use crate::wizard::{self, ConnectionInfo};

/// Work the shell has to do outside the UI thread.
#[derive(Debug, Clone)]
pub enum Action {
    /// Test the connection with these client settings.
    TestConnection(ClientConfig),
    /// Start the Syncthing binary.
    LaunchSyncthing {
        program: PathBuf,
        args: Vec<String>,
        home: Option<PathBuf>,
    },
    /// Start (or restart) the background session with these connection settings.
    StartSession(ConnectionSettings),
    /// Send a command to the running background session.
    Session(Command),
    /// Open a folder in the file manager of the system.
    OpenFolder(String),
    /// Open the Syncthing web interface in the browser.
    OpenWebGui(String),
}

/// Result sent back by the shell after an [`Action`].
#[derive(Debug)]
pub enum Message {
    ConnectionTested(Result<ConnectionInfo, String>),
    LauncherStarted(Result<(), String>),
    /// Snapshot, log or notice from the background session.
    Session(SessionUpdate),
}

/// Which screen is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Wizard,
    Main,
}

/// Page of the main interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Folders,
    Devices,
    Journal,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardStep {
    Welcome,
    Connection,
    Launcher,
    Finish,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TestState {
    Idle,
    Running,
    Ok(String),
    Failed(String),
}

/// State of the interface: settings being edited, wizard steps and test result.
pub struct StApp {
    settings_path: PathBuf,
    exe: PathBuf,
    settings: AppSettings,
    /// Edit buffer of the settings page. Appearance, notifications and
    /// launcher settings are saved at once. Connection fields are saved when
    /// the user leaves the field, tests the connection or leaves the page,
    /// so typing never restarts the session.
    settings_draft: AppSettings,
    /// Autostart state last applied for this user.
    autostart_applied: bool,
    screen: Screen,
    page: Page,
    session: Option<Box<SessionSnapshot>>,
    /// Connection settings of the session last asked to the shell.
    session_config: Option<ConnectionSettings>,
    log: Vec<LogEntry>,
    log_loading: bool,
    log_stale: bool,
    wizard_step: WizardStep,
    draft: AppSettings,
    detection: Option<wizard::Detection>,
    test: TestState,
    show_api_key: bool,
    show_password: bool,
    /// Native window theme last sent to the shell.
    window_theme: Option<egui::SystemTheme>,
    notice: Option<(String, bool)>,
    /// Inline editors of folders and devices, plus page changes from menus.
    management: dashboard::Management,
}

impl StApp {
    /// Loads the settings; starts with the wizard on the first run.
    pub fn new(settings_path: PathBuf, exe: PathBuf) -> Self {
        let settings = AppSettings::load(&settings_path);
        let screen = if settings.wizard_completed {
            Screen::Main
        } else {
            Screen::Wizard
        };
        Self {
            settings_path,
            exe,
            autostart_applied: settings.autostart,
            settings_draft: settings.clone(),
            settings,
            screen,
            page: Page::Overview,
            session: None,
            session_config: None,
            log: Vec::new(),
            log_loading: false,
            log_stale: true,
            wizard_step: WizardStep::Welcome,
            draft: AppSettings::default(),
            detection: None,
            test: TestState::Idle,
            show_api_key: false,
            show_password: false,
            window_theme: None,
            notice: None,
            management: dashboard::Management::default(),
        }
    }

    /// Current screen, for tests and the shell.
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// Handles a result sent by the shell.
    pub fn handle(&mut self, message: Message) {
        match message {
            Message::ConnectionTested(result) => {
                self.test = match result {
                    Ok(info) => TestState::Ok(success_message(&info)),
                    Err(message) => TestState::Failed(message),
                };
            }
            Message::LauncherStarted(result) => match result {
                Ok(()) => {
                    self.notice = Some((
                        "Syncthing est démarré. Patiente un instant, puis teste la connexion."
                            .to_string(),
                        true,
                    ));
                }
                Err(message) => {
                    self.notice = Some((format!("Impossible de démarrer Syncthing : {message}"), false))
                }
            },
            Message::Session(update) => match update {
                SessionUpdate::Snapshot(snapshot) => self.session = Some(snapshot),
                SessionUpdate::Log(log) => {
                    self.log = log;
                    self.log_loading = false;
                }
                SessionUpdate::Notice { text, ok } => {
                    self.log_loading = false;
                    if !ok {
                        // The folder or device editor stays open for correction.
                        self.management.editor_failed(&text);
                    }
                    self.notice = Some((text, ok));
                }
                SessionUpdate::EditorDone => self.management.editor_done(),
            },
        }
    }

    /// Draws the whole window and returns the actions to run.
    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> Vec<Action> {
        // The settings page previews the theme and accent of its draft.
        let (theme_mode, accent_setting) =
            if self.screen == Screen::Main && self.page == Page::Settings {
                (self.settings_draft.theme, self.settings_draft.accent.clone())
            } else {
                (self.settings.theme, self.settings.accent.clone())
            };
        let dark = theme::apply(ctx, theme_mode, &accent_setting);
        // The root `ui` was built before `apply`; give it the new style now.
        ui.set_style(ctx.global_style());
        // Make the native window frame (title bar on Windows) follow the theme.
        let window_theme = match theme_mode {
            ThemeMode::Light => egui::SystemTheme::Light,
            ThemeMode::Dark => egui::SystemTheme::Dark,
            ThemeMode::System => egui::SystemTheme::SystemDefault,
        };
        if self.window_theme != Some(window_theme) {
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(window_theme));
            self.window_theme = Some(window_theme);
        }
        let mut actions = Vec::new();
        let accent = theme::accent_color(&accent_setting, dark);
        let navigation_frame = egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(egui::Margin::same(18));
        egui::Panel::left("navigation")
            .exact_size(224.0)
            .resizable(false)
            .frame(navigation_frame)
            .show(ui, |ui| self.navigation_ui(ui, accent));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::same(24)),
            )
            .show(ui, |ui| {
                if self.screen == Screen::Wizard {
                    self.wizard_ui(ui, accent, &mut actions);
                    return;
                }
                self.ensure_session(&mut actions);
                egui::Panel::top("summary_bar")
                    .frame(
                        egui::Frame::new()
                            .fill(ui.visuals().panel_fill)
                            .inner_margin(egui::Margin {
                                left: 0,
                                right: 0,
                                top: 0,
                                bottom: 16,
                            }),
                    )
                    .show(ui, |ui| {
                        dashboard::summary_bar(
                            ui,
                            self.session.as_deref(),
                            accent,
                            &mut actions,
                            &mut self.management,
                        );
                    });
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(ui.visuals().panel_fill))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.page_ui(ui, accent, &mut actions));
                    });
            });
        // Folder and device editors open as a modal window over the interface.
        dashboard::editors_ui(
            ctx,
            self.session.as_deref(),
            accent,
            &mut actions,
            &mut self.management,
        );
        actions
    }

    /// Asks the shell to (re)start the session when the connection settings
    /// changed or when the main interface is shown again.
    fn ensure_session(&mut self, actions: &mut Vec<Action>) {
        if !self.settings.wizard_completed {
            return;
        }
        if self.session_config.as_ref() == Some(&self.settings.connection) {
            return;
        }
        self.session_config = Some(self.settings.connection.clone());
        self.session = None;
        self.log.clear();
        self.log_loading = false;
        self.log_stale = true;
        actions.push(Action::StartSession(self.settings.connection.clone()));
    }

    /// Draws the current page of the main interface.
    fn page_ui(&mut self, ui: &mut egui::Ui, accent: Color32, actions: &mut Vec<Action>) {
        let online = self
            .session
            .as_deref()
            .map(|snapshot| snapshot.connected)
            .unwrap_or(false);
        if self.page == Page::Journal && self.log_stale && online {
            self.log_stale = false;
            self.log_loading = true;
            actions.push(Action::Session(Command::FetchLog));
        }
        let before = actions.len();
        match self.page {
            Page::Overview => dashboard::overview_ui(
                ui,
                self.session.as_deref(),
                accent,
                actions,
                &mut self.management,
            ),
            Page::Folders => dashboard::folders_ui(
                ui,
                self.session.as_deref(),
                accent,
                actions,
                &mut self.management,
            ),
            Page::Devices => dashboard::devices_ui(
                ui,
                self.session.as_deref(),
                accent,
                actions,
                &mut self.management,
            ),
            Page::Journal => dashboard::journal_ui(
                ui,
                self.session.as_deref(),
                &self.log,
                self.log_loading,
                actions,
            ),
            Page::Settings => self.settings_page_ui(ui, actions),
        }
        for action in &actions[before..] {
            if matches!(action, Action::Session(Command::FetchLog)) {
                self.log_loading = true;
            }
        }
        // The settings page shows the notice under its header.
        if self.page != Page::Settings {
            self.notice_ui(ui);
        }
        // A context menu asked to show the page of an editor.
        if let Some(page) = self.management.goto.take() {
            self.page = page;
            self.notice = None;
        }
    }

    // --- wizard ---------------------------------------------------------

    fn restart_wizard(&mut self) {
        self.screen = Screen::Wizard;
        self.wizard_step = WizardStep::Welcome;
        self.test = TestState::Idle;
        self.notice = None;
        self.management = dashboard::Management::default();
    }

    /// Runs the detection and goes to the connection step.
    fn detect_and_continue(&mut self) {
        let detection = wizard::detect();
        let mut draft = self.settings.clone();
        draft.wizard_completed = false;
        if detection.config_file.is_some() {
            draft.connection.url = detection.url.clone();
            draft.connection.api_key = detection.api_key.clone();
        }
        if draft.connection.syncthing_binary.is_empty() {
            if let Some(binary) = &detection.binary {
                draft.connection.syncthing_binary = binary.display().to_string();
            }
        }
        self.draft = draft;
        self.detection = Some(detection);
        self.test = TestState::Idle;
        self.notice = None;
        self.wizard_step = WizardStep::Connection;
    }

    fn redetect(&mut self) {
        let detection = wizard::detect();
        if detection.config_file.is_some() {
            self.draft.connection.url = detection.url.clone();
            self.draft.connection.api_key = detection.api_key.clone();
            self.notice = Some((
                format!("Configuration Syncthing trouvée : {}", detection.url),
                true,
            ));
        } else {
            self.notice = Some((
                "Aucune configuration Syncthing trouvée. Renseigne les champs à la main."
                    .to_string(),
                false,
            ));
        }
        if self.draft.connection.syncthing_binary.is_empty() {
            if let Some(binary) = &detection.binary {
                self.draft.connection.syncthing_binary = binary.display().to_string();
            }
        }
        self.detection = Some(detection);
        self.test = TestState::Idle;
    }

    /// Ends the wizard: saves the settings and goes back to the main interface.
    fn finish_wizard(&mut self) {
        self.draft.wizard_completed = true;
        self.settings = self.draft.clone();
        self.settings_draft = self.settings.clone();
        self.screen = Screen::Main;
        self.page = Page::Overview;
        self.management = dashboard::Management::default();
        self.save_settings();
    }

    /// Opens the settings page with a fresh copy of the saved settings.
    fn open_settings(&mut self) {
        self.settings_draft = self.settings.clone();
        self.test = TestState::Idle;
        self.page = Page::Settings;
        self.notice = None;
    }

    fn save_settings(&mut self) {
        if let Err(err) = self.settings.save(&self.settings_path) {
            self.notice = Some((format!("Échec de l'enregistrement : {err}"), false));
            return;
        }
        let desired = self.settings.autostart;
        if desired != self.autostart_applied {
            match apply_autostart(&self.exe, desired) {
                Ok(()) => self.autostart_applied = desired,
                Err(err) => {
                    self.notice = Some((
                        format!("Réglages enregistrés, mais démarrage automatique impossible : {err}"),
                        false,
                    ));
                    return;
                }
            }
        }
        self.notice = Some(("Réglages enregistrés.".to_string(), true));
    }

    // --- drawing: navigation --------------------------------------------

    fn navigation_ui(&mut self, ui: &mut egui::Ui, accent: Color32) {
        ui.label(RichText::new("Syncthing Tray").size(20.0).strong());
        let version = self
            .session
            .as_deref()
            .map(|snapshot| short_version(&snapshot.version))
            .filter(|version| !version.is_empty());
        ui.label(RichText::new(version.unwrap_or_else(|| "Rust".to_string())).size(12.0).weak());
        ui.add_space(18.0);
        if self.screen == Screen::Wizard {
            ui.label(RichText::new("Assistant de démarrage").strong());
            return;
        }
        for (page, label) in [
            (Page::Overview, "Vue d'ensemble"),
            (Page::Folders, "Dossiers"),
            (Page::Devices, "Appareils"),
            (Page::Journal, "Journal"),
            (Page::Settings, "Réglages"),
        ] {
            if nav_button(ui, self.page == page, label, accent).clicked() {
                if self.page == Page::Settings && page != Page::Settings {
                    // Leaving the page applies what was typed in the fields.
                    self.autosave_settings();
                    self.commit_connection_draft();
                }
                if page == Page::Journal {
                    self.log_stale = true;
                }
                if page == Page::Settings && self.page != Page::Settings {
                    self.open_settings();
                } else {
                    self.page = page;
                    self.notice = None;
                }
            }
        }
    }

    // --- drawing: wizard ------------------------------------------------

    fn wizard_ui(&mut self, ui: &mut egui::Ui, accent: Color32, actions: &mut Vec<Action>) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let step = match self.wizard_step {
                    WizardStep::Welcome => 1,
                    WizardStep::Connection => 2,
                    WizardStep::Launcher => 3,
                    WizardStep::Finish => 4,
                };
                ui.label(
                    RichText::new(format!(
                        "Assistant de premier lancement — étape {step} sur 4"
                    ))
                    .size(13.0)
                    .weak(),
                );
                ui.add_space(4.0);
                match self.wizard_step {
                    WizardStep::Welcome => self.wizard_welcome(ui, accent),
                    WizardStep::Connection => self.wizard_connection(ui, accent, actions),
                    WizardStep::Launcher => self.wizard_launcher(ui, accent, actions),
                    WizardStep::Finish => self.wizard_finish(ui, accent),
                }
                self.notice_ui(ui);
            });
    }

    fn wizard_welcome(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let mut start = false;
        theme::card(ui, |ui| {
            ui.heading("Bienvenue dans Syncthing Tray");
            ui.add_space(6.0);
            ui.label(
                "Cette application affiche l'état de Syncthing et permet de le piloter. \
                 Elle se connecte à Syncthing par son API REST : il faut son adresse et sa clé API.",
            );
            ui.add_space(6.0);
            ui.label(
                "L'assistant cherche l'installation de Syncthing sur cette machine, \
                 teste la connexion et règle le démarrage automatique.",
            );
            ui.add_space(14.0);
            if theme::primary_button(ui, "Commencer", accent).clicked() {
                start = true;
            }
        });
        if start {
            self.detect_and_continue();
        }
    }

    fn wizard_connection(&mut self, ui: &mut egui::Ui, accent: Color32, actions: &mut Vec<Action>) {
        let info = match &self.detection {
            Some(detection) => match &detection.config_file {
                Some(path) => format!("Configuration Syncthing trouvée : {}", path.display()),
                None => "Aucune configuration Syncthing trouvée sur cette machine. \
                         Renseigne l'adresse et la clé API."
                    .to_string(),
            },
            None => "Aucune configuration Syncthing trouvée sur cette machine. \
                     Renseigne l'adresse et la clé API."
                .to_string(),
        };
        let draft = &mut self.draft.connection;
        let show_api_key = &mut self.show_api_key;
        let show_password = &mut self.show_password;
        let test = self.test.clone();
        let mut changed = false;
        let mut detect_clicked = false;
        let mut test_clicked = false;
        theme::card(ui, |ui| {
            ui.heading("Connexion à Syncthing");
            ui.add_space(4.0);
            ui.label(info);
            ui.add_space(6.0);
            changed |= text_field(ui, "Adresse du GUI", &mut draft.url, false);
            changed |= https_checkbox(ui, &mut draft.url);
            changed |= secret_field(ui, "Clé API", &mut draft.api_key, show_api_key);
            changed |= ui
                .checkbox(
                    &mut draft.auth_enabled,
                    "Utiliser un nom d'utilisateur et un mot de passe",
                )
                .changed();
            if draft.auth_enabled {
                changed |= text_field(ui, "Nom d'utilisateur", &mut draft.username, false);
                changed |= secret_field(ui, "Mot de passe", &mut draft.password, show_password);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Détecter").clicked() {
                    detect_clicked = true;
                }
                if ui.button("Tester la connexion").clicked() {
                    test_clicked = true;
                }
            });
            test_ui(ui, &test);
        });
        if changed {
            self.test = TestState::Idle;
        }
        if detect_clicked {
            self.redetect();
        }
        if test_clicked {
            self.test = TestState::Running;
            actions.push(Action::TestConnection(
                self.draft.connection.client_config(),
            ));
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button("Retour").clicked() {
                self.wizard_step = WizardStep::Welcome;
            }
            let can_continue = matches!(self.test, TestState::Ok(_));
            if ui
                .add_enabled(
                    can_continue,
                    egui::Button::new(RichText::new("Suivant").color(Color32::WHITE).strong())
                        .fill(accent)
                        .corner_radius(theme::CARD_RADIUS)
                        .min_size(egui::vec2(120.0, 34.0)),
                )
                .clicked()
            {
                self.wizard_step = WizardStep::Launcher;
            }
            if !can_continue {
                ui.label(RichText::new("Teste d'abord la connexion.").weak());
            }
        });
    }

    fn wizard_launcher(&mut self, ui: &mut egui::Ui, accent: Color32, actions: &mut Vec<Action>) {
        let (find, start) = launcher_cards_ui(ui, &mut self.draft);
        if find {
            find_binary_into(&mut self.draft, &mut self.notice);
        }
        if start {
            start_syncthing(&self.draft.connection, actions, &mut self.notice);
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button("Retour").clicked() {
                self.wizard_step = WizardStep::Connection;
            }
            if theme::primary_button(ui, "Suivant", accent).clicked() {
                self.wizard_step = WizardStep::Finish;
            }
        });
    }

    fn wizard_finish(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let draft = &self.draft;
        let key_state = if draft.connection.api_key.is_empty() {
            "non renseignée".to_string()
        } else {
            format!("{} caractères", draft.connection.api_key.chars().count())
        };
        let launcher_state = if draft.connection.launch_syncthing {
            match draft.connection.syncthing_binary.trim() {
                "" => "oui (binaire détecté automatiquement)".to_string(),
                path => format!("oui ({path})"),
            }
        } else {
            "non".to_string()
        };
        let mut finish = false;
        theme::card(ui, |ui| {
            ui.label(RichText::new("Dernière étape").size(12.5).color(accent).strong());
            ui.add_space(2.0);
            ui.label(RichText::new("Prêt").size(28.0).strong());
            ui.add_space(4.0);
            ui.label(
                RichText::new("Vérifie les réglages ci-dessous, puis clique sur Terminer.")
                    .size(15.0)
                    .weak(),
            );
            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);
            summary_row(ui, "Adresse", &draft.connection.url);
            summary_row(ui, "Clé API", &key_state);
            summary_row(ui, "Syncthing intégré", &launcher_state);
            summary_row(
                ui,
                "Démarrage à l'ouverture de session",
                if draft.autostart { "oui" } else { "non" },
            );
            summary_row(
                ui,
                "Démarrer réduit",
                if draft.start_minimized { "oui" } else { "non" },
            );
            ui.add_space(16.0);
            if theme::primary_button(ui, "Terminer", accent).clicked() {
                finish = true;
            }
        });
        if finish {
            self.finish_wizard();
        } else if ui.button("Retour").clicked() {
            self.wizard_step = WizardStep::Launcher;
        }
    }

    // --- drawing: settings ----------------------------------------------

    /// Settings page of the main interface: each group is a card inside the
    /// page, with a two-column label / control layout. Every change is saved
    /// at once; there is no "Enregistrer" button.
    fn settings_page_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.label(RichText::new("Réglages").size(24.0).strong());
        ui.label(
            RichText::new("Les modifications sont enregistrées automatiquement.")
                .size(13.5)
                .weak(),
        );
        self.notice_ui(ui);
        ui.add_space(CARD_GAP);
        let commit_connection = self.connection_settings_ui(ui, actions);
        ui.add_space(CARD_GAP);
        let (find, start) = launcher_cards_ui(ui, &mut self.settings_draft);
        if find {
            find_binary_into(&mut self.settings_draft, &mut self.notice);
        }
        if start {
            start_syncthing(&self.settings_draft.connection, actions, &mut self.notice);
        }
        ui.add_space(CARD_GAP);
        self.appearance_settings_ui(ui);
        ui.add_space(CARD_GAP);
        self.notifications_settings_ui(ui);
        ui.add_space(CARD_GAP);
        let mut restart = false;
        theme::card(ui, |ui| {
            card_title(ui, "Assistant de démarrage");
            ui.add_space(4.0);
            ui.label(
                RichText::new("Refais le choix de la connexion et du lancement de Syncthing.")
                    .size(13.0)
                    .weak(),
            );
            ui.add_space(8.0);
            if ui.button("Relancer l'assistant").clicked() {
                restart = true;
            }
        });
        if restart {
            self.restart_wizard();
            return;
        }
        self.autosave_settings();
        if commit_connection {
            self.commit_connection_draft();
        }
    }

    /// Saves the non-connection settings of the page (appearance,
    /// notifications, launcher, autostart) at once. The connection part is
    /// left untouched here.
    fn autosave_settings(&mut self) {
        let mut candidate = self.settings_draft.clone();
        candidate.connection = self.settings.connection.clone();
        if candidate != self.settings {
            self.settings = candidate;
            self.save_settings();
        }
    }

    /// Applies the typed connection settings. The session restarts once on the
    /// next frame when the address, the key or the credentials changed.
    fn commit_connection_draft(&mut self) {
        if self.settings_draft.connection != self.settings.connection {
            self.settings.connection = self.settings_draft.connection.clone();
            self.save_settings();
        }
    }

    /// Returns `true` when the typed connection settings must be applied now:
    /// a field lost focus, a checkbox changed or "Tester la connexion" was
    /// clicked. Typing alone returns `false`.
    fn connection_settings_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) -> bool {
        let draft = &mut self.settings_draft.connection;
        let show_api_key = &mut self.show_api_key;
        let show_password = &mut self.show_password;
        let test = self.test.clone();
        let mut changed = false;
        let mut commit = false;
        let mut test_clicked = false;
        theme::card(ui, |ui| {
            card_title(ui, "Connexion à Syncthing");
            ui.add_space(2.0);
            ui.label(
                RichText::new(
                    "Adresse et clé de l'API REST de Syncthing. La connexion est appliquée quand tu quittes le champ ou cliques sur « Tester la connexion ».",
                )
                .size(13.0)
                .weak(),
            );
            ui.add_space(10.0);
            let (typed, left) = form_text_commit(ui, "Adresse du GUI", &mut draft.url);
            changed |= typed;
            commit |= left;
            let mut https = url_is_https(&draft.url);
            if form_row(ui, "", |ui| ui.checkbox(&mut https, "Utiliser HTTPS")).changed() {
                changed |= set_url_https(&mut draft.url, https);
                commit = true;
            }
            let (typed, left) = form_secret_commit(ui, "Clé API", &mut draft.api_key, show_api_key);
            changed |= typed;
            commit |= left;
            if form_row(ui, "", |ui| {
                ui.checkbox(
                    &mut draft.auth_enabled,
                    "Utiliser un nom d'utilisateur et un mot de passe",
                )
            })
            .changed()
            {
                changed = true;
                commit = true;
            }
            if draft.auth_enabled {
                let (typed, left) = form_text_commit(ui, "Nom d'utilisateur", &mut draft.username);
                changed |= typed;
                commit |= left;
                let (typed, left) =
                    form_secret_commit(ui, "Mot de passe", &mut draft.password, show_password);
                changed |= typed;
                commit |= left;
            }
            ui.add_space(4.0);
            if ui.button("Tester la connexion").clicked() {
                test_clicked = true;
            }
            test_ui(ui, &test);
        });
        if changed {
            self.test = TestState::Idle;
        }
        if test_clicked {
            self.test = TestState::Running;
            actions.push(Action::TestConnection(
                self.settings_draft.connection.client_config(),
            ));
            commit = true;
        }
        commit
    }

    fn appearance_settings_ui(&mut self, ui: &mut egui::Ui) {
        let dark = ui.visuals().dark_mode;
        let settings = &mut self.settings_draft;
        theme::card(ui, |ui| {
            card_title(ui, "Interface");
            ui.add_space(2.0);
            ui.label(
                RichText::new("Thème et couleur d'accentuation.")
                    .size(13.0)
                    .weak(),
            );
            ui.add_space(10.0);
            form_row(ui, "Thème", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut settings.theme, ThemeMode::System, "Système");
                    ui.radio_value(&mut settings.theme, ThemeMode::Light, "Clair");
                    ui.radio_value(&mut settings.theme, ThemeMode::Dark, "Sombre");
                });
            });
            form_row(ui, "Couleur d'accentuation", |ui| {
                ui.horizontal_wrapped(|ui| {
                    for hex in theme::ACCENT_CHOICES {
                        let color = theme::parse_hex(hex).unwrap_or(theme::ACCENT);
                        let selected = settings.accent.trim().eq_ignore_ascii_case(hex);
                        if accent_swatch(ui, color, selected).clicked() {
                            settings.accent = hex.to_string();
                        }
                    }
                });
            });
            form_row(ui, "Couleur actuelle", |ui| {
                ui.horizontal(|ui| {
                    let current = theme::accent_color(&settings.accent, dark);
                    swatch(ui, current);
                    let label = if settings.accent.trim().is_empty() {
                        "Couleur du thème par défaut".to_string()
                    } else if theme::parse_hex(&settings.accent).is_some() {
                        settings.accent.trim().to_lowercase()
                    } else {
                        format!("{} (couleur personnalisée)", settings.accent.trim())
                    };
                    ui.label(RichText::new(label).weak());
                    if ui.button("Par défaut").clicked() {
                        settings.accent.clear();
                    }
                });
            });
        });
    }

    fn notifications_settings_ui(&mut self, ui: &mut egui::Ui) {
        let notifications = &mut self.settings_draft.notifications;
        theme::card(ui, |ui| {
            card_title(ui, "Notifications");
            ui.add_space(2.0);
            ui.label(
                RichText::new("Choisis les événements qui affichent une notification.")
                    .size(13.0)
                    .weak(),
            );
            ui.add_space(10.0);
            let rows: [(&str, &mut bool); 7] = [
                (
                    "Connexion et déconnexion de Syncthing",
                    &mut notifications.connected_disconnected,
                ),
                (
                    "Synchronisation locale terminée",
                    &mut notifications.local_sync_complete,
                ),
                (
                    "Synchronisation distante terminée",
                    &mut notifications.remote_sync_complete,
                ),
                ("Nouvel appareil", &mut notifications.new_device),
                ("Nouveau dossier partagé", &mut notifications.new_folder),
                ("Erreurs de Syncthing", &mut notifications.syncthing_errors),
                (
                    "Problème du lanceur Syncthing",
                    &mut notifications.syncthing_process_error,
                ),
            ];
            for (label, value) in rows {
                form_row(ui, label, |ui| {
                    ui.add(egui::Checkbox::without_text(value));
                });
            }
        });
    }

    fn notice_ui(&self, ui: &mut egui::Ui) {
        if let Some((text, ok)) = &self.notice {
            ui.add_space(6.0);
            let color = if *ok { theme::SECONDARY } else { theme::ERROR };
            ui.label(RichText::new(text).color(color));
        }
    }
}

// --- shared widgets ------------------------------------------------------

/// Vertical gap between two cards of a page.
const CARD_GAP: f32 = 12.0;
/// Width of the label column of the settings tables.
const FORM_LABEL_WIDTH: f32 = 200.0;

fn card_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(18.0).strong());
}

/// One label / control line of the settings tables: the label is in a fixed
/// left column, the control takes the remaining width.
pub(crate) fn form_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    add_control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let mut result = None;
    ui.horizontal_top(|ui| {
        ui.add_sized(
            [FORM_LABEL_WIDTH, 24.0],
            egui::Label::new(RichText::new(label).size(14.5)).halign(egui::Align::LEFT),
        );
        ui.vertical(|ui| {
            let width = ui.available_width().max(80.0);
            ui.set_width(width);
            result = Some(add_control(ui));
        });
    });
    ui.add_space(8.0);
    result.expect("form row draw")
}

pub(crate) fn form_text(ui: &mut egui::Ui, label: &str, value: &mut String) -> bool {
    form_row(ui, label, |ui| {
        ui.add(egui::TextEdit::singleline(value).desired_width(ui.available_width()))
            .changed()
    })
}

/// Like [`form_text`], and also tells when the field lost focus (click
/// elsewhere, Tab, Enter), i.e. when the typed value is ready to be applied.
pub(crate) fn form_text_commit(ui: &mut egui::Ui, label: &str, value: &mut String) -> (bool, bool) {
    form_row(ui, label, |ui| {
        let response = ui.add(
            egui::TextEdit::singleline(value).desired_width(ui.available_width()),
        );
        (response.changed(), response.lost_focus())
    })
}

fn form_secret_commit(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    show: &mut bool,
) -> (bool, bool) {
    form_row(ui, label, |ui| {
        let response = ui.add(
            egui::TextEdit::singleline(value)
                .password(!*show)
                .desired_width(ui.available_width()),
        );
        ui.checkbox(show, "Afficher");
        (response.changed(), response.lost_focus())
    })
}

fn nav_button(ui: &mut egui::Ui, selected: bool, label: &str, accent: Color32) -> egui::Response {
    let text = if selected {
        RichText::new(label).color(Color32::WHITE).strong()
    } else {
        RichText::new(label)
    };
    let fill = if selected { accent } else { Color32::TRANSPARENT };
    ui.add_sized(
        [ui.available_width(), 36.0],
        egui::Button::new(text).fill(fill).corner_radius(theme::CARD_RADIUS),
    )
}

fn text_field(ui: &mut egui::Ui, label: &str, value: &mut String, password: bool) -> bool {
    ui.label(label);
    let edit = egui::TextEdit::singleline(value).desired_width(f32::INFINITY);
    let edit = if password { edit.password(true) } else { edit };
    ui.add(edit).changed()
}

/// Checkbox that switches the GUI address between `http://` and `https://`.
/// The box is checked when the current address starts with `https://`, so a
/// saved or detected HTTPS address is shown correctly on start.
fn https_checkbox(ui: &mut egui::Ui, url: &mut String) -> bool {
    let mut https = url_is_https(url);
    if ui.checkbox(&mut https, "Utiliser HTTPS").changed() {
        set_url_https(url, https)
    } else {
        false
    }
}

fn url_is_https(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("https://")
}

/// Replaces the scheme of the GUI address. Adds a scheme when there is none.
fn set_url_https(url: &mut String, https: bool) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let scheme = if https { "https" } else { "http" };
    let rest = if let Some(rest) = lower.strip_prefix("https://") {
        &trimmed[trimmed.len() - rest.len()..]
    } else if let Some(rest) = lower.strip_prefix("http://") {
        &trimmed[trimmed.len() - rest.len()..]
    } else {
        let new = format!("{scheme}://{trimmed}");
        let changed = *url != new;
        *url = new;
        return changed;
    };
    let new = format!("{scheme}://{rest}");
    let changed = *url != new;
    *url = new;
    changed
}

fn secret_field(ui: &mut egui::Ui, label: &str, value: &mut String, show: &mut bool) -> bool {
    let changed = text_field(ui, label, value, !*show);
    ui.checkbox(show, "Afficher");
    changed
}

fn swatch(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(6), color);
}

/// Clickable accent color circle. `selected` draws a ring around it.
fn accent_swatch(ui: &mut egui::Ui, color: Color32, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = egui::CornerRadius::same(15);
        if selected {
            let ring = rect.expand(1.0);
            painter.rect_stroke(
                ring,
                egui::CornerRadius::same(16),
                egui::Stroke::new(2.0, ui.visuals().text_color()),
                egui::StrokeKind::Outside,
            );
        }
        painter.rect_filled(rect, radius, color);
        if response.hovered() {
            painter.rect_stroke(
                rect.expand(1.0),
                egui::CornerRadius::same(16),
                egui::Stroke::new(2.0, ui.visuals().weak_text_color()),
                egui::StrokeKind::Outside,
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One label / value line of the wizard summary.
fn summary_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [260.0, 22.0],
            egui::Label::new(RichText::new(label).size(14.0).weak()).halign(egui::Align::LEFT),
        );
        ui.label(RichText::new(value).size(15.0).strong());
    });
    ui.add_space(6.0);
}

fn test_ui(ui: &mut egui::Ui, test: &TestState) {
    match test {
        TestState::Idle => {}
        TestState::Running => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label("Test de la connexion…");
            });
        }
        TestState::Ok(message) => {
            ui.label(RichText::new(message).color(theme::SECONDARY));
        }
        TestState::Failed(message) => {
            ui.label(RichText::new(message).color(theme::ERROR));
        }
    }
}

/// Cards of the "Syncthing intégré" and "Démarrage" parts. Returns whether
/// "Chercher" or "Démarrer Syncthing maintenant" was clicked.
fn launcher_cards_ui(ui: &mut egui::Ui, settings: &mut AppSettings) -> (bool, bool) {
    let connection = &mut settings.connection;
    let mut find = false;
    let mut start = false;
    theme::card(ui, |ui| {
        card_title(ui, "Syncthing intégré");
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Syncthing Tray peut démarrer Syncthing avec l'application. \
                 Sinon, Syncthing doit déjà tourner.",
            )
            .size(13.0)
            .weak(),
        );
        ui.add_space(8.0);
        ui.checkbox(
            &mut connection.launch_syncthing,
            "Lancer Syncthing avec l'application",
        );
        if connection.launch_syncthing {
            ui.add_space(8.0);
            form_text(ui, "Binaire Syncthing", &mut connection.syncthing_binary);
            hint(ui, "Vide = recherche automatique du binaire.");
            if ui.button("Chercher le binaire").clicked() {
                find = true;
            }
            ui.add_space(4.0);
            form_text(ui, "Arguments ajoutés", &mut connection.syncthing_args);
            hint(ui, "Ajoutés à « serve --no-browser ».");
            form_text(ui, "Dossier de données", &mut connection.syncthing_home);
            hint(ui, "Variable STHOMEDIR. Vide = valeur par défaut.");
            ui.add_space(6.0);
            if ui.button("Démarrer Syncthing maintenant").clicked() {
                start = true;
            }
        }
    });
    ui.add_space(CARD_GAP);
    theme::card(ui, |ui| {
        card_title(ui, "Démarrage");
        ui.add_space(8.0);
        ui.checkbox(
            &mut settings.autostart,
            "Démarrer à l'ouverture de session",
        );
        ui.checkbox(
            &mut settings.start_minimized,
            "Démarrer réduit dans la zone de notification",
        );
    });
    (find, start)
}

pub(crate) fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).weak());
}

fn find_binary_into(settings: &mut AppSettings, notice: &mut Option<(String, bool)>) {
    match launcher::find_binary() {
        Some(binary) => {
            settings.connection.syncthing_binary = binary.display().to_string();
            *notice = Some((format!("Binaire trouvé : {}", binary.display()), true));
        }
        None => {
            *notice = Some((
                "Aucun binaire syncthing trouvé. Indique son chemin à la main.".to_string(),
                false,
            ));
        }
    }
}

/// Builds the launch action for the configured Syncthing binary.
pub fn launch_action(connection: &ConnectionSettings) -> Result<Action, String> {
    let program = if connection.syncthing_binary.trim().is_empty() {
        launcher::find_binary()
            .ok_or_else(|| "Binaire Syncthing introuvable. Indique son chemin.".to_string())?
    } else {
        PathBuf::from(connection.syncthing_binary.trim())
    };
    if !program.is_file() {
        return Err(format!("Le binaire « {} » n'existe pas.", program.display()));
    }
    let mut args = launcher::default_args();
    args.extend(launcher::split_args(&connection.syncthing_args));
    let home = Some(connection.syncthing_home.trim())
        .filter(|home| !home.is_empty())
        .map(PathBuf::from);
    Ok(Action::LaunchSyncthing {
        program,
        args,
        home,
    })
}

fn start_syncthing(
    connection: &ConnectionSettings,
    actions: &mut Vec<Action>,
    notice: &mut Option<(String, bool)>,
) {
    match launch_action(connection) {
        Ok(action) => {
            actions.push(action);
            *notice = Some(("Démarrage de Syncthing…".to_string(), true));
        }
        Err(message) => *notice = Some((message, false)),
    }
}

fn short_version(version: &str) -> String {
    version
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

fn success_message(info: &ConnectionInfo) -> String {
    let version: String = info
        .version
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    let version = if version.is_empty() {
        "Syncthing".to_string()
    } else {
        version
    };
    let id: String = info.my_id.chars().take(7).collect();
    if id.is_empty() {
        format!("Connexion réussie : {version}.")
    } else {
        format!("Connexion réussie : {version} — appareil {id}…")
    }
}

/// Applies or removes the autostart entry for this executable.
pub fn apply_autostart(exe: &Path, enabled: bool) -> st_core::Result<()> {
    if enabled {
        autostart::enable(APP_DIR, APP_NAME, exe)
    } else {
        autostart::disable(APP_DIR, APP_NAME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("st-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn first_run_shows_wizard_and_completion_saves_settings() {
        let dir = temp_dir("app");
        let path = dir.join("settings.toml");
        let exe = dir.join("st-desktop");

        let mut app = StApp::new(path.clone(), exe.clone());
        assert_eq!(app.screen(), Screen::Wizard);

        app.detect_and_continue();
        app.draft.connection.url = "http://192.168.1.10:8384".to_string();
        app.draft.connection.api_key = "cle-secrete".to_string();
        app.draft.connection.launch_syncthing = true;
        app.finish_wizard();

        assert_eq!(app.screen(), Screen::Main);
        assert_eq!(app.page, Page::Overview);
        assert_eq!(app.notice.as_ref().unwrap().0, "Réglages enregistrés.");
        let loaded = AppSettings::load(&path);
        assert!(loaded.wizard_completed);
        assert_eq!(loaded.connection.url, "http://192.168.1.10:8384");
        assert_eq!(loaded.connection.api_key, "cle-secrete");
        assert!(loaded.connection.launch_syncthing);

        // Next start goes straight to the main interface.
        let mut app = StApp::new(path.clone(), exe);
        assert_eq!(app.screen(), Screen::Main);

        // The connection is started once, not on every frame.
        let mut actions = Vec::new();
        app.ensure_session(&mut actions);
        assert_eq!(actions.len(), 1);
        assert!(matches!(actions[0], Action::StartSession(_)));
        actions.clear();
        app.ensure_session(&mut actions);
        assert!(actions.is_empty());

        // A snapshot and a log from the session reach the interface.
        let snapshot = SessionSnapshot {
            connected: true,
            has_config: true,
            status: st_core::OverallStatus::Idle,
            url: "http://localhost:8384".to_string(),
            my_id: "AAAA".to_string(),
            version: "syncthing v2.0.3".to_string(),
            error: None,
            dirs: Vec::new(),
            devs: Vec::new(),
            incoming_rate_bps: 0.0,
            outgoing_rate_bps: 0.0,
            total_incoming_bytes: 0,
            total_outgoing_bytes: 0,
            errors: Vec::new(),
        };
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(snapshot))));
        assert!(app.session.as_ref().unwrap().connected);
        app.handle(Message::Session(SessionUpdate::Log(Vec::new())));
        assert!(app.log.is_empty() && !app.log_loading);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn connection_test_message_and_wizard_restart() {
        let dir = temp_dir("app2");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.handle(Message::ConnectionTested(Ok(ConnectionInfo {
            url: "http://localhost:8384".to_string(),
            flavor: st_core::ApiFlavor::V2,
            my_id: "AAAA-BBBB-CCCC-DDDD".to_string(),
            version: "syncthing v2.0.3 \"Gold Grasshopper\" (go1.23)".to_string(),
        })));
        assert_eq!(
            app.test,
            TestState::Ok("Connexion réussie : syncthing v2.0.3 — appareil AAAA-BB…".to_string())
        );

        app.handle(Message::ConnectionTested(Err(
            "Clé API refusée.".to_string()
        )));
        assert_eq!(app.test, TestState::Failed("Clé API refusée.".to_string()));

        app.handle(Message::LauncherStarted(Err("introuvable".to_string())));
        assert!(app.notice.as_ref().unwrap().0.contains("introuvable"));

        app.restart_wizard();
        assert_eq!(app.screen(), Screen::Wizard);

        // Changing the connection settings starts a new session on return.
        app.draft.connection.url = "http://192.168.1.20:8384".to_string();
        app.finish_wizard();
        assert_eq!(app.screen(), Screen::Main);
        let mut actions = Vec::new();
        app.ensure_session(&mut actions);
        match actions.as_slice() {
            [Action::StartSession(connection)] => {
                assert_eq!(connection.url, "http://192.168.1.20:8384");
            }
            other => panic!("unexpected actions: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn https_checkbox_switches_the_url_scheme() {
        let mut url = "http://localhost:8384".to_string();
        assert!(!url_is_https(&url));
        assert!(set_url_https(&mut url, true));
        assert_eq!(url, "https://localhost:8384");
        assert!(url_is_https(&url));
        assert!(!set_url_https(&mut url, true));
        assert!(set_url_https(&mut url, false));
        assert_eq!(url, "http://localhost:8384");

        // Detected HTTPS config keeps its scheme and is recognised on start.
        let mut url = "HTTPS://192.168.1.10:8384".to_string();
        assert!(url_is_https(&url));
        assert!(set_url_https(&mut url, false));
        assert_eq!(url, "http://192.168.1.10:8384");

        // Address typed without a scheme gets one.
        let mut url = "127.0.0.1:8384".to_string();
        assert!(set_url_https(&mut url, true));
        assert_eq!(url, "https://127.0.0.1:8384");
        assert!(!url_is_https("http://localhost:8384"));
        assert!(!url_is_https(""));
    }

    /// Draws one frame of the interface on a headless egui context.
    fn draw_frame(app: &mut StApp) -> Vec<Action> {
        draw_frame_with_events(app, Vec::new())
    }

    /// Same as [`draw_frame`], with input events such as a key press.
    fn draw_frame_with_events(app: &mut StApp, events: Vec<egui::Event>) -> Vec<Action> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1040.0, 720.0),
            )),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            let ui_ctx = ui.ctx().clone();
            actions = app.ui(ui, &ui_ctx);
        });
        // Headless: no renderer consumes the texture updates.
        output.textures_delta.clear();
        actions
    }

    fn sample_snapshot() -> SessionSnapshot {
        use st_core::model::{Completion, DownloadItem, FileChange, Need, Statistics};
        let now = chrono::Utc::now();
        let mut remote = st_core::Dev {
            id: "REMOTE-ID-1234567890".to_string(),
            name: "Portable".to_string(),
            status: st_core::DevStatus::Idle,
            connection_address: "192.168.1.20:22000".to_string(),
            connection_type: "tcp-client".to_string(),
            connection_local: false,
            client_version: "syncthing v2.0.3".to_string(),
            total_incoming_traffic: 1024 * 1024,
            total_outgoing_traffic: 2048,
            last_seen: Some(now),
            ..Default::default()
        };
        remote.overall_completion = Completion {
            percentage: 80.0,
            global_bytes: 1000,
            needed: Need {
                bytes: 200,
                items: 2,
                deletes: 0,
            },
            ..Default::default()
        };
        let mut dir = st_core::Dir {
            id: "docs".to_string(),
            label: "Documents".to_string(),
            path: "C:\\Users\\moi\\Documents".to_string(),
            dir_type: st_core::DirType::SendReceive,
            status: st_core::DirStatus::Synchronizing,
            device_ids: vec!["REMOTE-ID-1234567890".to_string()],
            last_scan_time: Some(now),
            last_file_name: "rapport.pdf".to_string(),
            last_file_time: Some(now),
            scanning_percentage: 42,
            ..Default::default()
        };
        dir.global_stats = Statistics {
            bytes: 1000,
            files: 12,
            dirs: 2,
            total: 14,
            ..Default::default()
        };
        dir.local_stats = dir.global_stats;
        dir.needed_stats = Statistics {
            bytes: 200,
            files: 2,
            total: 2,
            ..Default::default()
        };
        dir.completion_by_device.insert(
            "REMOTE-ID-1234567890".to_string(),
            remote.overall_completion.clone(),
        );
        dir.recent_changes.push(FileChange {
            local: true,
            action: "modified".to_string(),
            kind: "file".to_string(),
            modified_by: String::new(),
            path: "documents/rapport.pdf".to_string(),
            time: Some(now),
        });
        dir.downloading_items.push(DownloadItem {
            relative_path: "photo.jpg".to_string(),
            blocks_pulling: 2,
            blocks_pulled: 3,
            total_blocks: 5,
            bytes_done: 3_000,
            bytes_total: 5_000,
        });
        dir.blocks_already_downloaded = 3;
        dir.blocks_to_be_downloaded = 5;
        let local = st_core::Dev {
            id: "LOCAL-ID".to_string(),
            name: "Moi".to_string(),
            status: st_core::DevStatus::ThisDevice,
            ..Default::default()
        };
        SessionSnapshot {
            connected: true,
            has_config: true,
            status: st_core::OverallStatus::Synchronizing,
            url: "http://localhost:8384".to_string(),
            my_id: "LOCAL-ID".to_string(),
            version: "syncthing v2.0.3 \"Gold Grasshopper\"".to_string(),
            error: None,
            dirs: vec![dir],
            devs: vec![local, remote],
            incoming_rate_bps: 2_500_000.0,
            outgoing_rate_bps: 12_000.0,
            total_incoming_bytes: 10_000_000,
            total_outgoing_bytes: 50_000,
            errors: vec![st_core::SystemError {
                when: Some(now),
                message: "Impossible de joindre le relais".to_string(),
            }],
        }
    }

    #[test]
    fn every_main_page_draws_without_panic() {
        let dir = temp_dir("draw");
        let path = dir.join("settings.toml");
        let mut app = StApp::new(path, dir.join("st-desktop"));
        app.detect_and_continue();
        app.draft.connection.url = "http://localhost:8384".to_string();
        app.draft.connection.api_key = "cle".to_string();
        app.finish_wizard();
        assert!(draw_frame(&mut app).iter().any(|a| matches!(a, Action::StartSession(_))));
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            sample_snapshot(),
        ))));
        app.handle(Message::Session(SessionUpdate::Log(vec![LogEntry {
            when: "2026-01-01T10:00:00Z".to_string(),
            message: "prêt".to_string(),
            level: 1,
            logger_name: "main".to_string(),
        }])));

        for page in [
            Page::Overview,
            Page::Folders,
            Page::Devices,
            Page::Journal,
            Page::Settings,
        ] {
            app.page = page;
            draw_frame(&mut app);
        }
        // Offline state also draws.
        let mut offline = sample_snapshot();
        offline.connected = false;
        offline.status = st_core::OverallStatus::Disconnected;
        offline.error = Some("Impossible de joindre Syncthing".to_string());
        offline.dirs.clear();
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(offline))));
        for page in [Page::Overview, Page::Folders, Page::Devices, Page::Journal] {
            app.page = page;
            draw_frame(&mut app);
        }

        // The connection error is shown in the log page state, not lost.
        app.page = Page::Overview;
        let _ = draw_frame(&mut app);

        // Folder and device editors draw, including the delete confirmation.
        // Restore a connected snapshot (the offline loop cleared the folders).
        let snapshot = sample_snapshot();
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            snapshot.clone(),
        ))));
        let sample_dir = snapshot.dirs[0].clone();
        app.page = Page::Folders;
        app.management.edit_folder(&sample_dir, false);
        draw_frame(&mut app);
        app.management.edit_folder(&sample_dir, true);
        draw_frame(&mut app);
        app.management.new_folder();
        draw_frame(&mut app);
        let remote = snapshot
            .devs
            .iter()
            .find(|dev| dev.id == "REMOTE-ID-1234567890")
            .unwrap()
            .clone();
        app.page = Page::Devices;
        app.management.edit_device(&remote, &snapshot.dirs, false);
        draw_frame(&mut app);
        app.management.edit_device(&remote, &snapshot.dirs, true);
        draw_frame(&mut app);
        app.management.new_device();
        draw_frame(&mut app);
        app.management.editor_done();

        // Device ID window with the QR code.
        app.management.show_device_id = true;
        draw_frame(&mut app);
        app.management.show_device_id = false;

        // Folder whose path does not exist yet: the creation question draws.
        app.management.new_folder();
        app.management.folder_editor.as_mut().unwrap().pending_create =
            Some("C:\\Temp\\Nouveau".to_string());
        draw_frame(&mut app);
        app.management.editor_done();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_windows_show_their_whole_form() {
        let dir = temp_dir("fit");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.detect_and_continue();
        app.finish_wizard();
        draw_frame(&mut app);
        let mut snapshot = sample_snapshot();
        // Several remote devices and folders: the lists grow and the form
        // must still fit on a 1040x720 screen.
        let template_dev = snapshot
            .devs
            .iter()
            .find(|dev| dev.id == "REMOTE-ID-1234567890")
            .unwrap()
            .clone();
        for index in 0..5 {
            let mut dev = template_dev.clone();
            dev.id = format!("REMOTE-ID-{index}");
            dev.name = format!("Appareil {index}");
            snapshot.devs.push(dev);
        }
        let template_dir = snapshot.dirs[0].clone();
        for index in 0..5 {
            let mut folder = template_dir.clone();
            folder.id = format!("dossier{index}");
            folder.label = format!("Dossier {index}");
            snapshot.dirs.push(folder);
        }
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            snapshot.clone(),
        ))));

        let check = |app: &mut StApp, id: &str| {
            dashboard::clear_modal_sizes();
            draw_frame(app);
            draw_frame(app);
            let sizes = dashboard::modal_sizes();
            let (_, content, visible) = sizes
                .iter()
                .rev()
                .find(|(kind, _, _)| kind == id)
                .unwrap_or_else(|| panic!("{id} not drawn: {sizes:?}"));
            assert!(
                *content <= *visible + 0.5,
                "{id} scrolls: content {content} > visible {visible}"
            );
            assert!(*visible > 500.0, "{id} too short: {visible}");
        };

        app.page = Page::Folders;
        app.management.new_folder();
        check(&mut app, "folder_editor");
        app.management.edit_folder(&snapshot.dirs[0], false);
        check(&mut app, "folder_editor");
        app.management.editor_done();

        app.page = Page::Devices;
        app.management.new_device();
        check(&mut app, "device_editor");
        app.management.edit_device(&snapshot.devs[1], &snapshot.dirs, false);
        check(&mut app, "device_editor");
        app.management.editor_done();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn escape_closes_editors_as_cancel() {
        let dir = temp_dir("escape");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.detect_and_continue();
        app.finish_wizard();
        // Start the session first: the snapshot sent before is reset when the
        // session starts on the first frame.
        draw_frame(&mut app);
        let snapshot = sample_snapshot();
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            snapshot.clone(),
        ))));

        let escape = || {
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }]
        };

        // Folder editor: Escape closes it like "Annuler".
        app.page = Page::Folders;
        app.management.new_folder();
        draw_frame(&mut app);
        assert!(app.management.folder_editor.is_some());
        draw_frame_with_events(&mut app, escape());
        assert!(app.management.folder_editor.is_none());

        // Delete confirmation: Escape cancels the confirmation first.
        app.management.edit_folder(&snapshot.dirs[0], true);
        draw_frame(&mut app);
        draw_frame_with_events(&mut app, escape());
        let editor = app.management.folder_editor.as_ref().unwrap();
        assert!(!editor.confirm_delete);
        draw_frame_with_events(&mut app, escape());
        assert!(app.management.folder_editor.is_none());

        // Device editor.
        app.page = Page::Devices;
        app.management.new_device();
        draw_frame(&mut app);
        assert!(app.management.device_editor.is_some());
        draw_frame_with_events(&mut app, escape());
        assert!(app.management.device_editor.is_none());

        // Device ID window.
        app.management.show_device_id = true;
        draw_frame(&mut app);
        assert!(app.management.show_device_id);
        draw_frame_with_events(&mut app, escape());
        assert!(!app.management.show_device_id);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn typed_settings_do_not_restart_the_session() {
        let dir = temp_dir("draft");
        let path = dir.join("settings.toml");
        let mut app = StApp::new(path.clone(), dir.join("st-desktop"));
        app.detect_and_continue();
        app.draft.connection.url = "http://localhost:8384".to_string();
        app.draft.connection.api_key = "cle".to_string();
        app.finish_wizard();
        assert!(draw_frame(&mut app)
            .iter()
            .any(|action| matches!(action, Action::StartSession(_))));

        // Every character change stays in the edit buffer: no test, no new
        // session, nothing written yet for the connection.
        app.open_settings();
        app.settings_draft.connection.url = "http://192.168.1.50:8384".to_string();
        assert!(draw_frame(&mut app).is_empty());
        app.settings_draft.connection.api_key = "nouvelle".to_string();
        assert!(draw_frame(&mut app).is_empty());
        app.settings_draft.connection.auth_enabled = true;
        app.settings_draft.connection.username = "moi".to_string();
        app.settings_draft.connection.password = "secret".to_string();
        for _ in 0..3 {
            let actions = draw_frame(&mut app);
            assert!(actions.is_empty(), "unexpected actions: {actions:?}");
        }
        assert_eq!(app.settings.connection.url, "http://localhost:8384");

        // A non-connection setting is saved at once, without a new session.
        app.settings_draft.theme = ThemeMode::Dark;
        assert!(draw_frame(&mut app).is_empty());
        assert_eq!(app.settings.theme, ThemeMode::Dark);
        assert_eq!(AppSettings::load(&path).theme, ThemeMode::Dark);
        assert_eq!(app.settings.connection.url, "http://localhost:8384");

        // Leaving the field (or testing the connection) applies the typed
        // connection and restarts the session once.
        app.autosave_settings();
        app.commit_connection_draft();
        assert_eq!(AppSettings::load(&path).connection.url, "http://192.168.1.50:8384");
        match draw_frame(&mut app).as_slice() {
            [Action::StartSession(connection)] => {
                assert_eq!(connection.url, "http://192.168.1.50:8384");
                assert_eq!(connection.api_key, "nouvelle");
                assert_eq!(connection.username, "moi");
            }
            other => panic!("unexpected actions: {other:?}"),
        }
        assert!(draw_frame(&mut app).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn launch_action_checks_the_binary() {
        let dir = temp_dir("launch");
        let mut connection = ConnectionSettings {
            syncthing_binary: dir.join("absent").display().to_string(),
            ..Default::default()
        };
        let err = launch_action(&connection).unwrap_err();
        assert!(err.contains("n'existe pas"));

        let binary = dir.join("syncthing");
        std::fs::write(&binary, b"#!/bin/sh\n").unwrap();
        connection.syncthing_binary = binary.display().to_string();
        connection.syncthing_args = "serve --gui-address \"127.0.0.1:8384\"".to_string();
        connection.syncthing_home = format!(" {}", dir.display());
        match launch_action(&connection).unwrap() {
            Action::LaunchSyncthing {
                program,
                args,
                home,
            } => {
                assert_eq!(program, binary);
                assert_eq!(
                    args,
                    vec![
                        "serve".to_string(),
                        "--no-browser".to_string(),
                        "serve".to_string(),
                        "--gui-address".to_string(),
                        "127.0.0.1:8384".to_string()
                    ]
                );
                assert_eq!(home, Some(dir.clone()));
            }
            other => panic!("unexpected action: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

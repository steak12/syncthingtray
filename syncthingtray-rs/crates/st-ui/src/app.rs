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
use crate::icons::{self, Icon};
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
    About,
}

/// Category of the settings page, used by the shortcut pills at the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    Connection,
    Launcher,
    Startup,
    Appearance,
    Notifications,
    Wizard,
}

/// Categories of the settings page, in the same order as the cards below.
const SETTINGS_SECTIONS: [(SettingsSection, &str); 6] = [
    (SettingsSection::Connection, "Connexion"),
    (SettingsSection::Launcher, "Syncthing intégré"),
    (SettingsSection::Startup, "Démarrage"),
    (SettingsSection::Appearance, "Apparence"),
    (SettingsSection::Notifications, "Notifications"),
    (SettingsSection::Wizard, "Assistant"),
];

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
    /// Category highlighted in the settings shortcut bar.
    settings_section: SettingsSection,
    /// Category to scroll to on the next frame.
    settings_scroll_to: Option<SettingsSection>,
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
            settings_section: SettingsSection::Connection,
            settings_scroll_to: None,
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
                    self.notice = Some((
                        format!("Impossible de démarrer Syncthing : {message}"),
                        false,
                    ))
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
                (
                    self.settings_draft.theme,
                    self.settings_draft.accent.clone(),
                )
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
        // Narrow sidebar on the same pale background as the page, like the
        // reference design: brand, big white action button, nav pills.
        let navigation_frame = egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(egui::Margin {
                left: 18,
                right: 14,
                top: 20,
                bottom: 16,
            });
        egui::Panel::left("navigation")
            .exact_size(216.0)
            .resizable(false)
            .frame(navigation_frame)
            .show(ui, |ui| self.navigation_ui(ui, accent, &mut actions));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin {
                        left: 28,
                        right: 28,
                        top: 24,
                        bottom: 18,
                    }),
            )
            .show(ui, |ui| {
                if self.screen == Screen::Wizard {
                    self.wizard_ui(ui, accent, &mut actions);
                    return;
                }
                self.ensure_session(&mut actions);
                // Title, subtitle and round controls (pause, settings, avatar)
                // sit above every page, like in the reference application.
                if let Some(target) = dashboard::header_ui(
                    ui,
                    self.page,
                    self.session.as_deref(),
                    accent,
                    &mut actions,
                    &mut self.management,
                ) {
                    self.navigate_to(target);
                }
                ui.add_space(18.0);
                if self.page == Page::Settings {
                    self.settings_tabs_ui(ui, accent);
                    ui.add_space(12.0);
                } else {
                    self.notice_ui(ui);
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.page_ui(ui, accent, &mut actions));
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

    /// Changes the shown page. Leaving the settings page applies what was
    /// typed in the connection fields; opening it takes a fresh copy.
    fn navigate_to(&mut self, page: Page) {
        if page == self.page {
            return;
        }
        if self.page == Page::Settings {
            self.autosave_settings();
            self.commit_connection_draft();
        }
        if page == Page::Journal {
            self.log_stale = true;
        }
        if page == Page::Settings {
            self.open_settings();
        } else {
            self.page = page;
            self.notice = None;
        }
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
                accent,
                actions,
            ),
            Page::Settings => self.settings_page_ui(ui, actions),
            Page::About => self.about_page_ui(ui, accent, actions),
        }
        for action in &actions[before..] {
            if matches!(action, Action::Session(Command::FetchLog)) {
                self.log_loading = true;
            }
        }
        // A link or context menu asked to show another page.
        if let Some(page) = self.management.goto.take() {
            self.navigate_to(page);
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
        self.settings_section = SettingsSection::Connection;
        self.settings_scroll_to = None;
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
                        format!(
                            "Réglages enregistrés, mais démarrage automatique impossible : {err}"
                        ),
                        false,
                    ));
                    return;
                }
            }
        }
        self.notice = Some(("Réglages enregistrés.".to_string(), true));
    }

    // --- drawing: navigation --------------------------------------------

    /// Sidebar of the reference design: brand at the top, a big white action
    /// button, then simple nav pills. Settings lives behind the gear button of
    /// the header. A discreet connection state and the Syncthing version sit
    /// at the bottom.
    fn navigation_ui(&mut self, ui: &mut egui::Ui, accent: Color32, actions: &mut Vec<Action>) {
        let muted = theme::muted_text(ui);
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            icons::brand(ui, 32.0, accent);
            ui.add_space(4.0);
            ui.label(RichText::new("Syncthing Tray").size(16.0).strong());
        });
        ui.add_space(20.0);
        if self.screen == Screen::Wizard {
            ui.label(
                RichText::new("Assistant de démarrage")
                    .size(13.5)
                    .color(muted),
            );
            return;
        }
        // Big white button of the reference sidebar. It opens the Syncthing
        // web interface; its URL comes from the live session or the settings.
        let web_url = self
            .session
            .as_deref()
            .map(|snapshot| snapshot.url.clone())
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| self.settings.connection.url.clone());
        if sidebar_action(ui, Icon::Globe, "Ouvrir Syncthing", accent).clicked() {
            actions.push(Action::OpenWebGui(web_url));
        }
        ui.add_space(20.0);
        let mut target = None;
        for (page, label, icon) in [
            (Page::Overview, "Vue d'ensemble", Icon::Home),
            (Page::Folders, "Dossiers", Icon::Folder),
            (Page::Devices, "Appareils", Icon::Devices),
            (Page::Journal, "Journal", Icon::Journal),
            (Page::About, "À propos", Icon::Info),
        ] {
            if nav_button(ui, self.page == page, label, icon, accent).clicked() {
                target = Some(page);
            }
            ui.add_space(4.0);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            let version = self
                .session
                .as_deref()
                .map(|snapshot| short_version(&snapshot.version))
                .filter(|version| !version.is_empty());
            ui.label(
                RichText::new(version.unwrap_or_else(|| "Syncthing Tray · Rust".to_string()))
                    .size(11.0)
                    .color(muted),
            );
            ui.add_space(2.0);
            let (label, color) = match self.session.as_deref() {
                Some(snapshot) => dashboard::overall_label(snapshot, accent),
                None => ("Connexion à Syncthing…", accent),
            };
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                let painter = ui.painter();
                painter.circle_filled(rect.center(), 4.5, color.gamma_multiply(0.22));
                painter.circle_filled(rect.center(), 3.0, color);
                ui.label(RichText::new(label).size(11.5).color(muted));
            });
        });
        if let Some(page) = target {
            self.navigate_to(page);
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
            changed |= secret_field(ui, "Clé API", &mut draft.api_key, show_api_key, accent);
            changed |= ui
                .checkbox(
                    &mut draft.auth_enabled,
                    "Utiliser un nom d'utilisateur et un mot de passe",
                )
                .changed();
            if draft.auth_enabled {
                changed |= text_field(ui, "Nom d'utilisateur", &mut draft.username, false);
                changed |= secret_field(
                    ui,
                    "Mot de passe",
                    &mut draft.password,
                    show_password,
                    accent,
                );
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
                        .corner_radius(theme::BUTTON_RADIUS)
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
            ui.label(
                RichText::new("Dernière étape")
                    .size(12.5)
                    .color(accent)
                    .strong(),
            );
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

    /// Settings page in the style of the reference application: a small
    /// section caption above each white card, and rows with the label and its
    /// explanation on the left and the control on the right. Every change is
    /// saved at once; there is no "Enregistrer" button.
    /// Shortcut pills at the top of the settings page. A click scrolls the
    /// single settings page to the matching category.
    fn settings_tabs_ui(&mut self, ui: &mut egui::Ui, accent: Color32) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for (section, label) in SETTINGS_SECTIONS {
                let kind = if self.settings_section == section {
                    theme::PillKind::Tonal
                } else {
                    theme::PillKind::Soft
                };
                if theme::pill_button(ui, label, kind, accent, true).clicked() {
                    self.settings_section = section;
                    self.settings_scroll_to = Some(section);
                }
            }
        });
    }

    fn settings_page_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        self.notice_ui(ui);
        let was_pending = self.settings_scroll_to.is_some();
        let mut tops: Vec<(SettingsSection, f32)> = Vec::new();

        let caption = section_caption(
            ui,
            "Connexion",
            SettingsSection::Connection,
            &mut self.settings_scroll_to,
        );
        tops.push((SettingsSection::Connection, caption.rect.top()));
        let commit_connection = self.connection_settings_ui(ui, actions);
        ui.add_space(SECTION_GAP);

        let caption = section_caption(
            ui,
            "Syncthing intégré",
            SettingsSection::Launcher,
            &mut self.settings_scroll_to,
        );
        tops.push((SettingsSection::Launcher, caption.rect.top()));
        let (find, start) = self.launcher_settings_ui(ui);
        if find {
            find_binary_into(&mut self.settings_draft, &mut self.notice);
        }
        if start {
            start_syncthing(&self.settings_draft.connection, actions, &mut self.notice);
        }
        ui.add_space(SECTION_GAP);

        let caption = section_caption(
            ui,
            "Démarrage",
            SettingsSection::Startup,
            &mut self.settings_scroll_to,
        );
        tops.push((SettingsSection::Startup, caption.rect.top()));
        self.startup_settings_ui(ui);
        ui.add_space(SECTION_GAP);

        let caption = section_caption(
            ui,
            "Apparence",
            SettingsSection::Appearance,
            &mut self.settings_scroll_to,
        );
        tops.push((SettingsSection::Appearance, caption.rect.top()));
        self.appearance_settings_ui(ui);
        ui.add_space(SECTION_GAP);

        let caption = section_caption(
            ui,
            "Notifications",
            SettingsSection::Notifications,
            &mut self.settings_scroll_to,
        );
        tops.push((SettingsSection::Notifications, caption.rect.top()));
        self.notifications_settings_ui(ui);
        ui.add_space(SECTION_GAP);

        let caption = section_caption(
            ui,
            "Assistant",
            SettingsSection::Wizard,
            &mut self.settings_scroll_to,
        );
        tops.push((SettingsSection::Wizard, caption.rect.top()));
        let accent = theme::accent_color(&self.settings_draft.accent, ui.visuals().dark_mode);
        let mut restart = false;
        theme::card(ui, |ui| {
            setting_row_control(
                ui,
                "setting_wizard",
                "Assistant de démarrage",
                "Refais le choix de la connexion et du lancement de Syncthing.",
                |ui| {
                    if theme::soft_button(ui, "Relancer l'assistant", accent, true).clicked() {
                        restart = true;
                    }
                },
            );
        });
        if restart {
            self.restart_wizard();
            return;
        }
        self.autosave_settings();
        if commit_connection {
            self.commit_connection_draft();
        }
        // Extra room after the last section so it can scroll to the top.
        ui.add_space(140.0);
        // The highlighted category follows the section at the top of the view.
        if !was_pending && self.settings_scroll_to.is_none() {
            let threshold = ui.clip_rect().top() + 72.0;
            if let Some((section, _)) = tops.iter().rev().find(|(_, top)| *top <= threshold) {
                self.settings_section = *section;
            }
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

    /// Connection section: typed values stay in the draft until a field loses
    /// focus, the HTTPS / authentication switch changes or "Tester la
    /// connexion" is clicked. Typing alone returns `false`.
    fn connection_settings_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) -> bool {
        let accent = theme::accent_color(&self.settings_draft.accent, ui.visuals().dark_mode);
        let draft = &mut self.settings_draft.connection;
        let show_api_key = &mut self.show_api_key;
        let show_password = &mut self.show_password;
        let test = self.test.clone();
        let mut changed = false;
        let mut commit = false;
        let mut test_clicked = false;
        theme::card(ui, |ui| {
            let (typed, left) = setting_text_row(
                ui,
                "setting_url",
                "Adresse du GUI",
                "Adresse de l'API REST de Syncthing. Appliquée quand tu quittes le champ ou cliques sur « Tester la connexion ».",
                &mut draft.url,
            );
            changed |= typed;
            commit |= left;
            setting_divider(ui);
            let mut https = url_is_https(&draft.url);
            if setting_row_control(
                ui,
                "setting_https",
                "Utiliser HTTPS",
                "Chiffre la connexion à l'interface de Syncthing.",
                |ui| theme::toggle(ui, &mut https, accent, true),
            )
            .changed()
            {
                changed |= set_url_https(&mut draft.url, https);
                commit = true;
            }
            setting_divider(ui);
            let (typed, left) = setting_secret_row(
                ui,
                "setting_api_key",
                "Clé API",
                "Clé affichée dans Syncthing : Actions > Réglages > GUI.",
                &mut draft.api_key,
                show_api_key,
                accent,
            );
            changed |= typed;
            commit |= left;
            setting_divider(ui);
            if setting_row_control(
                ui,
                "setting_auth",
                "Nom d'utilisateur et mot de passe",
                "Protège l'accès à l'interface de Syncthing.",
                |ui| theme::toggle(ui, &mut draft.auth_enabled, accent, true),
            )
            .changed()
            {
                changed = true;
                commit = true;
            }
            if draft.auth_enabled {
                setting_divider(ui);
                let (typed, left) = setting_text_row(
                    ui,
                    "setting_username",
                    "Nom d'utilisateur",
                    "Nom du compte défini dans Syncthing.",
                    &mut draft.username,
                );
                changed |= typed;
                commit |= left;
                setting_divider(ui);
                let (typed, left) = setting_secret_row(
                    ui,
                    "setting_password",
                    "Mot de passe",
                    "Mot de passe du compte Syncthing.",
                    &mut draft.password,
                    show_password,
                    accent,
                );
                changed |= typed;
                commit |= left;
            }
            setting_divider(ui);
            setting_row_control(
                ui,
                "setting_test",
                "Tester la connexion",
                "Vérifie l'adresse et la clé, puis enregistre la connexion.",
                |ui| {
                    if theme::soft_button(ui, "Tester la connexion", accent, true).clicked() {
                        test_clicked = true;
                    }
                },
            );
            if !matches!(test, TestState::Idle) {
                ui.add_space(10.0);
                test_ui(ui, &test);
            }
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

    /// "Syncthing intégré" section: launch switch, conditional fields and the
    /// two actions (find the binary, start Syncthing now).
    fn launcher_settings_ui(&mut self, ui: &mut egui::Ui) -> (bool, bool) {
        let accent = theme::accent_color(&self.settings_draft.accent, ui.visuals().dark_mode);
        let connection = &mut self.settings_draft.connection;
        let mut find = false;
        let mut start = false;
        theme::card(ui, |ui| {
            setting_row_control(
                ui,
                "setting_launch",
                "Lancer Syncthing avec l'application",
                "Syncthing Tray peut démarrer Syncthing avec l'application. Sinon, Syncthing doit déjà tourner.",
                |ui| theme::toggle(ui, &mut connection.launch_syncthing, accent, true),
            );
            if connection.launch_syncthing {
                setting_divider(ui);
                setting_text_row(
                    ui,
                    "setting_binary",
                    "Chemin du binaire",
                    "Vide = recherche automatique du binaire.",
                    &mut connection.syncthing_binary,
                );
                setting_divider(ui);
                setting_text_row(
                    ui,
                    "setting_args",
                    "Arguments ajoutés",
                    "Ajoutés à « serve --no-browser ».",
                    &mut connection.syncthing_args,
                );
                setting_divider(ui);
                setting_text_row(
                    ui,
                    "setting_home",
                    "Dossier de données",
                    "Variable STHOMEDIR. Vide = valeur par défaut.",
                    &mut connection.syncthing_home,
                );
                setting_divider(ui);
                setting_row_control(
                    ui,
                    "setting_find",
                    "Recherche automatique",
                    "Cherche le binaire Syncthing sur ce poste et remplit le champ ci-dessus.",
                    |ui| {
                        if theme::soft_button(ui, "Chercher le binaire", accent, true).clicked() {
                            find = true;
                        }
                    },
                );
                setting_divider(ui);
                setting_row_control(
                    ui,
                    "setting_start",
                    "Démarrage immédiat",
                    "Démarre Syncthing avec les réglages ci-dessus.",
                    |ui| {
                        if theme::soft_button(ui, "Démarrer maintenant", accent, true).clicked() {
                            start = true;
                        }
                    },
                );
            }
        });
        (find, start)
    }

    fn startup_settings_ui(&mut self, ui: &mut egui::Ui) {
        let accent = theme::accent_color(&self.settings_draft.accent, ui.visuals().dark_mode);
        let settings = &mut self.settings_draft;
        theme::card(ui, |ui| {
            setting_row_control(
                ui,
                "setting_autostart",
                "Démarrer à l'ouverture de session",
                "Ouvre Syncthing Tray automatiquement à l'ouverture de ta session.",
                |ui| theme::toggle(ui, &mut settings.autostart, accent, true),
            );
            setting_divider(ui);
            setting_row_control(
                ui,
                "setting_minimized",
                "Démarrer réduit dans la zone de notification",
                "L'application démarre sans afficher sa fenêtre principale.",
                |ui| theme::toggle(ui, &mut settings.start_minimized, accent, true),
            );
        });
    }

    fn appearance_settings_ui(&mut self, ui: &mut egui::Ui) {
        let dark = ui.visuals().dark_mode;
        let accent = theme::accent_color(&self.settings_draft.accent, dark);
        let settings = &mut self.settings_draft;
        theme::card(ui, |ui| {
            let total = ui.available_width();
            let control_width = 286.0_f32.min((total - 160.0).max(170.0));
            setting_row_sized(
                ui,
                "setting_theme",
                "Thème",
                "Suivre l'apparence du système ou choisir un mode.",
                control_width,
                |ui| {
                    theme_selector(ui, &mut settings.theme, accent);
                },
            );
            setting_divider(ui);
            setting_row_control(
                ui,
                "setting_accent_swatches",
                "Couleur d'accentuation",
                "Utilisée pour les boutons, les interrupteurs et l'élément actif.",
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for hex in theme::ACCENT_CHOICES {
                            let color = theme::parse_hex(hex).unwrap_or(theme::ACCENT);
                            let selected = settings.accent.trim().eq_ignore_ascii_case(hex);
                            if accent_swatch(ui, color, selected).clicked() {
                                settings.accent = hex.to_string();
                            }
                        }
                    });
                },
            );
            setting_divider(ui);
            setting_row(
                ui,
                "setting_accent_current",
                "Couleur actuelle",
                "Couleur du thème par défaut si aucune n'est choisie.",
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                        let current = theme::accent_color(&settings.accent, dark);
                        swatch(ui, current);
                        let label = if settings.accent.trim().is_empty() {
                            "Couleur du thème par défaut".to_string()
                        } else if theme::parse_hex(&settings.accent).is_some() {
                            settings.accent.trim().to_lowercase()
                        } else {
                            format!("{} (couleur personnalisée)", settings.accent.trim())
                        };
                        ui.label(RichText::new(label).size(13.0));
                        if theme::soft_button(ui, "Par défaut", accent, true).clicked() {
                            settings.accent.clear();
                        }
                    });
                },
            );
        });
    }

    fn notifications_settings_ui(&mut self, ui: &mut egui::Ui) {
        let accent = theme::accent_color(&self.settings_draft.accent, ui.visuals().dark_mode);
        let notifications = &mut self.settings_draft.notifications;
        theme::card(ui, |ui| {
            let rows: [(&str, &str, &mut bool); 7] = [
                (
                    "Connexion et déconnexion de Syncthing",
                    "Prévenir quand Syncthing se connecte ou se déconnecte.",
                    &mut notifications.connected_disconnected,
                ),
                (
                    "Synchronisation locale terminée",
                    "Prévenir quand cet appareil a fini de synchroniser.",
                    &mut notifications.local_sync_complete,
                ),
                (
                    "Synchronisation distante terminée",
                    "Prévenir quand un appareil distant a fini de synchroniser.",
                    &mut notifications.remote_sync_complete,
                ),
                (
                    "Nouvel appareil",
                    "Prévenir quand un appareil est ajouté à Syncthing.",
                    &mut notifications.new_device,
                ),
                (
                    "Nouveau dossier partagé",
                    "Prévenir quand un dossier est partagé avec toi.",
                    &mut notifications.new_folder,
                ),
                (
                    "Erreurs de Syncthing",
                    "Prévenir quand Syncthing signale une erreur.",
                    &mut notifications.syncthing_errors,
                ),
                (
                    "Problème du lanceur Syncthing",
                    "Prévenir si le Syncthing intégré ne démarre pas.",
                    &mut notifications.syncthing_process_error,
                ),
            ];
            for (index, (title, description, value)) in rows.into_iter().enumerate() {
                if index > 0 {
                    setting_divider(ui);
                }
                setting_row_control(ui, ("setting_notif", index), title, description, |ui| {
                    theme::toggle(ui, value, accent, true)
                });
            }
        });
    }

    /// "À propos" page: version, licence, links and credits.
    fn about_page_ui(&mut self, ui: &mut egui::Ui, accent: Color32, actions: &mut Vec<Action>) {
        let dark = ui.visuals().dark_mode;
        let muted = theme::muted_text(ui);
        let version = env!("CARGO_PKG_VERSION");
        theme::card(ui, |ui| {
            ui.horizontal_top(|ui| {
                icons::brand(ui, 56.0, accent);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new("Syncthing Tray").size(22.0).strong());
                    ui.label(
                        RichText::new(format!("Version {version} · Licence GPL-2.0-or-later"))
                            .size(13.0)
                            .color(muted),
                    );
                    ui.label(
                        RichText::new("Application de bureau pour suivre et piloter Syncthing.")
                            .size(13.0)
                            .color(muted),
                    );
                });
            });
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                if theme::soft_button(ui, "Dépôt GitHub", accent, true).clicked() {
                    actions.push(Action::OpenWebGui(PROJECT_URL.to_string()));
                }
                if theme::soft_button(ui, "Signaler un bug", accent, true).clicked() {
                    actions.push(Action::OpenWebGui(PROJECT_ISSUES_URL.to_string()));
                }
                if theme::soft_button(ui, "Site de Syncthing", accent, true).clicked() {
                    actions.push(Action::OpenWebGui(SYNCTHING_URL.to_string()));
                }
                if theme::soft_button(ui, "Copier la version", accent, true).clicked() {
                    ui.ctx().copy_text(format!("Syncthing Tray {version}"));
                }
            });
        });
        ui.add_space(SECTION_GAP);
        theme::card(ui, |ui| {
            card_title(ui, "À propos du projet");
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Syncthing Tray (Rust) est une réécriture en Rust de Syncthing Tray, créé par Martchus. Le projet d'origine et ses contributeurs gardent tous les crédits de l'idée et de l'application d'origine.",
                )
                .size(13.5)
                .color(muted),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "L'application se connecte à Syncthing par son API REST et reprend les codes visuels du design « Course Sync ». Elle n'est pas affiliée au projet Syncthing.",
                )
                .size(13.5)
                .color(muted),
            );
            ui.add_space(12.0);
            if theme::soft_button(ui, "Projet d'origine (Martchus)", accent, true).clicked() {
                actions.push(Action::OpenWebGui(ORIGINAL_PROJECT_URL.to_string()));
            }
        });
        ui.add_space(SECTION_GAP);
        theme::card(ui, |ui| {
            ui.horizontal_top(|ui| {
                icons::icon_tile(
                    ui,
                    Icon::Heart,
                    theme::accent_text(theme::SECONDARY, dark),
                    theme::SECONDARY.gamma_multiply(if dark { 0.24 } else { 0.13 }),
                    36.0,
                );
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new("Logiciel libre").size(15.0).strong());
                    ui.label(
                        RichText::new(
                            "Le code source est publié sous licence GPL-2.0-or-later. Tu peux le lire, le modifier et le partager dans les mêmes conditions.",
                        )
                        .size(13.0)
                        .color(muted),
                    );
                });
            });
            ui.add_space(12.0);
            if theme::soft_button(ui, "Texte de la licence GPL-2.0", accent, true).clicked() {
                actions.push(Action::OpenWebGui(GPL_URL.to_string()));
            }
        });
    }

    /// Notice shown under the header (or at the top of the settings page) as
    /// a soft colored banner with an icon, instead of a bare colored line.
    fn notice_ui(&self, ui: &mut egui::Ui) {
        let Some((text, ok)) = &self.notice else {
            return;
        };
        let dark = ui.visuals().dark_mode;
        let (color, icon, fg) = if *ok {
            (
                theme::SECONDARY,
                Icon::Check,
                theme::accent_text(theme::SECONDARY, dark),
            )
        } else {
            (
                theme::ERROR,
                Icon::Alert,
                if dark {
                    theme::mix(theme::ERROR, Color32::WHITE, 0.30)
                } else {
                    theme::ERROR
                },
            )
        };
        egui::Frame::new()
            .fill(color.gamma_multiply(if dark { 0.24 } else { 0.10 }))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    icons::icon(ui, icon, 16.0, fg);
                    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(fg)).wrap());
                });
            });
        ui.add_space(12.0);
    }
}

// --- shared widgets ------------------------------------------------------

/// Vertical gap between two cards of a wizard page.
const CARD_GAP: f32 = 12.0;
/// Vertical gap between two settings sections.
const SECTION_GAP: f32 = 20.0;
/// Width of the label column of the modal forms.
const FORM_LABEL_WIDTH: f32 = 200.0;
/// Links of the "À propos" page.
const PROJECT_URL: &str = "https://github.com/steak12/syncthingtray";
const PROJECT_ISSUES_URL: &str = "https://github.com/steak12/syncthingtray/issues";
const SYNCTHING_URL: &str = "https://syncthing.net";
const ORIGINAL_PROJECT_URL: &str = "https://github.com/Martchus/syncthingtray";
const GPL_URL: &str = "https://www.gnu.org/licenses/old-licenses/gpl-2.0.html";

fn card_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(17.0).strong());
}

/// Small section caption above a settings card, like "Sync" in the reference
/// settings screen.
fn setting_caption(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let response = ui.label(RichText::new(text).size(13.5).strong());
    ui.add_space(8.0);
    response
}

/// Section caption that scrolls to the top of the page when its category pill
/// was clicked.
fn section_caption(
    ui: &mut egui::Ui,
    text: &str,
    section: SettingsSection,
    scroll_to: &mut Option<SettingsSection>,
) -> egui::Response {
    let response = setting_caption(ui, text);
    if *scroll_to == Some(section) {
        ui.scroll_to_rect(response.rect, Some(egui::Align::Min));
        *scroll_to = None;
    }
    response
}

/// Thin line between two rows of a settings card.
fn setting_divider(ui: &mut egui::Ui) {
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(12.0);
}

/// One row of a settings card: label and description on the left, control on
/// the right. The control column takes 44 % of the card width so text fields
/// stay comfortable and switches align on the right edge.
fn setting_row<R>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    description: &str,
    add_control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let total = ui.available_width();
    let control_width = (total * 0.44).clamp(170.0, 330.0);
    setting_row_sized(ui, id, title, description, control_width, add_control)
}

/// [`setting_row`] with an explicit control width, used by the theme selector
/// so its three segments stay readable.
fn setting_row_sized<R>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    description: &str,
    control_width: f32,
    add_control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let muted = theme::muted_text(ui);
    let total = ui.available_width();
    let label_width = (total - control_width - 20.0).max(120.0);
    let mut result = None;
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([20.0, 4.0])
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(label_width);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(title).size(14.0).strong());
                if !description.is_empty() {
                    ui.label(RichText::new(description).size(12.0).color(muted));
                }
            });
            ui.vertical(|ui| {
                ui.set_width(control_width);
                result = Some(add_control(ui));
            });
            ui.end_row();
        });
    result.expect("setting row draw")
}

/// [`setting_row`] with the control aligned on the right edge of the card
/// (switches, buttons, combo boxes).
fn setting_row_control<R>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    description: &str,
    add_control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    setting_row(ui, id, title, description, |ui| {
        ui.with_layout(
            egui::Layout::right_to_left(egui::Align::Center),
            add_control,
        )
        .inner
    })
}

/// Text field row of the settings. Returns `(typed, left the field)` so typing
/// alone never applies the connection.
fn setting_text_row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    description: &str,
    value: &mut String,
) -> (bool, bool) {
    setting_row(ui, id, title, description, |ui| {
        let response = ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
        (response.changed(), response.lost_focus())
    })
}

/// Secret field followed by its "Afficher / Masquer" button, on one line.
fn secret_input(
    ui: &mut egui::Ui,
    value: &mut String,
    show: &mut bool,
    accent: Color32,
) -> egui::Response {
    let mut response = None;
    let mut toggle = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let button_width = 96.0;
        let width = (ui.available_width() - button_width - 6.0).max(60.0);
        let edit = ui.add(
            egui::TextEdit::singleline(value)
                .password(!*show)
                .desired_width(width),
        );
        let label = if *show { "Masquer" } else { "Afficher" };
        if theme::pill_button_sized(ui, label, theme::PillKind::Soft, accent, true, button_width)
            .clicked()
        {
            toggle = true;
        }
        response = Some(edit);
    });
    if toggle {
        *show = !*show;
    }
    response.expect("secret input drawn")
}

/// Secret field row with its "Afficher / Masquer" button beside the field.
fn setting_secret_row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    description: &str,
    value: &mut String,
    show: &mut bool,
    accent: Color32,
) -> (bool, bool) {
    setting_row(ui, id, title, description, |ui| {
        let response = secret_input(ui, value, show, accent);
        (response.changed(), response.lost_focus())
    })
}

/// Three-way theme selector drawn as one rounded bar with three segments.
fn theme_selector(ui: &mut egui::Ui, mode: &mut ThemeMode, accent: Color32) -> bool {
    let dark = ui.visuals().dark_mode;
    let border = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let text_color = ui.visuals().text_color();
    let mut changed = false;
    egui::Frame::new()
        .fill(theme::subtle_fill(ui))
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let options = [
                    (ThemeMode::System, "Système", Icon::Monitor),
                    (ThemeMode::Light, "Clair", Icon::Sun),
                    (ThemeMode::Dark, "Sombre", Icon::Moon),
                ];
                let width = ((ui.available_width() - 4.0) / 3.0).max(40.0);
                for (value, label, icon) in options {
                    let selected = *mode == value;
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(width, 32.0), egui::Sense::click());
                    if ui.is_rect_visible(rect) {
                        let painter = ui.painter();
                        let fill = if selected {
                            accent
                        } else if response.hovered() {
                            accent.gamma_multiply(if dark { 0.18 } else { 0.09 })
                        } else {
                            Color32::TRANSPARENT
                        };
                        painter.rect_filled(rect, egui::CornerRadius::same(9), fill);
                        let fg = if selected {
                            theme::on_accent(accent)
                        } else {
                            text_color
                        };
                        let galley = painter.layout_no_wrap(
                            label.to_owned(),
                            egui::FontId::proportional(12.5),
                            fg,
                        );
                        let total = 15.0 + 5.0 + galley.size().x;
                        let left = rect.center().x - total / 2.0;
                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(left + 7.5, rect.center().y),
                            egui::vec2(15.0, 15.0),
                        );
                        icons::paint(painter, icon_rect, icon, fg);
                        painter.galley(
                            egui::pos2(left + 20.0, rect.center().y - galley.size().y / 2.0),
                            galley,
                            fg,
                        );
                    }
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.clicked() && *mode != value {
                        *mode = value;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// One label / control line of the modal editors: the label is in a fixed
/// left column, the control takes the remaining width.
pub(crate) fn form_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    add_control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let mut result = None;
    ui.horizontal_top(|ui| {
        left_label(ui, label, FORM_LABEL_WIDTH, 24.0);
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

/// Navigation pill of the sidebar: pale accent background and dark text when
/// selected, transparent otherwise, with a small line icon.
fn nav_button(
    ui: &mut egui::Ui,
    selected: bool,
    label: &str,
    icon: Icon,
    accent: Color32,
) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let text_color = ui.visuals().text_color();
    let muted = theme::muted_text(ui);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            accent.gamma_multiply(if dark { 0.26 } else { 0.13 })
        } else if response.hovered() {
            accent.gamma_multiply(if dark { 0.12 } else { 0.06 })
        } else {
            Color32::TRANSPARENT
        };
        let painter = ui.painter();
        painter.rect_filled(rect, egui::CornerRadius::same(theme::NAV_RADIUS), fill);
        let icon_color = if selected {
            theme::accent_text(accent, dark)
        } else {
            muted
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 22.0, rect.center().y),
            egui::vec2(18.0, 18.0),
        );
        icons::paint(painter, icon_rect, icon, icon_color);
        let label_color = if selected {
            text_color
        } else {
            theme::mix(text_color, muted, 0.35)
        };
        painter.text(
            egui::pos2(rect.left() + 42.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0),
            label_color,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Big white button at the top of the sidebar (the "Open folder" button of the
/// reference design): soft shadow, thin border, accent line icon and label.
fn sidebar_action(ui: &mut egui::Ui, icon: Icon, label: &str, accent: Color32) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let surface = ui.visuals().window_fill;
    let text_color = ui.visuals().text_color();
    let border = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = egui::CornerRadius::same(14);
        // Soft shadow: two translucent rounded rectangles below the button.
        let shadow = egui::Color32::from_black_alpha(if dark { 130 } else { 16 });
        painter.rect_filled(rect.translate(egui::vec2(0.0, 4.0)), radius, shadow);
        painter.rect_filled(rect.translate(egui::vec2(0.0, 2.0)), radius, shadow);
        let fill = if response.hovered() {
            theme::mix(surface, accent, if dark { 0.12 } else { 0.05 })
        } else {
            surface
        };
        painter.rect_filled(rect, radius, fill);
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(
                1.0,
                if response.hovered() {
                    accent.gamma_multiply(0.45)
                } else {
                    border
                },
            ),
            egui::StrokeKind::Inside,
        );
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 24.0, rect.center().y),
            egui::vec2(18.0, 18.0),
        );
        icons::paint(painter, icon_rect, icon, theme::accent_text(accent, dark));
        painter.text(
            egui::pos2(rect.left() + 42.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0),
            text_color,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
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

fn secret_field(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    show: &mut bool,
    accent: Color32,
) -> bool {
    ui.label(label);
    secret_input(ui, value, show, accent).changed()
}

fn swatch(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(6), color);
}

/// Clickable accent color circle. `selected` draws a ring around it.
fn accent_swatch(ui: &mut egui::Ui, color: Color32, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = egui::CornerRadius::same(13);
        if selected {
            let ring = rect.expand(1.0);
            painter.rect_stroke(
                ring,
                egui::CornerRadius::same(14),
                egui::Stroke::new(2.0, ui.visuals().text_color()),
                egui::StrokeKind::Outside,
            );
        }
        painter.rect_filled(rect, radius, color);
        if response.hovered() {
            painter.rect_stroke(
                rect.expand(1.0),
                egui::CornerRadius::same(14),
                egui::Stroke::new(2.0, ui.visuals().weak_text_color()),
                egui::StrokeKind::Outside,
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Left-aligned text placed in a fixed-width box (`add_sized` would center it).
fn left_label(ui: &mut egui::Ui, text: &str, width: f32, height: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.label(RichText::new(text).size(14.0));
        },
    );
}

/// One label / value line of the wizard summary.
fn summary_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(260.0, 22.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(260.0);
                ui.label(RichText::new(label).size(14.0).weak());
            },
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
        TestState::Ok(message) => test_banner(ui, message, true),
        TestState::Failed(message) => test_banner(ui, message, false),
    }
}

/// Result of the connection test: soft colored banner with a state icon
/// (check or alert) and readable 13 px text in the normal text color.
fn test_banner(ui: &mut egui::Ui, text: &str, ok: bool) {
    let dark = ui.visuals().dark_mode;
    let (color, icon, fg) = if ok {
        (
            theme::SECONDARY,
            Icon::Check,
            theme::accent_text(theme::SECONDARY, dark),
        )
    } else {
        (
            theme::ERROR,
            Icon::Alert,
            if dark {
                theme::mix(theme::ERROR, Color32::WHITE, 0.30)
            } else {
                theme::ERROR
            },
        )
    };
    egui::Frame::new()
        .fill(color.gamma_multiply(if dark { 0.24 } else { 0.10 }))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                icons::icon(ui, icon, 16.0, fg);
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .size(13.0)
                            .color(ui.visuals().text_color()),
                    )
                    .wrap(),
                );
            });
        });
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
        ui.checkbox(&mut settings.autostart, "Démarrer à l'ouverture de session");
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
        return Err(format!(
            "Le binaire « {} » n'existe pas.",
            program.display()
        ));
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
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            snapshot,
        ))));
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
        draw_frame_at(app, egui::vec2(1040.0, 720.0), events).0
    }

    /// Same as [`draw_frame`] for a given window size; also returns the area
    /// painted by the frame so tests can detect content wider than the window.
    fn draw_frame_at(
        app: &mut StApp,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> (Vec<Action>, egui::Rect) {
        draw_frame_at_scale(app, size, events, 1.0)
    }

    /// Same as [`draw_frame_at`] with a display scale factor (`1.0` = 100 %,
    /// `1.5` = 150 %): layout and painted shapes stay in logical points.
    fn draw_frame_at_scale(
        app: &mut StApp,
        size: egui::Vec2,
        events: Vec<egui::Event>,
        pixels_per_point: f32,
    ) -> (Vec<Action>, egui::Rect) {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(pixels_per_point);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        // egui 0.38 can run several passes for one frame (multi-pass layout,
        // e.g. when a Grid changes). An action sent on an earlier pass must be
        // kept: the next pass sees the state change and returns none.
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            let ui_ctx = ui.ctx().clone();
            actions.extend(app.ui(ui, &ui_ctx));
        });
        // Headless: no renderer consumes the texture updates.
        output.textures_delta.clear();
        assert!(
            (ctx.pixels_per_point() - pixels_per_point).abs() < 0.001,
            "scale factor was not applied: {} != {pixels_per_point}",
            ctx.pixels_per_point()
        );
        // Area painted by widgets. Full-height panel backgrounds are skipped:
        // egui draws the central panel a few pixels wider when a scroll bar is
        // visible. Card shadows are included, so they count as content.
        let mut used = egui::Rect::NOTHING;
        for clipped in &output.shapes {
            let bounds = clipped.shape.visual_bounding_rect();
            let panel_background = bounds.top() <= 0.5
                && bounds.bottom() >= size.y - 0.5
                && bounds.width() > size.x * 0.4;
            if !panel_background {
                used = used.union(bounds);
            }
        }
        (actions, used)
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
        assert!(draw_frame(&mut app)
            .iter()
            .any(|a| matches!(a, Action::StartSession(_))));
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
            Page::About,
        ] {
            app.page = page;
            draw_frame(&mut app);
        }
        // Search fields with text and with no match also draw.
        app.page = Page::Folders;
        app.management.folder_filter = "introuvable".to_string();
        draw_frame(&mut app);
        app.management.folder_filter.clear();
        app.page = Page::Devices;
        app.management.device_filter = "introuvable".to_string();
        draw_frame(&mut app);
        app.management.device_filter.clear();
        // Offline state also draws.
        let mut offline = sample_snapshot();
        offline.connected = false;
        offline.status = st_core::OverallStatus::Disconnected;
        offline.error = Some("Impossible de joindre Syncthing".to_string());
        offline.dirs.clear();
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(offline))));
        for page in [
            Page::Overview,
            Page::Folders,
            Page::Devices,
            Page::Journal,
            Page::Settings,
            Page::About,
        ] {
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
        app.management
            .folder_editor
            .as_mut()
            .unwrap()
            .pending_create = Some("C:\\Temp\\Nouveau".to_string());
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
        app.management
            .edit_device(&snapshot.devs[1], &snapshot.dirs, false);
        check(&mut app, "device_editor");
        app.management.editor_done();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pages_fit_at_several_window_sizes() {
        let dir = temp_dir("sizes");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.detect_and_continue();
        app.draft.connection.url = "http://localhost:8384".to_string();
        app.draft.connection.api_key = "cle".to_string();
        app.finish_wizard();
        draw_frame(&mut app);
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            sample_snapshot(),
        ))));
        app.handle(Message::Session(SessionUpdate::Log(vec![LogEntry {
            when: "2026-01-01T10:00:00Z".to_string(),
            message: "prêt".to_string(),
            level: 1,
            logger_name: "main".to_string(),
        }])));

        for (width, height) in [
            (760.0, 520.0),
            (900.0, 640.0),
            (1040.0, 720.0),
            (1440.0, 900.0),
        ] {
            for theme_mode in [ThemeMode::Light, ThemeMode::Dark] {
                app.settings.theme = theme_mode;
                app.settings_draft.theme = theme_mode;
                for page in [
                    Page::Overview,
                    Page::Folders,
                    Page::Devices,
                    Page::Journal,
                    Page::Settings,
                    Page::About,
                ] {
                    app.page = page;
                    // Two frames: the first one measures the content.
                    draw_frame_at(&mut app, egui::vec2(width, height), Vec::new());
                    let (_, used) = draw_frame_at(&mut app, egui::vec2(width, height), Vec::new());
                    assert!(
                        used.max.x <= width + 0.5,
                        "{page:?} {theme_mode:?} at {width}x{height} is wider than the window: {used:?}"
                    );
                }
            }
        }
        app.settings.theme = ThemeMode::Light;
        app.settings_draft.theme = ThemeMode::Light;

        // The folder editor still fits at larger sizes, and it stays usable
        // (scrolls inside the window) on the minimum window size.
        let mut snapshot = sample_snapshot();
        let template_dev = snapshot.devs[1].clone();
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
            snapshot,
        ))));
        app.page = Page::Folders;
        app.management.new_folder();
        for (width, height) in [(1040.0, 720.0), (1280.0, 800.0), (1440.0, 900.0)] {
            dashboard::clear_modal_sizes();
            draw_frame_at(&mut app, egui::vec2(width, height), Vec::new());
            draw_frame_at(&mut app, egui::vec2(width, height), Vec::new());
            let sizes = dashboard::modal_sizes();
            let (_, content, visible) = sizes
                .iter()
                .rev()
                .find(|(kind, _, _)| kind == "folder_editor")
                .unwrap_or_else(|| {
                    panic!("folder_editor not drawn at {width}x{height}: {sizes:?}")
                });
            assert!(
                *content <= *visible + 0.5,
                "folder editor scrolls at {width}x{height}: content {content} > visible {visible}"
            );
        }
        dashboard::clear_modal_sizes();
        draw_frame_at(&mut app, egui::vec2(760.0, 520.0), Vec::new());
        draw_frame_at(&mut app, egui::vec2(760.0, 520.0), Vec::new());
        let sizes = dashboard::modal_sizes();
        let (_, content, visible) = sizes
            .iter()
            .rev()
            .find(|(kind, _, _)| kind == "folder_editor")
            .unwrap_or_else(|| panic!("folder_editor not drawn at 760x520: {sizes:?}"));
        assert!(
            *visible > 300.0,
            "folder editor too small at 760x520: {visible}"
        );
        assert!(*content > 0.0);
        app.management.editor_done();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overview_fits_at_100_and_150_percent_scale() {
        let dir = temp_dir("scale");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.detect_and_continue();
        app.draft.connection.url = "http://localhost:8384".to_string();
        app.draft.connection.api_key = "cle".to_string();
        app.finish_wizard();
        draw_frame(&mut app);
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            sample_snapshot(),
        ))));
        app.page = Page::Overview;

        for scale in [1.0_f32, 1.5] {
            for theme_mode in [ThemeMode::Light, ThemeMode::Dark] {
                app.settings.theme = theme_mode;
                app.settings_draft.theme = theme_mode;
                for (width, height) in [(760.0, 520.0), (1040.0, 720.0)] {
                    // Two frames: the first one measures the content.
                    draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    let (_, used) =
                        draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    assert!(
                        used.min.x >= -0.5,
                        "overview {theme_mode:?} at {width}x{height} scale {scale} starts left of the window: {used:?}"
                    );
                    assert!(
                        used.max.x <= width + 0.5,
                        "overview {theme_mode:?} at {width}x{height} scale {scale} is wider than the window: {used:?}"
                    );
                }
            }
        }
        app.settings.theme = ThemeMode::Light;
        app.settings_draft.theme = ThemeMode::Light;

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folders_and_modals_fit_at_100_and_150_percent_scale() {
        let dir = temp_dir("scale_folders");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.detect_and_continue();
        app.draft.connection.url = "http://localhost:8384".to_string();
        app.draft.connection.api_key = "cle".to_string();
        app.finish_wizard();
        draw_frame(&mut app);
        let snapshot = sample_snapshot();
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            snapshot.clone(),
        ))));
        app.page = Page::Folders;

        type Setup = fn(&mut StApp, &SessionSnapshot);
        let setups: [(&str, &str, Setup); 7] = [
            ("new folder", "folder_editor", |app, _| {
                app.management.new_folder();
            }),
            ("edit folder", "folder_editor", |app, snapshot| {
                app.management.edit_folder(&snapshot.dirs[0], false);
            }),
            ("delete folder", "folder_editor", |app, snapshot| {
                app.management.edit_folder(&snapshot.dirs[0], true);
            }),
            ("new device", "device_editor", |app, _| {
                app.management.new_device();
            }),
            ("edit device", "device_editor", |app, snapshot| {
                app.management
                    .edit_device(&snapshot.devs[1], &snapshot.dirs, false);
            }),
            ("delete device", "device_editor", |app, snapshot| {
                app.management
                    .edit_device(&snapshot.devs[1], &snapshot.dirs, true);
            }),
            ("device id", "device_id", |app, _| {
                app.management.show_device_id = true;
                app.management.device_id_copied = false;
            }),
        ];

        for scale in [1.0_f32, 1.5] {
            for theme_mode in [ThemeMode::Light, ThemeMode::Dark] {
                app.settings.theme = theme_mode;
                app.settings_draft.theme = theme_mode;
                for (width, height) in [(760.0, 520.0), (1040.0, 720.0)] {
                    // The folders page itself.
                    app.page = Page::Folders;
                    draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    let (_, used) =
                        draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    assert!(
                        used.min.x >= -0.5,
                        "folders {theme_mode:?} at {width}x{height} scale {scale} starts left of the window: {used:?}"
                    );
                    assert!(
                        used.max.x <= width + 0.5,
                        "folders {theme_mode:?} at {width}x{height} scale {scale} is wider than the window: {used:?}"
                    );
                    // Each modal window opened over the folders page.
                    for (label, modal_id, setup) in setups {
                        setup(&mut app, &snapshot);
                        dashboard::clear_modal_sizes();
                        draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                        let (_, used) = draw_frame_at_scale(
                            &mut app,
                            egui::vec2(width, height),
                            Vec::new(),
                            scale,
                        );
                        let sizes = dashboard::modal_sizes();
                        assert!(
                            sizes.iter().any(|(kind, _, _)| kind == modal_id),
                            "{label} not drawn at {width}x{height} scale {scale}: {sizes:?}"
                        );
                        assert!(
                            used.min.x >= -0.5,
                            "{label} {theme_mode:?} at {width}x{height} scale {scale} starts left of the window: {used:?}"
                        );
                        assert!(
                            used.max.x <= width + 0.5,
                            "{label} {theme_mode:?} at {width}x{height} scale {scale} is wider than the window: {used:?}"
                        );
                        app.management.editor_done();
                        app.management.show_device_id = false;
                    }
                }
            }
        }
        app.settings.theme = ThemeMode::Light;
        app.settings_draft.theme = ThemeMode::Light;

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn devices_and_modals_fit_at_100_and_150_percent_scale() {
        let dir = temp_dir("scale_devices");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.detect_and_continue();
        app.draft.connection.url = "http://localhost:8384".to_string();
        app.draft.connection.api_key = "cle".to_string();
        app.finish_wizard();
        draw_frame(&mut app);
        let snapshot = sample_snapshot();
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            snapshot.clone(),
        ))));
        app.page = Page::Devices;

        type Setup = fn(&mut StApp, &SessionSnapshot);
        let setups: [(&str, &str, Setup); 4] = [
            ("new device", "device_editor", |app, _| {
                app.management.new_device();
            }),
            ("edit device", "device_editor", |app, snapshot| {
                app.management
                    .edit_device(&snapshot.devs[1], &snapshot.dirs, false);
            }),
            ("delete device", "device_editor", |app, snapshot| {
                app.management
                    .edit_device(&snapshot.devs[1], &snapshot.dirs, true);
            }),
            ("device id", "device_id", |app, _| {
                app.management.show_device_id = true;
                app.management.device_id_copied = false;
            }),
        ];

        for scale in [1.0_f32, 1.5] {
            for theme_mode in [ThemeMode::Light, ThemeMode::Dark] {
                app.settings.theme = theme_mode;
                app.settings_draft.theme = theme_mode;
                for (width, height) in [(760.0, 520.0), (1040.0, 720.0)] {
                    // The devices page itself.
                    app.page = Page::Devices;
                    draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    let (_, used) =
                        draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    assert!(
                        used.min.x >= -0.5,
                        "devices {theme_mode:?} at {width}x{height} scale {scale} starts left of the window: {used:?}"
                    );
                    assert!(
                        used.max.x <= width + 0.5,
                        "devices {theme_mode:?} at {width}x{height} scale {scale} is wider than the window: {used:?}"
                    );
                    // Each modal window opened over the devices page.
                    for (label, modal_id, setup) in setups {
                        setup(&mut app, &snapshot);
                        dashboard::clear_modal_sizes();
                        draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                        let (_, used) = draw_frame_at_scale(
                            &mut app,
                            egui::vec2(width, height),
                            Vec::new(),
                            scale,
                        );
                        let sizes = dashboard::modal_sizes();
                        assert!(
                            sizes.iter().any(|(kind, _, _)| kind == modal_id),
                            "{label} not drawn at {width}x{height} scale {scale}: {sizes:?}"
                        );
                        assert!(
                            used.min.x >= -0.5,
                            "{label} {theme_mode:?} at {width}x{height} scale {scale} starts left of the window: {used:?}"
                        );
                        assert!(
                            used.max.x <= width + 0.5,
                            "{label} {theme_mode:?} at {width}x{height} scale {scale} is wider than the window: {used:?}"
                        );
                        app.management.editor_done();
                        app.management.show_device_id = false;
                    }
                }
            }
        }
        app.settings.theme = ThemeMode::Light;
        app.settings_draft.theme = ThemeMode::Light;

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn journal_fits_at_100_and_150_percent_scale() {
        let dir = temp_dir("scale_journal");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.detect_and_continue();
        app.draft.connection.url = "http://localhost:8384".to_string();
        app.draft.connection.api_key = "cle".to_string();
        app.finish_wizard();
        draw_frame(&mut app);
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            sample_snapshot(),
        ))));
        app.handle(Message::Session(SessionUpdate::Log(vec![
            LogEntry {
                when: "2026-01-01T10:00:00Z".to_string(),
                message: "prêt".to_string(),
                level: 1,
                logger_name: "main".to_string(),
            },
            LogEntry {
                when: "2026-01-01T10:01:00Z".to_string(),
                message:
                    "Impossible de joindre le relais distant, nouvelle tentative dans 30 secondes."
                        .to_string(),
                level: 3,
                logger_name: "relay".to_string(),
            },
        ])));
        app.page = Page::Journal;

        for scale in [1.0_f32, 1.5] {
            for theme_mode in [ThemeMode::Light, ThemeMode::Dark] {
                app.settings.theme = theme_mode;
                app.settings_draft.theme = theme_mode;
                for (width, height) in [(760.0, 520.0), (1040.0, 720.0)] {
                    // Two frames: the first one measures the content.
                    draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    let (_, used) =
                        draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    assert!(
                        used.min.x >= -0.5,
                        "journal {theme_mode:?} at {width}x{height} scale {scale} starts left of the window: {used:?}"
                    );
                    assert!(
                        used.max.x <= width + 0.5,
                        "journal {theme_mode:?} at {width}x{height} scale {scale} is wider than the window: {used:?}"
                    );
                }
            }
        }
        app.settings.theme = ThemeMode::Light;
        app.settings_draft.theme = ThemeMode::Light;

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_fits_at_100_and_150_percent_scale() {
        let dir = temp_dir("scale_settings");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.detect_and_continue();
        app.draft.connection.url = "http://localhost:8384".to_string();
        app.draft.connection.api_key = "cle".to_string();
        app.finish_wizard();
        draw_frame(&mut app);
        app.handle(Message::Session(SessionUpdate::Snapshot(Box::new(
            sample_snapshot(),
        ))));
        // Open every conditional row of the settings and a test message so
        // the tallest layout is measured too.
        app.open_settings();
        app.settings_draft.connection.launch_syncthing = true;
        app.settings_draft.connection.auth_enabled = true;
        app.notice = Some(("Réglages enregistrés.".to_string(), true));
        app.test = TestState::Failed("Connexion refusée : clé API invalide.".to_string());

        for scale in [1.0_f32, 1.5] {
            for theme_mode in [ThemeMode::Light, ThemeMode::Dark] {
                app.settings.theme = theme_mode;
                app.settings_draft.theme = theme_mode;
                for (width, height) in [(760.0, 520.0), (1040.0, 720.0)] {
                    // Two frames: the first one measures the content.
                    draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    let (_, used) =
                        draw_frame_at_scale(&mut app, egui::vec2(width, height), Vec::new(), scale);
                    assert!(
                        used.min.x >= -0.5,
                        "settings {theme_mode:?} at {width}x{height} scale {scale} starts left of the window: {used:?}"
                    );
                    assert!(
                        used.max.x <= width + 0.5,
                        "settings {theme_mode:?} at {width}x{height} scale {scale} is wider than the window: {used:?}"
                    );
                }
            }
        }
        app.settings.theme = ThemeMode::Light;
        app.settings_draft.theme = ThemeMode::Light;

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
        assert_eq!(
            AppSettings::load(&path).connection.url,
            "http://192.168.1.50:8384"
        );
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

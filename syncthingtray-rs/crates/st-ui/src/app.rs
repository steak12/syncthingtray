//! Application state and egui screens of the first-run wizard and the settings.
//!
//! The shell (`st-desktop`) owns the window and runs the actions returned by
//! [`StApp::ui`] off the UI thread, then sends the results back with
//! [`StApp::handle`].

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
    /// Ask the shell to retry: start the built-in Syncthing if needed, then
    /// reconnect. Replaced by [`Action::RetryConnection`] before it leaves
    /// [`StApp::ui`].
    Retry,
    /// Start the built-in Syncthing (when enabled and not running), then
    /// restart the background session.
    RetryConnection(ConnectionSettings),
    /// Restart Syncthing: stop the built-in child process, wait a short
    /// delay, then start it again with these settings.
    RestartSyncthing(ConnectionSettings),
    /// Open a file dialog to pick the Syncthing binary.
    PickBinary,
}

/// Result sent back by the shell after an [`Action`].
#[derive(Debug)]
pub enum Message {
    ConnectionTested(Result<ConnectionInfo, String>),
    LauncherStarted(Result<(), String>),
    LauncherRestarted(Result<(), String>),
    /// True when the built-in Syncthing child process is running.
    LauncherState(bool),
    /// Answer of [`Action::PickBinary`]: chosen path, or `None` when cancelled.
    BinaryPicked(Option<String>),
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
    /// Connection test succeeded. The button shows the green check; no text
    /// stays in the page.
    Ok,
    Failed(String),
}

/// Section shown on the settings page (tabs at the top).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Connection,
    Launcher,
    Startup,
    Appearance,
    Notifications,
    Wizard,
}

impl SettingsTab {
    const ALL: [SettingsTab; 6] = [
        SettingsTab::Connection,
        SettingsTab::Launcher,
        SettingsTab::Startup,
        SettingsTab::Appearance,
        SettingsTab::Notifications,
        SettingsTab::Wizard,
    ];

    fn label(self) -> &'static str {
        match self {
            SettingsTab::Connection => "Connexion",
            SettingsTab::Launcher => "Syncthing intégré",
            SettingsTab::Startup => "Démarrage",
            SettingsTab::Appearance => "Apparence",
            SettingsTab::Notifications => "Notifications",
            SettingsTab::Wizard => "Assistant",
        }
    }
}

/// Action button that shows a green check for a short time after success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DoneAction {
    Test,
    FindBinary,
    Start,
    Restart,
}

/// How long the green check stays on a button after the action succeeded.
const DONE_SHOW: Duration = Duration::from_millis(1600);
/// How long a toast stays at the bottom right of the window.
const TOAST_SHOW_SECS: f32 = 4.0;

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
    /// Toast message shown at the bottom right: text, ok, shown since.
    notice: Option<(String, bool, Instant)>,
    /// Action button that currently shows its success check.
    done: Option<(DoneAction, Instant)>,
    /// Selected settings tab.
    settings_tab: SettingsTab,
    /// Last Syncthing version seen, kept while the connection is down.
    last_version: String,
    /// True while the built-in Syncthing child process runs.
    launcher_running: bool,
    /// Small message shown next to the "Démarrer maintenant" button.
    launcher_message: Option<(String, bool)>,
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
            done: None,
            settings_tab: SettingsTab::Connection,
            last_version: String::new(),
            launcher_running: false,
            launcher_message: None,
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
                    Ok(_info) => {
                        self.done = Some((DoneAction::Test, Instant::now()));
                        TestState::Ok
                    }
                    Err(message) => TestState::Failed(message),
                };
            }
            Message::LauncherStarted(result) => match result {
                Ok(()) => {
                    self.launcher_running = true;
                    self.done = Some((DoneAction::Start, Instant::now()));
                    self.launcher_message = Some((
                        "Syncthing est démarré. Patiente un instant, puis réessaie la connexion."
                            .to_string(),
                        true,
                    ));
                }
                Err(message) => {
                    self.launcher_running = false;
                    self.launcher_message = Some((
                        format!("Impossible de démarrer Syncthing : {message}"),
                        false,
                    ));
                }
            },
            Message::LauncherRestarted(result) => match result {
                Ok(()) => {
                    self.launcher_running = true;
                    self.done = Some((DoneAction::Restart, Instant::now()));
                    self.launcher_message = Some((
                        "Syncthing est redémarré. Patiente un instant, puis réessaie la connexion."
                            .to_string(),
                        true,
                    ));
                }
                Err(message) => {
                    self.launcher_running = false;
                    self.launcher_message = Some((
                        format!("Impossible de redémarrer Syncthing : {message}"),
                        false,
                    ));
                }
            },
            Message::LauncherState(running) => self.launcher_running = running,
            Message::BinaryPicked(Some(path)) => {
                self.settings_draft.connection.syncthing_binary = path.clone();
                self.settings.connection.syncthing_binary = path.clone();
                self.done = Some((DoneAction::FindBinary, Instant::now()));
                self.launcher_message = Some((format!("Binaire choisi : {path}"), true));
            }
            Message::BinaryPicked(None) => {}
            Message::Session(update) => match update {
                SessionUpdate::Snapshot(snapshot) => {
                    if !snapshot.version.trim().is_empty() {
                        self.last_version = snapshot.version.clone();
                    }
                    self.session = Some(snapshot);
                }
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
                    self.notice = Some((text, ok, Instant::now()));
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
                left: 20,
                right: 16,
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
                        bottom: 20,
                    }),
            )
            .show(ui, |ui| {
                // Center the page and cap its width on wide windows.
                let available = ui.available_width();
                let content_width = available.min(theme::CONTENT_MAX_WIDTH);
                let side = ((available - content_width) / 2.0).max(0.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(content_width);
                        if self.screen == Screen::Wizard {
                            self.wizard_ui(ui, accent, &mut actions);
                            return;
                        }
                        self.ensure_session(&mut actions);
                        // Title, subtitle and round controls (pause, settings,
                        // avatar) sit above every page.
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
                        ui.add_space(16.0);
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.page_ui(ui, accent, &mut actions));
                    });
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
        self.toast_ui(ctx);
        // Clear an expired green check, or keep repainting until it expires.
        if let Some((_, at)) = &self.done {
            if at.elapsed() >= DONE_SHOW {
                self.done = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
        }
        // Complete the actions that need the current settings.
        actions
            .into_iter()
            .map(|action| match action {
                Action::Retry => Action::RetryConnection(self.settings.connection.clone()),
                other => other,
            })
            .collect()
    }

    /// True while the green check of `kind` must be shown on its button.
    fn just_done(&self, kind: DoneAction) -> bool {
        matches!(self.done, Some((done, at)) if done == kind && at.elapsed() < DONE_SHOW)
    }

    /// True when the built-in Syncthing must stop when the app closes.
    pub fn stop_syncthing_on_exit(&self) -> bool {
        self.settings.connection.stop_syncthing_on_exit
    }

    /// Toast at the bottom right of the window. It fades out by itself.
    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some((text, ok, at)) = &self.notice else {
            return;
        };
        let age = at.elapsed().as_secs_f32();
        if age >= TOAST_SHOW_SECS {
            self.notice = None;
            return;
        }
        let fade = ((TOAST_SHOW_SECS - age) / 0.4).clamp(0.0, 1.0);
        ctx.request_repaint_after(Duration::from_millis(80));
        let (text, ok) = (text.clone(), *ok);
        let dark = ctx.global_style().visuals.dark_mode;
        let bg = if dark {
            Color32::from_rgb(0x2a, 0x31, 0x3d)
        } else {
            Color32::from_rgb(0x23, 0x28, 0x31)
        };
        let icon_color = if ok {
            theme::state_text(theme::SECONDARY, true).gamma_multiply(fade)
        } else {
            theme::state_text(theme::ERROR, true).gamma_multiply(fade)
        };
        egui::Area::new(egui::Id::unique("app_toast"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-24.0, -24.0])
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(bg.gamma_multiply(fade))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.set_max_width(460.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            icons::icon(
                                ui,
                                if ok { Icon::Check } else { Icon::Alert },
                                18.0,
                                icon_color,
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text)
                                        .size(13.0)
                                        .color(Color32::WHITE.gamma_multiply(fade)),
                                )
                                .wrap(),
                            );
                        });
                    });
            });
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
                Instant::now(),
            ));
        } else {
            self.notice = Some((
                "Aucune configuration Syncthing trouvée. Renseigne les champs à la main."
                    .to_string(),
                false,
                Instant::now(),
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

    /// Writes the settings file. Success is silent: the user sees the change
    /// directly on the page. Only failures show a toast.
    fn save_settings(&mut self) {
        if let Err(err) = self.settings.save(&self.settings_path) {
            self.notice = Some((
                format!("Échec de l'enregistrement : {err}"),
                false,
                Instant::now(),
            ));
            return;
        }
        let desired = self.settings.autostart;
        if desired != self.autostart_applied {
            match apply_autostart(&self.exe, desired) {
                Ok(()) => self.autostart_applied = desired,
                Err(err) => {
                    self.notice = Some((
                        format!("Démarrage automatique impossible : {err}"),
                        false,
                        Instant::now(),
                    ));
                }
            }
        }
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
                    .size(13.0)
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
            let live = self
                .session
                .as_deref()
                .map(|snapshot| short_version(&snapshot.version))
                .filter(|version| !version.is_empty())
                .unwrap_or_else(|| short_version(&self.last_version));
            let version = (!live.is_empty()).then_some(live);
            ui.label(
                RichText::new(version.unwrap_or_else(|| "Syncthing Tray · Rust".to_string()))
                    .size(12.0)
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
                ui.label(RichText::new(label).size(12.0).color(muted));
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
            });
    }

    fn wizard_welcome(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let mut start = false;
        theme::card(ui, |ui| {
            ui.heading("Bienvenue dans Syncthing Tray");
            ui.add_space(8.0);
            ui.label(
                "Cette application affiche l'état de Syncthing et permet de le piloter. \
                 Elle se connecte à Syncthing par son API REST : il faut son adresse et sa clé API.",
            );
            ui.add_space(8.0);
            ui.label(
                "L'assistant cherche l'installation de Syncthing sur cette machine, \
                 teste la connexion et règle le démarrage automatique.",
            );
            ui.add_space(16.0);
            if theme::pill_button_sized(
                ui,
                "Commencer",
                theme::PillKind::Primary,
                accent,
                true,
                164.0,
            )
            .clicked()
            {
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
            ui.add_space(8.0);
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
            let can_continue = matches!(self.test, TestState::Ok);
            if theme::pill_button_sized(
                ui,
                "Suivant",
                theme::PillKind::Primary,
                accent,
                can_continue,
                170.0,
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
            if theme::pill_button_sized(
                ui,
                "Suivant",
                theme::PillKind::Primary,
                accent,
                true,
                170.0,
            )
            .clicked()
            {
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
        let dark = ui.visuals().dark_mode;
        theme::card(ui, |ui| {
            ui.label(
                RichText::new("Dernière étape")
                    .size(12.0)
                    .color(theme::accent_text(accent, dark))
                    .strong(),
            );
            ui.add_space(2.0);
            ui.label(RichText::new("Prêt").size(28.0).strong());
            ui.add_space(4.0);
            ui.label(
                RichText::new("Vérifie les réglages ci-dessous, puis clique sur Terminer.")
                    .size(14.0)
                    .weak(),
            );
            ui.add_space(16.0);
            ui.separator();
            ui.add_space(12.0);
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
            if theme::pill_button_sized(
                ui,
                "Terminer",
                theme::PillKind::Primary,
                accent,
                true,
                170.0,
            )
            .clicked()
            {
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
    fn settings_page_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let accent = theme::accent_color(&self.settings_draft.accent, ui.visuals().dark_mode);
        // Section tabs at the top of the page, like the reference settings
        // screen. Only the selected section is shown below.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for tab in SettingsTab::ALL {
                if settings_tab_button(ui, tab.label(), self.settings_tab == tab, accent).clicked()
                {
                    self.settings_tab = tab;
                }
            }
        });
        ui.add_space(12.0);

        let mut commit_connection = false;
        match self.settings_tab {
            SettingsTab::Connection => {
                setting_caption(ui, "Connexion");
                commit_connection = self.connection_settings_ui(ui, actions);
            }
            SettingsTab::Launcher => {
                setting_caption(ui, "Syncthing intégré");
                let (start, restart, find) = self.launcher_settings_ui(ui);
                if find {
                    match launcher::find_binary() {
                        Some(binary) => {
                            let path = binary.display().to_string();
                            self.settings_draft.connection.syncthing_binary = path.clone();
                            self.settings.connection.syncthing_binary = path;
                            self.done = Some((DoneAction::FindBinary, Instant::now()));
                            self.launcher_message = None;
                        }
                        // Not found automatically: open the file explorer.
                        None => actions.push(Action::PickBinary),
                    }
                }
                if start {
                    self.launcher_message = None;
                    match launch_action(&self.settings_draft.connection) {
                        Ok(action) => actions.push(action),
                        Err(message) => self.launcher_message = Some((message, false)),
                    }
                }
                if restart {
                    self.launcher_message = None;
                    actions.push(Action::RestartSyncthing(self.settings.connection.clone()));
                }
            }
            SettingsTab::Startup => {
                setting_caption(ui, "Démarrage");
                self.startup_settings_ui(ui);
            }
            SettingsTab::Appearance => {
                setting_caption(ui, "Apparence");
                self.appearance_settings_ui(ui);
            }
            SettingsTab::Notifications => {
                setting_caption(ui, "Notifications");
                self.notifications_settings_ui(ui);
            }
            SettingsTab::Wizard => {
                setting_caption(ui, "Assistant");
                let mut restart = false;
                theme::card(ui, |ui| {
                    setting_row_control(
                        ui,
                        "setting_wizard",
                        "Assistant de démarrage",
                        "Refais le choix de la connexion et du lancement de Syncthing.",
                        |ui| {
                            if theme::soft_button(ui, "Relancer l'assistant", accent, true)
                                .clicked()
                            {
                                restart = true;
                            }
                        },
                    );
                });
                if restart {
                    self.restart_wizard();
                    return;
                }
            }
        }
        self.autosave_settings();
        if commit_connection {
            self.commit_connection_draft();
        }
    }

    /// Saves the non-connection settings of the page (appearance,
    /// notifications, launcher, autostart) at once. The connection part (URL,
    /// key, credentials) is left untouched here.
    fn autosave_settings(&mut self) {
        let mut candidate = self.settings_draft.clone();
        candidate.connection.url = self.settings.connection.url.clone();
        candidate.connection.api_key = self.settings.connection.api_key.clone();
        candidate.connection.auth_enabled = self.settings.connection.auth_enabled;
        candidate.connection.username = self.settings.connection.username.clone();
        candidate.connection.password = self.settings.connection.password.clone();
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
        let test_done = self.just_done(DoneAction::Test);
        let draft = &mut self.settings_draft.connection;
        let show_api_key = &mut self.show_api_key;
        let show_password = &mut self.show_password;
        let test = self.test.clone();
        let mut changed = false;
        let mut commit = false;
        let mut test_clicked = false;
        theme::card(ui, |ui| {
            let gap = 20.0;
            let col = ((ui.available_width() - gap) / 2.0).max(180.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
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
                });
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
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
                            if feedback_button(ui, "Tester la connexion", accent, test_done, true)
                                .clicked()
                            {
                                test_clicked = true;
                            }
                        },
                    );
                });
            });
            if !matches!(test, TestState::Idle) {
                ui.add_space(12.0);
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

    /// "Syncthing intégré" section: launch switch, its fields and the two
    /// actions (find the binary with the folder icon, start or restart
    /// Syncthing).
    /// Returns `(start, restart, find)`.
    fn launcher_settings_ui(&mut self, ui: &mut egui::Ui) -> (bool, bool, bool) {
        let dark = ui.visuals().dark_mode;
        let accent = theme::accent_color(&self.settings_draft.accent, dark);
        let running = self.launcher_running;
        let done_done = self.just_done(DoneAction::Start) || self.just_done(DoneAction::Restart);
        let find_done = self.just_done(DoneAction::FindBinary);
        let message = self.launcher_message.clone();
        let connection = &mut self.settings_draft.connection;
        let mut start = false;
        let mut restart = false;
        let mut find = false;
        theme::card(ui, |ui| {
            let gap = 20.0;
            let col = ((ui.available_width() - gap) / 2.0).max(180.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    setting_row_control(
                        ui,
                        "setting_launch",
                        "Lancer Syncthing avec l'application",
                        "Syncthing Tray peut démarrer et arrêter Syncthing. Sinon, Syncthing doit déjà tourner.",
                        |ui| theme::toggle(ui, &mut connection.launch_syncthing, accent, true),
                    );
                    if connection.launch_syncthing {
                        setting_divider(ui);
                        setting_row(
                            ui,
                            "setting_binary",
                            "Chemin du binaire",
                            "Vide = recherche automatique du binaire.",
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let button = 32.0;
                                    let width = (ui.available_width() - button - 8.0).max(70.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut connection.syncthing_binary)
                                            .desired_width(width),
                                    );
                                    if square_icon_button(
                                        ui,
                                        Icon::Folder,
                                        "Chercher le binaire",
                                        accent,
                                        find_done,
                                    )
                                    .clicked()
                                    {
                                        find = true;
                                    }
                                });
                            },
                        );
                        setting_divider(ui);
                        setting_text_row(
                            ui,
                            "setting_args",
                            "Arguments ajoutés",
                            "Ajoutés à « serve --no-browser ».",
                            &mut connection.syncthing_args,
                        );
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if connection.launch_syncthing {
                        setting_text_row(
                            ui,
                            "setting_home",
                            "Dossier de données",
                            "Variable STHOMEDIR. Vide = valeur par défaut.",
                            &mut connection.syncthing_home,
                        );
                        setting_divider(ui);
                    }
                    setting_row(
                        ui,
                        "setting_start",
                        "Démarrage immédiat",
                        "Démarre Syncthing, ou le redémarre s'il tourne déjà, avec les réglages ci-dessus.",
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let label = if running {
                                    "Redémarrer"
                                } else {
                                    "Démarrer maintenant"
                                };
                                if feedback_button(
                                    ui,
                                    label,
                                    accent,
                                    done_done,
                                    connection.launch_syncthing,
                                )
                                .clicked()
                                {
                                    if running {
                                        restart = true;
                                    } else {
                                        start = true;
                                    }
                                }
                                // The launcher message stays next to the button.
                                if let Some((text, ok)) = &message {
                                    let color = if *ok {
                                        theme::state_text(theme::SECONDARY, dark)
                                    } else {
                                        theme::state_text(theme::ERROR, dark)
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(text).size(12.0).color(color),
                                        )
                                        .wrap(),
                                    );
                                }
                            });
                        },
                    );
                    setting_divider(ui);
                    setting_row_control(
                        ui,
                        "setting_stop_on_exit",
                        "Arrêter à la fermeture",
                        "Arrête Syncthing quand tu fermes Syncthing Tray.",
                        |ui| {
                            theme::toggle(
                                ui,
                                &mut connection.stop_syncthing_on_exit,
                                accent,
                                true,
                            )
                        },
                    );
                });
            });
        });
        (start, restart, find)
    }

    fn startup_settings_ui(&mut self, ui: &mut egui::Ui) {
        let accent = theme::accent_color(&self.settings_draft.accent, ui.visuals().dark_mode);
        let settings = &mut self.settings_draft;
        theme::card(ui, |ui| {
            let gap = 20.0;
            let col = ((ui.available_width() - gap) / 2.0).max(180.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    setting_row_control(
                        ui,
                        "setting_autostart",
                        "Démarrer à l'ouverture de session",
                        "Ouvre Syncthing Tray automatiquement à l'ouverture de ta session.",
                        |ui| theme::toggle(ui, &mut settings.autostart, accent, true),
                    );
                });
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    setting_row_control(
                        ui,
                        "setting_minimized",
                        "Démarrer réduit dans la zone de notification",
                        "L'application démarre sans afficher sa fenêtre principale.",
                        |ui| theme::toggle(ui, &mut settings.start_minimized, accent, true),
                    );
                });
            });
        });
    }

    fn appearance_settings_ui(&mut self, ui: &mut egui::Ui) {
        let dark = ui.visuals().dark_mode;
        let accent = theme::accent_color(&self.settings_draft.accent, dark);
        let settings = &mut self.settings_draft;
        theme::card(ui, |ui| {
            setting_row_with_width(
                ui,
                "setting_theme",
                "Thème",
                "Clair, sombre, ou comme le système.",
                286.0,
                |ui| {
                    let _ = theme_selector(ui, &mut settings.theme, accent);
                },
            );
            setting_divider(ui);
            let gap = 20.0;
            let col = ((ui.available_width() - gap) / 2.0).max(180.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    setting_row_control(
                        ui,
                        "setting_accent_current",
                        "Couleur actuelle",
                        "Couleur du thème par défaut si aucune n'est choisie.",
                        |ui| {
                            ui.horizontal(|ui| {
                                let current = theme::accent_color(&settings.accent, dark);
                                swatch(ui, current);
                                let label = if settings.accent.trim().is_empty() {
                                    "Par défaut".to_string()
                                } else if theme::parse_hex(&settings.accent).is_some() {
                                    settings.accent.trim().to_lowercase()
                                } else {
                                    format!("{} (personnalisée)", settings.accent.trim())
                                };
                                ui.label(RichText::new(label).size(13.0));
                                if theme::soft_button(ui, "Par défaut", accent, true).clicked() {
                                    settings.accent.clear();
                                }
                            });
                        },
                    );
                });
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    setting_row(
                        ui,
                        "setting_accent_swatches",
                        "Couleur d'accentuation",
                        "Utilisée pour les boutons, les interrupteurs et l'élément actif.",
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                                for hex in theme::ACCENT_CHOICES {
                                    let color = theme::parse_hex(hex).unwrap_or(theme::ACCENT);
                                    let selected = settings.accent.trim().eq_ignore_ascii_case(hex);
                                    if accent_swatch(ui, color, selected, accent).clicked() {
                                        settings.accent = hex.to_string();
                                    }
                                }
                            });
                        },
                    );
                });
            });
        });
    }

    fn notifications_settings_ui(&mut self, ui: &mut egui::Ui) {
        let accent = theme::accent_color(&self.settings_draft.accent, ui.visuals().dark_mode);
        let notifications = &mut self.settings_draft.notifications;
        theme::card(ui, |ui| {
            let gap = 20.0;
            let col = ((ui.available_width() - gap) / 2.0).max(180.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for index in 0..4 {
                        if index > 0 {
                            setting_divider(ui);
                        }
                        notification_setting_row(ui, index, notifications, accent);
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for index in 4..7 {
                        if index > 4 {
                            setting_divider(ui);
                        }
                        notification_setting_row(ui, index, notifications, accent);
                    }
                });
            });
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
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(RichText::new("Syncthing Tray").size(20.0).strong());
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
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Syncthing Tray (Rust) est une réécriture en Rust de Syncthing Tray, créé par Martchus. Le projet d'origine et ses contributeurs gardent tous les crédits de l'idée et de l'application d'origine.",
                )
                .size(13.0)
                .color(muted),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "L'application se connecte à Syncthing par son API REST et reprend les codes visuels du design « Course Sync ». Elle n'est pas affiliée au projet Syncthing.",
                )
                .size(13.0)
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
                    theme::state_text(theme::SECONDARY, dark),
                    theme::SECONDARY.gamma_multiply(if dark { 0.24 } else { 0.13 }),
                    36.0,
                );
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(RichText::new("Logiciel libre").size(14.0).strong());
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
}

// --- shared widgets ------------------------------------------------------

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
    ui.label(RichText::new(text).size(16.0).strong());
}

/// Small section caption above a settings card, like "Sync" in the reference
/// settings screen.
fn setting_caption(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).strong());
    ui.add_space(8.0);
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
    setting_row_with_width(ui, id, title, description, control_width, add_control)
}

/// [`setting_row`] with an explicit control width (theme selector). The row
/// stacks label and control when the column cannot hold both side by side.
fn setting_row_with_width<R>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    description: &str,
    control_width: f32,
    add_control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let muted = theme::muted_text(ui);
    let total = ui.available_width();
    let mut result = None;
    let stacked = total < 310.0 || control_width + 140.0 > total + 0.5;
    if stacked {
        ui.vertical(|ui| {
            ui.set_width(total);
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(RichText::new(title).size(14.0).strong());
            if !description.is_empty() {
                ui.label(RichText::new(description).size(12.0).color(muted));
            }
            ui.add_space(8.0);
            result = Some(add_control(ui));
        });
    } else {
        let label_width = (total - control_width - 20.0).max(120.0);
        egui::Grid::new(id)
            .num_columns(2)
            .spacing([20.0, 4.0])
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(label_width);
                    ui.spacing_mut().item_spacing.y = 4.0;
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
    }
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

/// Secret field row with a small "Afficher / Masquer" action under the field.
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
        let response = ui.add(
            egui::TextEdit::singleline(value)
                .password(!*show)
                .desired_width(f32::INFINITY),
        );
        let typed = response.changed();
        let left = response.lost_focus();
        ui.add_space(2.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if *show { "Masquer" } else { "Afficher" };
            if theme::pill_button(ui, label, theme::PillKind::Ghost, accent, true).clicked() {
                *show = !*show;
            }
        });
        (typed, left)
    })
}

/// Rounded square icon button (folder icon of the binary path row). Shows a
/// green check for a short time when `done` is true.
fn square_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    tooltip: &str,
    accent: Color32,
    done: bool,
) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let size = egui::vec2(32.0, 32.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = egui::CornerRadius::same(theme::BUTTON_RADIUS);
        let (fill, color, shown) = if done {
            (
                theme::SECONDARY.gamma_multiply(if dark { 0.24 } else { 0.13 }),
                theme::state_text(theme::SECONDARY, dark),
                Icon::Check,
            )
        } else {
            let soft = theme::soft_fill(ui);
            (
                if response.hovered() {
                    theme::mix(soft, accent, if dark { 0.22 } else { 0.12 })
                } else {
                    soft
                },
                ui.visuals().text_color(),
                icon,
            )
        };
        painter.rect_filled(rect, radius, fill);
        icons::paint(painter, rect.shrink(7.0), shown, color);
        if response.has_focus() {
            theme::focus_ring(ui, rect, theme::BUTTON_RADIUS, accent);
        }
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// Pill button that turns into a green check for a short time after the action
/// succeeded, then shows its label again.
fn feedback_button(
    ui: &mut egui::Ui,
    label: &str,
    accent: Color32,
    done: bool,
    enabled: bool,
) -> egui::Response {
    if !done {
        return theme::soft_button(ui, label, accent, enabled);
    }
    let dark = ui.visuals().dark_mode;
    let green = theme::SECONDARY;
    let fill = green.gamma_multiply(if dark { 0.24 } else { 0.13 });
    let fg = theme::state_text(green, dark);
    let font = egui::FontId::proportional(14.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), fg);
    let size = egui::vec2(galley.size().x + 44.0, 34.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, egui::CornerRadius::same(theme::BUTTON_RADIUS), fill);
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 20.0, rect.center().y),
            egui::vec2(16.0, 16.0),
        );
        icons::paint(painter, icon_rect, Icon::Check, fg);
        painter.text(
            egui::pos2(rect.left() + 32.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            font,
            fg,
        );
    }
    response
}

/// Section tab of the settings page.
fn settings_tab_button(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    accent: Color32,
) -> egui::Response {
    let kind = if selected {
        theme::PillKind::Tonal
    } else {
        theme::PillKind::Soft
    };
    theme::pill_button(ui, label, kind, accent, true)
}

/// One of the seven notification rows, addressed by index so the section can
/// split them between its two columns.
fn notification_setting_row(
    ui: &mut egui::Ui,
    index: usize,
    notifications: &mut st_core::settings::NotificationSettings,
    accent: Color32,
) {
    let (title, description, value): (&str, &str, &mut bool) = match index {
        0 => (
            "Connexion et déconnexion de Syncthing",
            "Prévenir quand Syncthing se connecte ou se déconnecte.",
            &mut notifications.connected_disconnected,
        ),
        1 => (
            "Synchronisation locale terminée",
            "Prévenir quand cet appareil a fini de synchroniser.",
            &mut notifications.local_sync_complete,
        ),
        2 => (
            "Synchronisation distante terminée",
            "Prévenir quand un appareil distant a fini de synchroniser.",
            &mut notifications.remote_sync_complete,
        ),
        3 => (
            "Nouvel appareil",
            "Prévenir quand un appareil est ajouté à Syncthing.",
            &mut notifications.new_device,
        ),
        4 => (
            "Nouveau dossier partagé",
            "Prévenir quand un dossier est partagé avec toi.",
            &mut notifications.new_folder,
        ),
        5 => (
            "Erreurs de Syncthing",
            "Prévenir quand Syncthing signale une erreur.",
            &mut notifications.syncthing_errors,
        ),
        _ => (
            "Problème du lanceur Syncthing",
            "Prévenir si le Syncthing intégré ne démarre pas.",
            &mut notifications.syncthing_process_error,
        ),
    };
    setting_row_control(ui, ("setting_notif", index), title, description, |ui| {
        theme::toggle(ui, value, accent, true)
    });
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
                            egui::FontId::proportional(12.0),
                            fg,
                        );
                        let total = 16.0 + 4.0 + galley.size().x;
                        let left = rect.center().x - total / 2.0;
                        let icon_rect = egui::Rect::from_center_size(
                            egui::pos2(left + 8.0, rect.center().y),
                            egui::vec2(16.0, 16.0),
                        );
                        icons::paint(painter, icon_rect, icon, fg);
                        painter.galley(
                            egui::pos2(left + 20.0, rect.center().y - galley.size().y / 2.0),
                            galley,
                            fg,
                        );
                    }
                    if response.has_focus() {
                        theme::focus_ring(ui, rect, 9, accent);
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
            theme::accent_text(accent, dark)
        } else {
            muted
        };
        painter.text(
            egui::pos2(rect.left() + 42.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0),
            label_color,
        );
        if response.has_focus() {
            theme::focus_ring(ui, rect, theme::NAV_RADIUS, accent);
        }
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
        if response.has_focus() {
            theme::focus_ring(ui, rect, 14, accent);
        }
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

fn secret_field(ui: &mut egui::Ui, label: &str, value: &mut String, show: &mut bool) -> bool {
    let changed = text_field(ui, label, value, !*show);
    ui.checkbox(show, "Afficher");
    changed
}

fn swatch(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(8), color);
}

/// Clickable accent color circle. `selected` draws a ring around it.
fn accent_swatch(
    ui: &mut egui::Ui,
    color: Color32,
    selected: bool,
    accent: Color32,
) -> egui::Response {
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
        if response.has_focus() {
            painter.circle_stroke(rect.center(), 15.0, egui::Stroke::new(2.0, accent));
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
        ui.label(RichText::new(value).size(14.0).strong());
    });
    ui.add_space(8.0);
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
        // The green check on the button already says the test passed.
        TestState::Ok => {}
        TestState::Failed(message) => {
            let dark = ui.visuals().dark_mode;
            ui.label(RichText::new(message).color(theme::state_text(theme::ERROR, dark)));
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
            ui.add_space(8.0);
            if ui.button("Démarrer Syncthing maintenant").clicked() {
                start = true;
            }
        }
    });
    ui.add_space(theme::CARD_GAP);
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
    ui.label(RichText::new(text).size(12.0).weak());
}

fn find_binary_into(settings: &mut AppSettings, notice: &mut Option<(String, bool, Instant)>) {
    match launcher::find_binary() {
        Some(binary) => {
            settings.connection.syncthing_binary = binary.display().to_string();
            *notice = Some((
                format!("Binaire trouvé : {}", binary.display()),
                true,
                Instant::now(),
            ));
        }
        None => {
            *notice = Some((
                "Aucun binaire syncthing trouvé. Indique son chemin à la main.".to_string(),
                false,
                Instant::now(),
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
    notice: &mut Option<(String, bool, Instant)>,
) {
    match launch_action(connection) {
        Ok(action) => {
            actions.push(action);
            *notice = Some(("Démarrage de Syncthing…".to_string(), true, Instant::now()));
        }
        Err(message) => {
            *notice = Some((message, false, Instant::now()));
        }
    }
}

fn short_version(version: &str) -> String {
    version
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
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
        // Success is silent: no "enregistré" banner at the top.
        assert!(app.notice.is_none());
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
        assert_eq!(app.test, TestState::Ok);

        app.handle(Message::ConnectionTested(Err(
            "Clé API refusée.".to_string()
        )));
        assert_eq!(app.test, TestState::Failed("Clé API refusée.".to_string()));

        app.handle(Message::LauncherStarted(Err("introuvable".to_string())));
        assert!(app
            .launcher_message
            .as_ref()
            .unwrap()
            .0
            .contains("introuvable"));
        assert!(!app.launcher_running);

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
            if page == Page::Settings {
                for tab in SettingsTab::ALL {
                    app.settings_tab = tab;
                    draw_frame(&mut app);
                }
            }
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
            let (_, content, visible, window) = sizes
                .iter()
                .rev()
                .find(|(kind, _, _, _)| kind == id)
                .unwrap_or_else(|| panic!("{id} not drawn: {sizes:?}"));
            assert!(
                *content <= *visible + 0.5,
                "{id} scrolls: content {content} > visible {visible}"
            );
            // The window follows its content: not the full screen height.
            assert!(*window > 250.0, "{id} too short: {window}");
            assert!(*window < 620.0, "{id} too tall: {window}");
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
    fn launcher_messages_stay_next_to_the_button() {
        let dir = temp_dir("launchmsg");
        let mut app = StApp::new(dir.join("settings.toml"), dir.join("st-desktop"));
        app.handle(Message::LauncherStarted(Ok(())));
        assert!(app.launcher_running);
        assert!(app.just_done(DoneAction::Start));
        assert!(app.launcher_message.is_some());
        assert!(app.notice.is_none());
        app.handle(Message::LauncherRestarted(Ok(())));
        assert!(app.launcher_running);
        assert!(app.just_done(DoneAction::Restart));
        app.handle(Message::LauncherRestarted(Err("absent".to_string())));
        assert!(!app.launcher_running);
        assert!(app
            .launcher_message
            .as_ref()
            .is_some_and(|(text, ok)| !ok && text.contains("redémarrer")));
        app.settings.connection.stop_syncthing_on_exit = true;
        assert!(app.stop_syncthing_on_exit());
        app.handle(Message::BinaryPicked(Some(
            "C:\\Syncthing\\syncthing.exe".to_string(),
        )));
        assert_eq!(
            app.settings_draft.connection.syncthing_binary,
            "C:\\Syncthing\\syncthing.exe"
        );
        assert!(app.just_done(DoneAction::FindBinary));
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

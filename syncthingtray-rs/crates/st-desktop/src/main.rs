//! Desktop shell of Syncthing Tray (Rust): window, runtime, background session
//! and actions.
//!
//! The window draws the main interface (summary bar, overview, folders,
//! devices, journal, settings) and the first-run wizard. The
//! background session runs on a Tokio task and talks to Syncthing.

use tokio::sync::mpsc;

use eframe::egui;
use st_core::launcher::SyncthingLauncher;
use st_core::settings::{AppSettings, ConnectionSettings};
use st_ui::app::{launch_action, Action, Message, StApp};
use st_ui::session::{self, Command, SessionUpdate};

mod web_proxy;

struct DesktopApp {
    app: StApp,
    runtime: tokio::runtime::Runtime,
    sender: mpsc::UnboundedSender<Message>,
    receiver: mpsc::UnboundedReceiver<Message>,
    launcher: SyncthingLauncher,
    /// Sends commands to the running session.
    commands: Option<mpsc::UnboundedSender<Command>>,
    session_task: Option<tokio::task::JoinHandle<()>>,
    /// Local proxy that logs the browser in to the Syncthing web interface.
    web_proxy: Option<web_proxy::CachedProxy>,
}

impl DesktopApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::ThemePreference::System);
        install_system_font(&cc.egui_ctx);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let (sender, receiver) = mpsc::unbounded_channel();
        let exe = std::env::current_exe().unwrap_or_default();
        let settings_path = AppSettings::default_path();
        let loaded = AppSettings::load(&settings_path);
        let app = StApp::new(settings_path, exe);
        let mut launcher = SyncthingLauncher::new();
        // Start the built-in Syncthing when the user asked for it.
        if loaded.wizard_completed && loaded.connection.launch_syncthing {
            if let Ok(Action::LaunchSyncthing { program, args, home }) =
                launch_action(&loaded.connection)
            {
                let _guard = runtime.enter();
                let _ = launcher.start(&program, &args, home.as_deref());
            }
        }
        let running = launcher.is_running();
        let _ = sender.send(Message::LauncherState(running));
        Self {
            app,
            runtime,
            sender,
            receiver,
            launcher,
            commands: None,
            session_task: None,
            web_proxy: None,
        }
    }

    /// Stops the old session and starts a new one with these settings.
    fn start_session(&mut self, connection: ConnectionSettings, ctx: &egui::Context) {
        if let Some(task) = self.session_task.take() {
            task.abort();
        }
        let (command_tx, command_rx) = mpsc::unbounded_channel::<Command>();
        self.commands = Some(command_tx);
        let sender = self.sender.clone();
        let wake_ctx = ctx.clone();
        let emitter = session::Emitter::new(
            move |update| {
                let _ = sender.send(Message::Session(update));
            },
            move || wake_ctx.request_repaint(),
        );
        self.session_task = Some(self.runtime.spawn(session::run(connection, command_rx, emitter)));
    }

    /// Runs an action requested by the interface, outside the UI thread.
    fn run(&mut self, action: Action, ctx: &egui::Context) {
        let sender = self.sender.clone();
        let ctx = ctx.clone();
        match action {
            Action::TestConnection(config) => {
                self.runtime.spawn(async move {
                    let result = st_ui::wizard::test_connection(&config).await;
                    let _ = sender.send(Message::ConnectionTested(result));
                    ctx.request_repaint();
                });
            }
            Action::LaunchSyncthing { program, args, home } => {
                let result = {
                    let _guard = self.runtime.enter();
                    self.launcher.start(&program, &args, home.as_deref())
                };
                let _ = sender.send(Message::LauncherStarted(result.map_err(|err| err.to_string())));
                ctx.request_repaint();
            }
            Action::StartSession(connection) => self.start_session(connection, &ctx),
            Action::Session(command) => {
                if let Some(commands) = &self.commands {
                    let _ = commands.send(command);
                }
            }
            Action::OpenFolder(path) => {
                if let Err(err) = open_external(&path) {
                    notice(&sender, format!("Impossible d'ouvrir le dossier : {err}"), false);
                    ctx.request_repaint();
                }
            }
            Action::OpenWebGui(url) => {
                if let Err(err) = open_external(&url) {
                    notice(&sender, format!("Impossible d'ouvrir le navigateur : {err}"), false);
                    ctx.request_repaint();
                }
            }
            Action::OpenWebGuiAuth {
                url,
                username,
                password,
            } => {
                let opened = if url.trim().to_ascii_lowercase().starts_with("http://") {
                    // Browsers strip user:pass from URLs: open a local proxy
                    // that adds the Authorization header to every request.
                    web_proxy::url_for(
                        &mut self.web_proxy,
                        self.runtime.handle(),
                        &url,
                        &username,
                        &password,
                    )
                    .and_then(|proxy_url| open_external(&proxy_url).map_err(|err| err.to_string()))
                } else {
                    credentials_url(&url, &username, &password)
                        .and_then(|target| open_external(&target).map_err(|err| err.to_string()))
                };
                if let Err(err) = opened {
                    notice(&sender, format!("Impossible d'ouvrir le navigateur : {err}"), false);
                    ctx.request_repaint();
                }
            }
            Action::Retry => {}
            Action::RetryConnection(connection) => {
                // "Réessayer" restarts the built-in Syncthing when it is
                // enabled and not running yet, then reconnects at once.
                if connection.launch_syncthing && !self.launcher.is_running() {
                    match launch_action(&connection) {
                        Ok(Action::LaunchSyncthing { program, args, home }) => {
                            let result = {
                                let _guard = self.runtime.enter();
                                self.launcher.start(&program, &args, home.as_deref())
                            };
                            let _ = sender.send(Message::LauncherStarted(
                                result.map_err(|err| err.to_string()),
                            ));
                        }
                        Ok(_) => {}
                        Err(message) => {
                            let _ = sender.send(Message::LauncherStarted(Err(message)));
                        }
                    }
                }
                self.start_session(connection, &ctx);
                ctx.request_repaint();
            }
            Action::StopSyncthing(connection) => {
                let result = self.launcher.kill();
                let _ = sender.send(Message::LauncherStopped(result.map_err(|err| err.to_string())));
                // Syncthing may not be our child (started earlier or already
                // running): ask it to stop through its API as well.
                self.runtime.spawn(async move {
                    if let Ok(client) = connection.build_client() {
                        if client.detect_flavor().await.is_ok() {
                            let _ = client.shutdown().await;
                        }
                    }
                });
                ctx.request_repaint();
            }
            Action::PickBinary => {
                self.runtime.spawn(async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_title("Choisir le binaire Syncthing")
                        .pick_file()
                        .await;
                    let path = picked.map(|file| file.path().display().to_string());
                    let _ = sender.send(Message::BinaryPicked(path));
                    ctx.request_repaint();
                });
            }
        }
    }
}

impl eframe::App for DesktopApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        while let Ok(message) = self.receiver.try_recv() {
            self.app.handle(message);
        }
        let ctx = ui.ctx().clone();
        let actions = self.app.ui(ui, &ctx);
        for action in actions {
            self.run(action, &ctx);
        }
    }
}

/// URL with the user name and password in it. Used for HTTPS, where the
/// local HTTP proxy is not available.
fn credentials_url(url: &str, username: &str, password: &str) -> Result<String, String> {
    let mut parsed = url::Url::parse(url.trim()).map_err(|err| err.to_string())?;
    parsed
        .set_username(username)
        .map_err(|_| "nom d'utilisateur invalide dans l'adresse".to_string())?;
    parsed
        .set_password((!password.is_empty()).then_some(password))
        .map_err(|_| "mot de passe invalide dans l'adresse".to_string())?;
    Ok(parsed.to_string())
}

fn notice(sender: &mpsc::UnboundedSender<Message>, text: String, ok: bool) {
    let _ = sender.send(Message::Session(SessionUpdate::Notice { text, ok }));
}

/// Opens a folder or an URL with the default application of the system.
fn open_external(target: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        // `start` is a command of cmd.exe; the empty title keeps the URL intact.
        std::process::Command::new("cmd")
            .args(["/C", "start", "", target])
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(target).spawn().map(|_| ())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map(|_| ())
    }
}

/// Loads a readable system font when one is found. Falls back to egui's
/// built-in fonts.
fn install_system_font(ctx: &egui::Context) {
    const CANDIDATES: &[&str] = &[
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];
    let Some(bytes) = CANDIDATES.iter().find_map(|path| std::fs::read(path).ok()) else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "system".to_owned(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "system".to_owned());
    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Syncthing Tray")
            .with_inner_size([1040.0, 720.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Syncthing Tray",
        options,
        Box::new(|cc| Ok(Box::new(DesktopApp::new(cc)))),
    )
}

//! Desktop shell of Syncthing Tray (Rust): window, runtime and actions.
//!
//! At this step it shows the first-run wizard and the settings screen. The
//! full desktop UI comes in step 3.

use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui;
use st_core::launcher::SyncthingLauncher;
use st_core::settings::AppSettings;
use st_ui::app::{Action, Message, StApp};

struct DesktopApp {
    app: StApp,
    runtime: tokio::runtime::Runtime,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
    launcher: SyncthingLauncher,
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
        let (sender, receiver) = mpsc::channel();
        let exe = std::env::current_exe().unwrap_or_default();
        let app = StApp::new(AppSettings::default_path(), exe);
        Self {
            app,
            runtime,
            sender,
            receiver,
            launcher: SyncthingLauncher::new(),
        }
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

//! What every native Nodalix app on Nodalia UI shares: one window drawn in the Nodalia Design
//! Language, a second launch handed to the first, and the desktop (appearance, portals, files).
//!
//! An app is a [`Screen`]; [`run`] does the rest.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use eframe::egui;

pub mod accel;
pub mod calendar;
pub mod desktop;
pub mod dialogs;
pub mod forms;
pub mod print;
pub mod system;
pub mod theme;
pub mod widgets;
pub mod window;
pub mod worker;

pub use desktop::{Desktop, Reply};
pub use eframe::egui as ui;
pub use nodalia_theme as ndl;

/// What an app says about its window.
pub struct Spec {
    pub app_id: &'static str,
    pub title: &'static str,
    pub size: [f32; 2],
    pub min_size: [f32; 2],
}

/// What a screen can reach besides its own state.
pub struct Shell {
    /// To ask for a repaint, from any thread.
    pub ctx: egui::Context,
    pub desktop: Desktop,
    pub look: theme::Look,
}

impl Shell {
    /// A shell with no desktop behind it, for tests of a [`Screen`].
    pub fn detached(ctx: egui::Context) -> Self {
        let look = theme::Look::install(&ctx, system::System::default());
        Self {
            ctx,
            desktop: Desktop::detached(),
            look,
        }
    }
}

/// The inside of an app's window.
pub trait Screen {
    /// Draws the window.
    fn ui(&mut self, ui: &mut egui::Ui, shell: &mut Shell);

    /// The window exists: for a screen that needs the native window itself, before anything is
    /// opened in it.
    fn created(&mut self, _context: &eframe::CreationContext<'_>, _shell: &mut Shell) {}

    /// What was named on the command line, or by a second launch: paths or addresses.
    fn open(&mut self, _arguments: &[String], _shell: &mut Shell) {}

    /// An answer from the desktop to something the screen asked.
    fn reply(&mut self, _reply: Reply, _shell: &mut Shell) {}

    /// Saves what is pending before the window closes. `false` keeps it open.
    fn close(&mut self, _shell: &mut Shell) -> bool {
        true
    }

    /// The window's name, as the desktop lists it.
    fn title(&self) -> String;
}

struct Host<S> {
    screen: S,
    shell: Shell,
    title: String,
}

impl<S: Screen> eframe::App for Host<S> {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Some(event) = self.shell.desktop.poll() {
            match event {
                desktop::Event::Appearance(system) => self.shell.look.follow(ctx, system),
                desktop::Event::Activate(arguments) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Informational,
                    ));
                    if !arguments.is_empty() {
                        self.screen.open(&arguments, &mut self.shell);
                    }
                }
                desktop::Event::Reply(reply) => self.screen.reply(reply, &mut self.shell),
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.screen.close(&mut self.shell) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let title = self.screen.title();
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.screen.ui(ui, &mut self.shell);
    }

    /// The window draws its own round corners over nothing.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

/// How [`run_with`] starts an app.
#[derive(Debug, Clone, Copy)]
pub struct Start {
    /// Each launch is a window of its own, in its own process, instead of being handed to the one
    /// running. The first still answers to the app's name, for [`desktop::tell_running`].
    pub apart: bool,
    /// Ctrl+C, X and V become copy, cut and paste before the app sees them as keys.
    pub clipboard_keys: bool,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            apart: false,
            clipboard_keys: true,
        }
    }
}

/// Runs a one-window app. A second launch brings the first forward, hands it what it was started
/// with and ends.
pub fn run<S: Screen + 'static>(spec: Spec, new: fn(&mut Shell) -> S) -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| desktop::absolute(&a.to_string_lossy()))
        .collect();
    run_with(spec, Start::default(), arguments, new)
}

/// [`run`] for an app that reads its command line itself: `arguments` reach it as they are.
pub fn run_with<S: Screen + 'static>(
    spec: Spec,
    start: Start,
    arguments: Vec<String>,
    new: fn(&mut Shell) -> S,
) -> ExitCode {
    let waker: Arc<Mutex<Option<egui::Context>>> = Arc::default();
    let wake = {
        let waker = waker.clone();
        move || {
            if let Some(ctx) = waker.lock().ok().and_then(|w| w.clone()) {
                ctx.request_repaint();
            }
        }
    };
    let Some((desktop, system)) = Desktop::start(spec.app_id, &arguments, start.apart, wake) else {
        return ExitCode::SUCCESS;
    };
    let viewport = egui::ViewportBuilder::default()
        .with_app_id(spec.app_id)
        .with_title(spec.title)
        .with_inner_size(spec.size)
        .with_min_inner_size(spec.min_size)
        .with_decorations(false)
        .with_transparent(true);
    let options = eframe::NativeOptions {
        viewport,
        clipboard_shortcuts: start.clipboard_keys,
        ..Default::default()
    };
    let title = spec.title.to_string();
    let result = eframe::run_native(
        spec.app_id,
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            if let Ok(mut slot) = waker.lock() {
                *slot = Some(ctx.clone());
            }
            let look = theme::Look::install(&ctx, system);
            let mut shell = Shell { ctx, desktop, look };
            let mut screen = new(&mut shell);
            screen.created(cc, &mut shell);
            if !arguments.is_empty() {
                screen.open(&arguments, &mut shell);
            }
            Ok(Box::new(Host {
                screen,
                shell,
                title,
            }))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error}", spec.app_id);
            ExitCode::FAILURE
        }
    }
}

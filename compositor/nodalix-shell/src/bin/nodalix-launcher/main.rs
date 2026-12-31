// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's application view. It opens over the windows, launches one thing and leaves. It
//! also answers sums and offers to search the web.

mod grid;
mod search;
mod spotlight;

use std::path::PathBuf;

use nodalia_theme::Palette;
use nodalix_shell::{
    address,
    apps::{self, Entry},
    clipboard,
    host::{self, App, Surface},
    icons, theme,
    toolkit::{
        reexports::client::protocol::wl_seat,
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};

use nodalix_shell::windows::{HasWindows, Windows};

use crate::grid::{Grid, Outcome};

struct Launcher {
    list: Vec<Entry>,
    grid: Grid,
    spotlight: Option<spotlight::Spotlight>,
    data_dirs: Vec<PathBuf>,
    themes: Vec<String>,
    windows: Windows,
}

impl Launcher {
    fn new(full: bool, share: bool, windows: Windows) -> Self {
        let data_dirs = apps::data_dirs(|name| std::env::var(name).ok());
        let language = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
            .unwrap_or_default();
        let mut grid = Grid::new(language.starts_with("es"), web_offered());
        if full {
            grid.remember_layout();
        }
        Self {
            list: apps::scan(&data_dirs, &language),
            grid,
            spotlight: (!full).then(|| spotlight::Spotlight::new(share)),
            themes: icons::themes(theme::icon_theme(), &data_dirs),
            data_dirs,
            windows,
        }
    }
}

impl HasWindows for Launcher {
    fn windows(&mut self) -> &mut Windows {
        &mut self.windows
    }
}

impl App for Launcher {
    const LASTS: bool = true;

    fn shape(&self) -> Option<host::Shape> {
        self.spotlight
            .as_ref()?
            .card
            .map(|(body, whole)| host::Shape::card(body, whole))
    }

    fn icons_changed(&mut self) {
        let themes = icons::themes(theme::icon_theme(), &self.data_dirs);
        if self.themes != themes {
            self.themes = themes;
            self.grid.refresh_icons();
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, seat: Option<&wl_seat::WlSeat>) -> bool {
        let (data_dirs, themes) = (&self.data_dirs, &self.themes);
        let mut draw = |entry: &Entry, side: u32| {
            let file = icons::find(entry.icon.as_deref()?, data_dirs, themes)?;
            icons::render(&file, side)
        };
        let action = match &mut self.spotlight {
            Some(view) => {
                view.sync_windows(&self.windows, &self.list);
                view.show(ui, palette, &mut self.grid, &self.list, &mut draw)
            }
            None => self.grid.show(ui, palette, &self.list, &mut draw),
        };
        match action {
            Outcome::Multitasking => {
                nodalix_shell::launch(&nodalix_shell::multitasking_command());
                false
            }
            Outcome::Open(ref file) | Outcome::Reveal(ref file) => {
                let mut command = if matches!(action, Outcome::Reveal(_)) {
                    let mut cmd = std::process::Command::new("nodalix-archivador");
                    cmd.arg("--select");
                    cmd
                } else {
                    std::process::Command::new("xdg-open")
                };
                if !file.is_absolute()
                    || !file.symlink_metadata().is_ok_and(|m| m.is_file())
                    || command.arg(file).spawn().is_err()
                {
                    if let Some(view) = &mut self.spotlight {
                        view.open_failed();
                    }
                    return true;
                }
                false
            }
            Outcome::Send(file) => {
                if let Err(error) = nodalix_shell::share::send(&file) {
                    tracing::warn!(%error,"LocalSend unavailable");
                    if let Some(view) = &mut self.spotlight {
                        view.send_failed();
                    }
                    return true;
                }
                false
            }
            Outcome::Stay => true,
            Outcome::Close => false,
            Outcome::Launch(position) => {
                if let Some(entry) = self.list.get(position) {
                    nodalix_shell::launch(&entry.exec);
                }
                false
            }
            Outcome::Activate(token) => {
                if seat.is_some_and(|seat| self.windows.activate_exact(token, seat)) {
                    return false;
                }
                if let Some(view) = &mut self.spotlight {
                    view.window_failed();
                    ui.ctx().request_repaint();
                }
                true
            }
            Outcome::Copy(text) => {
                copy(text);
                false
            }
            Outcome::Search(words) => {
                search(&words);
                false
            }
        }
    }
}

/// The person may have turned the web search off.
fn web_offered() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "os.nodalix.shell", "web-search"])
        .output()
        .map_or(true, |output| !output.stdout.starts_with(b"false"))
}

/// Another program of its own holds the words, as this one is about to close.
fn copy(text: String) {
    match std::env::current_exe() {
        Ok(own) => nodalix_shell::launch(&[
            own.to_string_lossy().into_owned(),
            "--copy".to_owned(),
            text,
        ]),
        Err(error) => tracing::warn!(%error, "could not copy"),
    }
}

/// Searches with the default browser: with its own engine through Nodalix's helper, where it
/// is installed.
fn search(words: &str) {
    const HELPER: &str = "/usr/lib/nodalix/web-search-provider";
    if std::path::Path::new(HELPER).is_file() {
        nodalix_shell::launch(&[HELPER.to_owned(), "--search".to_owned(), words.to_owned()]);
    } else {
        let query = address::encoded(words.as_bytes(), "");
        nodalix_shell::launch(&[
            "xdg-open".to_owned(),
            format!("https://duckduckgo.com/?q={query}"),
        ]);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, text] = arguments.as_slice()
        && flag == "--copy"
    {
        return clipboard::hold(clipboard::TEXT, text.clone().into_bytes());
    }

    let full = arguments == ["--grid"];
    let share = arguments == ["--share"];
    let surface = Surface {
        // The engine knows the view by this name: there is only ever one.
        namespace: if full { "launcher" } else { "spotlight" },
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 0,
        margin_bottom: 0,
        // Below the bar, not under it.
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run(surface, |globals, queue| {
        let windows = if full || share {
            Windows::default()
        } else {
            Windows::bind(globals, queue)
        };
        Launcher::new(full, share, windows)
    })
}

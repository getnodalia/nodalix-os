//! One pane: a VTE terminal running a program. A tab holds one, or several side by side.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ndl::gtk::{self, gdk, gio, glib, pango, prelude::*};
use nodalia_gtk as ndl;
use terminal_core::keys::{clipboard_key, Clip, Key, Mods};
use terminal_core::{cwd, shell, CursorShape, Settings};
use vte4::{PtyFlags, Terminal, TerminalExt, TerminalExtManual};

use crate::colors::Palette;
use crate::i18n::tr;

const URL: &str = r#"(https?|ftp)://[^\s<>"'`]+[^\s<>"'`.,;:!?)\]]"#;
// PCRE2_MULTILINE and PCRE2_CASELESS: VTE adds the UTF flags itself.
const PCRE2_CASELESS: u32 = 0x0000_0008;
const PCRE2_MULTILINE: u32 = 0x0000_0400;

pub struct Pane {
    /// What the tab shows: the terminal and its scroll bar.
    pub page: gtk::Box,
    pub terminal: Terminal,
    pid: Cell<Option<glib::Pid>>,
    /// The program was started with `-e`, so a failure is shown instead of closing the pane.
    holds_on_failure: bool,
    copy_on_select: Cell<bool>,
    /// Menus hanging from the terminal, which have to be let go of with it.
    menus: RefCell<Vec<gtk::PopoverMenu>>,
    /// Runs when the program ends and the pane should go.
    on_exit: RefCell<Option<Box<dyn Fn()>>>,
}

pub struct Start {
    pub dir: PathBuf,
    pub argv: Vec<String>,
    pub title: Option<String>,
    pub explicit_command: bool,
}

impl Pane {
    pub fn new(start: &Start, settings: &Settings, palette: &Palette, scale: f64) -> Rc<Self> {
        let terminal = Terminal::new();
        terminal.set_hexpand(true);
        terminal.set_vexpand(true);
        terminal.set_allow_hyperlink(true);
        terminal.set_scroll_on_keystroke(true);
        terminal.set_scroll_on_output(false);
        terminal.set_audible_bell(false);
        terminal.set_enable_fallback_scrolling(true);
        if let Ok(regex) = vte4::Regex::for_match(URL, PCRE2_MULTILINE | PCRE2_CASELESS) {
            let tag = terminal.match_add_regex(&regex, 0);
            terminal.match_set_cursor_name(tag, "pointer");
        }

        let scroll = gtk::ScrolledWindow::new();
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroll.set_child(Some(&terminal));
        scroll.set_hexpand(true);
        scroll.set_vexpand(true);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.add_css_class("terminal-page");
        page.append(&scroll);

        let pane = Rc::new(Self {
            page,
            terminal,
            pid: Cell::new(None),
            holds_on_failure: start.explicit_command,
            copy_on_select: Cell::new(settings.copy_on_select),
            menus: RefCell::new(Vec::new()),
            on_exit: RefCell::new(None),
        });
        pane.apply_settings(settings, scale);
        palette.apply(&pane.terminal);
        pane.wire();
        pane.spawn(start);
        pane
    }

    fn wire(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.terminal.connect_child_exited({
            let weak = weak.clone();
            move |terminal, status| {
                let Some(pane) = weak.upgrade() else { return };
                // `status` is a wait(2) status: the exit code is its second byte.
                let code = (status >> 8) & 0xff;
                if status != 0 && pane.holds_on_failure {
                    let note = format!("\r\n[{} — {}]\r\n", tr("The program ended"), code);
                    terminal.feed(note.as_bytes());
                    return;
                }
                let on_exit = pane.on_exit.borrow();
                if let Some(done) = on_exit.as_ref() {
                    done();
                }
            }
        });

        self.terminal.connect_selection_changed({
            let weak = weak.clone();
            move |terminal| {
                if let Some(pane) = weak.upgrade() {
                    if pane.copy_on_select.get() && terminal.has_selection() {
                        terminal.copy_clipboard_format(vte4::Format::Text);
                    }
                }
            }
        });

        // Ctrl+click opens a link, as in every other terminal.
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let terminal = self.terminal.clone();
        click.connect_pressed(move |gesture, _, x, y| {
            let ctrl = gesture
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            if !ctrl {
                return;
            }
            if let Some(url) = link_at(&terminal, x, y) {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                open_link(&url);
            }
        });
        self.terminal.add_controller(click);

        // Copy and paste keys, before VTE turns them into input for the program.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let terminal = self.terminal.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(key) = clipboard_name(key) else {
                return glib::Propagation::Proceed;
            };
            let mods = Mods {
                ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
                shift: state.contains(gdk::ModifierType::SHIFT_MASK),
                alt: state.contains(gdk::ModifierType::ALT_MASK),
            };
            match clipboard_key(key, mods, terminal.has_selection()) {
                Some(Clip::Copy) => {
                    terminal.copy_clipboard_format(vte4::Format::Text);
                    // Ctrl+C again is the interrupt, not a second copy.
                    if key == Key::C {
                        terminal.unselect_all();
                    }
                }
                Some(Clip::Paste) => terminal.paste_clipboard(),
                None => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.terminal.add_controller(keys);
    }

    /// Runs `f` when the program renames the window or changes folder.
    pub fn connect_title(&self, f: impl Fn() + 'static) {
        let f = Rc::new(f);
        let changed = f.clone();
        self.terminal
            .connect_window_title_changed(move |_| changed());
        self.terminal
            .connect_current_directory_uri_changed(move |_| f());
    }

    /// Runs `f` when the keyboard moves to this pane.
    pub fn connect_focus(&self, f: impl Fn() + 'static) {
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(move |_| f());
        self.terminal.add_controller(focus);
    }

    pub fn add_menu(&self, menu: &gtk::PopoverMenu) {
        menu.set_parent(&self.terminal);
        self.menus.borrow_mut().push(menu.clone());
    }

    /// Lets go of the menus before the terminal is dropped.
    pub fn dispose(&self) {
        for menu in self.menus.borrow_mut().drain(..) {
            menu.unparent();
        }
    }

    pub fn connect_exit(&self, f: impl Fn() + 'static) {
        *self.on_exit.borrow_mut() = Some(Box::new(f));
    }

    fn spawn(self: &Rc<Self>, start: &Start) {
        let dir = start.dir.to_string_lossy().into_owned();
        let argv: Vec<&str> = start.argv.iter().map(String::as_str).collect();
        let env = shell::child_env(
            std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))),
        );
        let envv: Vec<&str> = env.iter().map(String::as_str).collect();
        let weak = Rc::downgrade(self);
        self.terminal.spawn_async(
            PtyFlags::DEFAULT,
            Some(&dir),
            &argv,
            &envv,
            glib::SpawnFlags::SEARCH_PATH,
            || {},
            -1,
            gio::Cancellable::NONE,
            move |result| {
                let Some(pane) = weak.upgrade() else { return };
                match result {
                    Ok(pid) => pane.pid.set(Some(pid)),
                    Err(error) => {
                        let note =
                            format!("{}: {}\r\n", tr("Can't start the shell"), error.message());
                        pane.terminal.feed(note.as_bytes());
                    }
                }
            },
        );
    }

    pub fn apply_settings(&self, settings: &Settings, scale: f64) {
        self.copy_on_select.set(settings.copy_on_select);
        let mut font = pango::FontDescription::new();
        font.set_family("monospace");
        font.set_size((settings.font_size * f64::from(pango::SCALE)).round() as i32);
        self.terminal.set_font(Some(&font));
        self.terminal.set_font_scale(scale);
        self.terminal
            .set_scrollback_lines(libc_long(settings.scrollback));
        self.terminal.set_cursor_shape(match settings.cursor {
            CursorShape::Block => vte4::CursorShape::Block,
            CursorShape::Beam => vte4::CursorShape::Ibeam,
            CursorShape::Underline => vte4::CursorShape::Underline,
        });
        self.terminal
            .set_cursor_blink_mode(if settings.cursor_blink {
                vte4::CursorBlinkMode::On
            } else {
                vte4::CursorBlinkMode::Off
            });
    }

    pub fn set_scale(&self, scale: f64) {
        self.terminal.set_font_scale(scale);
    }

    /// The folder the shell is in, when it says so.
    pub fn current_dir(&self) -> Option<PathBuf> {
        let uri = self.terminal.current_directory_uri()?;
        cwd::from_uri(&uri)
    }

    /// The title the program set, else the program's folder, else the app's name.
    pub fn title(&self) -> String {
        if let Some(title) = self.terminal.window_title().filter(|t| !t.is_empty()) {
            return title.to_string();
        }
        match self.current_dir() {
            Some(dir) => cwd::short_name(&dir, home().as_deref()),
            None => tr("Terminal").to_string(),
        }
    }

    /// Whether something other than the shell is running in the foreground, which closing would
    /// end.
    pub fn is_busy(&self) -> bool {
        let (Some(pid), Some(pty)) = (self.pid.get(), self.terminal.pty()) else {
            return false;
        };
        let foreground = unsafe { libc::tcgetpgrp(pty.fd().as_raw_fd()) };
        foreground > 0 && foreground != pid.0
    }

    pub fn copy(&self) {
        self.terminal.copy_clipboard_format(vte4::Format::Text);
    }

    pub fn paste(&self) {
        self.terminal.paste_clipboard();
    }
}

use std::os::fd::AsRawFd;

fn libc_long(lines: u32) -> libc::c_long {
    libc::c_long::from(i32::try_from(lines).unwrap_or(i32::MAX))
}

fn clipboard_name(key: gdk::Key) -> Option<Key> {
    match key {
        gdk::Key::c | gdk::Key::C => Some(Key::C),
        gdk::Key::v | gdk::Key::V => Some(Key::V),
        gdk::Key::Insert | gdk::Key::KP_Insert => Some(Key::Insert),
        _ => None,
    }
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The link under a point of the terminal: an escape-sequence hyperlink (OSC 8) or a URL in the
/// text.
pub fn link_at(terminal: &Terminal, x: f64, y: f64) -> Option<String> {
    if let Some(link) = terminal.check_hyperlink_at(x, y) {
        return Some(link.to_string());
    }
    terminal.check_match_at(x, y).0.map(|m| m.to_string())
}

/// Opens a link in the default app, only when it is a web address: text printed by a program is
/// not trusted to name any other kind of target.
pub fn open_link(url: &str) {
    let allowed = ["http://", "https://", "ftp://", "mailto:"];
    if allowed
        .iter()
        .any(|p| url.to_ascii_lowercase().starts_with(p))
    {
        let _ = gio::AppInfo::launch_default_for_uri(url, gio::AppLaunchContext::NONE);
    }
}

/// A folder that exists, or the home folder.
pub fn existing_dir(dir: Option<&Path>) -> PathBuf {
    dir.filter(|d| d.is_dir())
        .map(Path::to_path_buf)
        .or_else(home)
        .unwrap_or_else(|| PathBuf::from("/"))
}

//! The window: choose what to capture, then see what came out.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use capturas_core::{Mode, DELAYS};
use ndl::gtk::{self, gdk, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;
use crate::portal::{self, Outcome};
use crate::ICON;

/// How long the window gets to leave the screen before the picture is taken.
const HIDE_TIME: Duration = Duration::from_millis(450);

pub struct ShotWindow {
    pub window: ndl::ApplicationWindow,
    app: gtk::Application,
    stack: gtk::Stack,
    status: gtk::Label,
    delay: gtk::DropDown,
    capture_buttons: gtk::Box,
    picture: gtk::Picture,
    name: gtk::Label,
    place: gtk::Label,
    copy: gtk::Button,
    last: RefCell<Option<PathBuf>>,
    busy: Cell<bool>,
    /// Keeps the app alive while a shot is taken without the window showing.
    hold: RefCell<Option<gio::ApplicationHoldGuard>>,
}

impl ShotWindow {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Screenshot")));
        window.set_default_size(560, 620);
        window.set_size_request(420, 420);
        window.set_icon_name(Some(ICON));
        let this = Rc::new(Self {
            window,
            app: app.clone(),
            stack: gtk::Stack::builder()
                .transition_type(gtk::StackTransitionType::Crossfade)
                .transition_duration(160)
                .build(),
            status: gtk::Label::new(None),
            delay: gtk::DropDown::from_strings(&[
                tr("No delay"),
                tr("3 seconds"),
                tr("5 seconds"),
                tr("10 seconds"),
            ]),
            capture_buttons: gtk::Box::new(gtk::Orientation::Vertical, 10),
            picture: gtk::Picture::new(),
            name: gtk::Label::new(None),
            place: gtk::Label::new(None),
            copy: gtk::Button::with_label(tr("Copy")),
            last: RefCell::new(None),
            busy: Cell::new(false),
            hold: RefCell::new(None),
        });
        this.build();
        this
    }

    fn weak(self: &Rc<Self>) -> Weak<Self> {
        Rc::downgrade(self)
    }

    fn build(self: &Rc<Self>) {
        let header = ndl::HeaderBar::new();
        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        let menu = gio::Menu::new();
        menu.append_item(&ndl::menu_item(
            tr("About"),
            "win.about",
            "help-about-symbolic",
        ));
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        ndl::menu_rows(&popover);
        menu_button.set_popover(Some(&popover));
        header.pack_end(&menu_button);

        // The page to start from.
        let start = gtk::Box::new(gtk::Orientation::Vertical, 14);
        start.add_css_class("shot-start");
        start.set_valign(gtk::Align::Center);
        start.set_halign(gtk::Align::Center);
        let icon = gtk::Image::from_icon_name("camera-photo-symbolic");
        icon.set_pixel_size(56);
        icon.add_css_class("shot-icon");
        let heading = gtk::Label::new(Some(tr("Take a screenshot")));
        heading.add_css_class("title-1");
        let about = gtk::Label::new(Some(tr(
            "Take pictures of the screen, an area or a window.",
        )));
        about.add_css_class("dim-label");
        about.set_wrap(true);
        about.set_max_width_chars(46);
        about.set_justify(gtk::Justification::Center);
        start.append(&icon);
        start.append(&heading);
        start.append(&about);

        let screen = gtk::Button::with_label(tr("Entire screen"));
        screen.add_css_class("suggested-action");
        screen.add_css_class("pill");
        screen.connect_clicked({
            let weak = self.weak();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.take(Mode::Screen, this.chosen_delay());
                }
            }
        });
        let area = gtk::Button::with_label(tr("Area or window…"));
        area.add_css_class("pill");
        area.connect_clicked({
            let weak = self.weak();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.take(Mode::Interactive, this.chosen_delay());
                }
            }
        });
        self.capture_buttons.add_css_class("shot-buttons");
        self.capture_buttons.append(&screen);
        self.capture_buttons.append(&area);
        let delay_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        delay_row.set_halign(gtk::Align::Center);
        delay_row.append(&gtk::Label::new(Some(tr("Delay"))));
        delay_row.append(&self.delay);
        self.capture_buttons.append(&delay_row);
        start.append(&self.capture_buttons);

        self.status.add_css_class("shot-status");
        self.status.set_wrap(true);
        self.status.set_max_width_chars(46);
        self.status.set_justify(gtk::Justification::Center);
        start.append(&self.status);
        let where_to = gtk::Label::new(Some(tr(
            "Screenshots are kept in Pictures, in the Screenshots folder.",
        )));
        where_to.add_css_class("dim-label");
        where_to.set_wrap(true);
        where_to.set_max_width_chars(46);
        where_to.set_justify(gtk::Justification::Center);
        start.append(&where_to);

        // The page that shows the result.
        let done = gtk::Box::new(gtk::Orientation::Vertical, 10);
        done.add_css_class("shot-done");
        self.picture.set_can_shrink(true);
        self.picture.set_content_fit(gtk::ContentFit::Contain);
        self.picture.set_vexpand(true);
        self.picture.add_css_class("shot-picture");
        done.append(&self.picture);
        self.name.add_css_class("heading");
        self.name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        self.place.add_css_class("dim-label");
        self.place.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        done.append(&self.name);
        done.append(&self.place);
        // Two short rows rather than one long one, so that the window can be narrow.
        let actions = gtk::Box::new(gtk::Orientation::Vertical, 8);
        actions.set_margin_top(4);
        self.copy.connect_clicked({
            let weak = self.weak();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.copy_to_clipboard();
                }
            }
        });
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.set_halign(gtk::Align::Center);
        top.append(&self.copy);
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bottom.set_halign(gtk::Align::Center);
        for (row, label, action) in [
            (&top, tr("Open in Preview"), "win.preview"),
            (&bottom, tr("Show in folder"), "win.show"),
            (&bottom, tr("Move to trash"), "win.trash"),
        ] {
            let button = gtk::Button::with_label(label);
            button.set_action_name(Some(action));
            row.append(&button);
        }
        actions.append(&top);
        actions.append(&bottom);
        done.append(&actions);
        let again = gtk::Button::with_label(tr("New screenshot"));
        again.add_css_class("suggested-action");
        again.set_action_name(Some("win.again"));
        again.set_halign(gtk::Align::Center);
        done.append(&again);

        self.stack.add_named(&start, Some("start"));
        self.stack.add_named(&done, Some("done"));
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&self.stack));
        self.window.set_content(Some(&toolbar));
        self.actions();
    }

    fn action(self: &Rc<Self>, name: &str, run: impl Fn(&Rc<Self>) + 'static) {
        let action = gio::SimpleAction::new(name, None);
        let weak = self.weak();
        action.connect_activate(move |_, _| {
            if let Some(this) = weak.upgrade() {
                run(&this);
            }
        });
        self.window.add_action(&action);
    }

    fn actions(self: &Rc<Self>) {
        self.action("about", |t| {
            nodalix_ui::about(
                &t.window,
                ICON,
                tr("Screenshot"),
                tr("Take pictures of the screen, an area or a window."),
                env!("CARGO_PKG_VERSION"),
            );
        });
        self.action("again", |t| t.show_start(""));
        self.action("preview", |t| {
            if let Some(path) = t.last.borrow().clone() {
                open_in_preview(&path);
            }
        });
        self.action("show", |t| {
            if let Some(path) = t.last.borrow().clone() {
                portal::show_in_folder(&path);
            }
        });
        self.action("trash", |t| t.trash());
    }

    fn chosen_delay(&self) -> u32 {
        DELAYS
            .get(self.delay.selected() as usize)
            .copied()
            .unwrap_or(0)
    }

    // ----- taking the picture --------------------------------------------------------------

    /// Waits `delay` seconds, takes the picture with the window out of the way, and shows it.
    /// With the window never shown (started from the command line) the app is held until done.
    pub fn take(self: &Rc<Self>, mode: Mode, delay: u32) {
        if self.busy.replace(true) {
            return;
        }
        if !self.window.is_visible() {
            *self.hold.borrow_mut() = Some(self.app.hold());
        }
        self.capture_buttons.set_sensitive(false);
        self.count(delay, mode);
    }

    fn count(self: &Rc<Self>, left: u32, mode: Mode) {
        if left == 0 {
            self.status.set_text("");
            self.window.set_visible(false);
            let weak = self.weak();
            glib::timeout_add_local_once(HIDE_TIME, move || {
                portal::capture(mode, move |outcome| {
                    if let Some(this) = weak.upgrade() {
                        this.finished(outcome);
                    }
                });
            });
            return;
        }
        self.status
            .set_text(&format!("{} {left}…", tr("Capturing in")));
        self.status.remove_css_class("error");
        let weak = self.weak();
        glib::timeout_add_local_once(Duration::from_secs(1), move || {
            if let Some(this) = weak.upgrade() {
                this.count(left - 1, mode);
            }
        });
    }

    fn finished(self: &Rc<Self>, outcome: Outcome) {
        match outcome {
            Outcome::Taken(path) => self.store(path),
            // Cancelled from a shortcut: the window was never shown, so none is left behind.
            Outcome::Cancelled if self.hold.borrow().is_some() => self.app.quit(),
            Outcome::Cancelled => self.show_start(""),
            Outcome::Failed(reason) => {
                let text = if reason.is_empty() {
                    tr("The screenshot could not be taken.").to_string()
                } else {
                    format!("{}\n{reason}", tr("The screenshot could not be taken."))
                };
                self.show_start(&text);
            }
        }
    }

    /// Moves the file into the screenshots folder, off the main thread, and shows it.
    fn store(self: &Rc<Self>, path: PathBuf) {
        let at = glib::DateTime::now_local().ok();
        let name = at.map_or_else(
            || "Screenshot.png".to_string(),
            |t| {
                capturas_core::file_name(
                    capturas_core::Moment {
                        year: t.year(),
                        month: t.month() as u32,
                        day: t.day_of_month() as u32,
                        hour: t.hour() as u32,
                        minute: t.minute() as u32,
                        second: t.second() as u32,
                    },
                    nodalix_ui::spanish(),
                )
            },
        );
        let pictures = glib::user_special_dir(glib::UserDirectory::Pictures);
        let home = glib::home_dir();
        let Some(dir) = capturas_core::folder(pictures.as_deref(), Some(&home)) else {
            return self.show_start(tr("The screenshot could not be saved."));
        };
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || capturas_core::keep(&path, &dir, &name)).await;
            let Some(this) = weak.upgrade() else { return };
            match result {
                Ok(Ok(kept)) => this.show_done(kept),
                _ => this.show_start(tr("The screenshot could not be saved.")),
            }
        });
    }

    fn release(&self) {
        self.busy.set(false);
        self.capture_buttons.set_sensitive(true);
        self.hold.borrow_mut().take();
        self.window.set_visible(true);
        self.window.present();
    }

    fn show_start(&self, message: &str) {
        self.last.borrow_mut().take();
        self.status.set_text(message);
        if message.is_empty() {
            self.status.remove_css_class("error");
        } else {
            self.status.add_css_class("error");
        }
        self.stack.set_visible_child_name("start");
        self.release();
    }

    fn show_done(&self, path: PathBuf) {
        self.picture.set_filename(Some(&path));
        self.name.set_text(
            &path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let folder = path.parent().map(tidy).unwrap_or_default();
        self.place.set_text(&format!("{} {folder}", tr("Saved in")));
        self.copy.set_label(tr("Copy"));
        *self.last.borrow_mut() = Some(path);
        self.stack.set_visible_child_name("done");
        self.release();
    }

    // ----- what to do with it --------------------------------------------------------------

    fn copy_to_clipboard(self: &Rc<Self>) {
        let Some(path) = self.last.borrow().clone() else {
            return;
        };
        if let Ok(texture) = gdk::Texture::from_filename(&path) {
            self.window.clipboard().set_texture(&texture);
            self.copy.set_label(tr("Copied"));
            let weak = self.weak();
            glib::timeout_add_local_once(Duration::from_millis(1800), move || {
                if let Some(this) = weak.upgrade() {
                    this.copy.set_label(tr("Copy"));
                }
            });
        }
    }

    fn trash(self: &Rc<Self>) {
        let Some(path) = self.last.borrow().clone() else {
            return;
        };
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let result = gio::File::for_path(&path)
                .trash_future(glib::Priority::DEFAULT)
                .await;
            if let (Some(this), Ok(())) = (weak.upgrade(), result) {
                this.show_start("");
            }
        });
    }
}

/// Opens the picture in Vista, or in whatever the system opens pictures with.
fn open_in_preview(path: &Path) {
    match std::process::Command::new("nodalix-vista")
        .arg("--")
        .arg(path)
        .spawn()
    {
        Ok(mut child) => {
            // Reap it when it ends, so that it does not stay a zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(_) => {
            let uri = gio::File::for_path(path).uri();
            let _ = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE);
        }
    }
}

/// A folder as the window shows it: `~` for the home folder.
fn tidy(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() => match text.strip_prefix(&home) {
            Some("") => "~".to_string(),
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => text,
        },
        _ => text,
    }
}

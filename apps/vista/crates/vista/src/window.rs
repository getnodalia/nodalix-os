//! The Vista window: a header with the file's name and the way through the files, and the
//! preview of the one showing.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use ndl::gtk::{self, gdk, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use vista_core::{classify, text as core_text, Kind, Playlist};

use crate::card::{self, Details};
use crate::i18n::tr;
use crate::image::ImageView;
use crate::media::Player;
use crate::pdf::{self, Opened, PdfView};
use crate::{prefs, ICON};

/// What the window shows now, kept so that zoom keys reach it and a sound can be stopped.
enum Current {
    None,
    Image(Rc<ImageView>),
    Pdf(Rc<PdfView>),
    Media(Player),
}

pub struct VistaWindow {
    pub window: ndl::ApplicationWindow,
    toolbar: ndl::ToolbarView,
    holder: gtk::Box,
    title: ndl::WindowTitle,
    previous: gtk::Button,
    next: gtk::Button,
    zoom_buttons: gtk::Box,
    playlist: RefCell<Option<Playlist>>,
    current: RefCell<Current>,
    /// Counts what has been asked for; an answer for an older number is dropped.
    generation: Cell<u64>,
    /// The generation that has finished loading.
    loaded: Cell<u64>,
}

impl VistaWindow {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Preview")));
        window.set_default_size(1000, 720);
        window.set_size_request(480, 320);
        window.set_icon_name(Some(ICON));
        let this = Rc::new(Self {
            window,
            toolbar: ndl::ToolbarView::new(),
            holder: gtk::Box::new(gtk::Orientation::Vertical, 0),
            title: ndl::WindowTitle::new(tr("Preview"), ""),
            previous: gtk::Button::from_icon_name("go-previous-symbolic"),
            next: gtk::Button::from_icon_name("go-next-symbolic"),
            zoom_buttons: gtk::Box::new(gtk::Orientation::Horizontal, 0),
            playlist: RefCell::new(None),
            current: RefCell::new(Current::None),
            generation: Cell::new(0),
            loaded: Cell::new(0),
        });
        this.build();
        this
    }

    fn weak(self: &Rc<Self>) -> Weak<Self> {
        Rc::downgrade(self)
    }

    fn build(self: &Rc<Self>) {
        let header = ndl::HeaderBar::new();
        self.previous.set_tooltip_text(Some(tr("Previous")));
        self.next.set_tooltip_text(Some(tr("Next")));
        self.previous.set_action_name(Some("win.previous"));
        self.next.set_action_name(Some("win.next"));
        let arrows = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        arrows.add_css_class("linked");
        arrows.append(&self.previous);
        arrows.append(&self.next);
        header.pack_start(&arrows);
        header.set_title_widget(Some(&self.title));

        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        let menu = gio::Menu::new();
        let file = gio::Menu::new();
        file.append_item(&ndl::menu_item(
            tr("Open file…"),
            "win.choose",
            "document-open-symbolic",
        ));
        file.append_item(&ndl::menu_item(
            tr("Open with…"),
            "win.open-with",
            "document-send-symbolic",
        ));
        file.append_item(&ndl::menu_item(
            tr("Show in folder"),
            "win.show-in-folder",
            "folder-open-symbolic",
        ));
        menu.append_section(None, &file);
        let app = gio::Menu::new();
        app.append_item(&ndl::menu_item(
            tr("Full screen"),
            "win.fullscreen",
            "view-fullscreen-symbolic",
        ));
        app.append_item(&ndl::menu_item(
            tr("Keyboard shortcuts"),
            "win.shortcuts",
            "input-keyboard-symbolic",
        ));
        app.append_item(&ndl::menu_item(
            tr("About"),
            "win.about",
            "help-about-symbolic",
        ));
        menu.append_section(None, &app);
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        ndl::menu_rows(&popover);
        menu_button.set_popover(Some(&popover));
        header.pack_end(&menu_button);

        let open = gtk::Button::with_label(tr("Open"));
        open.set_action_name(Some("win.open"));
        header.pack_end(&open);

        self.zoom_buttons.add_css_class("linked");
        for (icon, tip, action) in [
            ("zoom-out-symbolic", "Zoom out", "win.zoom-out"),
            ("zoom-fit-best-symbolic", "Fit to window", "win.zoom-fit"),
            ("zoom-in-symbolic", "Zoom in", "win.zoom-in"),
        ] {
            let button = gtk::Button::from_icon_name(icon);
            button.set_tooltip_text(Some(tr(tip)));
            button.set_action_name(Some(action));
            self.zoom_buttons.append(&button);
        }
        self.zoom_buttons.set_visible(false);
        header.pack_end(&self.zoom_buttons);

        self.holder.set_hexpand(true);
        self.holder.set_vexpand(true);
        self.toolbar.add_top_bar(&header);
        self.toolbar.set_content(Some(&self.holder));
        self.window.set_content(Some(&self.toolbar));

        self.actions();
        self.keys();
        self.drop_target();
        self.empty();
    }

    // ----- actions and keys ----------------------------------------------------------------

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
        self.action("previous", |t| t.step(-1));
        self.action("next", |t| t.step(1));
        self.action("open", |t| t.open_default());
        self.action("open-with", |t| t.open_with());
        self.action("show-in-folder", |t| t.show_in_folder());
        self.action("choose", |t| t.choose());
        self.action("fullscreen", |t| t.toggle_fullscreen());
        self.action("zoom-in", |t| match &*t.current.borrow() {
            Current::Image(v) => v.zoom_in(),
            Current::Pdf(v) => v.zoom_in(),
            _ => {}
        });
        self.action("zoom-out", |t| match &*t.current.borrow() {
            Current::Image(v) => v.zoom_out(),
            Current::Pdf(v) => v.zoom_out(),
            _ => {}
        });
        self.action("zoom-fit", |t| match &*t.current.borrow() {
            Current::Image(v) => v.fit(),
            Current::Pdf(v) => v.reset_zoom(),
            _ => {}
        });
        self.action("actual-size", |t| {
            if let Current::Image(v) = &*t.current.borrow() {
                v.actual_size();
            }
        });
        self.action("shortcuts", |t| prefs::shortcuts(&t.window));
        self.action("about", |t| prefs::about(&t.window));
        self.update_buttons();
    }

    fn keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = self.weak();
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(this) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            let run = |action: &str| {
                gtk::prelude::ActionGroupExt::activate_action(&this.window, action, None);
                glib::Propagation::Stop
            };
            match key {
                gdk::Key::Escape => {
                    if this.window.is_fullscreen() {
                        this.window.unfullscreen();
                        this.set_chrome(true);
                    } else {
                        this.window.close();
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::space => {
                    this.window.close();
                    glib::Propagation::Stop
                }
                gdk::Key::Left => run("previous"),
                gdk::Key::Right => run("next"),
                gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => run("zoom-in"),
                gdk::Key::minus | gdk::Key::KP_Subtract => run("zoom-out"),
                gdk::Key::_0 | gdk::Key::KP_0 => run("zoom-fit"),
                gdk::Key::_1 | gdk::Key::KP_1 => run("actual-size"),
                gdk::Key::f | gdk::Key::F | gdk::Key::F11 => run("fullscreen"),
                gdk::Key::Return | gdk::Key::KP_Enter => run("open"),
                gdk::Key::o if ctrl => run("choose"),
                gdk::Key::Page_Down | gdk::Key::Page_Up => {
                    if let Current::Pdf(v) = &*this.current.borrow() {
                        v.scroll_pages(if key == gdk::Key::Page_Down {
                            1.0
                        } else {
                            -1.0
                        });
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.window.add_controller(keys);

        // In full screen the header comes back when the pointer goes to the top.
        let motion = gtk::EventControllerMotion::new();
        let weak = self.weak();
        motion.connect_motion(move |_, _, y| {
            if let Some(this) = weak.upgrade() {
                if this.window.is_fullscreen() {
                    this.set_chrome(y < 60.0);
                }
            }
        });
        self.window.add_controller(motion);
    }

    fn set_chrome(&self, shown: bool) {
        self.toolbar.set_reveal_top_bars(shown);
    }

    fn toggle_fullscreen(&self) {
        if self.window.is_fullscreen() {
            self.window.unfullscreen();
            self.set_chrome(true);
        } else {
            self.window.fullscreen();
            self.set_chrome(false);
        }
    }

    /// Dropping a file on the window previews it.
    fn drop_target(self: &Rc<Self>) {
        let target = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        let weak = self.weak();
        target.connect_drop(move |_, value, _, _| {
            let (Some(this), Ok(file)) = (weak.upgrade(), value.get::<gio::File>()) else {
                return false;
            };
            match file.path() {
                Some(path) => {
                    this.open_paths(&[path]);
                    true
                }
                None => false,
            }
        });
        self.window.add_controller(target);
    }

    fn choose(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title(tr("Open file…"));
        let weak = self.weak();
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let (Some(this), Ok(files)) = (weak.upgrade(), result) else {
                return;
            };
            let paths: Vec<PathBuf> = files
                .iter::<gio::File>()
                .flatten()
                .filter_map(|f| f.path())
                .collect();
            this.open_paths(&paths);
        });
    }

    // ----- what is showing -----------------------------------------------------------------

    pub fn open_paths(self: &Rc<Self>, paths: &[PathBuf]) {
        *self.playlist.borrow_mut() = Playlist::for_paths(paths);
        if self.playlist.borrow().is_some() {
            self.show();
        } else {
            self.empty();
        }
    }

    fn step(self: &Rc<Self>, by: isize) {
        let moved = self
            .playlist
            .borrow_mut()
            .as_mut()
            .is_some_and(|p| p.step(by));
        if moved {
            self.show();
        }
    }

    fn current_path(&self) -> Option<PathBuf> {
        self.playlist
            .borrow()
            .as_ref()
            .map(|p| p.current().to_path_buf())
    }

    fn update_buttons(&self) {
        let (at, len) = self
            .playlist
            .borrow()
            .as_ref()
            .map_or((0, 0), Playlist::position);
        self.previous.set_sensitive(at > 1);
        self.next.set_sensitive(at > 0 && at < len);
        for action in ["open", "open-with", "show-in-folder"] {
            if let Some(a) = self
                .window
                .lookup_action(action)
                .and_downcast::<gio::SimpleAction>()
            {
                a.set_enabled(len > 0);
            }
        }
    }

    fn empty(self: &Rc<Self>) {
        self.set_current(Current::None, None);
        self.title.set_title(tr("Preview"));
        self.title.set_subtitle("");
        let status = ndl::StatusPage::builder()
            .icon_name("document-open-symbolic")
            .title(tr("Nothing to preview"))
            .description(tr("Choose a file, or drop one here."))
            .build();
        status.add_css_class("vista-stage");
        let button = gtk::Button::with_label(tr("Open file…"));
        button.add_css_class("suggested-action");
        button.add_css_class("pill");
        button.set_halign(gtk::Align::Center);
        button.set_action_name(Some("win.choose"));
        status.set_child(Some(&button));
        self.place(status.upcast_ref());
        self.update_buttons();
    }

    /// Puts a widget in the window in place of the one that was there.
    fn place(&self, widget: &gtk::Widget) {
        while let Some(child) = self.holder.first_child() {
            self.holder.remove(&child);
        }
        widget.set_hexpand(true);
        widget.set_vexpand(true);
        self.holder.append(widget);
    }

    fn set_current(&self, current: Current, zoomable: Option<()>) {
        if let Current::Media(player) = &*self.current.borrow() {
            player.stop();
        }
        *self.current.borrow_mut() = current;
        self.zoom_buttons.set_visible(zoomable.is_some());
    }

    fn show(self: &Rc<Self>) {
        let Some(path) = self.current_path() else {
            return;
        };
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.update_buttons();
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        self.title.set_title(&name);
        let (at, len) = self
            .playlist
            .borrow()
            .as_ref()
            .map_or((0, 0), Playlist::position);
        self.title.set_subtitle(&if len > 1 {
            format!("{at} {} {len}", tr("of"))
        } else {
            String::new()
        });
        self.window.set_title(Some(&name));

        // A spinner only when loading takes noticeable time.
        let weak = self.weak();
        glib::timeout_add_local_once(Duration::from_millis(250), move || {
            let Some(this) = weak.upgrade() else { return };
            if this.generation.get() == generation && this.loaded.get() != generation {
                let spinner = ndl::Spinner::builder()
                    .width_request(32)
                    .height_request(32)
                    .build();
                spinner.set_halign(gtk::Align::Center);
                spinner.set_valign(gtk::Align::Center);
                this.place(spinner.upcast_ref());
            }
        });
        let this = self.clone();
        glib::spawn_future_local(async move {
            this.load(path, generation).await;
            if this.generation.get() == generation {
                this.loaded.set(generation);
            }
        });
    }

    async fn load(self: &Rc<Self>, path: PathBuf, generation: u64) {
        let file = gio::File::for_path(&path);
        let info = file
            .query_info_future(
                "standard::content-type,standard::display-name,standard::size,standard::type,time::modified",
                gio::FileQueryInfoFlags::NONE,
                glib::Priority::DEFAULT,
            )
            .await;
        if self.generation.get() != generation {
            return;
        }
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let Ok(info) = info else {
            self.card(
                Details {
                    name,
                    mime: String::new(),
                    size: None,
                    modified: None,
                    note: Some(tr("This file could not be read.").to_string()),
                    items: None,
                },
                &path,
            );
            return;
        };
        let mime = info
            .content_type()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let is_dir = info.file_type() == gio::FileType::Directory;
        let mut kind = classify(&mime, is_dir);
        if kind == Kind::Other && vista_core::kind::may_be_text(&mime) {
            kind = Kind::Text;
        }
        let details = |note: Option<&'static str>, items: Option<usize>| Details {
            name: info.display_name().to_string(),
            mime: mime.clone(),
            size: (!is_dir).then(|| info.size().max(0) as u64),
            modified: info.modification_date_time().map(|d| d.to_unix()),
            note: note.map(|n| tr(n).to_string()),
            items,
        };

        match kind {
            Kind::Image => {
                let from = path.clone();
                let decoded = gio::spawn_blocking(move || {
                    gdk::Texture::from_filename(&from).map_err(|e| e.to_string())
                })
                .await;
                if self.generation.get() != generation {
                    return;
                }
                match decoded {
                    Ok(Ok(texture)) => {
                        let view = ImageView::new(&texture);
                        self.place(view.widget.upcast_ref());
                        self.set_current(Current::Image(view), Some(()));
                    }
                    _ => self.card(details(Some("Can't show this file"), None), &path),
                }
            }
            Kind::Pdf => match pdf::open(&file.uri()) {
                Opened::View(view) => {
                    self.place(view.widget.upcast_ref());
                    self.set_current(Current::Pdf(view.clone()), Some(()));
                    self.pdf_subtitle(&view);
                    let (weak, view_weak) = (self.weak(), Rc::downgrade(&view));
                    view.widget.vadjustment().connect_value_changed(move |_| {
                        if let (Some(this), Some(view)) = (weak.upgrade(), view_weak.upgrade()) {
                            this.pdf_subtitle(&view);
                        }
                    });
                }
                Opened::Locked => self.card(
                    details(Some("This PDF is protected with a password."), None),
                    &path,
                ),
                Opened::Failed => self.card(details(Some("Can't show this file"), None), &path),
            },
            Kind::Video => {
                let player = Player::video(&file);
                self.place(&player.widget);
                self.set_current(Current::Media(player), None);
            }
            Kind::Audio => {
                let player = Player::audio(&file, &info.display_name());
                self.place(&player.widget);
                self.set_current(Current::Media(player), None);
            }
            Kind::Text => {
                let from = path.clone();
                let read = gio::spawn_blocking(move || core_text::read(&from)).await;
                if self.generation.get() != generation {
                    return;
                }
                match read {
                    Ok(Ok(Some(preview))) => {
                        let view = crate::text::view(
                            &info.display_name(),
                            &mime,
                            &preview.text,
                            preview.truncated,
                        );
                        self.place(&view);
                        self.set_current(Current::None, None);
                    }
                    Ok(Ok(None)) => self.card(
                        details(Some("There is no preview for this kind of file."), None),
                        &path,
                    ),
                    _ => self.card(details(Some("This file could not be read."), None), &path),
                }
            }
            Kind::Folder => {
                let from = path.clone();
                let count = gio::spawn_blocking(move || {
                    std::fs::read_dir(from).map_or(0, |d| d.take(100_000).count())
                })
                .await
                .unwrap_or(0);
                if self.generation.get() != generation {
                    return;
                }
                self.card(details(Some("Folder"), Some(count)), &path);
            }
            Kind::Other => self.card(
                details(Some("There is no preview for this kind of file."), None),
                &path,
            ),
        }
    }

    /// "3 of 12 · Page 2 of 40": the file's place among the files, and the page showing.
    fn pdf_subtitle(&self, view: &PdfView) {
        let (at, len) = self
            .playlist
            .borrow()
            .as_ref()
            .map_or((0, 0), Playlist::position);
        let place = if len > 1 {
            format!("{at} {} {len} · ", tr("of"))
        } else {
            String::new()
        };
        self.title.set_subtitle(&format!(
            "{place}{} {} {} {}",
            tr("Page"),
            view.current_page(),
            tr("of"),
            view.pages()
        ));
    }

    fn card(self: &Rc<Self>, details: Details, path: &Path) {
        let weak = self.weak();
        let page = card::page(&details, move || {
            if let Some(this) = weak.upgrade() {
                this.open_default();
            }
        });
        self.place(&page);
        self.set_current(Current::None, None);
        let _ = path;
    }

    // ----- opening in other apps -----------------------------------------------------------

    fn open_default(&self) {
        if let Some(path) = self.current_path() {
            let uri = gio::File::for_path(path).uri();
            let _ = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE);
        }
    }

    fn open_with(&self) {
        if let Some(path) = self.current_path() {
            let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
            launcher.set_always_ask(true);
            launcher.launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
        }
    }

    fn show_in_folder(&self) {
        if let Some(path) = self.current_path() {
            let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
            launcher.open_containing_folder(Some(&self.window), gio::Cancellable::NONE, |_| {});
        }
    }
}

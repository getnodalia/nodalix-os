//! The Vista window: a header with the file's name and the way through the files, and the
//! preview of the one showing.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use ndl::gtk::{self, gdk, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use vista_core::{classify, info as core_info, text as core_text, Kind, Playlist};

use crate::card::{self, Details};
use crate::i18n::tr;
use crate::media::Player;
use crate::pdf::{self, Opened, PdfView};
use crate::pdf_pages::page_menu;
use crate::photo::Photo;
use crate::{prefs, ICON};

/// What to do once the question about unsaved marks is answered.
type Then = RefCell<Option<Box<dyn FnOnce(&Rc<VistaWindow>)>>>;

/// What the window shows now, kept so that zoom keys reach it and a sound can be stopped.
enum Current {
    None,
    Image(Rc<Photo>),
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
    /// Sidebar, find and note: only for PDFs.
    pdf_buttons: gtk::Box,
    note_toggle: gtk::ToggleButton,
    /// Shows the toolbar for changing a picture: only for pictures.
    edit_toggle: gtk::ToggleButton,
    /// Set once the window may close without asking about unsaved marks.
    closing: Cell<bool>,
    playlist: RefCell<Option<Playlist>>,
    current: RefCell<Current>,
    /// Counts what has been asked for; an answer for an older number is dropped.
    generation: Cell<u64>,
    /// The generation that has finished loading.
    loaded: Cell<u64>,
    /// The timer that turns the pictures, while a slideshow runs.
    slideshow: RefCell<Option<glib::SourceId>>,
}

/// How long a slideshow stays on each picture.
const SLIDE_SECONDS: u32 = 4;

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
            pdf_buttons: gtk::Box::new(gtk::Orientation::Horizontal, 0),
            note_toggle: gtk::ToggleButton::new(),
            edit_toggle: gtk::ToggleButton::with_label(tr("Edit")),
            closing: Cell::new(false),
            playlist: RefCell::new(None),
            current: RefCell::new(Current::None),
            generation: Cell::new(0),
            loaded: Cell::new(0),
            slideshow: RefCell::new(None),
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
        self.pdf_tools(&header);
        self.photo_tools(&header);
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
            tr("Print…"),
            "win.print",
            "printer-symbolic",
        ));
        file.append_item(&ndl::menu_item(
            tr("Information"),
            "win.info",
            "help-about-symbolic",
        ));
        file.append_item(&ndl::menu_item(
            tr("Show in folder"),
            "win.show-in-folder",
            "folder-open-symbolic",
        ));
        file.append_item(&ndl::menu_item(
            tr("Save"),
            "win.save",
            "document-save-symbolic",
        ));
        file.append_item(&ndl::menu_item(
            tr("Save as…"),
            "win.save-as",
            "document-save-as-symbolic",
        ));
        menu.append_section(None, &file);
        let edit = gio::Menu::new();
        edit.append_item(&ndl::menu_item(
            tr("Undo"),
            "win.undo",
            "edit-undo-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Redo"),
            "win.redo",
            "edit-redo-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Copy"),
            "win.copy",
            "edit-copy-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Find"),
            "win.find",
            "edit-find-symbolic",
        ));
        menu.append_section(None, &edit);
        menu.append_section(Some(tr("Page")), &page_menu());
        let app = gio::Menu::new();
        app.append_item(&ndl::menu_item(
            tr("Slideshow"),
            "win.slideshow",
            "media-playback-start-symbolic",
        ));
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
        self.action("info", |t| t.show_info());
        self.action("print", |t| t.print());
        self.action("slideshow", |t| {
            if t.slideshow.borrow().is_some() {
                t.stop_slideshow();
            } else {
                t.confirm(|t| t.start_slideshow());
            }
        });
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
        self.action("find", |t| {
            if let Some(v) = t.pdf() {
                v.show_find();
            }
        });
        self.action("sidebar", |t| {
            if let Some(v) = t.pdf() {
                v.toggle_sidebar();
            }
        });
        self.action("copy", |t| {
            if let Some(v) = t.pdf() {
                v.copy_selection();
            }
        });
        self.action("undo", |t| {
            if let Some(v) = t.pdf() {
                v.undo();
            } else if let Some(p) = t.photo() {
                p.undo();
            }
        });
        self.action("redo", |t| {
            if let Some(p) = t.photo() {
                p.redo();
            }
        });
        self.action("page-left", |t| {
            if let Some(v) = t.pdf() {
                v.attempt(|v| v.rotate_page(-1));
            }
        });
        self.action("page-right", |t| {
            if let Some(v) = t.pdf() {
                v.attempt(|v| v.rotate_page(1));
            }
        });
        self.action("page-delete", |t| {
            if let Some(v) = t.pdf() {
                v.attempt(PdfView::delete_page);
            }
        });
        self.action("page-insert", |t| t.insert_pages());
        self.action("save", |t| t.save(None));
        self.action("save-as", |t| t.save_as(None));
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
            let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
            let run = |action: &str| {
                gtk::prelude::ActionGroupExt::activate_action(&this.window, action, None);
                glib::Propagation::Stop
            };
            // A dialog is up: Escape closes it, not the window, and the arrows are its own.
            if this.in_dialog() {
                return glib::Propagation::Proceed;
            }
            // Words are being typed, in the find bar or a note: the keys are theirs.
            if this.typing() {
                return if ctrl && matches!(key, gdk::Key::f | gdk::Key::F) {
                    run("find")
                } else {
                    glib::Propagation::Proceed
                };
            }
            match key {
                gdk::Key::f | gdk::Key::F if ctrl => run("find"),
                gdk::Key::s | gdk::Key::S if ctrl => run(if shift { "save-as" } else { "save" }),
                gdk::Key::z | gdk::Key::Z if ctrl && shift => run("redo"),
                gdk::Key::y | gdk::Key::Y if ctrl => run("redo"),
                gdk::Key::z | gdk::Key::Z if ctrl => run("undo"),
                gdk::Key::c | gdk::Key::C
                    if ctrl && this.pdf().is_some_and(|v| v.has_selection()) =>
                {
                    run("copy")
                }
                gdk::Key::F9 => run("sidebar"),
                gdk::Key::F5 => run("slideshow"),
                gdk::Key::i | gdk::Key::I if ctrl => run("info"),
                gdk::Key::p | gdk::Key::P if ctrl => run("print"),
                gdk::Key::Escape | gdk::Key::space if this.slideshow.borrow().is_some() => {
                    this.stop_slideshow();
                    glib::Propagation::Stop
                }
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
        if self.slideshow.borrow().is_some() {
            self.stop_slideshow();
        } else if self.window.is_fullscreen() {
            self.window.unfullscreen();
            self.set_chrome(true);
        } else {
            self.window.fullscreen();
            self.set_chrome(false);
        }
    }

    // ----- the slideshow -------------------------------------------------------------------

    /// Shows the pictures one after another, full screen, starting at this one or the next.
    fn start_slideshow(self: &Rc<Self>) {
        let on_picture = self.current_path().is_some_and(|p| is_picture(&p));
        if !on_picture {
            let moved = self
                .playlist
                .borrow_mut()
                .as_mut()
                .is_some_and(|p| p.advance(is_picture));
            if !moved {
                return;
            }
            self.show();
        }
        self.window.fullscreen();
        self.set_chrome(false);
        self.time_slides();
    }

    /// Starts, or starts over, the wait for the next picture.
    fn time_slides(self: &Rc<Self>) {
        let weak = self.weak();
        let timer = glib::timeout_add_seconds_local(SLIDE_SECONDS, move || {
            let Some(this) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            // A picture being changed is left on screen.
            let moved = !this.modified()
                && this
                    .playlist
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(|p| p.advance(is_picture));
            if moved {
                this.show();
            }
            glib::ControlFlow::Continue
        });
        if let Some(old) = self.slideshow.borrow_mut().replace(timer) {
            old.remove();
        }
    }

    fn stop_slideshow(&self) {
        if let Some(timer) = self.slideshow.borrow_mut().take() {
            timer.remove();
            self.window.unfullscreen();
            self.set_chrome(true);
        }
    }

    fn print(&self) {
        let Some(name) = self
            .current_path()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        else {
            return;
        };
        if let Some(view) = self.pdf() {
            let document = view.document.borrow().clone();
            crate::print::pdf(&self.window, &name, document);
        } else if let Some(texture) = self.photo().and_then(|p| p.picture()) {
            crate::print::picture(&self.window, &name, &texture);
        }
    }

    // ----- information ---------------------------------------------------------------------

    fn show_info(&self) {
        let Some(path) = self.current_path() else {
            return;
        };
        let comma = nodalix_ui::spanish();
        let mut known = Vec::new();
        match &*self.current.borrow() {
            Current::Image(photo) => {
                let (width, height) = photo.size();
                let many = core_info::megapixels(width, height, comma)
                    .map_or_else(String::new, |m| format!(" ({m})"));
                known.push((tr("Dimensions"), format!("{width} × {height}{many}")));
            }
            Current::Pdf(view) => {
                known.push((tr("Pages"), view.pages().to_string()));
                let document = view.document.borrow();
                for (label, value) in [
                    (tr("Title"), document.title()),
                    (tr("Author"), document.author()),
                ] {
                    if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
                        known.push((label, value.to_string()));
                    }
                }
            }
            Current::Media(player) => {
                if let Some(seconds) = player.seconds() {
                    known.push((tr("Duration"), core_info::duration(seconds)));
                }
            }
            Current::None => {}
        }
        crate::info_panel::show(&self.window, path, known);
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
        let paths = paths.to_vec();
        self.confirm(move |this| this.open_now(&paths));
    }

    fn open_now(self: &Rc<Self>, paths: &[PathBuf]) {
        *self.playlist.borrow_mut() = Playlist::for_paths(paths);
        if self.playlist.borrow().is_some() {
            self.show();
        } else {
            self.empty();
        }
    }

    fn step(self: &Rc<Self>, by: isize) {
        self.confirm(move |this| this.step_now(by));
    }

    fn step_now(self: &Rc<Self>, by: isize) {
        let moved = self
            .playlist
            .borrow_mut()
            .as_mut()
            .is_some_and(|p| p.step(by));
        if moved {
            self.show();
            if self.slideshow.borrow().is_some() {
                self.time_slides();
            }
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
        for action in ["open", "open-with", "show-in-folder", "info", "slideshow"] {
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
        widget.add_css_class("nodalix-appear");
        self.holder.append(widget);
    }

    fn set_current(&self, current: Current, zoomable: Option<()>) {
        if let Current::Media(player) = &*self.current.borrow() {
            player.stop();
        }
        let is_pdf = matches!(current, Current::Pdf(_));
        let is_image = matches!(current, Current::Image(_));
        let can_trim = matches!(&current, Current::Media(p) if p.can_trim());
        *self.current.borrow_mut() = current;
        self.zoom_buttons.set_visible(zoomable.is_some());
        self.pdf_buttons.set_visible(is_pdf);
        self.note_toggle.set_active(false);
        self.edit_toggle.set_active(false);
        self.edit_toggle.set_visible(is_image || can_trim);
        self.update_actions();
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
                        let view = Photo::new(&texture);
                        self.place(view.widget.upcast_ref());
                        self.set_current(Current::Image(view.clone()), Some(()));
                        let weak = self.weak();
                        view.connect_changed(move || {
                            if let Some(this) = weak.upgrade() {
                                this.photo_changed();
                            }
                        });
                        self.photo_changed();
                    }
                    _ => self.card(details(Some("Can't show this file"), None), &path),
                }
            }
            Kind::Pdf => match pdf::open(&file.uri()) {
                Opened::View(view) => {
                    self.place(view.widget.upcast_ref());
                    self.set_current(Current::Pdf(view.clone()), Some(()));
                    let weak = self.weak();
                    view.connect_changed(move || {
                        if let Some(this) = weak.upgrade() {
                            this.pdf_changed();
                        }
                    });
                    let weak = self.weak();
                    view.connect_failed(move |reason| {
                        if let Some(this) = weak.upgrade() {
                            this.notice("Can't change the pages", &reason);
                        }
                    });
                    self.pdf_changed();
                }
                Opened::Locked => self.card(
                    details(Some("This PDF is protected with a password."), None),
                    &path,
                ),
                Opened::Failed => self.card(details(Some("Can't show this file"), None), &path),
            },
            Kind::Video => {
                let player = Player::video(&file, Some(&path));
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
        let edited = if view.is_modified() {
            format!(" · {}", tr("Edited"))
        } else {
            String::new()
        };
        self.title.set_subtitle(&format!(
            "{place}{} {} {} {}{edited}",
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

    // ----- working on a PDF ----------------------------------------------------------------

    /// The buttons that are only for PDFs, in the header.
    fn pdf_tools(self: &Rc<Self>, header: &ndl::HeaderBar) {
        self.pdf_buttons.add_css_class("linked");
        for (icon, tip, action) in [
            ("sidebar-show-symbolic", "Sidebar", "win.sidebar"),
            ("edit-find-symbolic", "Find", "win.find"),
        ] {
            let button = gtk::Button::from_icon_name(icon);
            button.set_tooltip_text(Some(tr(tip)));
            button.set_action_name(Some(action));
            self.pdf_buttons.append(&button);
        }
        self.note_toggle.set_icon_name("document-edit-symbolic");
        self.note_toggle.set_tooltip_text(Some(tr("Add note")));
        let weak = self.weak();
        self.note_toggle.connect_toggled(move |button| {
            if let Some(view) = weak.upgrade().and_then(|t| t.pdf()) {
                view.set_note_mode(button.is_active());
            }
        });
        self.pdf_buttons.append(&self.note_toggle);
        self.pdf_buttons.set_visible(false);
        header.pack_start(&self.pdf_buttons);

        // Closing with marks that are not saved asks first.
        let weak = self.weak();
        self.window.connect_close_request(move |_| {
            let Some(this) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if this.closing.get() || !this.modified() {
                return glib::Propagation::Proceed;
            }
            this.confirm(|t| t.close_now());
            glib::Propagation::Stop
        });
    }

    fn pdf(&self) -> Option<Rc<PdfView>> {
        match &*self.current.borrow() {
            Current::Pdf(view) => Some(view.clone()),
            _ => None,
        }
    }

    fn photo(&self) -> Option<Rc<Photo>> {
        match &*self.current.borrow() {
            Current::Image(photo) => Some(photo.clone()),
            _ => None,
        }
    }

    /// There are changes that are not saved, to a PDF or to a picture.
    fn modified(&self) -> bool {
        self.pdf().is_some_and(|v| v.is_modified()) || self.photo().is_some_and(|p| p.is_modified())
    }

    /// The buttons that are only for pictures, in the header.
    fn photo_tools(self: &Rc<Self>, header: &ndl::HeaderBar) {
        self.edit_toggle.set_tooltip_text(Some(tr("Edit")));
        self.edit_toggle.set_visible(false);
        let weak = self.weak();
        self.edit_toggle.connect_toggled(move |button| {
            let Some(this) = weak.upgrade() else { return };
            if let Some(photo) = this.photo() {
                photo.set_editing(button.is_active());
            } else if let Current::Media(player) = &*this.current.borrow() {
                player.set_trimming(button.is_active());
            }
        });
        header.pack_end(&self.edit_toggle);
    }

    fn photo_changed(&self) {
        if let Some(photo) = self.photo() {
            let (w, h) = photo.size();
            let edited = if photo.is_modified() {
                format!(" · {}", tr("Edited"))
            } else {
                String::new()
            };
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
            self.title
                .set_subtitle(&format!("{place}{w} × {h}{edited}"));
        }
        self.update_actions();
    }

    fn in_dialog(&self) -> bool {
        gtk::prelude::GtkWindowExt::focus(&self.window)
            .is_some_and(|w| w.ancestor(ndl::Dialog::static_type()).is_some())
    }

    /// True while words are being typed in the find bar or a note.
    fn typing(&self) -> bool {
        if self.photo().is_some_and(|p| p.is_typing()) {
            return true;
        }
        let Some(view) = self.pdf() else {
            return false;
        };
        view.is_editing()
            || gtk::prelude::GtkWindowExt::focus(&self.window)
                .is_some_and(|w| w.is_ancestor(&view.find_ui.entry))
    }

    fn pdf_changed(&self) {
        if let Some(view) = self.pdf() {
            self.pdf_subtitle(&view);
            self.note_toggle.set_active(view.note_mode());
        }
        self.update_actions();
    }

    fn update_actions(&self) {
        let (view, photo) = (self.pdf(), self.photo());
        let enable = |name: &str, on: bool| {
            if let Some(a) = self
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                a.set_enabled(on);
            }
        };
        enable("find", view.is_some());
        enable("sidebar", view.is_some());
        enable("save-as", view.is_some() || photo.is_some());
        enable("print", view.is_some() || photo.is_some());
        enable("save", self.modified());
        enable(
            "undo",
            view.as_ref().is_some_and(|v| v.can_undo())
                || photo.as_ref().is_some_and(|p| p.can_undo()),
        );
        enable("redo", photo.as_ref().is_some_and(|p| p.can_redo()));
        enable("copy", view.as_ref().is_some_and(|v| v.has_selection()));
        for name in ["page-left", "page-right", "page-insert"] {
            enable(name, view.is_some());
        }
        enable("page-delete", view.as_ref().is_some_and(|v| v.pages() > 1));
    }

    fn insert_pages(self: &Rc<Self>) {
        let Some(view) = self.pdf() else { return };
        let dialog = gtk::FileDialog::new();
        dialog.set_title(tr("Insert pages from file…"));
        let filter = gtk::FileFilter::new();
        filter.add_mime_type("application/pdf");
        filter.set_name(Some("PDF"));
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        dialog.set_filters(Some(&filters));
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let Ok(file) = result {
                view.insert_from(&file);
            }
        });
    }

    /// Writes the changes into the file. `then` runs once they are written.
    fn save(self: &Rc<Self>, then: Option<Box<dyn FnOnce()>>) {
        let Some(path) = self.current_path() else {
            return;
        };
        if let Some(photo) = self.photo() {
            // A picture in a format that cannot be written is saved as another file.
            if !Photo::can_write(&path) {
                self.save_as(then);
                return;
            }
            match photo.save_to(&path) {
                Ok(()) => {
                    if let Some(then) = then {
                        then();
                    }
                }
                Err(reason) => self.notice(tr("Can't save this file"), &reason),
            }
            return;
        }
        let Some(view) = self.pdf() else {
            return;
        };
        match view.save_to(&path) {
            Ok(()) if view.reload(&path) => {
                if let Some(then) = then {
                    then();
                }
            }
            Ok(()) => self.notice(tr("Can't save this file"), ""),
            Err(reason) => self.notice(tr("Can't save this file"), &reason),
        }
    }

    /// Writes a copy under a name the person picks. `then` runs once it is written; without it
    /// the window moves on to the copy.
    fn save_as(self: &Rc<Self>, then: Option<Box<dyn FnOnce()>>) {
        let (view, photo) = (self.pdf(), self.photo());
        if view.is_none() && photo.is_none() {
            return;
        }
        let dialog = gtk::FileDialog::new();
        dialog.set_title(tr("Save as…"));
        if let Some(path) = self.current_path() {
            let mut name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if photo.is_some() && !Photo::can_write(&path) {
                name = format!(
                    "{}.png",
                    path.file_stem()
                        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
                );
            }
            dialog.set_initial_name(Some(&name));
            if let Some(folder) = path.parent() {
                dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
            }
        }
        let then = RefCell::new(then);
        let weak = self.weak();
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let (Some(this), Ok(file)) = (weak.upgrade(), result) else {
                return;
            };
            let Some(dest) = file.path() else { return };
            let written = match (&view, &photo) {
                (Some(view), _) => view.save_to(&dest).inspect(|_| view.forget_changes()),
                (_, Some(photo)) => photo.save_to(&dest),
                _ => return,
            };
            match written {
                Ok(()) => match then.borrow_mut().take() {
                    Some(then) => then(),
                    // What was changed is in the new file; the window moves to it.
                    None => this.open_paths(&[dest]),
                },
                Err(reason) => this.notice(tr("Can't save this file"), &reason),
            }
        });
    }

    /// Runs `then` at once, or once the person has said what to do about marks that are not
    /// saved: save them, throw them away, or stay.
    fn confirm(self: &Rc<Self>, then: impl FnOnce(&Rc<Self>) + 'static) {
        if !self.modified() {
            then(self);
            return;
        }
        let name = self
            .current_path()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let then: Then = RefCell::new(Some(Box::new(then)));
        let weak = self.weak();
        nodalix_ui::ask_unsaved(
            &self.window,
            tr,
            &name,
            tr("Your changes will be lost if you leave without saving."),
            move |answer| {
                let Some(this) = weak.upgrade() else { return };
                let Some(then) = then.borrow_mut().take() else {
                    return;
                };
                match answer {
                    nodalix_ui::Unsaved::Discard => {
                        if let Some(view) = this.pdf() {
                            view.forget_changes();
                        }
                        if let Some(photo) = this.photo() {
                            photo.forget_changes();
                        }
                        then(&this);
                    }
                    nodalix_ui::Unsaved::Save => {
                        let again = this.clone();
                        this.save(Some(Box::new(move || then(&again))));
                    }
                    nodalix_ui::Unsaved::Cancel => {}
                }
            },
        );
    }

    fn close_now(&self) {
        self.closing.set(true);
        self.window.close();
    }

    fn notice(&self, heading: &'static str, body: &str) {
        nodalix_ui::notice(&self.window, tr, heading, body);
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

/// Whether a file is a picture, going by its name.
fn is_picture(path: &Path) -> bool {
    let (mime, _) = gio::content_type_guess(Some(path), None::<&[u8]>);
    classify(&mime, false) == Kind::Image
}

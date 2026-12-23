//! Cutting a piece out of a video: two handles under the player, and a copy saved with `ffmpeg`
//! (the cut itself is in `vista-core`). The video it is cut from is never changed.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use vista_core::trim::{self, Cut, Method, TrimError};

use crate::i18n::tr;

#[derive(Clone, Copy, PartialEq)]
enum Handle {
    Start,
    End,
}

pub struct TrimBar {
    pub widget: gtk::Revealer,
    video: gtk::Video,
    file: PathBuf,
    start: gtk::Scale,
    end: gtk::Scale,
    start_time: gtk::Label,
    end_time: gtk::Label,
    kept: gtk::Label,
    status: gtk::Label,
    save: gtk::Button,
    /// Whether to encode the video again, to begin exactly where the handle is.
    exact: gtk::CheckButton,
    /// The length the handles were last fitted to.
    fitted: Cell<f64>,
    /// Set while the program moves a handle, so that it is not taken for a hand moving it.
    moving: Cell<bool>,
}

impl TrimBar {
    pub fn new(video: &gtk::Video, file: &Path) -> Rc<Self> {
        let scale = || {
            let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.1);
            scale.set_draw_value(false);
            scale.set_hexpand(true);
            scale
        };
        let time = || {
            let label = gtk::Label::new(Some("0:00.0"));
            label.add_css_class("numeric");
            label.set_width_chars(8);
            label.set_xalign(1.0);
            label
        };
        let this = Rc::new(Self {
            widget: gtk::Revealer::new(),
            video: video.clone(),
            file: file.to_path_buf(),
            start: scale(),
            end: scale(),
            start_time: time(),
            end_time: time(),
            kept: gtk::Label::new(None),
            status: gtk::Label::new(None),
            save: gtk::Button::with_label(tr("Save trimmed copy…")),
            exact: gtk::CheckButton::with_label(tr("Exact cut (slower)")),
            fitted: Cell::new(0.0),
            moving: Cell::new(false),
        });
        this.build();
        this
    }

    fn build(self: &Rc<Self>) {
        let grid = gtk::Grid::new();
        grid.set_row_spacing(6);
        grid.set_column_spacing(10);
        for (row, (name, scale, time, handle)) in [
            (tr("Start"), &self.start, &self.start_time, Handle::Start),
            (tr("End"), &self.end, &self.end_time, Handle::End),
        ]
        .into_iter()
        .enumerate()
        {
            let row = row as i32;
            let label = gtk::Label::new(Some(name));
            label.set_xalign(0.0);
            let here = gtk::Button::from_icon_name("go-jump-symbolic");
            here.set_tooltip_text(Some(tr("Use the time being shown")));
            here.add_css_class("flat");
            let weak = Rc::downgrade(self);
            here.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    let now = this.stream_time();
                    this.scale(handle).set_value(now);
                }
            });
            let weak = Rc::downgrade(self);
            scale.connect_value_changed(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.moved(handle);
                }
            });
            grid.attach(&label, 0, row, 1, 1);
            grid.attach(scale, 1, row, 1, 1);
            grid.attach(time, 2, row, 1, 1);
            grid.attach(&here, 3, row, 1, 1);
        }

        self.kept.add_css_class("caption");
        self.status.add_css_class("caption");
        self.status.set_hexpand(true);
        self.status.set_xalign(0.0);
        self.status.set_wrap(true);
        self.save.add_css_class("suggested-action");
        self.exact.set_tooltip_text(Some(tr(
            "Without it, the video is copied as it is, so it begins on the nearest key frame before the start.",
        )));
        let weak = Rc::downgrade(self);
        self.save.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.ask_where();
            }
        });
        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        foot.append(&self.kept);
        foot.append(&self.status);
        foot.append(&self.exact);
        foot.append(&self.save);

        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        column.set_margin_top(10);
        column.set_margin_bottom(10);
        column.set_margin_start(16);
        column.set_margin_end(16);
        column.append(&grid);
        column.append(&foot);
        self.widget.set_child(Some(&column));
        self.widget
            .set_transition_type(gtk::RevealerTransitionType::SlideUp);
        self.widget.add_css_class("vista-photo-bar");

        if let Some(stream) = self.video.media_stream() {
            let weak = Rc::downgrade(self);
            stream.connect_duration_notify(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.fit();
                }
            });
        }
    }

    fn scale(&self, handle: Handle) -> &gtk::Scale {
        match handle {
            Handle::Start => &self.start,
            Handle::End => &self.end,
        }
    }

    /// How long the video is, in seconds (0 until the player knows).
    fn duration(&self) -> f64 {
        self.video
            .media_stream()
            .map_or(0.0, |s| s.duration() as f64 / 1e6)
    }

    fn stream_time(&self) -> f64 {
        self.video
            .media_stream()
            .map_or(0.0, |s| s.timestamp() as f64 / 1e6)
    }

    /// Shows or hides the handles; showing them pauses the video, to cut where it stands.
    pub fn set_open(self: &Rc<Self>, open: bool) {
        if open {
            if let Some(stream) = self.video.media_stream() {
                stream.pause();
            }
            self.fit();
        }
        self.widget.set_reveal_child(open);
    }

    /// Makes the handles span the whole video, once its length is known.
    fn fit(&self) {
        let duration = self.duration();
        if duration <= 0.0 || (duration - self.fitted.get()).abs() < 1e-6 {
            return;
        }
        self.fitted.set(duration);
        self.moving.set(true);
        for scale in [&self.start, &self.end] {
            scale.set_range(0.0, duration);
        }
        self.start.set_value(0.0);
        self.end.set_value(duration);
        self.moving.set(false);
        self.show_times();
    }

    fn moved(&self, handle: Handle) {
        if self.moving.get() {
            return;
        }
        let duration = self.duration();
        let (start, end) = (self.start.value(), self.end.value());
        // The handles never cross: the one not held is pushed along.
        self.moving.set(true);
        match handle {
            Handle::Start if start > end - trim::SHORTEST => {
                self.end.set_value((start + trim::SHORTEST).min(duration));
                self.start.set_value(self.end.value() - trim::SHORTEST);
            }
            Handle::End if end < start + trim::SHORTEST => {
                self.start.set_value((end - trim::SHORTEST).max(0.0));
                self.end.set_value(self.start.value() + trim::SHORTEST);
            }
            _ => {}
        }
        self.moving.set(false);
        // Show the frame under the handle that moved.
        if let Some(stream) = self.video.media_stream() {
            if stream.is_seekable() {
                stream.seek((self.scale(handle).value() * 1e6) as i64);
            }
        }
        self.status.set_text("");
        self.show_times();
    }

    fn show_times(&self) {
        let (start, end) = (self.start.value(), self.end.value());
        self.start_time.set_text(&trim::clock(start));
        self.end_time.set_text(&trim::clock(end));
        self.kept
            .set_text(&format!("{} {}", tr("Keeps"), trim::clock(end - start)));
    }

    fn cut(&self) -> Option<Cut> {
        Cut::new(self.start.value(), self.end.value(), self.duration())
    }

    fn ask_where(self: &Rc<Self>) {
        let Some(cut) = self.cut() else { return };
        if cut.is_all_of(self.duration()) {
            self.status
                .set_text(tr("Move the handles to choose what to keep."));
            return;
        }
        let dialog = gtk::FileDialog::new();
        dialog.set_title(tr("Save trimmed copy…"));
        dialog.set_initial_name(Some(&trim::suggested_name(&self.file)));
        if let Some(folder) = self.file.parent() {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let window = self.widget.root().and_downcast::<gtk::Window>();
        let weak = Rc::downgrade(self);
        dialog.save(window.as_ref(), gio::Cancellable::NONE, move |result| {
            let (Some(this), Ok(file)) = (weak.upgrade(), result) else {
                return;
            };
            if let Some(path) = file.path() {
                this.write(path, cut);
            }
        });
    }

    /// Makes the copy off the main thread and says how it went.
    fn write(self: &Rc<Self>, output: PathBuf, cut: Cut) {
        let method = if self.exact.is_active() {
            Method::Exact
        } else {
            Method::Copy
        };
        self.save.set_sensitive(false);
        self.status.set_text(tr("Saving…"));
        let (this, input) = (self.clone(), self.file.clone());
        glib::spawn_future_local(async move {
            let name = output
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let made = gio::spawn_blocking(move || trim::run(&input, &output, &cut, method)).await;
            this.save.set_sensitive(true);
            let said = match made {
                Ok(Ok(())) => format!("{} “{name}”", tr("Saved")),
                Ok(Err(TrimError::NoFfmpeg)) => {
                    tr("Trimming needs ffmpeg, which is not installed.").to_string()
                }
                Ok(Err(TrimError::SameFile)) => {
                    tr("Choose another name: a copy can't replace the original.").to_string()
                }
                Ok(Err(TrimError::Failed(why))) => {
                    format!("{}: {why}", tr("The video could not be trimmed"))
                }
                Err(_) => tr("The video could not be trimmed").to_string(),
            };
            this.status.set_text(&said);
        });
    }
}

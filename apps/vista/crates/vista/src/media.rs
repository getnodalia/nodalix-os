//! Video and audio.

use std::path::Path;
use std::rc::Rc;

use ndl::gtk::{self, gio, prelude::*};
use nodalia_gtk as ndl;
use vista_core::trim;

use crate::trim_bar::TrimBar;

pub struct Player {
    pub widget: gtk::Widget,
    video: Option<gtk::Video>,
    media: Option<gtk::MediaFile>,
    /// The handles for cutting a piece out, where `ffmpeg` is there to cut it.
    trim: Option<Rc<TrimBar>>,
}

impl Player {
    /// A video. `path` is where it is on disk, which is what cutting needs.
    pub fn video(file: &gio::File, path: Option<&Path>) -> Self {
        let video = gtk::Video::new();
        video.set_autoplay(true);
        video.set_loop(false);
        video.set_file(Some(file));
        video.set_hexpand(true);
        video.set_vexpand(true);
        video.add_css_class("vista-stage");
        let trim = path
            .filter(|_| trim::ffmpeg_installed())
            .map(|path| TrimBar::new(&video, path));
        let widget: gtk::Widget = match &trim {
            Some(bar) => {
                let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
                column.append(&video);
                column.append(&bar.widget);
                column.upcast()
            }
            None => video.clone().upcast(),
        };
        Self {
            widget,
            video: Some(video),
            media: None,
            trim,
        }
    }

    /// A sound: a big icon, the name, and the player's controls.
    pub fn audio(file: &gio::File, name: &str) -> Self {
        let media = gtk::MediaFile::for_file(file);
        media.set_loop(false);
        media.play();
        let controls = gtk::MediaControls::new(Some(&media));
        controls.set_margin_start(24);
        controls.set_margin_end(24);
        controls.set_margin_bottom(24);
        let status = ndl::StatusPage::builder()
            .icon_name("audio-x-generic-symbolic")
            .title(name)
            .build();
        status.set_vexpand(true);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.add_css_class("vista-stage");
        column.append(&status);
        column.append(&controls);
        Self {
            widget: column.upcast(),
            video: None,
            media: Some(media),
            trim: None,
        }
    }

    /// How long what is playing lasts, once the player knows.
    pub fn seconds(&self) -> Option<i64> {
        let stream = match (&self.video, &self.media) {
            (Some(video), _) => video.media_stream()?,
            (None, Some(media)) => media.clone().upcast(),
            (None, None) => return None,
        };
        let micros = stream.duration();
        (micros > 0).then_some(micros / 1_000_000)
    }

    /// Whether a piece can be cut out of what is playing.
    pub fn can_trim(&self) -> bool {
        self.trim.is_some()
    }

    /// Shows or hides the handles for cutting.
    pub fn set_trimming(&self, on: bool) {
        if let Some(bar) = &self.trim {
            bar.set_open(on);
        }
    }

    /// Stops the sound and lets go of the file, so a closed preview is silent.
    pub fn stop(&self) {
        if let Some(video) = &self.video {
            if let Some(stream) = video.media_stream() {
                stream.pause();
            }
            video.set_file(None::<&gio::File>);
        }
        if let Some(media) = &self.media {
            media.pause();
            media.clear();
        }
    }
}

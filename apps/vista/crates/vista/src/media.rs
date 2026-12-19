//! Video and audio.

use ndl::gtk::{self, gio, prelude::*};
use nodalia_gtk as ndl;

pub struct Player {
    pub widget: gtk::Widget,
    video: Option<gtk::Video>,
    media: Option<gtk::MediaFile>,
}

impl Player {
    pub fn video(file: &gio::File) -> Self {
        let video = gtk::Video::new();
        video.set_autoplay(true);
        video.set_loop(false);
        video.set_file(Some(file));
        video.set_hexpand(true);
        video.set_vexpand(true);
        video.add_css_class("vista-stage");
        Self {
            widget: video.clone().upcast(),
            video: Some(video),
            media: None,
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

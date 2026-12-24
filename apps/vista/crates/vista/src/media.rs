//! Video and audio, played by GStreamer: its frames are handed to the window, which draws them
//! with the controls under them, and the handles for cutting a piece out.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gio::prelude::FileExt;
use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gstreamer_video::prelude::VideoFrameExt;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, pos2, vec2, Color32, CornerRadius, Rect, Sense, Ui};
use nodalix_nui::widgets;
use vista_core::info::duration as clock;
use vista_core::trim::{self, Cut};

use crate::i18n::tr;
use crate::photo::choice;

/// The most pixels of a frame that are drawn: what an 8K video has.
const MAX_FRAME: usize = 7680 * 4320;

struct Frame {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

/// The handles for cutting a piece out.
#[derive(Default)]
pub struct Trim {
    pub open: bool,
    pub start: f64,
    pub end: f64,
    /// The length the handles were last fitted to.
    fitted: f64,
    /// Whether to encode the video again, to begin exactly where the handle is.
    pub exact: bool,
    pub saving: bool,
    pub status: String,
}

impl Trim {
    /// Makes the handles span the whole video, once its length is known.
    fn fit(&mut self, duration: f64) {
        if duration > 0.0 && (duration - self.fitted).abs() > 1e-6 {
            self.fitted = duration;
            self.start = 0.0;
            self.end = duration;
        }
    }

    /// The handles never cross: the one not held is pushed along.
    fn keep_apart(&mut self, start_moved: bool) {
        let duration = self.fitted;
        if start_moved && self.start > self.end - trim::SHORTEST {
            self.end = (self.start + trim::SHORTEST).min(duration);
            self.start = self.end - trim::SHORTEST;
        } else if !start_moved && self.end < self.start + trim::SHORTEST {
            self.start = (self.end - trim::SHORTEST).max(0.0);
            self.end = self.start + trim::SHORTEST;
        }
    }

    /// The piece chosen, or `None` when it is all of it.
    pub fn cut(&self) -> Option<Cut> {
        Cut::new(self.start, self.end, self.fitted).filter(|c| !c.is_all_of(self.fitted))
    }
}

pub struct Player {
    pipeline: gst::Element,
    video: bool,
    latest: Arc<Mutex<Option<Frame>>>,
    texture: Option<ui::TextureHandle>,
    playing: bool,
    ended: bool,
    failed: bool,
    volume: f64,
    muted: bool,
    pub trim: Option<Trim>,
}

fn frame(sample: &gst::Sample) -> Option<Frame> {
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let buffer = sample.buffer()?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info).ok()?;
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    if width == 0 || height == 0 || width.checked_mul(height)? > MAX_FRAME {
        return None;
    }
    let stride = usize::try_from(*frame.plane_stride().first()?).ok()?;
    let data = frame.plane_data(0).ok()?;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        rgba.extend_from_slice(data.get(row * stride..row * stride + width * 4)?);
    }
    Some(Frame {
        width,
        height,
        rgba,
    })
}

/// A sink that keeps only the newest frame and wakes the window to draw it.
fn frames(latest: &Arc<Mutex<Option<Frame>>>, ctx: &ui::Context) -> gst_app::AppSink {
    let caps = gst::Caps::builder("video/x-raw")
        .field("format", "RGBA")
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build();
    let sink = gst_app::AppSink::builder()
        .caps(&caps)
        .max_buffers(1)
        .drop(true)
        .build();
    let take = {
        let (latest, ctx) = (latest.clone(), ctx.clone());
        move |sample: Result<gst::Sample, gst::glib::BoolError>| {
            let sample = sample.map_err(|_| gst::FlowError::Eos)?;
            if let (Some(frame), Ok(mut slot)) = (frame(&sample), latest.lock()) {
                *slot = Some(frame);
                ctx.request_repaint();
            }
            Ok(gst::FlowSuccess::Ok)
        }
    };
    let preroll = take.clone();
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| take(sink.pull_sample()))
            .new_preroll(move |sink| preroll(sink.pull_preroll()))
            .build(),
    );
    sink
}

impl Player {
    /// Plays `path` at once. With `silent` nothing is heard, for tests.
    pub fn new(ctx: &ui::Context, path: &Path, video: bool, silent: bool) -> Result<Self, String> {
        gst::init().map_err(|e| e.to_string())?;
        let uri = gio::File::for_path(path).uri();
        let pipeline = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .build()
            .map_err(|e| e.to_string())?;
        let latest = Arc::new(Mutex::new(None));
        let nowhere = || {
            gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .build()
                .map_err(|e| e.to_string())
        };
        if video {
            pipeline.set_property("video-sink", frames(&latest, ctx));
        } else {
            // The cover of a song is not a video to show.
            pipeline.set_property("video-sink", nowhere()?);
        }
        if silent {
            pipeline.set_property("audio-sink", nowhere()?);
        }
        let playing = pipeline.set_state(gst::State::Playing).is_ok();
        let trim = (video && trim::ffmpeg_installed()).then(Trim::default);
        Ok(Self {
            pipeline,
            video,
            latest,
            texture: None,
            playing,
            ended: false,
            failed: false,
            volume: 1.0,
            muted: false,
            trim,
        })
    }

    /// Takes in what GStreamer has to say: the end, or that it cannot play this.
    fn listen(&mut self) {
        let Some(bus) = self.pipeline.bus() else {
            return;
        };
        while let Some(message) = bus.pop() {
            match message.view() {
                gst::MessageView::Eos(_) => {
                    self.ended = true;
                    self.pause();
                }
                gst::MessageView::Error(_) => {
                    self.failed = true;
                    self.playing = false;
                }
                _ => {}
            }
        }
    }

    #[cfg(test)]
    pub fn failed(&self) -> bool {
        self.failed
    }

    #[cfg(test)]
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn play(&mut self) {
        if self.ended {
            self.seek(0.0);
            self.ended = false;
        }
        self.playing = self.pipeline.set_state(gst::State::Playing).is_ok();
    }

    pub fn pause(&mut self) {
        if self.pipeline.set_state(gst::State::Paused).is_ok() {
            self.playing = false;
        }
    }

    /// Where it is, in seconds.
    fn position(&self) -> f64 {
        self.pipeline
            .query_position::<gst::ClockTime>()
            .map_or(0.0, |t| t.nseconds() as f64 / 1e9)
    }

    /// How long it lasts, in seconds (0 until the player knows).
    pub fn duration(&self) -> f64 {
        self.pipeline
            .query_duration::<gst::ClockTime>()
            .map_or(0.0, |t| t.nseconds() as f64 / 1e9)
    }

    pub fn seek(&mut self, seconds: f64) {
        let at = gst::ClockTime::from_nseconds((seconds.max(0.0) * 1e9) as u64);
        let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
        if self.pipeline.seek_simple(flags, at).is_ok() {
            self.ended = false;
        }
    }

    /// Shows or hides the handles; showing them pauses the video, to cut where it stands.
    pub fn set_trimming(&mut self, on: bool) {
        if on {
            self.pause();
        }
        if let Some(trim) = &mut self.trim {
            trim.open = on;
        }
    }

    /// Draws the player. `true` when a trimmed copy was asked for.
    pub fn show(&mut self, ui: &mut Ui, look: &Look, name: &str) -> bool {
        self.listen();
        if let Some(frame) = self.latest.lock().ok().and_then(|mut f| f.take()) {
            let image =
                ui::ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
            match &mut self.texture {
                Some(texture) => texture.set(image, ui::TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ui.ctx().load_texture(
                        "vista-video",
                        image,
                        ui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
        let full = ui.available_rect_before_wrap();
        let foot = if self.trim.as_ref().is_some_and(|t| t.open) {
            190.0
        } else {
            60.0
        };
        let stage = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - foot));
        self.stage(ui, look, stage, name);
        let mut under = ui.new_child(
            ui::UiBuilder::new()
                .id_salt("vista-controls")
                .max_rect(Rect::from_min_max(
                    pos2(full.left(), stage.bottom()),
                    full.max,
                ))
                .layout(ui::Layout::top_down(ui::Align::Min)),
        );
        self.controls(&mut under, look);
        let save = self.trim_bar(&mut under, look);
        if self.playing {
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
        save
    }

    fn stage(&mut self, ui: &mut Ui, look: &Look, stage: Rect, name: &str) {
        let response = ui.allocate_rect(stage, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| ui::WidgetInfo::labeled(ui::Role::Image, enabled, name));
        if response.clicked() {
            if self.playing {
                self.pause();
            } else {
                self.play();
            }
        }
        if self.failed {
            widgets::empty(ui, look, stage, "error", tr("Can't play this file"));
            return;
        }
        if !self.video {
            widgets::empty(ui, look, stage, "music", name);
            return;
        }
        ui.painter()
            .rect_filled(stage, CornerRadius::ZERO, Color32::BLACK);
        if let Some(texture) = &self.texture {
            let size = texture.size_vec2();
            let scale = (stage.width() / size.x).min(stage.height() / size.y);
            ui.painter().image(
                texture.id(),
                Rect::from_center_size(stage.center(), size * scale),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }

    fn controls(&mut self, ui: &mut Ui, look: &Look) {
        let (at, length) = (self.position(), self.duration());
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let (icon, label) = if self.playing {
                ("pause", tr("Pause"))
            } else {
                ("play", tr("Play"))
            };
            if widgets::icon_button(ui, look, icon, label).clicked() {
                if self.playing {
                    self.pause();
                } else {
                    self.play();
                }
            }
            ui.label(ui::RichText::new(clock(at as i64)).color(look.quiet()));
            let room = (ui.available_width() - 190.0).max(60.0);
            ui.spacing_mut().slider_width = room;
            let mut spot = at;
            let slider = ui.add_enabled(
                length > 0.0,
                ui::Slider::new(&mut spot, 0.0..=length.max(0.001)).show_value(false),
            );
            let enabled = slider.enabled();
            slider.widget_info(|| ui::WidgetInfo::slider(enabled, spot, tr("Position")));
            if slider.changed() {
                self.seek(spot);
            }
            ui.label(ui::RichText::new(clock(length as i64)).color(look.quiet()));
            let (icon, label) = if self.muted {
                ("mute", tr("Turn the sound on"))
            } else {
                ("volume", tr("Mute"))
            };
            if widgets::icon_button(ui, look, icon, label).clicked() {
                self.muted = !self.muted;
                self.pipeline.set_property("mute", self.muted);
            }
            ui.spacing_mut().slider_width = 70.0;
            let slider = ui.add(ui::Slider::new(&mut self.volume, 0.0..=1.0).show_value(false));
            let (enabled, volume) = (slider.enabled(), self.volume);
            slider.widget_info(|| ui::WidgetInfo::slider(enabled, volume, tr("Volume")));
            if slider.changed() {
                self.pipeline.set_property("volume", self.volume);
            }
        });
    }

    fn trim_bar(&mut self, ui: &mut Ui, look: &Look) -> bool {
        let (now, length) = (self.position(), self.duration());
        let mut seek = None;
        let mut save = false;
        let Some(trim) = self.trim.as_mut().filter(|t| t.open) else {
            return false;
        };
        trim.fit(length);
        ui.add_space(6.0);
        for start in [true, false] {
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                let label = tr(if start { "Start" } else { "End" });
                ui.add_sized(vec2(50.0, 20.0), ui::Label::new(label));
                ui.spacing_mut().slider_width = (ui.available_width() - 140.0).max(60.0);
                let value = if start {
                    &mut trim.start
                } else {
                    &mut trim.end
                };
                let slider =
                    ui.add(ui::Slider::new(value, 0.0..=length.max(0.001)).show_value(false));
                let (enabled, shown) = (slider.enabled(), *value);
                slider.widget_info(|| ui::WidgetInfo::slider(enabled, shown, label));
                let mut moved = slider.changed();
                ui.label(trim::clock(*value));
                if widgets::icon_button(ui, look, "clock", tr("Use the time being shown")).clicked()
                {
                    *value = now;
                    moved = true;
                }
                if moved {
                    trim.keep_apart(start);
                    // Show the frame under the handle that moved.
                    seek = Some(if start { trim.start } else { trim.end });
                    trim.status.clear();
                }
            });
        }
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.label(format!(
                "{} {}",
                tr("Keeps"),
                trim::clock(trim.end - trim.start)
            ));
            ui.add_space(8.0);
            ui.label(ui::RichText::new(&trim.status).color(look.quiet()));
            ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                ui.add_space(16.0);
                ui.add_enabled_ui(!trim.saving, |ui| {
                    if choice(ui, look, tr("Save trimmed copy…"), true).clicked() {
                        if trim.cut().is_some() {
                            save = true;
                        } else {
                            trim.status =
                                tr("Move the handles to choose what to keep.").to_string();
                        }
                    }
                });
                ui.checkbox(&mut trim.exact, tr("Exact cut (slower)"))
                    .on_hover_text(tr(
                        "Without it, the video is copied as it is, so it begins on the nearest key frame before the start.",
                    ));
            });
        });
        if let Some(at) = seek {
            self.seek(at);
        }
        save
    }
}

impl Drop for Player {
    /// A closed preview is silent.
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trim() -> Trim {
        let mut trim = Trim::default();
        trim.fit(10.0);
        trim
    }

    #[test]
    fn the_handles_span_the_video_and_never_cross() {
        let mut trim = trim();
        assert_eq!((trim.start, trim.end), (0.0, 10.0));
        assert!(trim.cut().is_none(), "all of it is not a cut");
        trim.end = 4.0;
        trim.keep_apart(false);
        assert!(trim.cut().is_some());
        trim.start = 8.0;
        trim.keep_apart(true);
        assert!(trim.start < trim.end);
        trim.end = 0.0;
        trim.keep_apart(false);
        assert!(trim.start >= 0.0 && trim.start < trim.end);
        // The same length again leaves the handles where they are.
        trim.fit(10.0);
        assert!(trim.end < 10.0);
    }
}

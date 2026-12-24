//! Mounted file systems.

use std::sync::mpsc;

use monitor_core::format_bytes;
use monitor_core::fs::{self, Kind, Mount};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Context, CornerRadius, Rect, Sense, Ui, WidgetInfo,
};
use nodalix_nui::widgets;

use crate::i18n::tr;

/// The mounts last read, and the read under way.
#[derive(Default)]
pub struct Disks {
    pub mounts: Option<Vec<Mount>>,
    /// A hung network mount can make `statvfs` wait for good, so reads run on a thread of their
    /// own, one at a time, and the window never waits for them.
    reading: Option<mpsc::Receiver<Vec<Mount>>>,
}

impl Disks {
    /// Reads the mounts again, unless a read is still under way.
    pub fn read(&mut self, ctx: &Context) {
        if self.reading.is_some() {
            return;
        }
        let (tell, heard) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if tell.send(fs::read()).is_ok() {
                ctx.request_repaint();
            }
        });
        self.reading = Some(heard);
    }

    /// Takes the read that has finished, if one has.
    pub fn take(&mut self) {
        let Some(reading) = &self.reading else { return };
        match reading.try_recv() {
            Ok(mounts) => {
                self.mounts = Some(mounts);
                self.reading = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => self.reading = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    pub fn show(&self, ui: &mut Ui, look: &Look) {
        // Before the first read there is nothing to say.
        let Some(mounts) = &self.mounts else { return };
        ui.spacing_mut().item_spacing.y = 2.0;
        if mounts.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    ui::RichText::new(tr("No mounted file systems"))
                        .font(look.regular(13.5))
                        .color(look.quiet()),
                );
            });
        }
        for (at, mount) in mounts.iter().enumerate() {
            row(ui, look, mount, at == 0, at + 1 == mounts.len());
        }
    }
}

fn usage(mount: &Mount) -> String {
    let used = format_bytes(mount.used());
    if mount.has_size() {
        format!(
            "{} {used} · {} {}",
            tr("Used"),
            tr("Free"),
            format_bytes(mount.free)
        )
    } else {
        // No limit is known: say what is used.
        format!("{} {used} · {}", tr("Used"), tr("No size limit"))
    }
}

fn row(ui: &mut Ui, look: &Look, mount: &Mount, first: bool, last: bool) {
    let height = look.size(62.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let corner = |on: bool| if on { 12 } else { 4 };
    ui.painter().rect_filled(
        rect,
        CornerRadius {
            nw: corner(first),
            ne: corner(first),
            sw: corner(last),
            se: corner(last),
        },
        look.color(look.palette.surface_panel),
    );
    let glyph = Rect::from_center_size(pos2(rect.left() + 28.0, rect.center().y), vec2(22.0, 22.0));
    let icon = match mount.kind() {
        Kind::Disk => "drive",
        Kind::Removable => "disc",
        Kind::Network => "network",
    };
    widgets::icon(ui, glyph, icon, look.quiet());

    let detail = usage(mount);
    let line = |text: &str, font, ink, width: f32| {
        let mut job = ui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
        job.wrap = ui::text::TextWrapping::truncate_at_width(width.max(20.0));
        ui.painter().layout_job(job)
    };
    let used = line(
        &detail,
        look.regular(12.5),
        look.quiet(),
        rect.width() * 0.45,
    );
    let bar_width = if mount.has_size() { 172.0 } else { 0.0 };
    let right = used.size().x + bar_width + 16.0;
    let left = rect.left() + 56.0;
    let room = rect.right() - right - 16.0 - left;
    let title = line(&mount.mount_point, look.medium(13.5), look.ink(), room);
    let subtitle = line(
        &format!("{} · {}", mount.device, mount.fs_type),
        look.regular(12.0),
        look.faint(),
        room,
    );
    let top = rect.center().y - (title.size().y + subtitle.size().y) / 2.0;
    let under = top + title.size().y;
    ui.painter().galley(pos2(left, top), title, look.ink());
    ui.painter()
        .galley(pos2(left, under), subtitle, look.faint());

    let text_right = rect.right() - 16.0 - bar_width;
    let at = Align2::RIGHT_CENTER.anchor_size(pos2(text_right, rect.center().y), used.size());
    ui.painter().galley(at.min, used, look.quiet());
    if mount.has_size() {
        let track = Rect::from_min_max(
            pos2(rect.right() - 16.0 - 160.0, rect.center().y - 3.0),
            pos2(rect.right() - 16.0, rect.center().y + 3.0),
        );
        ui.painter().rect_filled(
            track,
            CornerRadius::same(3),
            look.color(look.palette.control_bg_pressed),
        );
        let width = track.width() * mount.fraction().clamp(0.0, 1.0) as f32;
        if width > 0.0 {
            ui.painter().rect_filled(
                Rect::from_min_size(track.min, vec2(width.max(6.0), 6.0)),
                CornerRadius::same(3),
                look.color(look.palette.accent_default),
            );
        }
    }
    let label = format!(
        "{}, {} · {}, {detail}",
        mount.mount_point, mount.device, mount.fs_type
    );
    response.widget_info(|| WidgetInfo::labeled(ui::Role::Label, true, label.as_str()));
}

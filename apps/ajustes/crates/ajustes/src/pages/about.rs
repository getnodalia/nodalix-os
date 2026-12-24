//! About: the system's identity and hardware.

use ajustes_core::sysinfo;
use monitor_core::format_bytes;
use nodalix_nui::ui::{self, vec2, Sense, Ui};
use nodalix_nui::widgets;

use crate::app::{Cx, Page};
use crate::i18n::tr;
use crate::kit;

const LOGO: &str = "/usr/share/pixmaps/nodalix-logo.png";

pub struct About {
    info: sysinfo::Info,
    logo: bool,
}

impl About {
    pub fn new() -> Self {
        Self {
            info: sysinfo::read(),
            logo: std::path::Path::new(LOGO).is_file(),
        }
    }
}

impl Page for About {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let info = &self.info;
        ui.vertical_centered(|ui| {
            let side = if self.logo { 96.0 } else { 64.0 };
            let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            if !(self.logo && cx.parts.icons.paint(ui, rect, LOGO)) {
                widgets::icon(ui, rect, "info", look.quiet());
            }
            ui.label(
                ui::RichText::new(&info.os_name)
                    .font(look.strong(22.0))
                    .color(look.ink()),
            );
        });
        let unknown = tr("Unknown");
        let or_unknown = |v: &Option<String>| v.clone().unwrap_or_else(|| unknown.to_string());
        let hostname = if info.hostname.is_empty() {
            unknown.to_string()
        } else {
            info.hostname.clone()
        };
        let size = |v: Option<u64>| v.map_or(unknown.to_string(), format_bytes);
        kit::group(ui, look, tr("Device"), "", |rows| {
            for (title, value) in [
                (tr("Device name"), hostname),
                (tr("Version"), or_unknown(&info.nodalix_version)),
                (tr("Kernel"), format!("Linux {}", info.kernel)),
                (tr("Architecture"), info.arch.clone()),
                (tr("Processor"), or_unknown(&info.cpu)),
                (tr("Memory"), size(info.memory)),
                (tr("Disk"), size(info.disk)),
            ] {
                // The value is something to copy.
                rows.row("", title, "", |ui| kit::value(ui, look, &value));
            }
        });
    }
}

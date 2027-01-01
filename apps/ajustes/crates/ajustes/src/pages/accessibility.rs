//! Accessibility: seeing, hearing, typing and pointing.

use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::gs::{self, i, Gs};
use crate::i18n::tr;

const CURSOR_SIZE: [(&str, gs::Val); 6] = [
    i("Small", 24),
    i("Default", 28),
    i("Medium", 32),
    i("Large", 48),
    i("Larger", 64),
    i("Largest", 96),
];

pub struct Accessibility {
    contrast: Option<Gs>,
    interface: Option<Gs>,
    apps: Option<Gs>,
    wm: Option<Gs>,
    sound: Option<Gs>,
    keyboard: Option<Gs>,
    mouse: Option<Gs>,
}

impl Accessibility {
    pub fn new() -> Self {
        Self {
            contrast: gs::open("org.gnome.desktop.a11y.interface"),
            interface: gs::open("org.gnome.desktop.interface"),
            apps: gs::open("org.gnome.desktop.a11y.applications"),
            wm: gs::open("org.gnome.desktop.wm.preferences"),
            sound: gs::open("org.gnome.desktop.sound"),
            keyboard: gs::open("org.gnome.desktop.a11y.keyboard"),
            mouse: gs::open("org.gnome.desktop.a11y.mouse"),
        }
    }
}

impl Page for Accessibility {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let seeing = gs::group(
            ui,
            look,
            tr("Seeing"),
            vec![
                self.contrast
                    .as_ref()
                    .and_then(|g| g.switch("high-contrast", tr("High contrast"), "")),
                self.contrast.as_ref().and_then(|g| {
                    g.switch(
                        "show-status-shapes",
                        tr("Show shapes on switches"),
                        tr("Add an on/off mark to switches"),
                    )
                }),
                self.interface
                    .as_ref()
                    .and_then(|g| g.choice("cursor-size", tr("Cursor size"), &CURSOR_SIZE)),
                self.interface
                    .as_ref()
                    .and_then(|g| g.switch("cursor-blink", tr("Blinking text cursor"), "")),
                self.apps
                    .as_ref()
                    .and_then(|g| g.switch("screen-reader-enabled", tr("Screen reader"), "")),
                self.apps
                    .as_ref()
                    .and_then(|g| g.switch("screen-magnifier-enabled", tr("Zoom"), "")),
            ],
        );
        let hearing = gs::group(
            ui,
            look,
            tr("Hearing"),
            vec![
                self.wm.as_ref().and_then(|g| {
                    g.switch(
                        "visual-bell",
                        tr("Visual alerts"),
                        tr("Flash the window or the screen for an alert sound"),
                    )
                }),
                self.sound.as_ref().and_then(|g| {
                    g.switch(
                        "allow-volume-above-100-percent",
                        tr("Over-amplification"),
                        tr("Allow a volume above 100%"),
                    )
                }),
            ],
        );
        let typing = gs::group(
            ui,
            look,
            tr("Typing"),
            vec![
                self.apps
                    .as_ref()
                    .and_then(|g| g.switch("screen-keyboard-enabled", tr("Screen keyboard"), "")),
                self.keyboard.as_ref().and_then(|g| {
                    g.switch(
                        "stickykeys-enable",
                        tr("Sticky keys"),
                        tr("Type shortcuts one key at a time"),
                    )
                }),
                self.keyboard.as_ref().and_then(|g| {
                    g.switch(
                        "slowkeys-enable",
                        tr("Slow keys"),
                        tr("Ignore keys that are pressed only briefly"),
                    )
                }),
                self.keyboard.as_ref().and_then(|g| {
                    g.spin(
                        "slowkeys-delay",
                        tr("Slow keys delay (ms)"),
                        (0.0, 3000.0, 50.0),
                    )
                }),
                self.keyboard.as_ref().and_then(|g| {
                    g.switch(
                        "bouncekeys-enable",
                        tr("Bounce keys"),
                        tr("Ignore a key pressed again too quickly"),
                    )
                }),
                self.keyboard.as_ref().and_then(|g| {
                    g.spin(
                        "bouncekeys-delay",
                        tr("Bounce keys delay (ms)"),
                        (0.0, 3000.0, 50.0),
                    )
                }),
                self.keyboard.as_ref().and_then(|g| {
                    g.switch(
                        "togglekeys-enable",
                        tr("Toggle keys"),
                        tr("Beep when Caps Lock or Num Lock changes"),
                    )
                }),
            ],
        );
        let pointing = gs::group(
            ui,
            look,
            tr("Pointing and clicking"),
            vec![
                self.interface.as_ref().and_then(|g| {
                    g.switch(
                        "locate-pointer",
                        tr("Locate the pointer"),
                        tr("Press Ctrl to highlight the pointer"),
                    )
                }),
                self.keyboard.as_ref().and_then(|g| {
                    g.switch(
                        "mousekeys-enable",
                        tr("Mouse keys"),
                        tr("Move the pointer with the numeric keypad"),
                    )
                }),
                self.mouse.as_ref().and_then(|g| {
                    g.switch(
                        "secondary-click-enabled",
                        tr("Simulated secondary click"),
                        tr("Hold the main button to right-click"),
                    )
                }),
                self.mouse.as_ref().and_then(|g| {
                    g.switch(
                        "dwell-click-enabled",
                        tr("Hover click"),
                        tr("Click by holding the pointer still"),
                    )
                }),
            ],
        );
        gs::nothing(ui, look, &[seeing, hearing, typing, pointing]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_is_translated() {
        for (label, _) in &CURSOR_SIZE {
            assert!(crate::i18n::has_translation(label), "{label}");
        }
    }
}

//! Mouse and touchpad.

use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::gs::{self, s, Gs};
use crate::i18n::tr;

const ACCELERATION: [(&str, gs::Val); 3] = [
    s("Default", "default"),
    s("Flat", "flat"),
    s("Adaptive", "adaptive"),
];
const TOUCHPAD_EVENTS: [(&str, gs::Val); 3] = [
    s("On", "enabled"),
    s("Off", "disabled"),
    s(
        "Off while a mouse is connected",
        "disabled-on-external-mouse",
    ),
];
const CLICK_METHOD: [(&str, gs::Val); 3] = [
    s("Default", "default"),
    s("Press with two fingers to right-click", "fingers"),
    s("Press in the bottom corners to right-click", "areas"),
];

pub struct Pointing {
    interface: Option<Gs>,
    mouse: Option<Gs>,
    touchpad: Option<Gs>,
}

impl Pointing {
    pub fn new() -> Self {
        Self {
            interface: gs::open("org.gnome.desktop.interface"),
            mouse: gs::open("org.gnome.desktop.peripherals.mouse"),
            touchpad: gs::open("org.gnome.desktop.peripherals.touchpad"),
        }
    }
}

impl Page for Pointing {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let mouse = self.mouse.as_ref().is_some_and(|g| {
            gs::group(
                ui,
                look,
                tr("Mouse"),
                vec![
                    self.interface.as_ref().and_then(Gs::cursor_size),
                    g.switch(
                        "left-handed",
                        tr("Left-handed"),
                        tr("Swap the main and secondary buttons"),
                    ),
                    g.switch(
                        "natural-scroll",
                        tr("Natural scrolling"),
                        tr("Content follows the scroll"),
                    ),
                    g.slider("speed", tr("Pointer speed"), "", (-1.0, 1.0, 0.1)),
                    g.choice("accel-profile", tr("Acceleration"), &ACCELERATION),
                    g.spin(
                        "double-click",
                        tr("Double-click time (ms)"),
                        (100.0, 1000.0, 50.0),
                    ),
                ],
            )
        });
        let touchpad = self.touchpad.as_ref().is_some_and(|g| {
            gs::group(
                ui,
                look,
                tr("Touchpad"),
                vec![
                    g.choice("send-events", tr("Touchpad"), &TOUCHPAD_EVENTS),
                    g.switch("tap-to-click", tr("Tap to click"), ""),
                    g.switch(
                        "two-finger-scrolling-enabled",
                        tr("Two-finger scrolling"),
                        "",
                    ),
                    g.switch("edge-scrolling-enabled", tr("Edge scrolling"), ""),
                    g.switch(
                        "natural-scroll",
                        tr("Natural scrolling"),
                        tr("Content follows the scroll"),
                    ),
                    g.switch("disable-while-typing", tr("Disable while typing"), ""),
                    g.slider("speed", tr("Pointer speed"), "", (-1.0, 1.0, 0.1)),
                    g.choice("click-method", tr("Secondary click"), &CLICK_METHOD),
                ],
            )
        });
        gs::nothing(ui, look, &[mouse, touchpad]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_is_translated() {
        for (label, _) in ACCELERATION
            .iter()
            .chain(&TOUCHPAD_EVENTS)
            .chain(&CLICK_METHOD)
        {
            assert!(crate::i18n::has_translation(label), "{label}");
        }
    }
}

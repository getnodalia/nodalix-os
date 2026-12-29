//! Privacy and security: screen lock, file history, clean-up, USB protection and reports.

use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::gs::{self, i, s, Gs};
use crate::i18n::tr;

pub const BLANK: [(&str, gs::Val); 10] = [
    i("1 minute", 60),
    i("2 minutes", 120),
    i("3 minutes", 180),
    i("4 minutes", 240),
    i("5 minutes", 300),
    i("8 minutes", 480),
    i("10 minutes", 600),
    i("12 minutes", 720),
    i("15 minutes", 900),
    i("Never", 0),
];
const LOCK_DELAY: [(&str, gs::Val); 7] = [
    i("Immediately", 0),
    i("30 seconds", 30),
    i("1 minute", 60),
    i("3 minutes", 180),
    i("5 minutes", 300),
    i("30 minutes", 1800),
    i("1 hour", 3600),
];
const HISTORY: [(&str, gs::Val); 4] = [
    i("1 day", 1),
    i("7 days", 7),
    i("30 days", 30),
    i("Forever", -1),
];
const OLD_FILES: [(&str, gs::Val); 3] = [i("1 day", 1), i("7 days", 7), i("30 days", 30)];
const USB: [(&str, gs::Val); 2] = [
    s("When the screen is locked", "lockscreen"),
    s("Always", "always"),
];

pub struct Privacy {
    screensaver: Option<Gs>,
    session: Option<Gs>,
    privacy: Option<Gs>,
    location: Option<Gs>,
}

impl Privacy {
    pub fn new() -> Self {
        Self {
            screensaver: gs::open("org.gnome.desktop.screensaver"),
            session: gs::open("org.gnome.desktop.session"),
            privacy: gs::open("org.gnome.desktop.privacy"),
            location: gs::open("org.gnome.system.location"),
        }
    }
}

impl Page for Privacy {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let privacy = self.privacy.as_ref();
        let screensaver = self.screensaver.as_ref();
        let lock = gs::group(
            ui,
            look,
            tr("Screen lock"),
            vec![
                self.session
                    .as_ref()
                    .and_then(|g| g.choice("idle-delay", tr("Turn the screen off after"), &BLANK)),
                screensaver.and_then(|g| {
                    g.switch("lock-enabled", tr("Lock the screen automatically"), "")
                }),
                screensaver.and_then(|g| {
                    g.choice(
                        "lock-delay",
                        tr("Lock after the screen turns off"),
                        &LOCK_DELAY,
                    )
                }),
            ],
        );
        let files = privacy.is_some_and(|g| {
            gs::group(
                ui,
                look,
                tr("File history and trash"),
                vec![
                    g.switch(
                        "remember-recent-files",
                        tr("File history"),
                        tr("Remember the files you open"),
                    ),
                    g.choice("recent-files-max-age", tr("Keep the history for"), &HISTORY),
                    g.switch(
                        "remove-old-trash-files",
                        tr("Empty the trash automatically"),
                        "",
                    ),
                    g.switch(
                        "remove-old-temp-files",
                        tr("Delete temporary files automatically"),
                        "",
                    ),
                    g.choice("old-files-age", tr("Delete files older than"), &OLD_FILES),
                ],
            )
        });
        let device = gs::group(
            ui,
            look,
            tr("Devices"),
            vec![
                privacy.and_then(|g| {
                    g.switch(
                        "usb-protection",
                        tr("USB protection"),
                        tr("Block new USB devices while the screen is locked"),
                    )
                }),
                privacy
                    .and_then(|g| g.choice("usb-protection-level", tr("Block USB devices"), &USB)),
                self.location.as_ref().and_then(|g| {
                    g.switch(
                        "enabled",
                        tr("Location services"),
                        tr("Let apps know where you are"),
                    )
                }),
            ],
        );
        let reports = privacy.is_some_and(|g| {
            gs::group(
                ui,
                look,
                tr("Reports"),
                vec![
                    g.switch("report-technical-problems", tr("Send problem reports"), ""),
                    g.switch(
                        "remember-app-usage",
                        tr("Remember app usage"),
                        tr("Used to sort the app list"),
                    ),
                ],
            )
        });
        gs::nothing(ui, look, &[lock, files, device, reports]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_is_translated() {
        for (label, _) in BLANK
            .iter()
            .chain(&LOCK_DELAY)
            .chain(&HISTORY)
            .chain(&OLD_FILES)
            .chain(&USB)
        {
            assert!(crate::i18n::has_translation(label), "{label}");
        }
    }
}

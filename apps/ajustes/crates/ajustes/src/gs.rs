//! Rows bound to GSettings keys, the way most of the GNOME settings are stored. Every helper
//! returns `None` when the schema or the key is not installed (another GNOME version, or a part
//! of the desktop that is missing), so a page shows the rows that exist and never aborts: reading
//! a key that does not exist ends the process in GIO.

use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::Ui;

use crate::i18n::tr;
use crate::kit::{self, Rows};

/// A value a choice maps to: the key is a string (also an enum) or an integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Val {
    S(&'static str),
    I(i64),
}

impl Val {
    fn of(variant: &glib::Variant) -> Option<Val> {
        // Only integers are read back as a `Val`; strings are compared in place by `matches`.
        match variant.type_().as_str() {
            "i" => variant.get::<i32>().map(|v| Val::I(v.into())),
            "u" => variant.get::<u32>().map(|v| Val::I(v.into())),
            "x" => variant.get::<i64>().map(Val::I),
            "t" => variant
                .get::<u64>()
                .and_then(|v| i64::try_from(v).ok().map(Val::I)),
            _ => None,
        }
    }

    fn matches(self, variant: &glib::Variant) -> bool {
        match self {
            Val::S(s) => variant.str() == Some(s),
            Val::I(_) => Val::of(variant) == Some(self),
        }
    }

    /// The value as a variant of the same type as the key's.
    fn to_variant(self, like: &glib::Variant) -> Option<glib::Variant> {
        match (self, like.type_().as_str()) {
            (Val::S(s), "s") => Some(s.to_variant()),
            (Val::I(v), "i") => i32::try_from(v).ok().map(|v| v.to_variant()),
            (Val::I(v), "u") => u32::try_from(v).ok().map(|v| v.to_variant()),
            (Val::I(v), "x") => Some(v.to_variant()),
            (Val::I(v), "t") => u64::try_from(v).ok().map(|v| v.to_variant()),
            _ => None,
        }
    }
}

/// The icon that stands for a key in its row, like the icons in GNOME's settings: found by what
/// the key's name talks about, so a new key of a known kind gets one without a table entry.
const ICONS: &[(&str, &str)] = &[
    // More specific names first: the first that the key contains wins.
    ("locate-pointer", "select"),
    ("double-click", "select"),
    ("left-handed", "select"),
    ("mousekeys", "select"),
    ("bouncekeys", "text-box"),
    ("slowkeys", "text-box"),
    ("stickykeys", "text-box"),
    ("togglekeys", "text-box"),
    ("screen-keyboard", "text-box"),
    ("allow-volume", "volume"),
    ("show-status-shapes", "view"),
    ("visual-bell", "bulb"),
    ("automatic-timezone", "pin"),
    ("show-banners", "bell"),
    ("sleep-inactive-ac", "power"),
    ("battery", "battery"),
    ("power-saver", "battery"),
    ("dock-position", "panel-bottom"),
    ("max-icon-size", "fit"),
    ("dock-fixed", "view"),
    ("extend-height", "fit-width"),
    ("show-trash", "delete"),
    ("click-action", "select"),
    ("max-windows", "window"),
    ("gap", "grid"),
    ("auto-tiling", "layout"),
    ("shake-pointer", "select"),
    ("web-search", "search"),
    ("num-workspaces", "grid"),
    ("dynamic-workspaces", "plus"),
    ("workspaces-only-on-primary", "monitor"),
    ("current-workspace-only", "window"),
    ("repeat-interval", "refresh"),
    ("natural-scroll", "arrow-down"),
    ("remember-app-usage", "grid-view"),
    ("remove-old-temp", "eraser"),
    ("remove-old-trash", "delete"),
    ("night-light", "moon"),
    // "clock" and "numlock" contain "lock", so they come first.
    ("numlock", "text-box"),
    ("clock", "clock"),
    ("lock", "lock"),
    ("idle-dim", "sun"),
    ("idle", "clock"),
    ("power-button", "power"),
    ("sleep", "moon"),
    ("tap", "move"),
    ("click", "move"),
    ("scroll", "move"),
    ("send-events", "move"),
    ("accel", "speed"),
    ("speed", "speed"),
    ("cursor-size", "font-size"),
    ("cursor-blink", "text"),
    ("cursor", "select"),
    ("typing", "text-box"),
    ("repeat", "repeat"),
    ("delay", "clock"),
    ("event-sounds", "volume"),
    ("old-files", "delete"),
    ("recent", "history"),
    ("report", "warning"),
    ("usb", "database"),
    ("magnifier", "zoom"),
    ("screen-reader", "zoom"),
    ("picture", "image"),
    ("workspace", "grid"),
    ("hot-corner", "fullscreen"),
    ("edge-tiling", "columns"),
    ("animation", "play"),
    ("high-contrast", "contrast"),
    ("large-text", "text"),
    ("overlay-scrolling", "select"),
];

pub fn icon_for(key: &str) -> Option<&'static str> {
    ICONS
        .iter()
        .find(|(needle, _)| key.contains(needle))
        .map(|(_, icon)| *icon)
}

pub const fn s(label: &'static str, value: &'static str) -> (&'static str, Val) {
    (label, Val::S(value))
}

pub const fn i(label: &'static str, value: i64) -> (&'static str, Val) {
    (label, Val::I(value))
}

/// The settings of one schema, if it is installed.
#[derive(Clone)]
pub struct Gs(gio::Settings);

pub fn open(schema: &str) -> Option<Gs> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup(schema, true)?;
    Some(Gs(gio::Settings::new(schema)))
}

/// A relocatable schema at `path`.
pub fn open_path(schema: &str, path: &str) -> Option<Gs> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup(schema, true)?;
    Some(Gs(gio::Settings::with_path(schema, path)))
}

/// A schema shipped in `directory` (a module of the shell keeps its own), or an installed one.
pub fn open_in(directory: &str, schema: &str) -> Option<Gs> {
    let installed = gio::SettingsSchemaSource::default()?;
    let found = gio::SettingsSchemaSource::from_directory(directory, Some(&installed), false)
        .ok()
        .and_then(|source| source.lookup(schema, true))
        .or_else(|| installed.lookup(schema, true))?;
    Some(Gs(gio::Settings::new_full(
        &found,
        None::<&gio::SettingsBackend>,
        None,
    )))
}

enum Kind {
    /// The switch is on while the key is off when `inverted`.
    Switch {
        inverted: bool,
    },
    Spin((f64, f64, f64)),
    Choice(&'static [(&'static str, Val)]),
    Slider((f64, f64, f64)),
}

/// One row of a group, for a key that is there.
pub struct Item {
    settings: gio::Settings,
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    icon: Option<&'static str>,
    enabled: bool,
    kind: Kind,
}

impl Item {
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Greyed out when `false`, on top of what an administrator locked.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn draw(&self, rows: &mut Rows<'_>) {
        let (settings, key) = (&self.settings, self.key);
        // A key an administrator locked cannot be changed from here.
        let enabled = self.enabled && settings.is_writable(key);
        let icon = self.icon.unwrap_or("");
        let title = self.title;
        match &self.kind {
            Kind::Switch { inverted } => {
                let on = settings.boolean(key) != *inverted;
                if let Some(on) = kit::switch_row(rows, icon, title, self.subtitle, on, enabled) {
                    // Refused writes show what is really stored at the next frame.
                    let _ = settings.set_boolean(key, on != *inverted);
                }
            }
            Kind::Spin(range) => {
                let look = rows.look();
                rows.row(icon, title, self.subtitle, |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        let current = settings.value(key);
                        let now = number(&current);
                        if let Some(new) = kit::spin(ui, look, title, now, *range) {
                            write_number(settings, key, &current, new);
                        }
                    });
                });
            }
            Kind::Slider(range) => {
                rows.row(icon, title, self.subtitle, |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        let current = settings.value(key);
                        let width = (ui.available_width() * 0.6).min(220.0);
                        if let Some(new) = kit::slider(ui, title, number(&current), *range, width) {
                            write_number(settings, key, &current, new);
                        }
                    });
                });
            }
            Kind::Choice(table) => {
                let look = rows.look();
                let current = settings.value(key);
                let mut labels: Vec<String> =
                    table.iter().map(|(l, _)| tr(l).to_string()).collect();
                // A current value the table does not list is shown as its own entry instead of
                // being replaced by the first choice.
                if !table.iter().any(|(_, v)| v.matches(&current)) {
                    labels.push(current.print(false).to_string());
                }
                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                let selected = selected_for(table, &current);
                rows.row(icon, title, self.subtitle, |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        let id = format!("{}:{key}", settings.schema_id().unwrap_or_default());
                        let picked =
                            kit::pick(ui, look, &id, title, &labels, Some(selected), 240.0);
                        if let Some((_, value)) = picked.and_then(|at| table.get(at)) {
                            if let Some(value) = value.to_variant(&current) {
                                let _ = settings.set_value(key, &value);
                            }
                        }
                    });
                });
            }
        }
    }
}

fn number(value: &glib::Variant) -> f64 {
    match value.type_().as_str() {
        "d" => value.get::<f64>().unwrap_or_default(),
        _ => match Val::of(value) {
            Some(Val::I(v)) => v as f64,
            _ => 0.0,
        },
    }
}

fn write_number(settings: &gio::Settings, key: &str, like: &glib::Variant, new: f64) {
    let value = if like.type_() == glib::VariantTy::DOUBLE {
        Some(new.to_variant())
    } else {
        Val::I(new.round() as i64).to_variant(like)
    };
    if let Some(value) = value.filter(|v| v != like) {
        let _ = settings.set_value(key, &value);
    }
}

impl Gs {
    pub fn has(&self, key: &str) -> bool {
        self.0.settings_schema().is_some_and(|s| s.has_key(key))
    }

    pub fn settings(&self) -> &gio::Settings {
        &self.0
    }

    pub fn boolean(&self, key: &str) -> Option<bool> {
        self.has(key).then(|| self.0.boolean(key))
    }

    fn item(
        &self,
        key: &'static str,
        title: &'static str,
        subtitle: &'static str,
        kind: Kind,
    ) -> Option<Item> {
        self.has(key).then(|| Item {
            settings: self.0.clone(),
            key,
            title,
            subtitle,
            icon: icon_for(key),
            enabled: true,
            kind,
        })
    }

    /// A switch for a boolean key.
    pub fn switch(
        &self,
        key: &'static str,
        title: &'static str,
        subtitle: &'static str,
    ) -> Option<Item> {
        self.item(key, title, subtitle, Kind::Switch { inverted: false })
    }

    /// A switch that is on while the key is off, for a row that says the opposite of its key.
    pub fn switch_off(
        &self,
        key: &'static str,
        title: &'static str,
        subtitle: &'static str,
    ) -> Option<Item> {
        self.item(key, title, subtitle, Kind::Switch { inverted: true })
    }

    /// Keep Mouse and Appearance in sync, including custom accessibility sizes.
    pub fn cursor_size(&self) -> Option<Item> {
        self.spin("cursor-size", tr("Cursor size"), (8.0, 256.0, 2.0))
            .map(|row| row.icon("select"))
    }

    /// A number box for a numeric key.
    pub fn spin(
        &self,
        key: &'static str,
        title: &'static str,
        range: (f64, f64, f64),
    ) -> Option<Item> {
        self.item(key, title, "", Kind::Spin(range))
    }

    /// A list of choices for a string or integer key.
    pub fn choice(
        &self,
        key: &'static str,
        title: &'static str,
        table: &'static [(&'static str, Val)],
    ) -> Option<Item> {
        self.item(key, title, "", Kind::Choice(table))
    }

    /// A slider for a numeric key.
    pub fn slider(
        &self,
        key: &'static str,
        title: &'static str,
        subtitle: &'static str,
        range: (f64, f64, f64),
    ) -> Option<Item> {
        self.item(key, title, subtitle, Kind::Slider(range))
    }
}

fn selected_for(table: &[(&str, Val)], current: &glib::Variant) -> usize {
    table
        .iter()
        .position(|(_, v)| v.matches(current))
        .unwrap_or(table.len())
}

/// A card with every row that exists; a group without any is not drawn. `false` when it was not.
pub fn group(ui: &mut Ui, look: &Look, title: &str, items: Vec<Option<Item>>) -> bool {
    let items: Vec<Item> = items.into_iter().flatten().collect();
    if items.is_empty() {
        return false;
    }
    kit::group(ui, look, title, "", |rows| {
        for item in &items {
            item.draw(rows);
        }
    });
    true
}

/// Says so when nothing on a page could be shown.
pub fn nothing(ui: &mut Ui, look: &Look, shown: &[bool]) {
    if !shown.iter().any(|shown| *shown) {
        kit::quiet(
            ui,
            look,
            tr("These settings are not available on this system."),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_gets_the_icon_of_what_it_talks_about() {
        assert_eq!(icon_for("tap-to-click"), Some("move"));
        assert_eq!(icon_for("night-light-enabled"), Some("moon"));
        assert_eq!(icon_for("clock-show-seconds"), Some("clock"));
        assert_eq!(icon_for("lock-enabled"), Some("lock"));
        // Neighbouring rows of a page do not share an icon.
        let keys = [
            "num-workspaces",
            "dynamic-workspaces",
            "workspaces-only-on-primary",
            "current-workspace-only",
        ];
        let icons: std::collections::HashSet<_> = keys.iter().filter_map(|k| icon_for(k)).collect();
        assert_eq!(icons.len(), keys.len());
        let typing: std::collections::HashSet<_> = ["repeat", "delay", "repeat-interval"]
            .iter()
            .filter_map(|k| icon_for(k))
            .collect();
        assert_eq!(typing.len(), 3);
        assert_eq!(icon_for("sleep-inactive-ac-type"), Some("power"));
        assert_eq!(icon_for("something-unknown"), None);
    }

    #[test]
    fn every_icon_of_the_table_exists() {
        for (_, icon) in ICONS {
            assert!(nodalix_nui::ndl::icons::get(icon).is_some(), "{icon}");
        }
    }

    #[test]
    fn values_match_variants_of_their_own_type() {
        assert!(Val::S("a").matches(&"a".to_variant()));
        assert!(!Val::S("a").matches(&"b".to_variant()));
        assert!(Val::I(5).matches(&5i32.to_variant()));
        assert!(Val::I(5).matches(&5u32.to_variant()));
        assert!(!Val::I(5).matches(&"5".to_variant()));
    }

    #[test]
    fn a_value_is_written_with_the_type_of_the_key() {
        let like = 1u32.to_variant();
        assert_eq!(Val::I(30).to_variant(&like), Some(30u32.to_variant()));
        // Negative for an unsigned key, or text for a number: nothing is written.
        assert_eq!(Val::I(-1).to_variant(&like), None);
        assert_eq!(Val::S("x").to_variant(&like), None);
        assert_eq!(
            Val::I(-1).to_variant(&0i32.to_variant()),
            Some((-1i32).to_variant())
        );
    }

    #[test]
    fn the_selection_falls_after_the_table_for_an_unlisted_value() {
        let table = [s("A", "a"), s("B", "b")];
        assert_eq!(selected_for(&table, &"b".to_variant()), 1);
        assert_eq!(selected_for(&table, &"zzz".to_variant()), 2);
    }
}

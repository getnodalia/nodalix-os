// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only appearance backend. Only the accent belongs to Nodalix.
//! The existing GTK backend still supplies the rest of the settings.
use nodalix_accent::Tone;
use nodalix_shell::{theme, watch};
use std::collections::HashMap;
use zbus::{blocking::connection, fdo, interface, zvariant::Value};

const BUS: &str = "org.freedesktop.impl.portal.desktop.nodalix.appearance";
const PATH: &str = "/org/freedesktop/portal/desktop";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "accent-color";

struct Appearance;

fn requested(filters: &[&str]) -> bool {
    filters.is_empty()
        || filters.iter().any(|&s| {
            s.is_empty()
                || s == NAMESPACE
                || s.strip_suffix('*')
                    .is_some_and(|p| NAMESPACE.starts_with(p))
        })
}

fn rgb(tone: Tone) -> Value<'static> {
    let [r, g, b] = tone.rgb().map(|channel| f64::from(channel) / 255.);
    Value::from((r, g, b))
}

type Settings = HashMap<String, HashMap<String, Value<'static>>>;

#[interface(name = "org.freedesktop.impl.portal.Settings")]
impl Appearance {
    fn read_all(&self, namespaces: Vec<&str>) -> Settings {
        if !requested(&namespaces) {
            return HashMap::new();
        }
        let values = HashMap::from([(KEY.into(), rgb(theme::accent()))]);
        HashMap::from([(NAMESPACE.into(), values)])
    }

    fn read(&self, namespace: &str, key: &str) -> fdo::Result<Value<'static>> {
        if (namespace, key) == (NAMESPACE, KEY) {
            Ok(rgb(theme::accent()))
        } else {
            Err(fdo::Error::UnknownProperty(
                "Not provided by Nodalix".into(),
            ))
        }
    }

    #[zbus(signal)]
    async fn setting_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        namespace: &str,
        key: &str,
        value: Value<'_>,
    ) -> zbus::Result<()>;

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

/// Activated by the user's session bus. No window, display, or widget process.
pub fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let (_watch, changes) = watch::mapped(
        "gsettings",
        &["monitor", "org.gnome.desktop.interface", KEY],
        Tone::monitor_line,
    )
    .ok_or("cannot monitor the desktop accent")?;
    theme::load_accent();
    let connection = connection::Builder::session()?
        .serve_at(PATH, Appearance)?
        .name(BUS)?
        .build()?;
    while let Ok(tone) = changes.recv() {
        if theme::accent() == tone {
            continue;
        }
        theme::set_accent(tone);
        connection.emit_signal(
            None::<&str>,
            PATH,
            "org.freedesktop.impl.portal.Settings",
            "SettingChanged",
            &(NAMESPACE, KEY, rgb(tone)),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_accent_is_exposed_and_other_settings_fall_through() {
        let backend = Appearance;
        for filter in [
            vec![],
            vec![""],
            vec!["*"],
            vec!["org.freedesktop.*"],
            vec!["other", NAMESPACE],
        ] {
            let values = backend.read_all(filter);
            assert_eq!(values.len(), 1);
            assert_eq!(values[NAMESPACE].len(), 1);
            assert_eq!(
                values[NAMESPACE][KEY],
                backend.read(NAMESPACE, KEY).unwrap()
            );
        }
        for ns in [
            "org.gnome.desktop.interface",
            "org.*.appearance",
            "org.freedesktop.appearance.extra",
        ] {
            assert!(backend.read_all(vec![ns]).is_empty());
            assert!(backend.read(ns, KEY).is_err());
        }
        assert!(backend.read(NAMESPACE, "color-scheme").is_err());
    }
    #[test]
    fn the_wire_format_round_trips_all_swatches_as_unit_range_doubles() {
        for (_, key, _) in nodalix_accent::ACCENTS {
            let tone = Tone::from_key(key).unwrap();
            let value = rgb(tone);
            assert_eq!(value.value_signature().to_string(), "(ddd)");
            let (r, g, b) = <(f64, f64, f64)>::try_from(value).unwrap();
            assert_eq!(Tone::from_rgb([r, g, b]), Some(tone));
        }
    }
}

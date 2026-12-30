// SPDX-License-Identifier: GPL-3.0-or-later
//! The paired Bluetooth devices, and connecting them, asked of BlueZ over the bus. Pairing a
//! new one is Settings' work.

use std::collections::HashMap;

use zbus::{
    blocking::Connection,
    zvariant::{OwnedObjectPath, OwnedValue},
};

const BLUEZ: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// What it is called on the bus, to ask things of it.
    pub path: String,
    pub name: String,
    pub connected: bool,
}

/// What BlueZ tells of each thing it knows: its interfaces, each with its properties.
type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

fn paired(objects: &Objects) -> Vec<Device> {
    let mut found: Vec<Device> = objects
        .iter()
        .filter_map(|(path, interfaces)| {
            let properties = interfaces.get(DEVICE)?;
            let is = |name: &str| {
                properties
                    .get(name)
                    .is_some_and(|value| bool::try_from(value) == Ok(true))
            };
            let name = <&str>::try_from(properties.get("Alias")?).ok()?;
            is("Paired").then(|| Device {
                path: path.as_str().to_owned(),
                name: name.to_owned(),
                connected: is("Connected"),
            })
        })
        .collect();
    found.sort_by(|a, b| (!a.connected, &a.name).cmp(&(!b.connected, &b.name)));
    found
}

fn objects(bus: &Connection) -> zbus::Result<Objects> {
    let answer = bus.call_method(
        Some(BLUEZ),
        "/",
        Some("org.freedesktop.DBus.ObjectManager"),
        "GetManagedObjects",
        &(),
    )?;
    answer.body().deserialize()
}

pub fn list() -> zbus::Result<Vec<Device>> {
    Ok(paired(&objects(&Connection::system()?)?))
}

/// The panel needs only a yes or no. Reuse its system bus and skip names and sorting.
pub(crate) fn connected(bus: &Connection) -> bool {
    objects(bus).is_ok_and(|all| any_connected(&all))
}

fn any_connected(objects: &Objects) -> bool {
    objects
        .values()
        .filter_map(|interfaces| interfaces.get(DEVICE))
        .any(|properties| {
            ["Paired", "Connected"].iter().all(|key| {
                properties
                    .get(*key)
                    .is_some_and(|value| bool::try_from(value) == Ok(true))
            })
        })
}

/// Connects a device or lets it go. It takes as long as the device does to answer.
pub fn connect(path: &str, on: bool) -> zbus::Result<()> {
    Connection::system()?.call_method(
        Some(BLUEZ),
        path,
        Some(DEVICE),
        if on { "Connect" } else { "Disconnect" },
        &(),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::Value;

    use super::*;

    fn object(path: &str, alias: &str, paired: bool, connected: bool) -> Objects {
        let value = |value: Value<'_>| value.try_to_owned().expect("a value");
        let properties = HashMap::from([
            ("Alias".to_owned(), value(alias.into())),
            ("Paired".to_owned(), value(paired.into())),
            ("Connected".to_owned(), value(connected.into())),
        ]);
        HashMap::from([(
            OwnedObjectPath::try_from(path).expect("a path"),
            HashMap::from([(DEVICE.to_owned(), properties)]),
        )])
    }

    #[test]
    fn the_panel_ignores_nearby_and_disconnected_devices() {
        let mut objects = object("/a", "Uno", true, false);
        objects.extend(object("/b", "Dos", false, true));
        assert!(!any_connected(&objects));
        objects.extend(object("/c", "Tres", true, true));
        assert!(any_connected(&objects));
    }

    #[test]
    fn the_paired_devices_are_listed_the_connected_ones_first() {
        let mut objects = object("/a", "Teclado", true, false);
        objects.extend(object("/b", "Auriculares", true, false));
        objects.extend(object("/c", "Ratón", true, true));
        objects.extend(object("/d", "De un vecino", false, false));
        let found: Vec<_> = paired(&objects)
            .into_iter()
            .map(|device| (device.name, device.path, device.connected))
            .collect();
        let entry = |name: &str, path: &str, on| (name.to_owned(), path.to_owned(), on);
        assert_eq!(
            found,
            [
                entry("Ratón", "/c", true),
                entry("Auriculares", "/b", false),
                entry("Teclado", "/a", false),
            ]
        );
    }
}

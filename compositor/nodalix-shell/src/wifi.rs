// SPDX-License-Identifier: GPL-3.0-or-later
//! The Wi-Fi networks in reach and how to join one, asked of NetworkManager over the bus.
//! A password goes to NetworkManager, which keeps it, and nowhere else.

use std::{
    collections::HashMap,
    thread,
    time::{Duration, Instant},
};

use zbus::{
    blocking::Connection,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

const NM: &str = "org.freedesktop.NetworkManager";
const PATH: &str = "/org/freedesktop/NetworkManager";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
/// How long a network is given to let us in.
const PATIENCE: Duration = Duration::from_secs(30);

/// A connection's settings, as NetworkManager keeps them.
type Settings = HashMap<String, HashMap<String, OwnedValue>>;

/// One network, however many places broadcast it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    /// From 0 to 100.
    pub strength: u8,
    pub lock: Lock,
    pub connected: bool,
    /// It has been joined before and can be joined again without asking.
    pub known: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Open,
    Password,
    /// Company and very old networks ask for more than the card can.
    More,
}

/// What one access point says.
#[derive(Clone, Debug)]
pub struct Seen {
    pub name: String,
    pub strength: u8,
    pub flags: u32,
    pub wpa: u32,
    pub rsn: u32,
    pub connected: bool,
}

/// The kinds of key NetworkManager tells of: a company's sign-in and no password at all.
const SIGN_IN: u32 = 0x200;
const NO_PASSWORD: u32 = 0x800 | 0x1000;

fn lock(seen: &Seen) -> Lock {
    let keys = seen.wpa | seen.rsn;
    if keys & SIGN_IN != 0 {
        Lock::More
    } else if keys & NO_PASSWORD != 0 || (keys == 0 && seen.flags & 1 == 0) {
        Lock::Open
    } else if keys == 0 {
        // Private with neither WPA nor RSN is WEP.
        Lock::More
    } else {
        Lock::Password
    }
}

/// The networks to offer: the one in use, then those joined before, then by how near.
pub fn networks(seen: &[Seen], known: &[String]) -> Vec<Network> {
    let mut found: Vec<Network> = Vec::new();
    for point in seen.iter().filter(|point| !point.name.is_empty()) {
        match found.iter_mut().find(|network| network.name == point.name) {
            Some(network) => {
                network.strength = network.strength.max(point.strength);
                network.connected |= point.connected;
            }
            None => found.push(Network {
                name: point.name.clone(),
                strength: point.strength,
                lock: lock(point),
                connected: point.connected,
                known: known.contains(&point.name),
            }),
        }
    }
    found.sort_by_key(|network| {
        std::cmp::Reverse((network.connected, network.known, network.strength))
    });
    found
}

fn property<T>(bus: &Connection, path: &str, interface: &str, name: &str) -> zbus::Result<T>
where
    T: TryFrom<OwnedValue>,
    T::Error: Into<zbus::Error>,
{
    let answer = bus.call_method(
        Some(NM),
        path,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(interface, name),
    )?;
    let value: OwnedValue = answer.body().deserialize()?;
    T::try_from(value).map_err(Into::into)
}

fn paths(
    bus: &Connection,
    path: &str,
    interface: &str,
    method: &str,
) -> zbus::Result<Vec<OwnedObjectPath>> {
    let answer = bus.call_method(Some(NM), path, Some(interface), method, &())?;
    answer.body().deserialize()
}

/// The first Wi-Fi card.
fn card(bus: &Connection) -> zbus::Result<Option<OwnedObjectPath>> {
    const IS_WIFI: u32 = 2;
    Ok(paths(bus, PATH, NM, "GetDevices")?
        .into_iter()
        .find(|device| {
            property::<u32>(
                bus,
                device,
                "org.freedesktop.NetworkManager.Device",
                "DeviceType",
            )
            .is_ok_and(|kind| kind == IS_WIFI)
        }))
}

/// What the card sees, with where each was said.
fn seen(bus: &Connection, card: &str) -> zbus::Result<Vec<(OwnedObjectPath, Seen)>> {
    let used: Option<OwnedObjectPath> = property(bus, card, WIRELESS, "ActiveAccessPoint").ok();
    let read = |point: &str| -> zbus::Result<Seen> {
        let name: Vec<u8> = property::<OwnedValue>(bus, point, ACCESS_POINT, "Ssid")?.try_into()?;
        Ok(Seen {
            name: String::from_utf8_lossy(&name).into_owned(),
            strength: property(bus, point, ACCESS_POINT, "Strength")?,
            flags: property(bus, point, ACCESS_POINT, "Flags")?,
            wpa: property(bus, point, ACCESS_POINT, "WpaFlags")?,
            rsn: property(bus, point, ACCESS_POINT, "RsnFlags")?,
            connected: used.as_deref().is_some_and(|used| used.as_str() == point),
        })
    };
    // One that goes out of reach while being asked is left out.
    Ok(paths(bus, card, WIRELESS, "GetAllAccessPoints")?
        .into_iter()
        .filter_map(|point| {
            let what = read(&point).ok()?;
            Some((point, what))
        })
        .collect())
}

/// The saved connections that are Wi-Fi, with the network each is for.
fn saved(bus: &Connection) -> zbus::Result<Vec<(OwnedObjectPath, String)>> {
    const STORE: &str = "/org/freedesktop/NetworkManager/Settings";
    let all = paths(
        bus,
        STORE,
        "org.freedesktop.NetworkManager.Settings",
        "ListConnections",
    )?;
    let network = |connection: &str| -> Option<String> {
        let answer = bus
            .call_method(
                Some(NM),
                connection,
                Some("org.freedesktop.NetworkManager.Settings.Connection"),
                "GetSettings",
                &(),
            )
            .ok()?;
        let mut settings: Settings = answer.body().deserialize().ok()?;
        let name: Vec<u8> = settings
            .remove("802-11-wireless")?
            .remove("ssid")?
            .try_into()
            .ok()?;
        Some(String::from_utf8_lossy(&name).into_owned())
    };
    Ok(all
        .into_iter()
        .filter_map(|connection| {
            let name = network(&connection)?;
            Some((connection, name))
        })
        .collect())
}

/// The strength of the network in use, out of 100.
pub fn strength(bus: &Connection) -> zbus::Result<Option<u8>> {
    let Some(card) = card(bus)? else {
        return Ok(None);
    };
    let used: OwnedObjectPath = property(bus, &card, WIRELESS, "ActiveAccessPoint")?;
    Ok(property(bus, &used, ACCESS_POINT, "Strength").ok())
}

/// The networks in reach. Also asks the card to look again for the next time.
pub fn list() -> zbus::Result<Vec<Network>> {
    let bus = Connection::system()?;
    let Some(card) = card(&bus)? else {
        return Ok(Vec::new());
    };
    let points: Vec<Seen> = seen(&bus, &card)?
        .into_iter()
        .map(|(_, seen)| seen)
        .collect();
    let known: Vec<String> = saved(&bus)?.into_iter().map(|(_, name)| name).collect();
    // NetworkManager refuses when it has only just looked.
    let nothing: HashMap<&str, Value<'_>> = HashMap::new();
    if let Err(error) = bus.call_method(
        Some(NM),
        card.as_str(),
        Some(WIRELESS),
        "RequestScan",
        &(nothing,),
    ) {
        tracing::debug!(%error, "not looking again");
    }
    Ok(networks(&points, &known))
}

/// Joins a network and waits to know whether it went well. With no password, what was saved
/// for it is used.
pub fn join(name: &str, password: Option<&str>) -> zbus::Result<bool> {
    let bus = Connection::system()?;
    let Some(card) = card(&bus)? else {
        return Ok(false);
    };
    let Some((point, _)) = seen(&bus, &card)?
        .into_iter()
        .filter(|(_, seen)| seen.name == name)
        .max_by_key(|(_, seen)| seen.strength)
    else {
        return Ok(false);
    };
    let card = ObjectPath::try_from(card.as_str())?;
    let point = ObjectPath::try_from(point.as_str())?;
    let kept = saved(&bus)?
        .into_iter()
        .find(|(_, saved)| saved == name)
        .filter(|_| password.is_none());
    let (made, active): (Option<OwnedObjectPath>, OwnedObjectPath) = match kept {
        Some((connection, _)) => {
            let answer = bus.call_method(
                Some(NM),
                PATH,
                Some(NM),
                "ActivateConnection",
                &(ObjectPath::try_from(connection.as_str())?, card, point),
            )?;
            (None, answer.body().deserialize()?)
        }
        None => {
            // NetworkManager fills in the rest from what the access point says.
            let mut settings: HashMap<&str, HashMap<&str, Value<'_>>> = HashMap::new();
            if let Some(password) = password {
                settings.insert(
                    "802-11-wireless-security",
                    HashMap::from([("psk", Value::from(password))]),
                );
            }
            let answer = bus.call_method(
                Some(NM),
                PATH,
                Some(NM),
                "AddAndActivateConnection",
                &(settings, card, point),
            )?;
            let (made, active) = answer.body().deserialize()?;
            (Some(made), active)
        }
    };
    let joined = wait(&bus, &active);
    // One made for a password that did not work is not worth keeping.
    if let (false, Some(made)) = (joined, made) {
        bus.call_method(
            Some(NM),
            made.as_str(),
            Some("org.freedesktop.NetworkManager.Settings.Connection"),
            "Delete",
            &(),
        )?;
    }
    Ok(joined)
}

/// Whether a connection that is coming up gets there.
fn wait(bus: &Connection, active: &str) -> bool {
    const ACTIVATED: u32 = 2;
    const DEACTIVATING: u32 = 3;
    let until = Instant::now() + PATIENCE;
    while Instant::now() < until {
        // One that failed goes away altogether.
        match property::<u32>(bus, active, ACTIVE, "State") {
            Ok(ACTIVATED) => return true,
            Ok(state) if state >= DEACTIVATING => return false,
            Err(_) => return false,
            Ok(_) => thread::sleep(Duration::from_millis(250)),
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(name: &str, strength: u8, rsn: u32, connected: bool) -> Seen {
        Seen {
            name: name.into(),
            strength,
            flags: u32::from(rsn != 0),
            wpa: 0,
            rsn,
            connected,
        }
    }

    #[test]
    fn each_network_is_listed_once_the_useful_ones_first() {
        let found = networks(
            &[
                seen("Vecino", 90, 0x100, false),
                seen("Casa", 40, 0x100, false),
                seen("Bar", 70, 0, false),
                // Another of the home's access points, the one in use.
                seen("Casa", 30, 0x100, true),
                seen("Trabajo", 50, 0x200, false),
                seen("", 99, 0, false),
                seen("Antigua", 20, 0x100, false),
            ],
            &["Antigua".into()],
        );
        let said: Vec<_> = found
            .iter()
            .map(|network| (network.name.as_str(), network.strength, network.lock))
            .collect();
        assert_eq!(
            said,
            [
                ("Casa", 40, Lock::Password),
                ("Antigua", 20, Lock::Password),
                ("Vecino", 90, Lock::Password),
                ("Bar", 70, Lock::Open),
                ("Trabajo", 50, Lock::More),
            ]
        );
        assert!(found[0].connected && !found[1].connected);
        assert!(found[1].known && !found[2].known);
    }
}

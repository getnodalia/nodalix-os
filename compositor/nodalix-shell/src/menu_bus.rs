// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking with the menu reader (`global-menu`), the program that reads the menus that
//! applications put on the bus. It is the one the GNOME session's menu bar uses.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError},
    thread,
    time::Duration,
};

use zbus::{
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::Type,
};

const NAME: &str = "space.unmade.GlobalMenu";
const PATH: &str = "/space/unmade/GlobalMenu";
const PROGRAM: &str = "global-menu";
/// How long the reader may take to listen after it is started.
const STARTING: Duration = Duration::from_secs(3);

fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(
    bus: &Connection,
    method: &str,
    body: &B,
) -> zbus::Result<()> {
    bus.call_method(Some(NAME), PATH, Some(NAME), method, body)
        .map(drop)
}

/// Whether there is a reader to speak to, running or installed.
pub fn available() -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(PROGRAM).is_file()))
}

/// Starts the reader if nobody is it yet. Says whether it had to.
pub fn start(bus: &Connection) -> bool {
    let running = DBusProxy::new(bus)
        .ok()
        .and_then(|dbus| dbus.name_has_owner(NAME.try_into().ok()?).ok());
    if running == Some(true) {
        return false;
    }
    crate::launch(&[PROGRAM.to_owned()]);
    true
}

/// Asks for the menus of the window the reader was last told about.
pub fn ask(bus: &Connection) -> zbus::Result<()> {
    call(bus, "RequestMenuTree", &())
}

/// Has the item with this key pressed.
pub fn activate(bus: &Connection, key: &str) -> zbus::Result<()> {
    call(bus, "ActivateMenuItem", &key)
}

fn tell(bus: &Connection, window: &[(String, String)]) -> zbus::Result<()> {
    let window: HashMap<&str, &str> = window
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    call(bus, "WindowSwitched", &window)
}

/// Hands every tree the reader sends to `heard`, until it says to stop.
pub fn listen(bus: Connection, mut heard: impl FnMut(String) -> bool + Send + 'static) {
    thread::spawn(move || {
        let rule = zbus::MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(NAME)
            .and_then(|rule| rule.member("SendMenuTree"))
            .map(|rule| rule.build());
        let signals = rule.and_then(|rule| MessageIterator::for_match_rule(rule, &bus, Some(16)));
        let signals = match signals {
            Ok(signals) => signals,
            Err(error) => return tracing::warn!(%error, "the menus are not heard"),
        };
        for signal in signals {
            let tree = signal.and_then(|signal| signal.body().deserialize::<String>());
            match tree.map(&mut heard) {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => tracing::warn!(%error, "a menu did not arrive"),
            }
        }
    });
}

/// Tells the reader of each window that comes into use, starting it if need be.
pub fn follow(bus: Connection, windows: Receiver<Vec<(String, String)>>) {
    thread::spawn(move || {
        let mut started = start(&bus);
        while let Ok(mut window) = windows.recv() {
            loop {
                let told = tell(&bus, &window).and_then(|()| ask(&bus));
                // One just started may not be listening yet, so it is told again.
                if told.is_ok() && !started {
                    break;
                }
                match windows.recv_timeout(STARTING) {
                    Ok(newer) => window = newer,
                    Err(RecvTimeoutError::Timeout) if started => started = false,
                    Err(_) => {
                        if let Err(error) = told {
                            tracing::warn!(%error, "the menu reader was not told");
                        }
                        break;
                    }
                }
            }
        }
    });
}

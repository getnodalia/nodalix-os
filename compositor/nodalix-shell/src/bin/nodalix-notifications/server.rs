// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.freedesktop.Notifications`, the service programs send their notifications to.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use nodalix_shell::toolkit::reexports::calloop::channel::Sender;
use zbus::{
    blocking::{Connection, connection},
    interface,
    zvariant::{OwnedValue, Structure, Value},
};

use crate::model::{self, History, Notice, Picture};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// The path and name of what only the shell asks: the past notifications.
const OWN_PATH: &str = "/os/nodalix/Notifications";

/// What the bus asks of the banners.
pub enum Asked {
    /// Put one up; the number is the time its program asked for.
    Show(Box<Notice>, i32),
    Close(u32),
    /// Open a past one, as a press on its banner would have.
    Activate(u32),
    /// Private inbox keys, checked by the banner thread before acting.
    Dismiss(Vec<u32>),
    Open(u32),
}

/// The past notifications, read by the bus and written by the banners.
pub type Shared = Arc<Mutex<History>>;

/// A panic elsewhere must not lose the list.
pub fn lock(history: &Shared) -> MutexGuard<'_, History> {
    history.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the clock's menu asks of the service.
struct Past {
    history: Shared,
    banners: Sender<Asked>,
}

#[interface(name = "os.nodalix.Notifications")]
impl Past {
    fn newest(&self) -> i64 {
        lock(&self.history).newest()
    }

    fn history(&self) -> Vec<model::Past> {
        lock(&self.history).list()
    }

    fn inbox(&self) -> Vec<model::Entry> {
        lock(&self.history).inbox()
    }

    fn dismiss(&self, keys: Vec<u32>) {
        if (1..=model::KEPT).contains(&keys.len()) {
            self.ask(Asked::Dismiss(keys));
        }
    }

    fn open(&self, key: u32) {
        self.ask(Asked::Open(key));
    }

    fn remove(&self, id: u32) {
        lock(&self.history).remove(id);
        self.ask(Asked::Close(id));
    }

    fn clear(&self) {
        let ids: Vec<u32> = {
            let mut history = lock(&self.history);
            let ids = history.list().into_iter().map(|past| past.0).collect();
            history.clear();
            ids
        };
        for id in ids {
            self.ask(Asked::Close(id));
        }
    }

    fn activate(&self, id: u32) {
        self.ask(Asked::Activate(id));
    }
}

impl Past {
    fn ask(&self, asked: Asked) {
        if self.banners.send(asked).is_err() {
            tracing::warn!("the banners are gone");
        }
    }
}

struct Server {
    banners: Sender<Asked>,
    last: u32,
}

fn text<'a>(hints: &'a HashMap<String, OwnedValue>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| hints.get(*key)?.downcast_ref::<&str>().ok())
}

/// The `image-data` hint: width, height, row length, alpha, bits, channels and the bytes.
fn image(value: &Value<'_>) -> Option<Picture> {
    let fields = value.downcast_ref::<Structure>().ok()?;
    let [width, height, stride, _, bits, channels, data] = fields.fields() else {
        return None;
    };
    let number = |value: &Value<'_>| value.downcast_ref::<i32>().ok();
    let Value::Array(array) = data else {
        return None;
    };
    // Nothing larger than the largest picture that is taken is even copied.
    if array.len() > 1024 * 1024 * 4 {
        return None;
    }
    let bytes: Vec<u8> = array
        .iter()
        .map(|byte| byte.downcast_ref::<u8>().ok())
        .collect::<Option<_>>()?;
    model::picture(
        number(width)?,
        number(height)?,
        number(stride)?,
        number(bits)?,
        number(channels)?,
        &bytes,
    )
}

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        ["actions", "body", "icon-static"].map(String::from).into()
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id == 0 {
            self.last = self.last.checked_add(1).unwrap_or(1);
            self.last
        } else {
            replaces_id
        };
        let picture = ["image-data", "image_data", "icon_data"]
            .iter()
            .find_map(|key| image(hints.get(*key)?));
        let icon = text(&hints, &["image-path", "image_path"])
            .or_else(|| (!app_icon.is_empty()).then_some(app_icon))
            .or_else(|| text(&hints, &["desktop-entry"]))
            .unwrap_or_default();
        let (actions, opens) = model::actions(&actions);
        let notice = Notice {
            id,
            app: model::plain(app_name, 40),
            summary: model::plain(summary, model::SUMMARY),
            body: model::plain(body, model::BODY),
            icon: icon.strip_prefix("file://").unwrap_or(icon).to_owned(),
            picture,
            actions,
            opens,
            passing: hints
                .get("transient")
                .and_then(|passing| passing.downcast_ref::<bool>().ok())
                == Some(true),
            critical: hints
                .get("urgency")
                .and_then(|urgency| urgency.downcast_ref::<u8>().ok())
                == Some(2),
        };
        if self
            .banners
            .send(Asked::Show(Box::new(notice), expire_timeout))
            .is_err()
        {
            tracing::warn!("the banners are gone");
        }
        id
    }

    fn close_notification(&self, id: u32) {
        if self.banners.send(Asked::Close(id)).is_err() {
            tracing::warn!("the banners are gone");
        }
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        [
            "nodalix-notifications",
            "Nodalia",
            env!("CARGO_PKG_VERSION"),
            "1.2",
        ]
        .map(String::from)
        .into()
    }
}

/// The service on the session's bus, and the way back to the programs.
pub struct Service(Connection);

impl Service {
    /// Takes the name. It fails where another program already answers to it.
    pub fn start(banners: Sender<Asked>, history: Shared) -> zbus::Result<Self> {
        let past = Past {
            history,
            banners: banners.clone(),
        };
        let connection = connection::Builder::session()?
            .serve_at(OWN_PATH, past)?
            .serve_at(PATH, Server { banners, last: 0 })?
            .name(NAME)?
            .build()?;
        Ok(Self(connection))
    }

    pub fn closed(&self, id: u32, reason: u32) {
        self.signal("NotificationClosed", &(id, reason));
    }

    /// Tells the shell that the list of past notifications has one more.
    pub fn changed(&self) {
        let told = self.0.emit_signal(
            None::<&str>,
            OWN_PATH,
            "os.nodalix.Notifications",
            "Changed",
            &(),
        );
        if let Err(error) = told {
            tracing::warn!(%error, "the bar is not told");
        }
    }

    pub fn invoked(&self, id: u32, action: &str) {
        self.signal("ActionInvoked", &(id, action));
    }

    fn signal<B>(&self, name: &str, body: &B)
    where
        B: zbus::export::serde::ser::Serialize + zbus::zvariant::DynamicType,
    {
        if let Err(error) = self.0.emit_signal(None::<&str>, PATH, NAME, name, body) {
            tracing::warn!(%error, "could not tell the program");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{LE, serialized::Context, to_bytes};

    #[test]
    fn the_clock_gets_private_keys_and_a_bounded_batch_of_dismissals() {
        let (banners, asked) = nodalix_shell::toolkit::reexports::calloop::channel::channel();
        let past = Past {
            history: Shared::default(),
            banners,
        };
        lock(&past.history).add(
            &Notice {
                id: 70,
                opens: true,
                ..Default::default()
            },
            300,
        );
        let rows = past.inbox();
        let key = rows[0].0;
        assert_ne!(key, 70);
        assert_eq!(past.history()[0].0, 70);
        let wire = to_bytes(Context::new_dbus(LE, 0), &rows).unwrap();
        let (decoded, _): (Vec<model::Entry>, _) = wire.deserialize().unwrap();
        assert_eq!(decoded, rows);
        past.dismiss(vec![]);
        past.dismiss(vec![key; model::KEPT + 1]);
        assert!(asked.try_recv().is_err());
        past.open(key);
        assert!(matches!(asked.try_recv(), Ok(Asked::Open(k)) if k == key));
        past.dismiss(vec![key]);
        assert!(matches!(asked.try_recv(), Ok(Asked::Dismiss(keys)) if keys == [key]));
        // The banner thread, not a bus callback, resolves the key.
        assert_eq!(past.newest(), 300);
    }

    #[test]
    fn the_panel_receives_eight_bytes_even_with_a_full_history() {
        let (banners, _asked) = nodalix_shell::toolkit::reexports::calloop::channel::channel();
        let past = Past {
            history: Shared::default(),
            banners,
        };
        let context = Context::new_dbus(LE, 0);
        for id in 1..=model::KEPT as u32 {
            let item = Notice {
                id,
                app: "Correo".into(),
                summary: "Aviso".into(),
                body: "Texto de ejemplo".repeat(12),
                ..Notice::default()
            };
            lock(&past.history).add(&item, i64::from(id));
        }
        let newest = past.newest();
        let history = past.history();
        assert_eq!(newest, model::KEPT as i64);
        assert_eq!(history.len(), model::KEPT);
        assert_eq!(to_bytes(context, &newest).unwrap().len(), 8);
        assert!(to_bytes(context, &history).unwrap().len() > 10_000);
        past.clear();
        assert_eq!(past.newest(), 0);
    }
}

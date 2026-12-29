// SPDX-License-Identifier: GPL-3.0-or-later
//! Looks after an unattended computer: when nobody has been there for a while the screens go
//! dark and lock, and it locks before the computer sleeps and when logind asks for the session
//! to be locked. It draws nothing.

mod model;

use std::{
    error::Error,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use nodalix_shell::{
    toolkit::reexports::{
        calloop::{EventLoop, channel},
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Dispatch, QueueHandle, delegate_noop,
            globals::{GlobalListContents, registry_queue_init},
            protocol::{wl_output, wl_registry, wl_seat},
        },
    },
    watch,
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
    zwlr_output_power_v1::{Mode, ZwlrOutputPowerV1},
};
use zbus::zvariant::{OwnedFd, OwnedObjectPath};

const LOGIND: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";

/// Locks and waits a moment for the screen to be covered, which the lock says by writing a
/// line. Where a lock already holds it, the new one leaves at once.
fn lock() {
    let program = std::env::current_exe().map(|own| own.with_file_name("nodalix-lock"));
    let child = program.and_then(|program| Command::new(program).stdout(Stdio::piped()).spawn());
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            tracing::error!(%error, "could not lock the screen");
            return;
        }
    };
    let (told, locked) = mpsc::channel();
    let said = child.stdout.take();
    thread::spawn(move || {
        if let Some(said) = said {
            // The line, or nothing if the program went first.
            let _ = BufReader::new(said).read_line(&mut String::new());
        }
        let _ = told.send(());
        let _ = child.wait();
    });
    if locked.recv_timeout(Duration::from_secs(3)).is_err() {
        tracing::warn!("the lock has not said that the screen is covered");
    }
}

fn manager(system: &zbus::blocking::Connection) -> zbus::Result<zbus::blocking::Proxy<'static>> {
    zbus::blocking::Proxy::new(system, LOGIND, MANAGER_PATH, MANAGER)
}

/// Asks logind to wait for us before sleeping.
fn hold_sleep(system: &zbus::blocking::Connection) -> Option<OwnedFd> {
    let why = (
        "sleep",
        "Nodalix",
        "Bloquear la pantalla antes de suspender",
        "delay",
    );
    manager(system)
        .and_then(|manager| manager.call("Inhibit", &why))
        .map_err(|error| tracing::warn!(%error, "sleeping will not wait for the lock"))
        .ok()
}

/// Locks before each sleep, holding it back until the screen is covered.
fn before_sleep() -> zbus::Result<()> {
    let system = zbus::blocking::Connection::system()?;
    let changes = manager(&system)?.receive_signal("PrepareForSleep")?;
    let mut held = hold_sleep(&system);
    for change in changes {
        if change.body().deserialize::<bool>()? {
            lock();
            held = None;
        } else if held.is_none() {
            held = hold_sleep(&system);
        }
    }
    Ok(())
}

/// Locks when logind says so, as `loginctl lock-session` does.
fn when_asked() -> zbus::Result<()> {
    let system = zbus::blocking::Connection::system()?;
    let manager = manager(&system)?;
    let session: OwnedObjectPath = match std::env::var("XDG_SESSION_ID") {
        Ok(id) => manager.call("GetSession", &id)?,
        Err(_) => manager.call("GetSessionByPID", &std::process::id())?,
    };
    let session =
        zbus::blocking::Proxy::new(&system, LOGIND, session, "org.freedesktop.login1.Session")?;
    for _ in session.receive_signal("Lock")? {
        lock();
    }
    Ok(())
}

fn setting(schema: &str, key: &str) -> Option<String> {
    let output = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

fn delay() -> Option<Duration> {
    model::delay(setting("org.gnome.desktop.session", "idle-delay").as_deref())
}

fn locks() -> bool {
    model::locks(setting("org.gnome.desktop.screensaver", "lock-enabled").as_deref())
}

struct Watcher {
    /// The screens, to turn them off and on; kept while they are dark.
    power: Option<ZwlrOutputPowerManagerV1>,
    registry: wl_registry::WlRegistry,
    outputs: Vec<(u32, u32)>,
    dark: Vec<ZwlrOutputPowerV1>,
    notifier: ExtIdleNotifierV1,
    seat: wl_seat::WlSeat,
    queue: QueueHandle<Watcher>,
    notification: Option<ExtIdleNotificationV1>,
}

impl Watcher {
    fn darken(&mut self) {
        let Some(manager) = &self.power else {
            return;
        };
        for &(name, version) in &self.outputs {
            let output: wl_output::WlOutput =
                self.registry.bind(name, version.min(4), &self.queue, ());
            let switch = manager.get_output_power(&output, &self.queue, ());
            switch.set_mode(Mode::Off);
            self.dark.push(switch);
        }
    }

    fn light(&mut self) {
        for switch in self.dark.drain(..) {
            switch.set_mode(Mode::On);
            switch.destroy();
        }
    }

    /// Asks again to be told, with what the settings now say.
    fn listen(&mut self) {
        if let Some(old) = self.notification.take() {
            old.destroy();
        }
        self.notification = delay().map(|delay| {
            let millis = u32::try_from(delay.as_millis()).unwrap_or(u32::MAX);
            self.notifier
                .get_idle_notification(millis, &self.seat, &self.queue, ())
        });
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => {
                // Locked first, so that it comes back asking for the password.
                if locks() {
                    lock();
                }
                watcher.darken();
            }
            ext_idle_notification_v1::Event::Resumed => watcher.light(),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Watcher {
    fn event(
        watcher: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Screens come and go.
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_output" => watcher.outputs.push((name, version)),
            wl_registry::Event::GlobalRemove { name } => {
                watcher.outputs.retain(|(known, _)| *known != name);
            }
            _ => {}
        }
    }
}

delegate_noop!(Watcher: ignore wl_seat::WlSeat);
delegate_noop!(Watcher: ExtIdleNotifierV1);
delegate_noop!(Watcher: ignore wl_output::WlOutput);
delegate_noop!(Watcher: ZwlrOutputPowerManagerV1);
delegate_noop!(Watcher: ignore ZwlrOutputPowerV1);

fn main() -> Result<(), Box<dyn Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    thread::spawn(|| {
        if let Err(error) = before_sleep() {
            tracing::warn!(%error, "sleeping will not lock the screen");
        }
    });
    thread::spawn(|| {
        if let Err(error) = when_asked() {
            tracing::warn!(%error, "logind's asks to lock are not heard");
        }
    });

    let connection = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Watcher>(&connection)?;
    let handle = queue.handle();
    let outputs = globals.contents().with_list(|list| {
        list.iter()
            .filter(|global| global.interface == "wl_output")
            .map(|global| (global.name, global.version))
            .collect()
    });
    let mut watcher = Watcher {
        power: globals.bind(&handle, 1..=1, ()).ok(),
        registry: globals.registry().clone(),
        outputs,
        dark: Vec::new(),
        notifier: globals.bind(&handle, 1..=1, ())?,
        seat: globals.bind(&handle, 1..=1, ())?,
        queue: handle,
        notification: None,
    };
    watcher.listen();

    let mut event_loop: EventLoop<'static, Watcher> = EventLoop::try_new()?;
    WaylandSource::new(connection, queue).insert(event_loop.handle())?;
    let watched = [
        ("org.gnome.desktop.session", "idle-delay"),
        ("org.gnome.desktop.screensaver", "lock-enabled"),
    ];
    let mut watching = Vec::new();
    for (schema, key) in watched {
        let Some((watch, changes)) = watch::lines("gsettings", &["monitor", schema, key]) else {
            continue;
        };
        event_loop
            .handle()
            .insert_source(changes, |event, (), watcher: &mut Watcher| {
                if let channel::Event::Msg(()) = event {
                    watcher.listen();
                }
            })
            .map_err(|error| error.error)?;
        watching.push(watch);
    }
    event_loop.run(None, &mut watcher, |_| {})?;
    Ok(())
}

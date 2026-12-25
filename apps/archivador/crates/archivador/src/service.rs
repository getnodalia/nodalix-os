// SPDX-License-Identifier: GPL-3.0-or-later
//! What the two D-Bus services share: they have no window, start one in a process of its own for
//! each call, and leave when the last one has been closed for a while.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;

/// This program, to start another of it.
pub fn program() -> PathBuf {
    std::env::current_exe()
        .ok()
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("nodalix-archivador"))
}

/// The arguments that start a window with `launch`.
pub fn window_arguments(launch: &crate::app::Launch) -> Option<Vec<OsString>> {
    let text = serde_json::to_string(launch).ok()?;
    Some(vec![program().into(), "--launch".into(), text.into()])
}

/// A service that stays while it has windows open, and `linger` seconds after. Leaving at once
/// would also close its windows where the service manager ends everything a service started.
#[derive(Clone)]
pub struct Stay {
    main: glib::MainLoop,
    open: Rc<Cell<u32>>,
    /// The windows that are open, to close them when asked to quit.
    windows: Rc<RefCell<Vec<gio::Subprocess>>>,
    linger: u32,
    timer: Rc<RefCell<Option<glib::SourceId>>>,
}

impl Stay {
    pub fn new(main: glib::MainLoop, linger: u32) -> Self {
        let stay = Self {
            main,
            open: Rc::default(),
            windows: Rc::default(),
            linger,
            timer: Rc::default(),
        };
        stay.count_down();
        stay
    }

    fn count_down(&self) {
        self.cancel();
        let (main, timer) = (self.main.clone(), self.timer.clone());
        let source = glib::timeout_add_seconds_local_once(self.linger, move || {
            timer.borrow_mut().take();
            main.quit();
        });
        *self.timer.borrow_mut() = Some(source);
    }

    fn cancel(&self) {
        if let Some(source) = self.timer.borrow_mut().take() {
            source.remove();
        }
    }

    /// A window was started.
    pub fn hold(&self) {
        self.open.set(self.open.get() + 1);
        self.cancel();
    }

    /// Keeps the service while this window is open.
    pub fn watch(&self, window: gio::Subprocess) {
        self.hold();
        self.windows.borrow_mut().push(window.clone());
        let stay = self.clone();
        let done = window.clone();
        window.wait_async(gio::Cancellable::NONE, move |_| {
            stay.windows.borrow_mut().retain(|w| *w != done);
            stay.release();
        });
    }

    /// Closes every window and leaves.
    pub fn quit(&self) {
        for window in self.windows.borrow().iter() {
            // SIGTERM.
            window.send_signal(15);
        }
        self.main.quit();
    }

    /// One of them is gone.
    pub fn release(&self) {
        self.open.set(self.open.get().saturating_sub(1));
        if self.open.get() == 0 {
            self.count_down();
        }
    }
}

/// Asks the session bus for a name, for as long as the program runs.
pub fn own_name(name: &str, flags: gio::BusNameOwnerFlags) {
    // Not `bus_own_name_on_connection`: when the bus goes away, at the end of the session, it says
    // the name is lost without a connection, which its Rust wrapper unwraps, and that aborts. This
    // one uses the same shared connection. Dropping the id does not give the name up.
    let _owner = gio::bus_own_name(
        gio::BusType::Session,
        name,
        flags,
        |_, _| {},
        |_, _| {},
        |connection, name| {
            // Without a connection it is the bus that went away, not a program that has the name.
            if connection.is_some() {
                eprintln!("archivador: {name} is held by another program");
            }
        },
    );
}

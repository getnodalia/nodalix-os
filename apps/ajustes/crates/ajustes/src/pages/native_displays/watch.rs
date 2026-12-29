// SPDX-License-Identifier: GPL-3.0-or-later
//! Attach a one-shot socket to Settings' existing background context.
use crate::bg::Bg;
use gio::prelude::SocketExtManual;
use std::{
    os::unix::net::UnixStream,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(super) struct Watch {
    source: glib::Source,
    changed: Arc<AtomicBool>,
}

impl Watch {
    pub fn new(stream: UnixStream, bg: &Bg) -> Option<Self> {
        let socket = gio::Socket::from_fd(stream.into()).ok()?;
        let changed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&changed);
        let window = bg.window().clone();
        let source = socket.create_source(
            glib::IOCondition::IN | glib::IOCondition::HUP | glib::IOCondition::ERR,
            None::<&gio::Cancellable>,
            Some("nodalix-display-watch"),
            glib::Priority::DEFAULT,
            move |_, _| {
                flag.store(true, Ordering::Release);
                window.request_repaint();
                glib::ControlFlow::Break
            },
        );
        source.attach(Some(&glib::MainContext::ref_thread_default()));
        Some(Self { source, changed })
    }

    pub fn changed(&self) -> bool {
        self.changed.load(Ordering::Acquire)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.source.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn one_rescan_wakes_the_private_context_and_leaving_removes_the_source() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let (bg, _) = Bg::detached(Default::default());
                let (client, server) = UnixStream::pair().unwrap();
                let watch = Watch::new(client, &bg).unwrap();
                assert!(!watch.changed());
                drop(server);
                assert!(context.iteration(false));
                assert!(watch.changed());
                assert!(watch.source.is_destroyed());

                let (client, mut server) = UnixStream::pair().unwrap();
                let watch = Watch::new(client, &bg).unwrap();
                drop(watch);
                server.set_nonblocking(true).unwrap();
                assert_eq!(server.read(&mut [0]).unwrap(), 0);
            })
            .unwrap();
    }
}

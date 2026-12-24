//! A thread with a main loop of its own, for what must not hold up the window: a server to talk
//! to, files to read.

use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::mpsc;

use eframe::egui;

thread_local! {
    /// What the thread keeps between jobs.
    static STATE: RefCell<Option<Rc<dyn Any>>> = const { RefCell::new(None) };
}

/// Tells the window something from another thread, and wakes it to hear it.
pub struct Teller<E> {
    events: mpsc::Sender<E>,
    window: egui::Context,
}

impl<E> Clone for Teller<E> {
    fn clone(&self) -> Self {
        Self {
            events: self.events.clone(),
            window: self.window.clone(),
        }
    }
}

impl<E> Teller<E> {
    pub fn tell(&self, event: E) {
        if self.events.send(event).is_ok() {
            self.window.request_repaint();
        }
    }
}

pub fn teller<E>(window: egui::Context) -> (Teller<E>, mpsc::Receiver<E>) {
    let (events, receive) = mpsc::channel();
    (Teller { events, window }, receive)
}

/// Jobs sent to it are done one at a time, in the order sent, on its thread.
pub struct Worker<S> {
    context: glib::MainContext,
    state: PhantomData<fn(S)>,
}

impl<S: 'static> Worker<S> {
    /// Starts the thread; `make` runs on it first and builds what it keeps.
    pub fn start(make: impl FnOnce(&glib::MainContext) -> S + Send + 'static) -> Self {
        let context = glib::MainContext::new();
        let run = context.clone();
        std::thread::spawn(move || {
            let inner = run.clone();
            let ran = run.with_thread_default(move || {
                let state: Rc<dyn Any> = Rc::new(make(&inner));
                STATE.set(Some(state));
                glib::MainLoop::new(Some(&inner), false).run();
            });
            if let Err(error) = ran {
                eprintln!("worker: {error}");
            }
        });
        Self {
            context,
            state: PhantomData,
        }
    }

    pub fn send(&self, job: impl FnOnce(&Rc<S>) + Send + 'static) {
        // Spawned rather than invoked: it must never run on the caller's thread.
        drop(self.context.spawn(async move {
            let state = STATE.with_borrow(Clone::clone);
            if let Some(state) = state.and_then(|s| s.downcast::<S>().ok()) {
                job(&state);
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_run_in_order_on_one_thread() {
        let (told, heard) = teller(egui::Context::default());
        let worker = Worker::start(move |_| told);
        worker.send(|t| t.tell((1, std::thread::current().id())));
        worker.send(|t| t.tell((2, std::thread::current().id())));
        let wait = std::time::Duration::from_secs(5);
        let first = heard.recv_timeout(wait).expect("the first");
        let second = heard.recv_timeout(wait).expect("the second");
        assert_eq!((first.0, second.0), (1, 2));
        assert_eq!(first.1, second.1);
        assert_ne!(first.1, std::thread::current().id());
    }
}

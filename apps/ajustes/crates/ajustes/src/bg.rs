//! What must not hold up the window: services to ask and commands to run. It all happens on one
//! thread with a main loop of its own, and a page reads what it left behind.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};

use nodalix_nui::ui::Context;
use nodalix_nui::worker::Worker;

/// The way to the background thread.
#[derive(Clone)]
pub struct Bg {
    /// `None` in tests, where nothing is asked of the system.
    worker: Option<Arc<Worker<()>>>,
    window: Context,
    toasts: mpsc::Sender<String>,
}

impl Bg {
    pub fn start(window: Context) -> (Self, mpsc::Receiver<String>) {
        let (mut bg, heard) = Self::detached(window);
        bg.worker = Some(Arc::new(Worker::start(|_| ())));
        (bg, heard)
    }

    /// A background that does nothing, for tests of the pages.
    pub fn detached(window: Context) -> (Self, mpsc::Receiver<String>) {
        let (toasts, heard) = mpsc::channel();
        (
            Self {
                worker: None,
                window,
                toasts,
            },
            heard,
        )
    }

    /// Runs on the background thread the future that `make` builds there, so it may hold what
    /// cannot leave a thread (bus connections, proxies, file monitors).
    pub fn run<F>(&self, make: impl FnOnce(Bg) -> F + Send + 'static)
    where
        F: Future<Output = ()> + 'static,
    {
        let bg = self.clone();
        if let Some(worker) = &self.worker {
            worker.send(move |_| {
                glib::spawn_future_local(make(bg));
            });
        }
    }

    /// Says something short at the foot of the window.
    pub fn toast(&self, text: impl Into<String>) {
        // Without a window there is nobody to tell.
        if self.toasts.send(text.into()).is_ok() {
            self.window.request_repaint();
        }
    }

    pub fn wake(&self) {
        self.window.request_repaint();
    }

    pub fn window(&self) -> &Context {
        &self.window
    }
}

/// What a page knows about the system: written by the background, read by the window.
pub struct Live<T> {
    data: Arc<Mutex<T>>,
    /// A [`Live::refresh`] is under way.
    pending: Arc<AtomicBool>,
    pub bg: Bg,
}

impl<T> Clone for Live<T> {
    fn clone(&self) -> Self {
        Self {
            data: self.data.clone(),
            pending: self.pending.clone(),
            bg: self.bg.clone(),
        }
    }
}

/// Lets the next refresh start when one ends, however it ends.
struct Done(Arc<AtomicBool>);

impl Drop for Done {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl<T: Send + 'static> Live<T> {
    pub fn new(bg: &Bg, data: T) -> Self {
        Self {
            data: Arc::new(Mutex::new(data)),
            pending: Arc::default(),
            bg: bg.clone(),
        }
    }

    /// Looks at what is there. Do not hold it while drawing: take a copy of what is needed.
    pub fn get(&self) -> MutexGuard<'_, T> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what is there and has the window drawn again.
    pub fn set(&self, change: impl FnOnce(&mut T)) {
        change(&mut self.get());
        self.bg.wake();
    }

    /// Runs `make`'s future on the background thread.
    pub fn run<F>(&self, make: impl FnOnce(Live<T>) -> F + Send + 'static)
    where
        F: Future<Output = ()> + 'static,
    {
        let live = self.clone();
        self.bg.run(move |_| make(live));
    }

    /// Like [`Live::run`], but not while an earlier refresh is still under way.
    pub fn refresh<F>(&self, make: impl FnOnce(Live<T>) -> F + Send + 'static)
    where
        F: Future<Output = ()> + 'static,
    {
        if self.bg.worker.is_none() || self.pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let live = self.clone();
        let done = Done(self.pending.clone());
        self.bg.run(move |_| async move {
            let _done = done;
            make(live).await;
        });
    }
}

/// Says when something is due again while a page is on screen.
#[derive(Default)]
pub struct Every {
    last: Option<f64>,
}

impl Every {
    /// `true` the first time and then every `seconds`, as long as this is asked each frame.
    pub fn due(&mut self, ctx: &Context, seconds: f64) -> bool {
        let now = ctx.input(|i| i.time);
        let due = self.last.is_none_or(|last| now - last >= seconds);
        if due {
            self.last = Some(now);
        }
        let wait = self
            .last
            .map_or(seconds, |last| (last + seconds - now).max(0.05));
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        due
    }

    /// Makes the next [`Every::due`] true.
    pub fn now(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    fn refresh(live: &Live<()>, runs: &Arc<AtomicUsize>) {
        let runs = runs.clone();
        live.refresh(move |_| async move {
            glib::timeout_future(Duration::from_millis(100)).await;
            runs.fetch_add(1, Ordering::SeqCst);
        });
    }

    fn settle(live: &Live<()>) {
        let start = Instant::now();
        while live.pending.load(Ordering::Acquire) {
            assert!(start.elapsed() < Duration::from_secs(10), "never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_refresh_can_start_again_only_after_the_one_under_way_ends() {
        let (bg, _heard) = Bg::start(Context::default());
        let live = Live::new(&bg, ());
        let runs = Arc::new(AtomicUsize::new(0));
        refresh(&live, &runs);
        refresh(&live, &runs);
        settle(&live);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        refresh(&live, &runs);
        settle(&live);
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }
}

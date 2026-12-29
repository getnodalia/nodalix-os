// SPDX-License-Identifier: GPL-3.0-or-later
//! Thumbnails, made on worker threads and remembered while the app runs: images are decoded here,
//! everything else (videos, PDFs…) comes from the system's thumbnailers.
//!
//! A file asks for its thumbnail every frame it is on screen. What nobody asked for in the last
//! frames is not made at all, so a fast scroll leaves nothing behind.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::UNIX_EPOCH;

use archivador_core::entry::Entry;
use egui::{Context, TextureHandle, TextureOptions};

use crate::pictures::{self, Picture};
use crate::thumbnailers;

/// Past this size a file is not worth decoding just to draw a thumbnail.
const LARGEST: u64 = 40_000_000;
/// How many thumbnails are kept; the oldest go first.
const KEPT: usize = 400;
/// How many are made at once: enough to use the machine, few enough that it stays quick.
const WORKERS: usize = 4;
/// A thumbnail nobody asked for in this many frames is not made.
const STALE: u64 = 3;

const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "tif", "tiff",
];

type Key = (PathBuf, u64, i32);

fn decodable(entry: &Entry) -> bool {
    entry.size <= LARGEST && EXTENSIONS.contains(&entry.extension().as_str())
}

pub fn content_type(name: &str) -> String {
    gio::content_type_guess(Some(name), None::<&[u8]>)
        .0
        .to_string()
}

/// Whether a thumbnail can be made for this file.
pub fn wanted(entry: &Entry) -> bool {
    !entry.is_dir
        && entry.size > 0
        && (decodable(entry) || thumbnailers::handles(&content_type(&entry.name)))
}

fn key(entry: &Entry, size: i32) -> Key {
    let modified = entry
        .modified
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    (entry.path.clone(), modified, size)
}

struct Request {
    key: Key,
    decode: bool,
}

#[derive(Default)]
struct Queue {
    /// The last asked for on top: after a scroll, what is on screen comes first.
    waiting: Vec<Request>,
    /// The frame each waiting file was last asked for in.
    asked: HashMap<Key, u64>,
    frame: u64,
    closed: bool,
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

pub struct Thumbs {
    queue: Shared,
    done: mpsc::Receiver<(Key, Option<Picture>)>,
    ready: HashMap<Key, TextureHandle>,
    order: VecDeque<Key>,
    /// Files no thumbnail could be made of, so they are not tried at every frame.
    failed: HashSet<Key>,
}

impl Thumbs {
    pub fn new(ctx: &Context) -> Self {
        let queue: Shared = Arc::default();
        let (send, done) = mpsc::channel();
        for _ in 0..WORKERS {
            let (queue, send, ctx) = (queue.clone(), send.clone(), ctx.clone());
            std::thread::spawn(move || work(&queue, &send, &ctx));
        }
        Self {
            queue,
            done,
            ready: HashMap::new(),
            order: VecDeque::new(),
            failed: HashSet::new(),
        }
    }

    /// Call once a frame, before anything asks: takes what the workers finished.
    pub fn receive(&mut self, ctx: &Context) {
        if let Ok(mut queue) = self.queue.0.lock() {
            queue.frame = ctx.cumulative_frame_nr();
        }
        while let Ok((key, picture)) = self.done.try_recv() {
            let Some(picture) = picture else {
                self.failed.insert(key);
                continue;
            };
            let name = format!("thumb:{}:{}", key.0.display(), key.2);
            let texture = ctx.load_texture(name, picture.color_image(), TextureOptions::LINEAR);
            if self.ready.insert(key.clone(), texture).is_none() {
                self.order.push_back(key);
            }
            if self.order.len() > KEPT {
                if let Some(oldest) = self.order.pop_front() {
                    self.ready.remove(&oldest);
                }
            }
        }
    }

    /// The thumbnail of `entry`, `size` pixels at most on a side, if it is made. Otherwise it is
    /// asked for, and the window is redrawn when it arrives.
    pub fn get(&mut self, entry: &Entry, size: i32) -> Option<&TextureHandle> {
        if !wanted(entry) {
            return None;
        }
        let key = key(entry, size);
        if self.ready.contains_key(&key) {
            return self.ready.get(&key);
        }
        if self.failed.contains(&key) {
            return None;
        }
        let Ok(mut queue) = self.queue.0.lock() else {
            return None;
        };
        let frame = queue.frame;
        if queue.asked.insert(key.clone(), frame).is_none() {
            queue.waiting.push(Request {
                key,
                decode: decodable(entry),
            });
            self.queue.1.notify_one();
        }
        None
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.queue.0.lock() {
            queue.closed = true;
        }
        self.queue.1.notify_all();
    }
}

fn next(queue: &Shared) -> Option<Request> {
    let (lock, woken) = &**queue;
    let mut state = lock.lock().ok()?;
    loop {
        if state.closed {
            return None;
        }
        while let Some(request) = state.waiting.pop() {
            let fresh = state
                .asked
                .get(&request.key)
                .is_some_and(|&at| state.frame <= at + STALE);
            if fresh {
                return Some(request);
            }
            state.asked.remove(&request.key);
        }
        state = woken.wait(state).ok()?;
    }
}

fn work(queue: &Shared, send: &mpsc::Sender<(Key, Option<Picture>)>, ctx: &Context) {
    while let Some(Request { key, decode }) = next(queue) {
        let (path, mtime, size) = (&key.0, key.1, key.2);
        let picture = if decode {
            pictures::load(path, size)
        } else {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let content_type = content_type(&name.unwrap_or_default());
            thumbnailers::thumbnail(path, &content_type, mtime, size)
        };
        if send.send((key.clone(), picture)).is_err() {
            return;
        }
        // Only now, so that the file is not queued again while it is on its way.
        if let Ok(mut state) = queue.0.lock() {
            state.asked.remove(&key);
        }
        ctx.request_repaint();
    }
}

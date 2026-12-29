// SPDX-License-Identifier: GPL-3.0-or-later
//! What only the window system can do, through Nodalia UI's winit: files on the clipboard and
//! dragged to other programs, and a chooser kept over the window that asked for it. Without it
//! (X11, tests) a copy stays inside Archivador and there is no dragging out.

use std::path::PathBuf;
use std::sync::Arc;

use archivador_core::clipboard::{Clipboard as Files, Mode};
use egui::Context;
use winit::platform::wayland::{
    Clipboard, ClipboardContent, ClipboardFiles, DragIcon, RegularTransferHandle, SelectionClaim,
    TransferOptions, TransferWaker, WindowExtWayland,
};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::Window;

use crate::pictures::Picture;

/// The side of the picture that follows the pointer.
pub const DRAG_ICON: usize = 56;
/// How far each file of a pile is drawn from the one under it.
const PILE: usize = 6;

#[derive(Default)]
pub struct Platform {
    window: Option<Arc<Window>>,
    clipboard: Option<Clipboard>,
    /// What was copied when the window system takes no files.
    kept: Option<Files>,
    pasting: Option<RegularTransferHandle>,
    generation: u64,
}

fn waker(ctx: &Context) -> TransferWaker {
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint())
}

impl Platform {
    pub fn new(window: Option<Arc<Window>>) -> Self {
        let clipboard =
            window
                .as_ref()
                .and_then(|window| match window.display_handle().ok()?.as_raw() {
                    RawDisplayHandle::Wayland(handle) => Clipboard::for_display(handle.display),
                    _ => None,
                });
        Self {
            window,
            clipboard,
            ..Self::default()
        }
    }

    fn claim(&self) -> Option<(&Clipboard, SelectionClaim)> {
        let (clipboard, window) = (self.clipboard.as_ref()?, self.window.as_ref()?);
        let claim = SelectionClaim {
            target_window: window.id(),
            caller_generation: self.generation,
            trigger: clipboard.input_origin(window.id()).ok()?,
        };
        Some((clipboard, claim))
    }

    /// Puts files on the clipboard, saying whether they were copied or cut. Call while the input
    /// that asked for it is being handled.
    pub fn copy(&mut self, mode: Mode, paths: Vec<PathBuf>) {
        self.generation += 1;
        let files = ClipboardFiles {
            paths: paths.clone(),
            cut: mode == Mode::Cut,
        };
        let taken = self
            .claim()
            .is_some_and(|(clipboard, claim)| clipboard.claim_files(files, claim).is_ok());
        self.kept = (!taken).then(|| Files::new(mode, paths));
    }

    /// Asks for the files on the clipboard; [`Self::pasted`] has them.
    pub fn paste(&mut self, ctx: &Context) {
        if self.kept.is_some() {
            ctx.request_repaint();
            return;
        }
        let (Some(clipboard), Some(window)) = (&self.clipboard, &self.window) else {
            return;
        };
        self.generation += 1;
        let options = TransferOptions::new(window.id(), self.generation, waker(ctx));
        self.pasting = clipboard.begin_load_files(options).ok();
    }

    /// The files asked for with [`Self::paste`], once they are there. A cut is taken off the
    /// clipboard, so that a second paste does not move what is already moving.
    pub fn pasted(&mut self) -> Option<Files> {
        if let Some(kept) = self.kept.clone() {
            if kept.mode == Mode::Cut {
                self.kept = None;
            }
            return Some(kept);
        }
        let answer = self.pasting.as_ref()?.try_take()?;
        self.pasting = None;
        let Ok(ClipboardContent::Text(text)) = answer else {
            return None;
        };
        let files = ClipboardFiles::parse(&text)?;
        if files.paths.is_empty() {
            return None;
        }
        if files.cut {
            if let Some((clipboard, claim)) = self.claim() {
                let _ = clipboard.claim_text(Arc::from(""), claim);
            }
        }
        let mode = if files.cut { Mode::Cut } else { Mode::Copy };
        Some(Files::new(mode, files.paths))
    }

    /// Drags files out, to be dropped on this window or any other program's. `true` when the
    /// drag started: the button is then the window system's.
    pub fn drag(&self, paths: Vec<PathBuf>, icon: Option<&Picture>) -> bool {
        let Some(window) = &self.window else {
            return false;
        };
        let pile = icon.map(|icon| pile(icon, paths.len().min(3)));
        let scale = window.scale_factor().round().max(1.0) as u32;
        let icon = pile.as_ref().map(|p| DragIcon {
            rgba: p.rgba.clone(),
            width: p.width as u32,
            height: p.height as u32,
            scale,
        });
        let files = ClipboardFiles { paths, cut: false };
        window.start_file_drag(&files, icon.as_ref()).is_ok()
    }

    /// Keeps this window over the one that asked, from the handle it exported.
    pub fn set_parent(&self, handle: &str, modal: bool) {
        if let (Some(window), Some(handle)) = (&self.window, handle.strip_prefix("wayland:")) {
            if let Err(error) = window.set_parent_from_handle(handle, modal) {
                eprintln!("archivador: {error}");
            }
        }
    }
}

/// The icon, over copies of itself when several files are carried.
fn pile(icon: &Picture, count: usize) -> Picture {
    let count = count.max(1);
    let step = PILE * (icon.width.max(1) / DRAG_ICON).max(1);
    let spread = step * (count - 1);
    let (width, height) = (icon.width + spread, icon.height + spread);
    let mut rgba = vec![0u8; width * height * 4];
    for layer in (0..count).rev() {
        let offset = step * layer;
        for y in 0..icon.height {
            for x in 0..icon.width {
                let from = &icon.rgba[(y * icon.width + x) * 4..][..4];
                let at = ((y + offset) * width + x + offset) * 4;
                let to = &mut rgba[at..at + 4];
                // Straight alpha, the upper over the lower.
                let (top, under) = (u32::from(from[3]), u32::from(to[3]));
                let out = top * 255 + under * (255 - top);
                if out == 0 {
                    continue;
                }
                for channel in 0..3 {
                    let mixed = u32::from(from[channel]) * top * 255
                        + u32::from(to[channel]) * under * (255 - top);
                    to[channel] = (mixed / out) as u8;
                }
                to[3] = (out / 255) as u8;
            }
        }
    }
    Picture {
        width,
        height,
        rgba,
    }
}

/// Whether a drop means copy rather than move: a drag from another program is copied, one of
/// ours moves unless Ctrl is held.
pub fn drop_copies(ours: bool, ctrl: bool) -> bool {
    !ours || ctrl
}

/// The files of a drop.
pub fn dropped(files: &[egui::DroppedFileHandle]) -> Vec<PathBuf> {
    files.iter().map(|f| f.path().to_path_buf()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pile_is_as_big_as_its_files_spread() {
        let icon = Picture {
            width: DRAG_ICON,
            height: DRAG_ICON,
            rgba: vec![255; DRAG_ICON * DRAG_ICON * 4],
        };
        assert_eq!(pile(&icon, 1), icon);
        let three = pile(&icon, 3);
        assert_eq!((three.width, three.height), (68, 68));
        // The corner nothing covers stays clear.
        assert_eq!(three.rgba[(67 * 68) * 4 + 3], 0);
    }

    #[test]
    fn a_drag_from_another_program_copies() {
        assert!(drop_copies(false, false));
        assert!(!drop_copies(true, false));
        assert!(drop_copies(true, true));
    }
}

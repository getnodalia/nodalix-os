//! Changing the pages of the PDF being read: turning one, deleting it, moving it, putting the
//! pages of another file in. The file is changed in memory (by `vista-core`) and read again, and
//! each step is kept so that it can be undone; nothing reaches the disk until it is saved.

use std::fs;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use ndl::gtk::{gio, glib, prelude::FileExt};
use nodalia_gtk as ndl;
use vista_core::pdfpages::{self, Op};

use crate::i18n::tr;
use crate::pdf::PdfView;

/// Steps of page changes kept for undo, in bytes of PDF, as a whole.
const KEPT_BYTES: usize = 400 * 1024 * 1024;

/// Reads a PDF from bytes the document then keeps hold of.
pub fn document_from(bytes: Vec<u8>) -> Result<poppler::Document, String> {
    poppler::Document::from_bytes(&glib::Bytes::from_owned(bytes), None)
        .map_err(|e| e.message().to_string())
}

impl PdfView {
    /// The document as a file's bytes, with the marks put on it.
    fn bytes(&self) -> Result<Vec<u8>, String> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let temp = std::env::temp_dir().join(format!(
            "vista-{}-{}.pdf",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let result = self
            .document
            .borrow()
            .save(&gio::File::for_path(&temp).uri())
            .map_err(|e| e.message().to_string())
            .and_then(|()| fs::read(&temp).map_err(|e| e.to_string()));
        let _ = fs::remove_file(&temp);
        result
    }

    /// Does `op` to the document and shows the result.
    pub fn page_op(self: &Rc<Self>, op: &Op) -> Result<(), String> {
        let before = self.bytes()?;
        let after = pdfpages::apply(&before, op)?;
        let document = document_from(after)?;
        {
            let mut kept = self.snapshots.borrow_mut();
            kept.push(before);
            while kept.len() > 1 && kept.iter().map(Vec::len).sum::<usize>() > KEPT_BYTES {
                kept.remove(0);
            }
        }
        // The marks were written into the bytes, so they are part of the document now.
        self.replace_document(document);
        self.notify();
        Ok(())
    }

    /// The page in view, from 0.
    fn here(&self) -> usize {
        (self.current_page() - 1).max(0) as usize
    }

    /// Turns the page in view a quarter turn: 1 clockwise, -1 the other way.
    pub fn rotate_page(self: &Rc<Self>, quarter_turns: i32) -> Result<(), String> {
        let page = self.here();
        self.page_op(&Op::Rotate {
            page,
            quarter_turns,
        })?;
        self.goto(page as i32, 0.0, 12.0);
        Ok(())
    }

    pub fn delete_page(self: &Rc<Self>) -> Result<(), String> {
        let page = self.here();
        self.page_op(&Op::Delete { page })?;
        self.goto(page.min(self.pages() as usize - 1) as i32, 0.0, 12.0);
        Ok(())
    }

    /// Puts the pages of another PDF after the page in view.
    pub fn insert_pages(self: &Rc<Self>, other: Vec<u8>) -> Result<(), String> {
        let at = self.here() + 1;
        self.page_op(&Op::Insert { at, other })?;
        self.goto(at as i32, 0.0, 12.0);
        Ok(())
    }

    /// Moves page `from` so that it is page `to` (both from 0), as a drag in the strip does.
    pub fn move_page(self: &Rc<Self>, from: usize, to: usize) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        self.page_op(&Op::Move { from, to })?;
        self.goto(to as i32, 0.0, 12.0);
        Ok(())
    }

    /// Reads the PDF in `file` and puts its pages after the page in view.
    pub fn insert_from(self: &Rc<Self>, file: &gio::File) {
        let (this, file) = (self.clone(), file.clone());
        glib::spawn_future_local(async move {
            let read = gio::spawn_blocking(move || {
                file.load_bytes(gio::Cancellable::NONE)
                    .map(|(bytes, _)| bytes.to_vec())
                    .map_err(|e| e.message().to_string())
            })
            .await;
            match read {
                Ok(Ok(bytes)) => {
                    if let Err(reason) = this.insert_pages(bytes) {
                        this.fail(reason);
                    }
                }
                Ok(Err(reason)) => this.fail(reason),
                Err(_) => this.fail(String::new()),
            }
        });
    }

    /// Does a change to the pages and says why if it could not be made.
    pub fn attempt(self: &Rc<Self>, change: impl FnOnce(&Rc<Self>) -> Result<(), String>) {
        if let Err(reason) = change(self) {
            self.fail(reason);
        }
    }
}

/// The menu of what can be done to a page, in the header menu and on a right click in the strip.
pub fn page_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for (label, action, icon) in [
        (
            tr("Rotate page left"),
            "win.page-left",
            "object-rotate-left-symbolic",
        ),
        (
            tr("Rotate page right"),
            "win.page-right",
            "object-rotate-right-symbolic",
        ),
        (
            tr("Insert pages from file…"),
            "win.page-insert",
            "list-add-symbolic",
        ),
        (tr("Delete page"), "win.page-delete", "edit-delete-symbolic"),
    ] {
        menu.append_item(&ndl::menu_item(label, action, icon));
    }
    menu
}

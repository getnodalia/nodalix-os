//! Changing which pages a PDF has and how they are turned or ordered, on the bytes of the file:
//! rotate a page, delete one, move one, put the pages of another PDF in. No GTK and no poppler;
//! the file is read and written with `lopdf`.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Error, Object, ObjectId};

/// What to do to a document. Pages are counted from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// Turn a page by a quarter turn: 1 is clockwise, -1 anticlockwise.
    Rotate {
        page: usize,
        quarter_turns: i32,
    },
    Delete {
        page: usize,
    },
    /// Take a page and put it so that it is page `to` afterwards.
    Move {
        from: usize,
        to: usize,
    },
    /// Put every page of `other` (the bytes of another PDF) before page `at`; `at` equal to the
    /// number of pages puts them at the end.
    Insert {
        at: usize,
        other: Vec<u8>,
    },
}

/// The order the pages of a document of `len` pages have after page `from` is moved to place
/// `to`: the old page numbers, in the new order. `None` when either is out of range.
pub fn reorder(len: usize, from: usize, to: usize) -> Option<Vec<usize>> {
    if from >= len || to >= len {
        return None;
    }
    let mut order: Vec<usize> = (0..len).collect();
    let page = order.remove(from);
    order.insert(to, page);
    Some(order)
}

/// How many pages the PDF in `bytes` has.
pub fn page_count(bytes: &[u8]) -> Result<usize, String> {
    Ok(load(bytes)?.get_pages().len())
}

/// The PDF in `bytes` with `op` done to it.
pub fn apply(bytes: &[u8], op: &Op) -> Result<Vec<u8>, String> {
    let mut doc = load(bytes)?;
    let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let check = |page: usize| {
        if page < pages.len() {
            Ok(())
        } else {
            Err(format!("There is no page {}.", page + 1))
        }
    };
    match op {
        Op::Rotate {
            page,
            quarter_turns,
        } => {
            check(*page)?;
            let id = pages[*page];
            let mut dict = materialized(&doc, id).map_err(text)?;
            let now = dict
                .get(b"Rotate")
                .ok()
                .and_then(|r| r.as_i64().ok())
                .unwrap_or(0);
            let next = (now + i64::from(*quarter_turns) * 90).rem_euclid(360);
            dict.set("Rotate", Object::Integer(next));
            doc.objects.insert(id, Object::Dictionary(dict));
        }
        Op::Delete { page } => {
            check(*page)?;
            if pages.len() < 2 {
                return Err("A PDF needs at least one page.".to_string());
            }
            doc.delete_pages(&[u32::try_from(page + 1).map_err(|e| e.to_string())?]);
        }
        Op::Move { from, to } => {
            check(*from)?;
            check(*to)?;
            let order = reorder(pages.len(), *from, *to).ok_or("There is no such page.")?;
            let ordered: Vec<ObjectId> = order.into_iter().map(|i| pages[i]).collect();
            flatten(&mut doc, &ordered)?;
        }
        Op::Insert { at, other } => {
            if *at > pages.len() {
                return Err(format!("There is no place {}.", at + 1));
            }
            let mut other = load(other)?;
            // What each page inherits from its parents is written into the page first: the
            // page tree of the other file is not kept.
            let other_pages: Vec<ObjectId> = other.get_pages().into_values().collect();
            for id in &other_pages {
                let dict = materialized(&other, *id).map_err(text)?;
                other.objects.insert(*id, Object::Dictionary(dict));
            }
            other.renumber_objects_with(doc.max_id + 1);
            doc.max_id = other.max_id;
            let moved: Vec<ObjectId> = other.get_pages().into_values().collect();
            for (id, object) in other.objects {
                // The other file's own catalog and page tree are left behind.
                if !matches!(object.type_name().unwrap_or(b""), b"Catalog" | b"Pages") {
                    doc.objects.insert(id, object);
                }
            }
            let mut ordered = pages.clone();
            for (n, id) in moved.into_iter().enumerate() {
                ordered.insert(at + n, id);
            }
            flatten(&mut doc, &ordered)?;
        }
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

fn load(bytes: &[u8]) -> Result<Document, String> {
    let doc = Document::load_mem(bytes).map_err(text)?;
    if doc.is_encrypted() {
        return Err("This PDF is protected.".to_string());
    }
    if doc.get_pages().is_empty() {
        return Err("This PDF has no pages.".to_string());
    }
    Ok(doc)
}

fn text(e: Error) -> String {
    e.to_string()
}

/// The value of `key` for a page, from the page or the nearest page-tree node above it that has
/// one.
fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Result<Option<Object>, Error> {
    let mut current = page;
    let mut seen = HashSet::new();
    loop {
        if !seen.insert(current) {
            return Err(Error::ReferenceCycle(current));
        }
        let node = match doc.get_dictionary(current) {
            Ok(node) => node,
            // A parent that is gone (the page tree of a file whose pages were taken out of it)
            // has nothing more to give.
            Err(_) if current != page => return Ok(None),
            Err(e) => return Err(e),
        };
        if let Ok(value) = node.get(key) {
            if !matches!(value, Object::Null) {
                return Ok(Some(value.clone()));
            }
        }
        match node.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => return Ok(None),
        }
    }
}

/// The page's dictionary with what it inherits written into it.
fn materialized(doc: &Document, page: ObjectId) -> Result<Dictionary, Error> {
    let mut dict = doc.get_dictionary(page)?.clone();
    for key in [&b"MediaBox"[..], b"CropBox", b"Resources", b"Rotate"] {
        if dict.get(key).is_err() {
            if let Some(value) = inherited(doc, page, key)? {
                dict.set(key.to_vec(), value);
            }
        }
    }
    if dict.get(b"MediaBox").is_err() {
        return Err(Error::DictKey("MediaBox".to_string()));
    }
    Ok(dict)
}

/// Makes `order` the pages of the document: one page tree node, the root, with the pages
/// directly under it in that order.
fn flatten(doc: &mut Document, order: &[ObjectId]) -> Result<(), String> {
    let root = doc
        .catalog()
        .map_err(text)?
        .get(b"Pages")
        .and_then(Object::as_reference)
        .map_err(text)?;
    for id in order {
        let mut dict = materialized(doc, *id).map_err(text)?;
        dict.set("Parent", Object::Reference(root));
        doc.objects.insert(*id, Object::Dictionary(dict));
    }
    let tree = doc.get_dictionary_mut(root).map_err(text)?;
    tree.set(
        "Kids",
        Object::Array(order.iter().map(|id| Object::Reference(*id)).collect()),
    );
    tree.set(
        "Count",
        Object::Integer(i64::try_from(order.len()).map_err(|e| e.to_string())?),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    /// A document of `widths.len()` pages, each as wide as the number says, so a page can be
    /// told from the others. With `nested`, the pages hang under an inner page tree node that
    /// gives them their size and a quarter turn, as many files do.
    fn sample(widths: &[i64], nested: bool) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let root = doc.new_object_id();
        let inner = doc.new_object_id();
        let parent = if nested { inner } else { root };
        let mut kids = Vec::new();
        for width in widths {
            let content = doc.add_object(lopdf::Stream::new(Dictionary::new(), b"q Q".to_vec()));
            let mut page = dictionary! {
                "Type" => "Page",
                "Parent" => parent,
                "Contents" => content,
            };
            if !nested {
                page.set(
                    "MediaBox",
                    vec![0.into(), 0.into(), (*width).into(), 100.into()],
                );
                page.set("Resources", Dictionary::new());
            } else {
                page.set("Width", *width);
            }
            kids.push(Object::Reference(doc.add_object(page)));
        }
        if nested {
            // The inner node's pages are all as wide as the first one: only the order shows.
            let first = widths[0];
            doc.objects.insert(
                inner,
                Object::Dictionary(dictionary! {
                    "Type" => "Pages",
                    "Parent" => root,
                    "Kids" => kids.clone(),
                    "Count" => kids.len() as i64,
                    "MediaBox" => vec![0.into(), 0.into(), first.into(), 100.into()],
                    "Resources" => Dictionary::new(),
                    "Rotate" => 90,
                }),
            );
            doc.objects.insert(
                root,
                Object::Dictionary(dictionary! {
                    "Type" => "Pages",
                    "Kids" => vec![Object::Reference(inner)],
                    "Count" => kids.len() as i64,
                }),
            );
        } else {
            doc.objects.insert(
                root,
                Object::Dictionary(dictionary! {
                    "Type" => "Pages",
                    "Kids" => kids.clone(),
                    "Count" => kids.len() as i64,
                }),
            );
        }
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).expect("saved");
        out
    }

    /// The width of each page's box, which is how the tests tell the pages apart.
    fn widths(bytes: &[u8]) -> Vec<i64> {
        let doc = Document::load_mem(bytes).expect("a document");
        doc.get_pages()
            .into_values()
            .map(|id| {
                let dict = materialized(&doc, id).expect("a page");
                let b = dict
                    .get(b"MediaBox")
                    .expect("a box")
                    .as_array()
                    .expect("an array");
                b[2].as_i64().expect("a number")
            })
            .collect()
    }

    fn rotation(bytes: &[u8], page: usize) -> i64 {
        let doc = Document::load_mem(bytes).expect("a document");
        let id = doc.get_pages().into_values().nth(page).expect("a page");
        materialized(&doc, id)
            .expect("a page")
            .get(b"Rotate")
            .ok()
            .and_then(|r| r.as_i64().ok())
            .unwrap_or(0)
    }

    #[test]
    fn the_new_order_after_a_move() {
        assert_eq!(reorder(4, 0, 2), Some(vec![1, 2, 0, 3]));
        assert_eq!(reorder(4, 3, 0), Some(vec![3, 0, 1, 2]));
        assert_eq!(reorder(4, 1, 1), Some(vec![0, 1, 2, 3]));
        assert_eq!(reorder(4, 4, 0), None);
        assert_eq!(reorder(4, 0, 4), None);
        assert_eq!(reorder(0, 0, 0), None);
    }

    #[test]
    fn pages_are_counted() {
        assert_eq!(page_count(&sample(&[100, 101, 102], false)), Ok(3));
        assert!(page_count(b"not a pdf").is_err());
    }

    #[test]
    fn rotating_adds_to_the_turn_and_wraps() {
        let a = sample(&[100, 101], false);
        let once = apply(
            &a,
            &Op::Rotate {
                page: 1,
                quarter_turns: 1,
            },
        )
        .expect("rotated");
        assert_eq!((rotation(&once, 0), rotation(&once, 1)), (0, 90));
        let back = apply(
            &once,
            &Op::Rotate {
                page: 1,
                quarter_turns: -1,
            },
        )
        .expect("rotated");
        assert_eq!(rotation(&back, 1), 0);
        let wrap = apply(
            &once,
            &Op::Rotate {
                page: 1,
                quarter_turns: -2,
            },
        )
        .expect("rotated");
        // 90 less two quarters is -90, which is 270 turned the right way round.
        assert_eq!(rotation(&wrap, 1), 270);
    }

    #[test]
    fn rotating_a_page_that_inherits_its_turn_adds_to_it() {
        let a = sample(&[100, 101], true);
        // Every page is turned 90 by the node above; one more quarter makes 180.
        assert_eq!(rotation(&a, 0), 90);
        let out = apply(
            &a,
            &Op::Rotate {
                page: 0,
                quarter_turns: 1,
            },
        )
        .expect("rotated");
        assert_eq!((rotation(&out, 0), rotation(&out, 1)), (180, 90));
    }

    #[test]
    fn deleting_takes_the_page_out() {
        let a = sample(&[100, 101, 102], false);
        let out = apply(&a, &Op::Delete { page: 1 }).expect("deleted");
        assert_eq!(widths(&out), vec![100, 102]);
    }

    #[test]
    fn the_last_page_cannot_be_deleted_and_missing_ones_are_refused() {
        let one = sample(&[100], false);
        assert!(apply(&one, &Op::Delete { page: 0 }).is_err());
        let two = sample(&[100, 101], false);
        assert!(apply(&two, &Op::Delete { page: 2 }).is_err());
        assert!(apply(
            &two,
            &Op::Rotate {
                page: 5,
                quarter_turns: 1
            }
        )
        .is_err());
        assert!(apply(&two, &Op::Move { from: 0, to: 2 }).is_err());
    }

    #[test]
    fn moving_reorders_the_pages() {
        let a = sample(&[100, 101, 102, 103], false);
        let out = apply(&a, &Op::Move { from: 0, to: 2 }).expect("moved");
        assert_eq!(widths(&out), vec![101, 102, 100, 103]);
        let out = apply(&out, &Op::Move { from: 3, to: 0 }).expect("moved");
        assert_eq!(widths(&out), vec![103, 101, 102, 100]);
    }

    #[test]
    fn moving_keeps_what_pages_inherited() {
        let a = sample(&[100, 101, 102], true);
        let out = apply(&a, &Op::Move { from: 0, to: 2 }).expect("moved");
        // The pages hung under a node that sized and turned them; they keep both on their own now.
        assert_eq!(widths(&out), vec![100, 100, 100]);
        assert_eq!(rotation(&out, 0), 90);
        assert_eq!(rotation(&out, 2), 90);
        assert_eq!(page_count(&out), Ok(3));
    }

    #[test]
    fn inserting_puts_the_other_pages_in_place() {
        let a = sample(&[100, 101], false);
        let b = sample(&[200, 201, 202], false);
        let front = apply(
            &a,
            &Op::Insert {
                at: 0,
                other: b.clone(),
            },
        )
        .expect("inserted");
        assert_eq!(widths(&front), vec![200, 201, 202, 100, 101]);
        let middle = apply(
            &a,
            &Op::Insert {
                at: 1,
                other: b.clone(),
            },
        )
        .expect("inserted");
        assert_eq!(widths(&middle), vec![100, 200, 201, 202, 101]);
        let end = apply(&a, &Op::Insert { at: 2, other: b }).expect("inserted");
        assert_eq!(widths(&end), vec![100, 101, 200, 201, 202]);
    }

    #[test]
    fn inserting_past_the_end_or_garbage_is_refused() {
        let a = sample(&[100, 101], false);
        let b = sample(&[200], false);
        assert!(apply(&a, &Op::Insert { at: 3, other: b }).is_err());
        assert!(apply(
            &a,
            &Op::Insert {
                at: 0,
                other: b"nope".to_vec()
            }
        )
        .is_err());
    }

    #[test]
    fn a_file_that_is_not_a_pdf_is_refused() {
        assert!(apply(b"hello", &Op::Delete { page: 0 }).is_err());
    }
}

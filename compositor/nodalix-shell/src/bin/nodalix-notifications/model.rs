// SPDX-License-Identifier: GPL-3.0-or-later
//! The notifications on screen: what each one says, for how long, and when it goes. What
//! arrives comes from any program, so it is cut and checked here.

use std::time::{Duration, Instant};

/// How many banners are on screen at once; an older one goes to make room.
pub const SHOWN: usize = 3;
/// How long one stays when its program does not say.
const USUAL: Duration = Duration::from_secs(5);
/// The longest a program may ask for.
const LONGEST: Duration = Duration::from_secs(30);
pub const SUMMARY: usize = 120;
pub const BODY: usize = 400;

/// Why one left, as the specification numbers it.
pub const EXPIRED: u32 = 1;
pub const DISMISSED: u32 = 2;
pub const CLOSED: u32 = 3;

/// A picture that came with a notification, not premultiplied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    /// An icon's name or file.
    pub icon: String,
    pub picture: Option<Picture>,
    /// The button for each: its key and what it says.
    pub actions: Vec<(String, String)>,
    /// What a press on the banner itself asks for, if the program offered it.
    pub opens: bool,
    pub critical: bool,
    /// Its program asked for it not to be kept.
    pub passing: bool,
}

/// How long a banner stays; nothing for one that waits to be seen.
pub fn lasts(asked: i32, critical: bool) -> Option<Duration> {
    if critical {
        return None;
    }
    Some(match u64::try_from(asked) {
        Ok(asked) if asked > 0 => Duration::from_millis(asked).min(LONGEST),
        _ => USUAL,
    })
}

/// Text to show: without markup, with its entities read, and no longer than `limit`.
pub fn plain(text: &str, limit: usize) -> String {
    let mut bare = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        let (before, tag) = rest.split_at(at);
        bare.push_str(before);
        // Only what opens like a tag is one: "5 < 6" is text.
        let looks = tag[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match tag.find('>').filter(|_| looks) {
            Some(end) => rest = &tag[end + 1..],
            None => {
                bare.push('<');
                rest = &tag[1..];
            }
        }
    }
    bare.push_str(rest);
    let read = bare
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    let lines: Vec<String> = read
        .lines()
        .map(|line| {
            let words: Vec<&str> = line
                .split(|c: char| c.is_whitespace() || c.is_control())
                .filter(|word| !word.is_empty())
                .collect();
            words.join(" ")
        })
        .filter(|line| !line.is_empty())
        .collect();
    let joined = lines.join("\n");
    if joined.chars().count() <= limit {
        return joined;
    }
    let mut cut: String = joined.chars().take(limit.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// The actions of the specification's flat list, without the one for the banner itself.
pub fn actions(flat: &[String]) -> (Vec<(String, String)>, bool) {
    let pairs = flat.as_chunks::<2>().0.iter();
    let opens = pairs.clone().any(|pair| pair[0] == "default");
    let buttons = pairs
        .filter(|pair| pair[0] != "default")
        .take(3)
        .map(|pair| (pair[0].clone(), plain(&pair[1], 32)))
        .collect();
    (buttons, opens)
}

/// The `image-data` hint as pixels, if what it says about itself holds.
pub fn picture(
    width: i32,
    height: i32,
    stride: i32,
    bits: i32,
    channels: i32,
    data: &[u8],
) -> Option<Picture> {
    let side = |value: i32| {
        usize::try_from(value)
            .ok()
            .filter(|v| (1..=1024).contains(v))
    };
    let (width, height) = (side(width)?, side(height)?);
    let channels = usize::try_from(channels)
        .ok()
        .filter(|c| (3..=4).contains(c))?;
    let row = width * channels;
    let stride = usize::try_from(stride).ok().filter(|s| *s >= row)?;
    let needed = stride.checked_mul(height - 1)?.checked_add(row)?;
    if bits != 8 || data.len() < needed {
        return None;
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    for line in data.chunks(stride).take(height) {
        for pixel in line.get(..row)?.chunks_exact(channels) {
            rgba.extend_from_slice(&pixel[..3]);
            rgba.push(pixel.get(3).copied().unwrap_or(255));
        }
    }
    Some(Picture {
        size: [width, height],
        rgba,
    })
}

/// How many past notifications are kept.
pub const KEPT: usize = 50;

/// One that has been shown, or would have been, as the clock's menu lists it: its number,
/// program, summary, body and the second it came, counted from 1970.
pub type Past = (u32, String, String, String, i64);

/// The clock sees a fresh key for every replacement, even in the same second.
/// Keep the public notification number private to the service on this path.
pub type Entry = (u32, String, String, String, i64, bool);

struct Record {
    key: u32,
    item: Past,
    opens: bool,
}

/// The notifications the person has not dealt with, the newest first.
#[derive(Default)]
pub struct History {
    rows: Vec<Record>,
    last: u32,
}

impl History {
    /// A small reply for the panel without cloning message contents.
    pub fn newest(&self) -> i64 {
        self.rows.iter().map(|r| r.item.4).max().unwrap_or_default()
    }

    pub fn list(&self) -> Vec<Past> {
        self.rows.iter().map(|r| r.item.clone()).collect()
    }

    pub fn inbox(&self) -> Vec<Entry> {
        self.rows
            .iter()
            .map(|row| {
                let (_, app, title, body, at) = row.item.clone();
                (row.key, app, title, body, at, row.opens)
            })
            .collect()
    }

    /// Resolve gestures on the banner thread, in order with replacements.
    pub fn take(&mut self, keys: &[u32], open: bool) -> Vec<u32> {
        let mut removed = Vec::new();
        self.rows.retain(|row| {
            if (!open || row.opens) && keys.contains(&row.key) {
                removed.push(row.item.0);
                return false;
            }
            true
        });
        removed
    }

    /// Keeps one, over an earlier one with its number.
    pub fn add(&mut self, notice: &Notice, at: i64) {
        self.remove(notice.id);
        let past = (
            notice.id,
            notice.app.clone(),
            notice.summary.clone(),
            notice.body.clone(),
            at,
        );
        self.last = self.last.checked_add(1).unwrap_or(1);
        self.rows.insert(
            0,
            Record {
                key: self.last,
                item: past,
                opens: notice.opens,
            },
        );
        self.rows.truncate(KEPT);
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.rows.len();
        self.rows.retain(|r| r.item.0 != id);
        self.rows.len() < before
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }
}

#[derive(Default)]
pub struct Queue {
    shown: Vec<(Notice, Option<Instant>, Option<Duration>)>,
}

impl Queue {
    pub fn list(&self) -> impl Iterator<Item = &Notice> {
        self.shown.iter().map(|(notice, _, _)| notice)
    }

    /// Puts one up, in the place of an earlier one with its number. Returns the number of the
    /// one pushed off to make room.
    pub fn add(&mut self, notice: Notice, lasts: Option<Duration>, now: Instant) -> Option<u32> {
        let due = lasts.and_then(|lasts| now.checked_add(lasts));
        if let Some(known) = self.shown.iter_mut().find(|(n, _, _)| n.id == notice.id) {
            *known = (notice, due, lasts);
            return None;
        }
        self.shown.push((notice, due, lasts));
        (self.shown.len() > SHOWN).then(|| self.shown.remove(0).0.id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.shown.len();
        self.shown.retain(|(notice, _, _)| notice.id != id);
        self.shown.len() < before
    }

    /// Takes down those whose time is over and returns their numbers.
    pub fn expire(&mut self, now: Instant) -> Vec<u32> {
        let over = |due: &Option<Instant>| due.is_some_and(|due| due <= now);
        let gone = self
            .shown
            .iter()
            .filter(|(_, due, _)| over(due))
            .map(|(notice, _, _)| notice.id)
            .collect();
        self.shown.retain(|(_, due, _)| !over(due));
        gone
    }

    /// Starts every time over, while the person is on the banners.
    pub fn hold(&mut self, now: Instant) {
        for (_, due, lasts) in &mut self.shown {
            *due = lasts.and_then(|lasts| now.checked_add(lasts));
        }
    }

    /// How long until the next one is due to leave.
    pub fn next(&self, now: Instant) -> Option<Duration> {
        self.shown
            .iter()
            .filter_map(|(_, due, _)| *due)
            .min()
            .map(|due| due.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(id: u32) -> Notice {
        Notice {
            id,
            summary: format!("n{id}"),
            ..Notice::default()
        }
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_banner_stays_as_long_as_it_asks_within_reason() {
        assert_eq!(lasts(-1, false), Some(USUAL));
        assert_eq!(lasts(2000, false), Some(secs(2)));
        assert_eq!(lasts(600_000, false), Some(LONGEST));
        // Never goes by itself only when it matters.
        assert_eq!(lasts(0, false), Some(USUAL));
        assert_eq!(lasts(-1, true), None);
        assert_eq!(lasts(1000, true), None);
    }

    #[test]
    fn markup_is_taken_out_and_long_text_cut() {
        assert_eq!(
            plain("<b>Hola</b> &amp; <a href=\"x\">adiós</a>", 100),
            "Hola & adiós"
        );
        assert_eq!(plain("a &lt;b&gt; c", 100), "a <b> c");
        assert_eq!(plain("  dos\n\n\nlíneas \u{7} ", 100), "dos\nlíneas");
        assert_eq!(plain("5 < 6", 100), "5 < 6");
        assert_eq!(plain("ñandú", 3), "ña…");
    }

    #[test]
    fn the_default_action_is_the_banner_and_the_rest_are_buttons() {
        let flat = ["default", "Abrir", "reply", "Responder", "odd"].map(String::from);
        assert_eq!(
            actions(&flat),
            (vec![("reply".to_owned(), "Responder".to_owned())], true)
        );
        assert_eq!(actions(&[]), (Vec::new(), false));
        let many: Vec<String> = (0..20).map(|n| n.to_string()).collect();
        assert_eq!(actions(&many).0.len(), 3);
    }

    #[test]
    fn a_picture_is_taken_only_if_its_numbers_hold() {
        let rgb = picture(2, 1, 8, 8, 3, &[1, 2, 3, 4, 5, 6]).expect("a picture");
        assert_eq!(rgb.size, [2, 1]);
        assert_eq!(rgb.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
        // Rows may have padding after them, but not the last one.
        let rows = picture(1, 2, 6, 8, 4, &[1, 2, 3, 4, 0, 0, 5, 6, 7, 8]).expect("a picture");
        assert_eq!(rows.rgba, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(picture(2, 1, 8, 8, 3, &[1, 2, 3]), None);
        assert_eq!(picture(0, 1, 8, 8, 3, &[]), None);
        assert_eq!(picture(-2, -1, 8, 8, 4, &[0; 64]), None);
        assert_eq!(picture(4096, 1, 16384, 8, 4, &[0; 16384]), None);
        assert_eq!(picture(2, 2, 1, 8, 4, &[0; 64]), None);
        assert_eq!(picture(1, 1, 4, 16, 4, &[0; 64]), None);
    }

    #[test]
    fn banners_replace_make_room_and_leave() {
        let now = Instant::now();
        let mut queue = Queue::default();
        for id in 1..=3 {
            assert_eq!(queue.add(notice(id), Some(secs(id.into())), now), None);
        }
        assert_eq!(queue.next(now), Some(secs(1)));
        // The same number keeps its place.
        let mut again = notice(2);
        again.summary = "new".into();
        queue.add(again, Some(secs(9)), now);
        let texts: Vec<&str> = queue.list().map(|n| n.summary.as_str()).collect();
        assert_eq!(texts, ["n1", "new", "n3"]);
        // A fourth pushes the oldest off.
        assert_eq!(queue.add(notice(4), None, now), Some(1));
        assert_eq!(queue.expire(now + secs(3)), [3]);
        assert!(queue.remove(2));
        assert!(!queue.remove(2));
        // Nothing left has a time.
        assert_eq!(queue.next(now), None);
        assert_eq!(queue.list().count(), 1);
    }

    #[test]
    fn old_gestures_cannot_open_or_clear_replacements_or_new_arrivals() {
        let mut history = History::default();
        let mut call = notice(51);
        call.opens = true;
        history.add(&call, 1);
        history.add(&notice(52), 1);
        let snapshot = history.inbox();
        assert!(snapshot[1].5);
        let old = snapshot[1].0;
        let keys = [old, snapshot[0].0, snapshot[0].0];
        history.add(&call, 1); // Identical text, same second and same public id.
        history.add(&notice(53), 1);
        assert!(history.take(&[old], true).is_empty());
        assert_eq!(history.take(&keys, false), [52]);
        let fresh = history.inbox();
        assert_eq!(fresh.len(), 2);
        assert_ne!(fresh[1].0, old);
        assert_eq!(history.take(&[fresh[1].0], true), [51]);
        assert!(history.take(&[fresh[1].0], true).is_empty());
        assert_eq!(history.list()[0].0, 53);
    }

    #[test]
    fn a_read_only_notice_survives_open_and_clear_does_not_recycle_its_key() {
        let mut history = History::default();
        let mut item = notice(91);
        item.opens = false;
        history.add(&item, 10);
        let key = history.inbox()[0].0;
        assert!(history.take(&[key], true).is_empty());
        assert_eq!(history.newest(), 10);
        history.clear();
        history.add(&item, 11);
        assert!(history.take(&[key], false).is_empty());
        assert!(history.remove(91));
        assert!(!history.remove(91));
    }

    #[test]
    fn the_unread_timestamp_follows_replacements_removal_and_clear() {
        let mut history = History::default();
        assert_eq!(history.newest(), 0);
        history.add(&notice(1), 15);
        history.add(&notice(2), 10);
        assert_eq!(history.newest(), 15);
        history.add(&notice(1), 5);
        assert_eq!(history.newest(), 10);
        history.remove(2);
        assert_eq!(history.newest(), 5);
        history.clear();
        assert_eq!(history.newest(), 0);
    }

    #[test]
    fn the_past_ones_are_kept_newest_first_and_not_for_ever() {
        let mut past = History::default();
        past.add(&notice(1), 10);
        past.add(&notice(2), 20);
        let mut again = notice(1);
        again.summary = "new".into();
        past.add(&again, 30);
        let texts: Vec<String> = past.list().into_iter().map(|p| p.2).collect();
        assert_eq!(texts, ["new", "n2"]);
        past.remove(2);
        assert_eq!(past.list().len(), 1);
        for id in 10..200 {
            past.add(&notice(id), 40);
        }
        assert_eq!(past.list().len(), KEPT);
        assert_eq!(past.list()[0].0, 199);
        past.clear();
        assert!(past.list().is_empty());
    }

    #[test]
    fn a_banner_under_the_pointer_does_not_leave() {
        let now = Instant::now();
        let mut queue = Queue::default();
        queue.add(notice(1), Some(secs(2)), now);
        queue.hold(now + secs(10));
        assert!(queue.expire(now + secs(11)).is_empty());
        assert_eq!(queue.expire(now + secs(12)), [1]);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! One six-week page, shared by the dots in the month and the selected day's list.
//! The reader exists only while the menu needs it. Stale replies never replace a new page.

use std::{
    io::Read,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use chrono::NaiveDate;

const LIMIT: u64 = 1024 * 1024;
pub const HELPER: &str = "/usr/lib/nodalix/agenda";

#[derive(Debug)]
pub struct Item {
    pub title: String,
    pub time: String,
}

#[derive(Debug)]
pub struct Page {
    pub first: NaiveDate,
    pub partial: bool,
    days: Vec<Vec<Item>>,
}

impl Page {
    pub fn on(&self, day: NaiveDate) -> &[Item] {
        let offset = (day - self.first).num_days();
        usize::try_from(offset)
            .ok()
            .and_then(|i| self.days.get(i))
            .map_or(&[], Vec::as_slice)
    }
}

type Row = (usize, u16, u16, bool, Option<String>);

pub fn decode(first: NaiveDate, bytes: &[u8]) -> Option<Page> {
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let (version, stamp, partial, rows): (u8, String, bool, Vec<Row>) =
        serde_json::from_slice(bytes).ok()?;
    if version != 1 || stamp != first.format("%Y%m%d").to_string() || rows.len() > 42 * 32 {
        return None;
    }
    let mut days: Vec<Vec<Item>> = (0..42).map(|_| Vec::new()).collect();
    for (index, from, to, all_day, title) in rows {
        let list = days.get_mut(index)?;
        if list.len() >= 32 || from >= 1440 || to > 1440 || from > to {
            return None;
        }
        let title = match title {
            None => "Ocupado".into(),
            Some(t) if t.trim().is_empty() => "Sin título".into(),
            Some(t) if t.chars().count() <= 120 && !t.chars().any(char::is_control) => t,
            _ => return None,
        };
        let hour = |minute: u16| format!("{:02}:{:02}", minute / 60, minute % 60);
        let time = if all_day {
            "Todo el día".into()
        } else if from == to {
            hour(from)
        } else {
            format!("{} – {}", hour(from), hour(to))
        };
        list.push(Item { time, title });
    }
    Some(Page {
        first,
        partial,
        days,
    })
}

#[derive(Default)]
pub enum State {
    #[default]
    Loading,
    Ready(Page),
    Unavailable,
}

impl State {
    pub fn has(&self, day: NaiveDate) -> bool {
        matches!(self, Self::Ready(page) if !page.on(day).is_empty())
    }
}

pub struct Reply(u64, Option<Page>);

struct Pending {
    id: u64,
    deadline: Instant,
    process: Child,
}

impl Drop for Pending {
    fn drop(&mut self) {
        // A close or a fast month change must not leave the reader behind.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[derive(Default)]
pub struct Reader {
    first: Option<NaiveDate>,
    serial: u64,
    pending: Option<Pending>,
    due: Option<Instant>,
}

impl Reader {
    /// Coalesce repeated refreshes while waiting for the same six weeks.
    pub fn refresh(&mut self) {
        if self.due.is_none() && self.pending.is_none() {
            self.first = None;
        }
    }

    pub fn receive(&mut self, reply: Reply, state: &mut State) {
        if self.pending.as_ref().is_some_and(|p| p.id == reply.0) {
            self.pending = None;
            *state = reply.1.map_or(State::Unavailable, State::Ready);
        }
    }

    pub fn update(
        &mut self,
        ctx: &egui::Context,
        first: NaiveDate,
        state: &mut State,
        deliver: impl FnOnce(Reply) + Send + 'static,
    ) {
        let now = Instant::now();
        if self.first != Some(first) {
            self.first = Some(first);
            self.pending = None;
            self.due = Some(now + Duration::from_millis(100));
            *state = State::Loading;
            ctx.request_repaint();
        }
        if let Some(due) = self.due {
            if now < due {
                ctx.request_repaint_after(due - now);
                return;
            }
            self.due = None;
            self.serial = self.serial.wrapping_add(1);
            let id = self.serial;
            let result = Command::new(HELPER)
                .arg(first.format("%Y%m%d").to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut process) = result else {
                *state = State::Unavailable;
                ctx.request_repaint();
                return;
            };
            let output = process.stdout.take().expect("piped agenda");
            self.pending = Some(Pending {
                id,
                deadline: now + Duration::from_secs(6),
                process,
            });
            thread::spawn(move || {
                let mut bytes = Vec::new();
                let page = output
                    .take(LIMIT + 1)
                    .read_to_end(&mut bytes)
                    .ok()
                    .and_then(|_| decode(first, &bytes));
                deliver(Reply(id, page));
            });
        }
        if let Some(active) = &self.pending {
            if active.deadline <= now {
                self.pending = None;
                *state = State::Unavailable;
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(active.deadline - now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn first() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 28).unwrap()
    }

    #[test]
    fn private_and_empty_titles_and_the_end_of_the_day() {
        let first = first();
        let page = decode(first, br#"[1,"20261228",true,[[0,0,1440,true,null],[0,570,600,false,""],[41,1380,1440,false,"Last"]]]"#).unwrap();
        assert!(page.partial);
        assert!(page.on(first.pred_opt().unwrap()).is_empty());
        assert_eq!(page.on(first)[0].title, "Ocupado");
        assert_eq!(page.on(first)[0].time, "Todo el día");
        assert_eq!(page.on(first)[1].time, "09:30 – 10:00");
        assert_eq!(page.on(first)[1].title, "Sin título");
        assert_eq!(page.days[41][0].time, "23:00 – 24:00");
    }

    #[test]
    fn bad_or_unrelated_pages_are_not_an_empty_day() {
        for data in [
            r#"[1,"20261229",false,[]]"#,
            r#"[2,"20261228",false,[]]"#,
            r#"[1,"20261228",false,[[42,5,6,false,"a"]]]"#,
            r#"[1,"20261228",false,[[0,80,60,false,"a"]]]"#,
            r#"[1,"20261228",false,[[0,80,1441,false,"a"]]]"#,
            r#"[1,"20261228",false,[[0,80,90,false,"a\nb"]]]"#,
            "not json",
        ] {
            assert!(decode(first(), data.as_bytes()).is_none());
        }
        assert!(decode(first(), &vec![0; LIMIT as usize + 1]).is_none());
    }

    #[test]
    fn refresh_retries_an_idle_page_once_without_postponing_it() {
        let mut reader = Reader {
            first: Some(first()),
            ..Reader::default()
        };
        let mut state = State::Unavailable;
        let ctx = egui::Context::default();
        reader.refresh();
        reader.update(&ctx, first(), &mut state, |_| unreachable!());
        assert!(matches!(state, State::Loading));
        let due = reader.due.unwrap();
        reader.refresh();
        assert_eq!(reader.first, Some(first()));
        assert_eq!(reader.due, Some(due));
    }

    #[test]
    fn stale_reply_and_same_month_selection_do_not_trigger_a_fetch() {
        let mut reader = Reader::default();
        let mut state = State::Unavailable;
        let ctx = egui::Context::default();
        reader.update(&ctx, first(), &mut state, |_| unreachable!());
        reader.due = Some(Instant::now() + Duration::from_secs(30));
        let due = reader.due;
        reader.receive(Reply(0, None), &mut state);
        assert!(matches!(state, State::Loading));
        reader.update(&ctx, first(), &mut state, |_| unreachable!());
        assert_eq!(reader.due, due);
    }
}

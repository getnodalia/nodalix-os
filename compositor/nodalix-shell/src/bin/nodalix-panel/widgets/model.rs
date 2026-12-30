// SPDX-License-Identifier: GPL-3.0-or-later
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Week,
    Focus,
    Usage,
}

pub const KINDS: [Kind; 3] = [Kind::Week, Kind::Focus, Kind::Usage];

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Self::Week => "week",
            Self::Focus => "focus",
            Self::Usage => "usage",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub order: Vec<Kind>,
    pub folded: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            order: KINDS.to_vec(),
            folded: false,
        }
    }
}

impl Layout {
    pub fn parse(raw: &str) -> Self {
        let mut words = raw.split_whitespace();
        let folded = match words.next() {
            Some("folded") => true,
            Some("open") => false,
            _ => return Self::default(),
        };
        let mut order = Vec::new();
        for word in words {
            if let Some(kind) = KINDS.into_iter().find(|k| k.key() == word)
                && !order.contains(&kind)
            {
                order.push(kind);
            }
        }
        Self { order, folded }
    }

    pub fn encode(&self) -> String {
        let mut words = vec![if self.folded { "folded" } else { "open" }];
        words.extend(self.order.iter().map(|kind| kind.key()));
        words.join(" ")
    }

    pub fn toggle(&mut self, kind: Kind) {
        if let Some(i) = self.order.iter().position(|k| *k == kind) {
            self.order.remove(i);
        } else {
            self.order.push(kind);
        }
    }

    pub fn raise(&mut self, kind: Kind) {
        if let Some(i) = self.order.iter().position(|k| *k == kind)
            && i > 0
        {
            self.order.swap(i - 1, i);
        }
    }
}

pub struct Focus {
    pub minutes: u64,
    left: Duration,
    until: Option<Instant>,
}

impl Default for Focus {
    fn default() -> Self {
        Self::new(25)
    }
}

impl Focus {
    pub fn new(minutes: u64) -> Self {
        Self {
            minutes,
            left: Duration::from_secs(minutes * 60),
            until: None,
        }
    }
    pub fn running(&self) -> bool {
        self.until.is_some()
    }
    fn remaining(&self, now: Instant) -> Duration {
        self.until
            .map_or(self.left, |end| end.saturating_duration_since(now))
    }
    pub fn seconds(&self, now: Instant) -> u64 {
        self.remaining(now).as_secs_f64().ceil() as u64
    }
    pub fn toggle(&mut self, now: Instant) {
        if self.running() {
            self.left = self.remaining(now);
            self.until = None;
        } else {
            if self.left.is_zero() {
                self.left = Duration::from_secs(self.minutes * 60);
            }
            self.until = Some(now + self.left);
        }
    }
    /// Only the first tick across the deadline should issue a notification.
    pub fn finish(&mut self, now: Instant) -> bool {
        if self.until.is_some_and(|end| end <= now) {
            self.left = Duration::ZERO;
            self.until = None;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy)]
struct Cpu {
    total: u64,
    idle: u64,
}

impl Cpu {
    fn parse(stat: &str) -> Option<Self> {
        let mut values = stat.lines().next()?.split_whitespace();
        if values.next()? != "cpu" {
            return None;
        }
        // guest and guest_nice are already included in user and nice.
        let times = values
            .take(8)
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let idle = times
            .get(3)?
            .checked_add(times.get(4).copied().unwrap_or_default())?;
        let total = times.into_iter().try_fold(0_u64, u64::checked_add)?;
        Some(Self { total, idle })
    }
    fn busy(self, prev: Self) -> Option<f32> {
        let elapsed = self.total.checked_sub(prev.total)?;
        let idle = self.idle.checked_sub(prev.idle)?;
        if elapsed == 0 || idle > elapsed {
            return None;
        }
        Some((elapsed - idle) as f32 / elapsed as f32)
    }
}

fn memory(info: &str) -> Option<f32> {
    let read = |key| {
        info.lines().find_map(|line| {
            line.strip_prefix(key)?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
    };
    let total = read("MemTotal:")?;
    let available = read("MemAvailable:")?;
    (total > 0 && available <= total).then(|| (total - available) as f32 / total as f32)
}

pub const SAMPLES: usize = 40;

#[derive(Default)]
pub struct History {
    last: Option<Cpu>,
    pub cpu: VecDeque<f32>,
    pub ram: VecDeque<f32>,
}

impl History {
    pub fn record(&mut self, stat: &str, info: &str) {
        let current = Cpu::parse(stat);
        let busy = current.and_then(|cpu| cpu.busy(self.last?));
        self.last = current;
        for (samples, value) in [(&mut self.cpu, busy), (&mut self.ram, memory(info))] {
            if let Some(value) = value {
                if samples.len() == SAMPLES {
                    samples.pop_front();
                }
                samples.push_back(value);
            } else {
                samples.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_round_trip_filters_duplicates_and_unknown_widgets() {
        let mut view = Layout::parse("folded week week unknown usage");
        view.toggle(Kind::Week);
        view.toggle(Kind::Focus);
        view.raise(Kind::Focus);
        assert_eq!(view.encode(), "folded focus usage");
        assert_eq!(Layout::parse(&view.encode()), view);
        assert_eq!(Layout::parse("invalid"), Layout::default());
        assert_eq!(Layout::parse("open").encode(), "open");
    }

    #[test]
    fn timer_does_not_depend_on_the_render_rate() {
        let now = Instant::now();
        let mut timer = Focus::new(5);
        timer.toggle(now);
        timer.toggle(now + Duration::from_millis(12_400));
        assert_eq!(timer.seconds(now + Duration::from_secs(999)), 288);
        timer.toggle(now + Duration::from_secs(1000));
        assert!(!timer.finish(now + Duration::from_secs(1287)));
        assert!(timer.finish(now + Duration::from_secs(1288)));
        assert!(!timer.finish(now + Duration::from_secs(1289)));
        timer.toggle(now);
        assert_eq!(timer.seconds(now), 300);
    }

    #[test]
    fn cpu_accounts_for_idle_and_iowait_but_not_guest_twice() {
        let mut h = History::default();
        let mem = "MemTotal: 4000 kB\nMemFree: 100 kB\nMemAvailable: 1000 kB";
        h.record("cpu 10 0 0 80 10 0 0 0 0", mem);
        assert!(h.cpu.is_empty());
        h.record("cpu 30 0 0 150 20 0 0 0 20", mem);
        assert_eq!(h.cpu.back(), Some(&0.2));
        assert_eq!(h.ram.back(), Some(&0.75));
        for n in 200..400 {
            h.record(&format!("cpu {n} 0 0 150 20"), mem);
        }
        assert_eq!(h.cpu.len(), SAMPLES);
        h.record("cpu 0 0 0 0", "MemTotal: 0\nMemAvailable: 1");
        assert!(h.cpu.is_empty() && h.ram.is_empty());
        h.record("broken", "");
        assert!(h.cpu.is_empty() && h.ram.is_empty());
    }
}

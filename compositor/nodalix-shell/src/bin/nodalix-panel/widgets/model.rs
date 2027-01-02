// SPDX-License-Identifier: GPL-3.0-or-later
use super::policy::{self, Plan};
use std::{
    collections::BTreeMap,
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Clocks,
    Charge,
    Traffic,
    Progress,
    Week,
    Stopwatch,
    Focus,
    Usage,
    Weather,
    Recent,
    Git,
    Gpu,
    Shelf,
    App(String),
}

pub const KINDS: [Kind; 13] = [
    Kind::Week,
    Kind::Focus,
    Kind::Usage,
    Kind::Weather,
    Kind::Recent,
    Kind::Git,
    Kind::Gpu,
    Kind::Shelf,
    Kind::Stopwatch,
    Kind::Clocks,
    Kind::Charge,
    Kind::Traffic,
    Kind::Progress,
];

impl Kind {
    pub(super) fn key(&self) -> String {
        match self {
            Self::Clocks => "clocks",
            Self::Charge => "charge",
            Self::Traffic => "traffic",
            Self::Progress => "progress",
            Self::Week => "week",
            Self::Stopwatch => "stopwatch",
            Self::Focus => "focus",
            Self::Usage => "usage",
            Self::Weather => "weather",
            Self::Recent => "recent",
            Self::Git => "git",
            Self::Gpu => "gpu",
            Self::Shelf => "shelf",
            Self::App(id) => return format!("app:{id}"),
        }
        .into()
    }
    fn parse(key: &str) -> Option<Self> {
        if let Some(id) = key.strip_prefix("app:") {
            return (!id.is_empty()
                && id.len() <= 255
                && !id.contains('/')
                && !id.chars().any(char::is_control))
            .then(|| Self::App(id.into()));
        }
        KINDS.into_iter().find(|k| k.key() == key)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Today,
    Work,
    Play,
}

pub const PROFILES: [Profile; 3] = [Profile::Today, Profile::Work, Profile::Play];

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Self::Today => "Hoy",
            Self::Work => "Trabajo",
            Self::Play => "Juego",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub order: Vec<Kind>,
    pub folded: bool,
    pub profile: Profile,
    pub plans: [Plan; 3],
    // Normalized travel for each axis, separately for every profile.
    pub positions: [BTreeMap<String, [u16; 2]>; 3],
    pub sizes: [BTreeMap<String, [u16; 2]>; 3],
    // The active profile always lives in order, never in two places.
    saved: [Vec<Kind>; 3],
}

impl Default for Layout {
    fn default() -> Self {
        use Kind::*;
        Self {
            order: vec![Week, Focus, Usage],
            folded: false,
            profile: Profile::Today,
            plans: policy::DEFAULTS,
            positions: Default::default(),
            sizes: Default::default(),
            saved: [
                vec![],
                vec![Shelf, Git, Recent, Focus],
                vec![Shelf, Gpu, Usage],
            ],
        }
    }
}

fn unique(keys: impl IntoIterator<Item = String>) -> Vec<Kind> {
    let mut order = Vec::new();
    for key in keys {
        if let Some(kind) = Kind::parse(&key)
            && !order.contains(&kind)
        {
            order.push(kind);
        }
    }
    order
}

impl Layout {
    pub fn initial() -> Self {
        Self {
            order: vec![Kind::Weather, Kind::Week, Kind::Focus, Kind::Usage],
            ..Self::default()
        }
    }

    pub fn select(&mut self, profile: Profile) {
        if profile != self.profile {
            self.saved[self.profile as usize] = std::mem::take(&mut self.order);
            self.profile = profile;
            self.order = std::mem::take(&mut self.saved[profile as usize]);
        }
    }

    pub fn parse(raw: &str) -> Self {
        type Saved = (
            usize,
            bool,
            [Vec<String>; 3],
            [(usize, Option<bool>); 3],
            [BTreeMap<String, [u16; 2]>; 3],
        );
        type Sizes = [BTreeMap<String, [u16; 2]>; 3];
        if raw.starts_with("v3 ") || raw.starts_with("v4 ") {
            let parsed = if let Some(data) = raw.strip_prefix("v4 ") {
                serde_json::from_str::<(Saved, Sizes)>(data)
            } else {
                serde_json::from_str::<Saved>(&raw[3..]).map(|v| (v, Sizes::default()))
            };
            let Ok(((index, folded, rows, plans, mut positions), mut sizes)) = parsed else {
                return Self::default();
            };
            let Some(&profile) = PROFILES.get(index) else {
                return Self::default();
            };
            let mut saved = rows.map(unique);
            for (keys, points) in saved.iter().zip(&mut positions) {
                points.retain(|key, _| key == "header" || keys.iter().any(|k| k.key() == *key));
            }
            for (keys, dimensions) in saved.iter().zip(&mut sizes) {
                dimensions.retain(|key, size| {
                    keys.iter().any(|k| k.key() == *key)
                        && (260..=540).contains(&size[0])
                        && (52..=320).contains(&size[1])
                });
            }
            let order = std::mem::take(&mut saved[index]);
            return Self {
                order,
                folded,
                profile,
                saved,
                plans: plans.map(Plan::parse),
                positions,
                sizes,
            };
        }
        type Stored = (usize, bool, [Vec<String>; 3]);
        if let Some(data) = raw.strip_prefix("v2 ") {
            let Ok((index, folded, rows)) = serde_json::from_str::<Stored>(data) else {
                return Self::default();
            };
            let Some(&profile) = PROFILES.get(index) else {
                return Self::default();
            };
            let mut saved = rows.map(unique);
            let order = std::mem::take(&mut saved[index]);
            return Self {
                order,
                folded,
                profile,
                saved,
                ..Self::default()
            };
        }
        let mut words = raw.split_whitespace();
        let folded = match words.next() {
            Some("folded") => true,
            Some("open") => false,
            _ => return Self::default(),
        };
        Self {
            folded,
            order: unique(words.map(str::to_owned)),
            ..Self::default()
        }
    }

    pub fn encode(&self) -> String {
        // Preserve the original single-profile format for old configurations.
        let resized = self.sizes.iter().any(|map| !map.is_empty());
        let custom = resized
            || self.plans != policy::DEFAULTS
            || self.positions.iter().any(|map| !map.is_empty());
        if !custom
            && self.profile == Profile::Today
            && self.saved == Self::default().saved
            && !self.order.iter().any(|k| matches!(k, Kind::App(_)))
        {
            let mut words = vec![if self.folded {
                "folded".to_owned()
            } else {
                "open".to_owned()
            }];
            words.extend(self.order.iter().map(Kind::key));
            return words.join(" ");
        }
        let rows = PROFILES.map(|profile| {
            let kinds = if self.profile == profile {
                &self.order
            } else {
                &self.saved[profile as usize]
            };
            kinds.iter().map(Kind::key).collect::<Vec<_>>()
        });
        if custom {
            let layout = serde_json::json!([
                self.profile as usize,
                self.folded,
                rows,
                self.plans.map(Plan::encode),
                self.positions
            ]);
            return if resized {
                format!("v4 {}", serde_json::json!([layout, self.sizes]))
            } else {
                format!("v3 {layout}")
            };
        }
        format!(
            "v2 {}",
            serde_json::json!([self.profile as usize, self.folded, rows])
        )
    }

    pub fn toggle(&mut self, kind: Kind) {
        if let Some(i) = self.order.iter().position(|k| *k == kind) {
            self.positions[self.profile as usize].remove(&kind.key());
            self.sizes[self.profile as usize].remove(&kind.key());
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
    fn profiles_round_trip_without_leaking_apps_or_forgetting_the_old_layout() {
        let mut layout = Layout::parse("open focus week");
        layout.select(Profile::Work);
        layout.toggle(Kind::App("org.example.Test 1".into()));
        layout.raise(Kind::Git);
        layout.select(Profile::Play);
        assert!(layout.order.contains(&Kind::Gpu));
        assert!(!layout.order.contains(&Kind::Recent));
        let mut read = Layout::parse(&layout.encode());
        assert_eq!(layout, read);
        read.select(Profile::Work);
        assert_eq!(read.order[0], Kind::Git);
        assert_eq!(
            read.order.last(),
            Some(&Kind::App("org.example.Test 1".into()))
        );
        read.select(Profile::Today);
        assert_eq!(read.order, [Kind::Focus, Kind::Week]);
        assert_eq!(Layout::parse("v2 [42,false,[[],[],[]]]"), Layout::default());
        assert_eq!(Kind::parse("app:../bin/evil"), None);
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

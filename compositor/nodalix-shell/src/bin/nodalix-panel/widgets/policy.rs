// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop profiles share the system controls used by Quick Settings. Only
//! change a setting when the user asks, or while following our own power mode.
use super::feeds::query;
use nodalix_shell::battery;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Power {
    Saver,
    Balanced,
    Fast,
}

impl Power {
    pub fn id(self) -> &'static str {
        match self {
            Self::Saver => "power-saver",
            Self::Balanced => "balanced",
            Self::Fast => "performance",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Saver => "Ahorro",
            Self::Balanced => "Equilibrado",
            Self::Fast => "Rendimiento",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [Self::Saver, Self::Balanced, Self::Fast]
            .into_iter()
            .find(|mode| mode.id() == value)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    System,
    Adaptive,
    Fixed(Power),
}

pub const MODES: [Mode; 5] = [
    Mode::System,
    Mode::Adaptive,
    Mode::Fixed(Power::Saver),
    Mode::Fixed(Power::Balanced),
    Mode::Fixed(Power::Fast),
];
pub const BANNERS: [Option<bool>; 3] = [None, Some(true), Some(false)];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Plan {
    pub mode: Mode,
    pub banners: Option<bool>,
}

pub const DEFAULTS: [Plan; 3] = [
    Plan {
        mode: Mode::System,
        banners: None,
    },
    Plan {
        mode: Mode::Adaptive,
        banners: Some(false),
    },
    Plan {
        mode: Mode::Fixed(Power::Fast),
        banners: Some(false),
    },
];

impl Plan {
    pub fn encode(self) -> (usize, Option<bool>) {
        (
            MODES
                .iter()
                .position(|m| *m == self.mode)
                .unwrap_or_default(),
            self.banners,
        )
    }
    pub fn parse((index, banners): (usize, Option<bool>)) -> Self {
        Self {
            mode: MODES.get(index).copied().unwrap_or_default(),
            banners,
        }
    }

    fn target(self, battery: Option<u8>, fast: bool) -> Option<Power> {
        use Power::*;
        match self.mode {
            Mode::System => None,
            _ if battery.is_some_and(|level| level <= 20) => Some(Saver),
            Mode::Adaptive if battery.is_some() => Some(Saver),
            Mode::Adaptive => Some(Balanced),
            Mode::Fixed(Fast) if battery.is_some() || !fast => Some(Balanced),
            Mode::Fixed(mode) => Some(mode),
        }
    }
}

/// A pair of the previous value and the last request. If another control
/// changed the value since that request it now belongs to the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Managed {
    power: Option<(Power, Power)>,
    banners: Option<(bool, bool)>,
}

impl Managed {
    pub fn parse(text: &str) -> Self {
        type Saved = (Option<(String, String)>, Option<(bool, bool)>);
        let Ok((power, banners)) = serde_json::from_str::<Saved>(text) else {
            return Self::default();
        };
        Self {
            power: power.and_then(|(old, set)| Some((Power::parse(&old)?, Power::parse(&set)?))),
            banners,
        }
    }
    pub fn encode(self) -> String {
        serde_json::json!([
            self.power.map(|(old, set)| (old.id(), set.id())),
            self.banners
        ])
        .to_string()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub power: Option<Power>,
    pub banners: Option<bool>,
    pub on_battery: Option<u8>,
    pub fast: bool,
    pub error: bool,
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Change {
    pub power: bool,
    pub banners: bool,
}

impl Change {
    pub fn any(self) -> bool {
        self.power || self.banners
    }
}

fn request<T: Copy + Eq>(
    previous: &mut Option<(T, T)>,
    actual: Option<T>,
    wanted: Option<T>,
    explicit: bool,
) -> Option<T> {
    let current = actual?;
    if previous.is_some_and(|(_, last)| last != current) {
        *previous = None;
    }
    if !explicit && previous.is_none() {
        return None;
    }
    let old = previous.map_or(current, |(old, _)| old);
    let next = wanted.unwrap_or(old);
    // Keep ownership even when an automatic plan initially agrees with the
    // system, so unplugging the charger can still lower the power mode.
    *previous = wanted.map(|next| (old, next));
    (next != current).then_some(next)
}

trait System {
    fn read(&self) -> Status;
    fn power(&self, power: Power) -> bool;
    fn banners(&self, enabled: bool) -> bool;
}

struct Linux;
const SCHEMA: &str = "org.gnome.desktop.notifications";
const KEY: &str = "show-banners";

fn on_battery(root: &Path) -> Option<u8> {
    let (percent, charging) = battery::battery(root)?;
    if charging {
        return None;
    }
    let plugged = root.read_dir().ok()?.flatten().any(|entry| {
        let path = entry.path();
        std::fs::read_to_string(path.join("type"))
            .is_ok_and(|s| matches!(s.trim(), "Mains" | "USB" | "USB_C" | "USB_PD" | "Wireless"))
            && std::fs::read_to_string(path.join("online")).is_ok_and(|s| s.trim() == "1")
    });
    (!plugged).then_some(percent)
}

impl System for Linux {
    fn read(&self) -> Status {
        let power = query("powerprofilesctl", &["get"], 2)
            .and_then(|b| Power::parse(std::str::from_utf8(&b).ok()?.trim()));
        let fast = power == Some(Power::Fast)
            || (power.is_some()
                && query("powerprofilesctl", &["list"], 2).is_some_and(|b| {
                    String::from_utf8_lossy(&b)
                        .lines()
                        .any(|l| l.trim().trim_start_matches('*').trim() == "performance:")
                }));
        let banners = query("gsettings", &["get", SCHEMA, KEY], 2)
            .and_then(|b| std::str::from_utf8(&b).ok()?.trim().parse().ok());
        Status {
            power,
            fast,
            banners,
            on_battery: on_battery(Path::new(battery::SUPPLIES)),
            ready: true,
            error: false,
        }
    }
    fn power(&self, power: Power) -> bool {
        query("powerprofilesctl", &["set", power.id()], 3).is_some()
    }
    fn banners(&self, enabled: bool) -> bool {
        query(
            "gsettings",
            &["set", SCHEMA, KEY, if enabled { "true" } else { "false" }],
            2,
        )
        .is_some()
    }
}

/// A manual override does not rewrite a desktop profile.
pub fn set_banners(enabled: bool) -> bool {
    Linux.banners(enabled)
}

impl Managed {
    pub fn apply(self, plan: Plan, change: Change, save: impl Fn(Self) -> bool) -> (Self, Status) {
        self.sync(plan, change, &Linux, save)
    }

    fn sync(
        self,
        plan: Plan,
        change: Change,
        sys: &impl System,
        save: impl Fn(Self) -> bool,
    ) -> (Self, Status) {
        let mut status = sys.read();
        let mut next = self;
        let target = plan.target(status.on_battery, status.fast);
        let power = request(&mut next.power, status.power, target, change.power);
        let banners = request(
            &mut next.banners,
            status.banners,
            plan.banners,
            change.banners,
        );
        // Persist the original values before taking ownership. Never change
        // a system setting when its recovery record cannot be stored.
        let mut checkpoint = next;
        if power.is_some() && next.power.is_none() {
            checkpoint.power = self.power
        }
        if banners.is_some() && next.banners.is_none() {
            checkpoint.banners = self.banners
        }
        if checkpoint != self && !save(checkpoint) {
            status.error = true;
            return (self, status);
        }
        let power_ok = power.is_none_or(|p| sys.power(p));
        let banners_ok = banners.is_none_or(|b| sys.banners(b));
        if power.is_some() || banners.is_some() {
            status = sys.read();
        }
        if !power_ok || power.is_some() && power != status.power {
            next.power = self.power.filter(|(_, v)| Some(*v) == status.power);
            status.error = true;
        }
        if !banners_ok || banners.is_some() && banners != status.banners {
            next.banners = self.banners.filter(|(_, v)| Some(*v) == status.banners);
            status.error = true;
        }
        if next != checkpoint && !save(next) {
            status.error = true
        }
        (next, status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Device(Cell<Status>, bool);
    impl Default for Device {
        fn default() -> Self {
            Self(
                Cell::new(Status {
                    power: Some(Power::Balanced),
                    banners: Some(true),
                    fast: true,
                    ready: true,
                    ..Status::default()
                }),
                true,
            )
        }
    }
    impl System for Device {
        fn read(&self) -> Status {
            self.0.get()
        }
        fn power(&self, power: Power) -> bool {
            if self.1 {
                self.0.set(Status {
                    power: Some(power),
                    ..self.read()
                });
            }
            self.1
        }
        fn banners(&self, enabled: bool) -> bool {
            self.0.set(Status {
                banners: Some(enabled),
                ..self.read()
            });
            true
        }
    }
    const SELECT: Change = Change {
        power: true,
        banners: true,
    };

    #[test]
    fn game_backs_off_on_battery_and_restores_after_restart() {
        let sys = Device::default();
        let initial = sys.read();
        let (m, s) = Managed::default().sync(DEFAULTS[2], SELECT, &sys, |_| true);
        assert_eq!((s.power, s.banners), (Some(Power::Fast), Some(false)));
        let mut managed = Managed::parse(&m.encode());
        assert_eq!(managed, m);
        for (battery, expected) in [
            (Some(90), Power::Balanced),
            (Some(20), Power::Saver),
            (None, Power::Fast),
        ] {
            sys.0.set(Status {
                on_battery: battery,
                ..sys.read()
            });
            let (next, s) = managed.sync(DEFAULTS[2], Change::default(), &sys, |_| true);
            assert_eq!(s.power, Some(expected));
            managed = next;
        }
        let (done, restored) = managed.sync(DEFAULTS[0], SELECT, &sys, |_| true);
        assert_eq!(restored, initial);
        assert_eq!(done, Managed::default());
    }

    #[test]
    fn no_write_on_first_read_or_after_manual_override() {
        let sys = Device::default();
        let (_, s) = Managed::default().sync(DEFAULTS[2], Change::default(), &sys, |_| {
            panic!("startup write")
        });
        assert_eq!(s.power, Some(Power::Balanced));
        let (m, _) = Managed::default().sync(DEFAULTS[2], SELECT, &sys, |_| true);
        sys.power(Power::Saver);
        sys.banners(true);
        let manual = sys.read();
        let (m, after) = m.sync(DEFAULTS[2], Change::default(), &sys, |_| true);
        assert_eq!(after, manual);
        assert_eq!(m, Managed::default());
        let (_, after) = m.sync(DEFAULTS[0], SELECT, &sys, |_| true);
        assert_eq!(after, manual);
    }

    #[test]
    fn no_power_service_or_failed_backup_cannot_claim_success() {
        let mut sys = Device::default();
        let before = sys.read();
        let (managed, s) = Managed::default().sync(DEFAULTS[2], SELECT, &sys, |_| false);
        assert_eq!(sys.read(), before);
        assert!(s.error);
        assert_eq!(managed, Managed::default());
        sys.1 = false;
        let (managed, s) = managed.sync(DEFAULTS[2], SELECT, &sys, |_| true);
        assert_eq!(s.power, before.power);
        assert!(managed.power.is_none() && s.error);
        assert_eq!(s.banners, Some(false));
        sys.0.set(Status { power: None, ..s });
        let (_, s) = managed.sync(DEFAULTS[0], SELECT, &sys, |_| true);
        assert_eq!((s.power, s.banners), (None, Some(true)));
        assert_eq!(Managed::parse("not json"), Managed::default());
    }

    #[test]
    fn work_selects_saver_on_battery_and_game_respects_driver_support() {
        assert_eq!(DEFAULTS[1].target(None, true), Some(Power::Balanced));
        assert_eq!(DEFAULTS[1].target(Some(77), true), Some(Power::Saver));
        assert_eq!(DEFAULTS[2].target(None, false), Some(Power::Balanced));
        assert_eq!(DEFAULTS[0].target(Some(9), false), None);
    }

    #[test]
    fn external_power_counts_when_the_battery_has_stopped_charging() {
        let root = std::env::temp_dir().join(format!("nodalix-profile-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let bat = root.join("BAT0");
        let ac = root.join("AC");
        for (path, kind) in [(&bat, "Battery"), (&ac, "Mains")] {
            std::fs::create_dir(path).unwrap();
            std::fs::write(path.join("type"), kind).unwrap();
        }
        std::fs::write(bat.join("status"), "Not charging").unwrap();
        std::fs::write(bat.join("capacity"), "80").unwrap();
        std::fs::write(ac.join("online"), "1").unwrap();
        assert_eq!(on_battery(&root), None);
        std::fs::write(ac.join("online"), "0").unwrap();
        assert_eq!(on_battery(&root), Some(80));
        std::fs::remove_dir_all(root).unwrap();
    }
}

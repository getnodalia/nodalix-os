// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage validated connector timings as a group. No driver sees an arbitrary modeline.
use super::Timing;

/// A late page flip from the old scanout must not validate the new timing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    Ready,
    AwaitDraw,
    AwaitFlip,
}

impl Proof {
    pub fn queued(&mut self) {
        if *self == Self::AwaitDraw {
            *self = Self::AwaitFlip;
        }
    }

    pub fn presented(&mut self, actual: Timing, requested: Timing) {
        if *self == Self::AwaitFlip && actual == requested {
            *self = Self::Ready;
        }
    }
}

/// A replacement monitor may not support the timing saved for this port.
/// Leave its working mode alone on unrelated edits. Reject new unknown modes.
pub fn target(
    active: Timing,
    preferred: Timing,
    saved: Option<Timing>,
    requested: Option<Timing>,
    available: impl FnOnce(Timing) -> bool,
) -> Option<Timing> {
    match requested {
        None => Some(preferred),
        Some(t) if t == active || available(t) => Some(t),
        Some(t) if Some(t) == saved => Some(active),
        Some(_) => None,
    }
}

#[derive(Clone, Copy)]
pub struct Change {
    pub index: usize,
    pub before: Timing,
    pub after: Timing,
}

/// Try reductions first. If a driver rejects a change, unwind the accepted
/// changes in reverse order. A restore still attempts every remaining connector.
pub fn stage(
    changes: &mut [Change],
    restoring: bool,
    mut set: impl FnMut(usize, Timing) -> bool,
) -> bool {
    let load = |t: Timing| i64::from(t.width) * i64::from(t.height) * i64::from(t.refresh);
    changes.sort_by_key(|c| load(c.after) - load(c.before));
    let mut ok = true;
    for (i, change) in changes.iter().enumerate() {
        if !set(change.index, change.after) {
            ok = false;
            if !restoring {
                for applied in changes[..i].iter().rev() {
                    set(applied.index, applied.before);
                }
                break;
            }
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_previous_frame_or_a_different_frequency_cannot_prove_a_switch() {
        let before = Timing::parse("1920x1080@59940").unwrap();
        let after = Timing::parse("1920x1080@60000").unwrap();
        let mut proof = Proof::AwaitDraw;
        proof.presented(after, after);
        assert!(proof == Proof::AwaitDraw);
        proof.queued();
        proof.presented(before, after);
        assert!(proof == Proof::AwaitFlip);
        proof.presented(after, after);
        assert!(proof == Proof::Ready);
    }

    #[test]
    fn a_replacement_monitor_keeps_working_with_a_stale_saved_mode() {
        let old = Timing::parse("3840x2160@120000").unwrap();
        let now = Timing::parse("1920x1080@60000").unwrap();
        let select = |saved, request| target(now, now, saved, request, |t| t == now);
        assert_eq!(select(Some(old), Some(old)), Some(now));
        assert_eq!(select(None, Some(old)), None);
        assert_eq!(select(Some(old), None), Some(now));
        assert_eq!(select(Some(old), Some(now)), Some(now));
    }

    #[test]
    fn release_bandwidth_first_and_undo_on_partial_failure() {
        let low = Timing::parse("1920x1080@59940").unwrap();
        let high = Timing::parse("1920x1080@60000").unwrap();
        assert_ne!(low, high);
        let mut changes = [
            Change {
                index: 0,
                before: low,
                after: high,
            },
            Change {
                index: 1,
                before: high,
                after: low,
            },
        ];
        let mut calls = Vec::new();
        assert!(!stage(&mut changes, false, |i, mode| {
            calls.push((i, mode));
            i != 0
        }));
        assert_eq!(calls, [(1, low), (0, high), (1, high)]);
        calls.clear();
        assert!(!stage(&mut changes, true, |i, mode| {
            calls.push((i, mode));
            i != 1
        }));
        assert_eq!(calls, [(1, low), (0, high)]);
    }
}

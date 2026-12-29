// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage validated connector timings as a group. No driver sees an arbitrary modeline.
use super::Timing;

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

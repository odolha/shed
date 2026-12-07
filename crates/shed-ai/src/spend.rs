//! An AI tab's spending stop: whether the account's usage, as Claude Code
//! last reported it, is past where the tab is to stop (a share of a usage
//! window, or ahead of a steady pace through it).

use shed_model::SpendStop;

use crate::{Limits, Window};

/// The usage windows' lengths, in seconds.
pub const FIVE_HOURS: u64 = 5 * 3600;
pub const WEEK: u64 = 7 * 86400;

/// How much of a usage window has gone at `now`, 0 to 1: where a steady
/// pace through it would be (the bars' marker).
pub fn elapsed(resets: u64, now: u64, length: u64) -> f32 {
    let left = resets.saturating_sub(now).min(length);
    (length - left) as f32 / length.max(1) as f32
}

/// Too early in a window to tell a pace (its first 2 %: six minutes of
/// five hours, three hours and a half of a week).
pub fn too_early(resets: u64, now: u64, length: u64) -> bool {
    let left = resets.saturating_sub(now).min(length);
    length - left < length / 50
}

/// Why the stop holds at `now`, if it does: "5-hour usage reached 82 %
/// (your limit: 80 %)". Windows that have reset since they were reported
/// are not known any more, and hold nothing.
pub fn over(limits: Option<&Limits>, stop: &SpendStop, now: u64) -> Option<String> {
    let limits = limits?;
    let current = |w: Option<Window>| w.filter(|w| w.resets > now);
    let (five, week) = (current(limits.five_hour), current(limits.week));
    let pct = |used: f32| (used * 100.0).round() as u32;
    let reached = |w: Option<Window>, limit: Option<u8>, name: &str| {
        let (w, limit) = (w?, limit?);
        (w.used * 100.0 >= f32::from(limit) - 0.001).then(|| format!("{name} usage reached {} % (your limit: {limit} %)", pct(w.used)))
    };
    let ahead = |w: Option<Window>, on: bool, length: u64, name: &str| {
        let w = w.filter(|_| on)?;
        if too_early(w.resets, now, length) {
            return None;
        }
        let gone = elapsed(w.resets, now, length);
        (w.used > gone).then(|| format!("{name} usage is ahead of a steady pace ({} % used, {} % of the window gone)", pct(w.used), pct(gone)))
    };
    reached(five, stop.five_hour, "5-hour")
        .or_else(|| reached(week, stop.week, "Weekly"))
        .or_else(|| ahead(five, stop.pace.five_hour(), FIVE_HOURS, "5-hour"))
        .or_else(|| ahead(week, stop.pace.week(), WEEK, "Weekly"))
}

#[cfg(test)]
mod tests {
    use shed_model::PaceStop;

    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn limits(five: f32, five_left: u64, week: f32, week_left: u64) -> Limits {
        Limits {
            five_hour: Some(Window { used: five, resets: NOW + five_left }),
            week: Some(Window { used: week, resets: NOW + week_left }),
            seen: NOW,
        }
    }

    #[test]
    fn percentages_stop_once_reached() {
        let stop = SpendStop { five_hour: Some(80), week: Some(90), pace: PaceStop::Off };
        assert_eq!(over(Some(&limits(0.5, 3600, 0.5, 86400)), &stop, NOW), None);
        assert_eq!(over(Some(&limits(0.8, 3600, 0.5, 86400)), &stop, NOW).as_deref(), Some("5-hour usage reached 80 % (your limit: 80 %)"));
        assert_eq!(over(Some(&limits(0.5, 3600, 0.93, 86400)), &stop, NOW).as_deref(), Some("Weekly usage reached 93 % (your limit: 90 %)"));
        // The 5-hour window first.
        assert!(over(Some(&limits(0.85, 3600, 0.95, 86400)), &stop, NOW).unwrap().starts_with("5-hour"));
        // Nothing known, or nothing asked.
        assert_eq!(over(None, &stop, NOW), None);
        assert_eq!(over(Some(&limits(1.0, 3600, 1.0, 86400)), &SpendStop::default(), NOW), None);
    }

    #[test]
    fn a_window_that_reset_holds_nothing() {
        let stop = SpendStop { five_hour: Some(80), week: Some(90), pace: PaceStop::Both };
        let l = limits(0.95, 3600, 0.95, 86400);
        assert!(over(Some(&l), &stop, NOW).is_some());
        // Past both resets: what was reported is not usage any more.
        assert_eq!(over(Some(&l), &stop, NOW + 86400), None);
        // The 5-hour one reset, the week's not yet.
        assert!(over(Some(&l), &stop, NOW + 3600).unwrap().starts_with("Weekly"));
    }

    #[test]
    fn steady_pace_for_either_window() {
        // Two hours of five gone (40 %), 50 % used: ahead.
        let five = limits(0.5, 3 * 3600, 0.1, 6 * 86400);
        let pace = |pace| SpendStop { pace, ..Default::default() };
        assert_eq!(over(Some(&five), &pace(PaceStop::FiveHour), NOW).as_deref(), Some("5-hour usage is ahead of a steady pace (50 % used, 40 % of the window gone)"));
        assert_eq!(over(Some(&five), &pace(PaceStop::Week), NOW), None, "the week is on pace: a day gone, 10 % used");
        assert!(over(Some(&five), &pace(PaceStop::Both), NOW).is_some());
        assert_eq!(over(Some(&five), &pace(PaceStop::Off), NOW), None);
        // Three and a half days of seven gone, 60 % used: the week is ahead.
        let week = limits(0.1, 4 * 3600, 0.6, 7 * 86400 / 2);
        assert_eq!(over(Some(&week), &pace(PaceStop::Week), NOW).as_deref(), Some("Weekly usage is ahead of a steady pace (60 % used, 50 % of the window gone)"));
        assert_eq!(over(Some(&week), &pace(PaceStop::FiveHour), NOW), None);
        // Behind the pace: nothing; and too early in a window to tell.
        assert_eq!(over(Some(&limits(0.3, 3600, 0.1, 86400)), &pace(PaceStop::Both), NOW), None);
        assert_eq!(over(Some(&limits(0.05, FIVE_HOURS - 120, 0.0, 86400)), &pace(PaceStop::FiveHour), NOW), None);
    }

    #[test]
    fn the_pace_is_the_bars_marker() {
        assert_eq!(elapsed(NOW + 3 * 3600, NOW, FIVE_HOURS), 0.4);
        assert_eq!(elapsed(NOW, NOW, FIVE_HOURS), 1.0);
        assert_eq!(elapsed(NOW + WEEK * 2, NOW, WEEK), 0.0, "a reset further off than the window: just begun");
        assert!(too_early(NOW + FIVE_HOURS - 60, NOW, FIVE_HOURS) && !too_early(NOW + FIVE_HOURS - 600, NOW, FIVE_HOURS));
    }
}

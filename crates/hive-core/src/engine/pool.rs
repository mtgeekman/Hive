//! The warm pool's policy (spec Defaults, D8): which of Hive's processes to stop.
//!
//! A process starts when the composer gets focus (pre-warm) or a message is sent. It is stopped
//! after [`Limits::idle`] without use, and when more than [`Limits::cap`] are running the least
//! recently used idle ones are stopped. A working process (a turn running), a blocked one (a
//! permission card waiting), one whose side job still runs (stopping it would kill the job;
//! decided 2026-10-21) or one with Remote Control on (stopping it would end the remote session;
//! decided 2026-10-25; a lost bridge, which serves no device, does not count: item 132) is never
//! stopped, so the cap can be passed while every process is busy;
//! the extra ones go as soon as they are idle.
//!
//! Pure: the caller passes the time, so tests run on a fake clock.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most processes kept warm.
    pub cap: usize,
    /// How long an unused process is kept.
    pub idle: Duration,
}

impl Default for Limits {
    /// The spec's defaults: 6 processes, 30 minutes.
    fn default() -> Self {
        Self {
            cap: 6,
            idle: Duration::from_secs(30 * 60),
        }
    }
}

/// One running process, as the policy sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub session: String,
    /// The last time the user used it (focus, a message, an answer) or a turn of it ended.
    pub last_used: Instant,
    /// A turn is running.
    pub working: bool,
    /// A permission card is waiting for the user.
    pub blocked: bool,
    /// A side job run in the background (a subagent or a shell) is still running; one run in the
    /// foreground ends with its turn.
    pub jobs: bool,
    /// Remote Control is on: the user may be going on with the session from another device.
    pub remote: bool,
}

impl Slot {
    fn stoppable(&self) -> bool {
        !self.working && !self.blocked && !self.jobs && !self.remote
    }
}

/// The sessions whose processes to stop at `now`: every idle one unused for `limits.idle`, then
/// the least recently used idle ones until at most `limits.cap` run.
pub fn to_stop(slots: &[Slot], limits: &Limits, now: Instant) -> Vec<String> {
    let mut stop: Vec<&Slot> = slots
        .iter()
        .filter(|s| s.stoppable() && now.saturating_duration_since(s.last_used) >= limits.idle)
        .collect();
    let mut idle: Vec<&Slot> = slots
        .iter()
        .filter(|s| s.stoppable() && !stop.iter().any(|t| t.session == s.session))
        .collect();
    idle.sort_by_key(|s| s.last_used);
    let mut running = slots.len() - stop.len();
    for slot in idle {
        if running <= limits.cap {
            break;
        }
        stop.push(slot);
        running -= 1;
    }
    stop.into_iter().map(|s| s.session.clone()).collect()
}

/// The `count` least recently used idle processes among `slots`, to make room on a local server
/// at its limit (7b.31, the user's choice of 2026-11-13: an idle process makes no requests, so one
/// goes before a start is refused); `None` when fewer than `count` are idle, and none should stop.
pub fn to_free(slots: &[Slot], count: usize) -> Option<Vec<String>> {
    let mut idle: Vec<&Slot> = slots.iter().filter(|s| s.stoppable()).collect();
    if idle.len() < count {
        return None;
    }
    idle.sort_by_key(|s| s.last_used);
    Some(
        idle.into_iter()
            .take(count)
            .map(|s| s.session.clone())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_made_from_the_least_recently_used_idle_processes_or_none_is() {
        let start = Instant::now();
        let busy = Slot {
            working: true,
            ..slot("busy", start)
        };
        let blocked = Slot {
            blocked: true,
            ..slot("blocked", start)
        };
        let old = slot("old", start);
        let newer = slot("newer", start + MINUTE);
        let slots = [newer.clone(), busy, old, blocked];
        assert_eq!(to_free(&slots, 1), Some(vec!["old".to_owned()]));
        assert_eq!(
            to_free(&slots, 2),
            Some(vec!["old".to_owned(), "newer".to_owned()])
        );
        // Two idle of three asked for: none stops, and the start is refused.
        assert_eq!(to_free(&slots, 3), None);
        assert_eq!(to_free(&slots, 0), Some(Vec::new()));
    }

    const MINUTE: Duration = Duration::from_secs(60);

    fn slot(session: &str, last_used: Instant) -> Slot {
        Slot {
            session: session.into(),
            last_used,
            working: false,
            blocked: false,
            jobs: false,
            remote: false,
        }
    }

    #[test]
    fn an_idle_process_stops_after_thirty_minutes_and_not_before() {
        let start = Instant::now();
        let limits = Limits::default();
        let slots = [slot("a", start)];
        assert!(to_stop(&slots, &limits, start + 29 * MINUTE).is_empty());
        assert_eq!(to_stop(&slots, &limits, start + 30 * MINUTE), ["a"]);
    }

    #[test]
    fn over_the_cap_the_least_recently_used_idle_ones_stop() {
        let start = Instant::now();
        let limits = Limits::default();
        // Seven processes, used a minute apart: "s0" is the oldest.
        let slots: Vec<Slot> = (0..7)
            .map(|n| slot(&format!("s{n}"), start + n * MINUTE))
            .collect();
        let now = start + 10 * MINUTE;
        assert_eq!(to_stop(&slots, &limits, now), ["s0"]);
        // Six is the cap, so six run with nothing stopped.
        assert!(to_stop(&slots[1..], &limits, now).is_empty());
    }

    #[test]
    fn a_process_with_remote_control_on_is_never_stopped() {
        // Forward from now, never back: an `Instant` counts from the machine's start, and one
        // taken back half an hour does not exist for the first half hour after a boot (the
        // test panicked there, 2026-12-01).
        let long_ago = Instant::now();
        let limits = Limits::default();
        let now = long_ago + limits.idle + Duration::from_secs(60);
        let mut slots = vec![slot("a", long_ago), slot("b", long_ago)];
        slots[0].remote = true;
        assert_eq!(to_stop(&slots, &limits, now), ["b"]);
    }

    #[test]
    fn a_working_or_blocked_process_is_never_stopped() {
        let start = Instant::now();
        let limits = Limits::default();
        let mut slots: Vec<Slot> = (0..8)
            .map(|n| slot(&format!("s{n}"), start + n * MINUTE))
            .collect();
        slots[0].working = true;
        slots[1].blocked = true;
        // Long idle: every idle one stops, the working and blocked ones stay.
        let late = start + 120 * MINUTE;
        let stopped = to_stop(&slots, &limits, late);
        assert_eq!(stopped, ["s2", "s3", "s4", "s5", "s6", "s7"]);
        // Over the cap and recent: the two oldest are kept, so the next two oldest go.
        let now = start + 10 * MINUTE;
        assert_eq!(to_stop(&slots, &limits, now), ["s2", "s3"]);
        // A side job still running keeps its process too (decided 2026-10-21).
        slots[2].jobs = true;
        let stopped = to_stop(&slots, &limits, late);
        assert_eq!(stopped, ["s3", "s4", "s5", "s6", "s7"]);
        assert_eq!(to_stop(&slots, &limits, now), ["s3", "s4"]);
    }

    #[test]
    fn when_every_process_is_busy_the_cap_is_passed() {
        let start = Instant::now();
        let limits = Limits::default();
        let slots: Vec<Slot> = (0..8)
            .map(|n| Slot {
                working: true,
                ..slot(&format!("s{n}"), start)
            })
            .collect();
        assert!(to_stop(&slots, &limits, start + 120 * MINUTE).is_empty());
    }

    #[test]
    fn an_idle_stop_counts_toward_the_cap() {
        let start = Instant::now();
        let limits = Limits {
            cap: 2,
            idle: 30 * MINUTE,
        };
        // "old" is past idle; with it gone, two remain, which is the cap.
        let slots = [
            slot("old", start),
            slot("b", start + 40 * MINUTE),
            slot("c", start + 41 * MINUTE),
        ];
        assert_eq!(to_stop(&slots, &limits, start + 45 * MINUTE), ["old"]);
    }
}

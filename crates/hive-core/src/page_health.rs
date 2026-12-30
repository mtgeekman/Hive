//! Hive's own page dying or hanging (Phase 7b.53): what the shell does when the page no longer
//! answers. The sessions run in the shell's process and go on without it.
//!
//! The page draws the "Close Hive?" question, so a dead page left the window's X doing nothing
//! while anything ran (2026-12-30). [`CloseWatch`] says when the shell asks instead, [`Failures`]
//! what it does as WebView2 tells it the page failed, and [`note`] keeps both in a small log.

use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use hive_platform::FailureKind;

/// How long the page has to show the close question before the shell asks it.
pub const CLOSE_ANSWER: Duration = Duration::from_secs(3);

/// Whether the page has shown the question a press of the window's X asked for. One wait at a
/// time: pressing X again and again neither puts the shell's question off nor asks it twice.
#[derive(Debug, Default)]
pub struct CloseWatch {
    /// The newest wait's number, so one that ended leaves its timer nothing to do.
    wait: u64,
    at: At,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum At {
    #[default]
    Idle,
    /// The page was told and has not shown the question.
    Waiting,
    /// The shell's own question is up.
    Asking,
}

impl CloseWatch {
    /// X was pressed and the page told. The wait to time, or none while one is under way.
    pub fn pressed(&mut self) -> Option<u64> {
        if self.at != At::Idle {
            return None;
        }
        self.at = At::Waiting;
        self.wait += 1;
        Some(self.wait)
    }

    /// Whether the shell's own question is up.
    pub fn asking(&self) -> bool {
        self.at == At::Asking
    }

    /// The page shows its question.
    pub fn shown(&mut self) {
        if self.at == At::Waiting {
            self.at = At::Idle;
        }
    }

    /// `wait`'s time is up: whether the shell asks, the page having shown nothing.
    pub fn time_up(&mut self, wait: u64) -> bool {
        let asks = self.at == At::Waiting && self.wait == wait;
        if asks {
            self.at = At::Asking;
        }
        asks
    }

    /// `wait`'s time is up and the page is another one than was told: whether the wait was still on.
    /// It ends, and the new page is told.
    pub fn told_an_old_page(&mut self, wait: u64) -> bool {
        let was_on = self.at == At::Waiting && self.wait == wait;
        if was_on {
            self.at = At::Idle;
        }
        was_on
    }

    /// The shell has a question of its own to ask: whether it may, none being up. A wait under way
    /// ends, since this question offers to close too.
    pub fn may_ask(&mut self) -> bool {
        let may = self.at != At::Asking;
        self.at = At::Asking;
        may
    }

    /// The user answered the shell's question.
    pub fn answered(&mut self) {
        self.at = At::Idle;
    }
}

/// Reloads Hive does by itself within [`CRASH_WINDOW`]; one more and it asks.
pub const RELOADS: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(5 * 60);
/// WebView2 says a hang again and again while it lasts: noted once in this long, so a page left
/// hanging does not push every other line out of the log.
const HANG_AGAIN: Duration = Duration::from_secs(10 * 60);

/// What the shell does about a failure of Hive's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Load the page again, the so-manieth time in a row.
    Reload(usize),
    /// Hive ended the page's process itself: load the page, and count nothing.
    LoadEnded,
    /// It keeps failing: ask, or a PC out of memory has Hive reload for ever.
    AskFailing,
    /// WebView2 itself is gone, and with it every page: ask.
    AskGone,
    /// Note it and go on. A hang is only noted, since a busy PC looks the same (the user,
    /// 2026-12-30); the window's X offers the reload.
    Note,
    Nothing,
}

/// The page's failures so far.
#[derive(Debug, Default)]
pub struct Failures {
    crashes: Vec<Instant>,
    hang_noted: Option<Instant>,
}

impl Failures {
    /// A failure WebView2 told of at `now`.
    pub fn heard(&mut self, kind: FailureKind, now: Instant) -> Act {
        match kind {
            FailureKind::PageExited => {
                self.crashes
                    .retain(|at| now.duration_since(*at) < CRASH_WINDOW);
                if self.crashes.len() >= RELOADS {
                    return Act::AskFailing;
                }
                self.crashes.push(now);
                Act::Reload(self.crashes.len())
            }
            FailureKind::PageHung => {
                let noted = self
                    .hang_noted
                    .is_some_and(|at| now.duration_since(at) < HANG_AGAIN);
                if noted {
                    return Act::Nothing;
                }
                self.hang_noted = Some(now);
                Act::Note
            }
            FailureKind::BrowserExited => Act::AskGone,
            FailureKind::Other(_) => Act::Note,
        }
    }

    /// The user had the page loaded again: the count starts over.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Bringing the page back: what its processes' ends mean, and whether it can come back at all.
#[derive(Debug, Default)]
pub struct Recovery {
    failures: Failures,
    /// Hive is ending the page's process itself, so its end is no crash.
    ending: bool,
    /// WebView2's browser process ended: no page comes back in this run.
    gone: bool,
    /// How many pages have begun.
    begun: u64,
}

impl Recovery {
    pub fn heard(&mut self, kind: FailureKind, now: Instant) -> Act {
        match kind {
            FailureKind::PageExited if std::mem::take(&mut self.ending) => Act::LoadEnded,
            FailureKind::BrowserExited => {
                self.gone = true;
                self.failures.heard(kind, now)
            }
            _ => self.failures.heard(kind, now),
        }
    }

    /// A page began, whoever asked for it.
    pub fn began(&mut self) {
        self.begun += 1;
        self.ending = false;
        self.gone = false;
    }

    /// The user had the page loaded again: the reloads count from nothing, and
    /// [`begun_since`](Self::begun_since) takes the answer.
    pub fn reviving(&mut self) -> u64 {
        self.failures.forget();
        self.begun
    }

    pub fn begun_since(&self, seen: u64) -> bool {
        self.begun != seen
    }

    /// How many pages have begun, for [`begun_since`](Self::begun_since).
    pub fn begun(&self) -> u64 {
        self.begun
    }

    /// Asked at the moment Hive would end the page's process: not once a page has begun since
    /// `seen`, or a late answer from WebView2 would end the page that came back.
    pub fn may_end(&mut self, seen: u64) -> bool {
        self.ending = self.begun == seen;
        self.ending
    }

    /// It was not, or nothing came of it: its next end is a crash like any other.
    pub fn not_ended(&mut self) {
        self.ending = false;
    }

    /// What to ask when `why` came up: with WebView2 gone, a reload has nothing to load with.
    pub fn asks(&self, why: Why) -> Why {
        if self.gone { Why::Gone } else { why }
    }
}

/// What closing Hive would stop, for [`question`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Stops {
    /// A turn runs or a card waits.
    pub sessions: bool,
    pub remote: bool,
    /// How many projects' terminals run a command.
    pub terminals: usize,
    /// An editor holds unsaved text.
    pub unsaved: bool,
}

/// Why the shell asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The page did not show the close question.
    Stuck,
    /// The page ended again after [`RELOADS`] reloads.
    Failing,
    /// Hive loaded the page again for the user and none has begun yet.
    NotBack,
    /// WebView2 itself ended.
    Gone,
}

/// What the user picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Reload,
    Close,
    Nothing,
}

/// The shell's question in words: its heading, its text and its buttons with what each means,
/// the last changing nothing.
pub struct Asked {
    pub heading: &'static str,
    pub text: String,
    pub buttons: &'static [(&'static str, Pick)],
}

pub fn question(why: Why, stops: Stops) -> Asked {
    const RELOAD: (&str, Pick) = ("Reload the page", Pick::Reload);
    const CLOSE: (&str, Pick) = ("Close Hive", Pick::Close);
    let (heading, first, buttons): (_, _, &[_]) = match why {
        Why::Stuck => (
            "Hive's page isn't answering",
            "Reload brings the page back and stops nothing that is running. Text you typed and \
             have not sent or saved is lost.",
            &[RELOAD, CLOSE, ("Keep waiting", Pick::Nothing)],
        ),
        Why::Failing => (
            "Hive's page keeps failing",
            "Hive loaded it again several times and it failed each time, so it has stopped \
             trying. The PC may be out of memory. What was running still runs.",
            &[RELOAD, CLOSE, ("Not now", Pick::Nothing)],
        ),
        Why::NotBack => (
            "Hive's page hasn't come back yet",
            "It may still come: a PC that is out of memory takes its time, and this box goes away \
             when it does. What was running still runs.",
            &[
                ("Try again", Pick::Reload),
                CLOSE,
                ("Keep waiting", Pick::Nothing),
            ],
        ),
        Why::Gone => (
            "Hive's page can't come back by itself",
            "The part of Windows that draws it, WebView2, has stopped. Close Hive and start it \
             again. What was running runs until you do.",
            &[CLOSE, ("Not now", Pick::Nothing)],
        ),
    };
    let mut stopped = Vec::new();
    if stops.sessions {
        stopped.push("a session that is working or waiting on you");
    }
    if stops.remote {
        stopped.push("Remote Control");
    }
    match stops.terminals {
        0 => {}
        1 => stopped.push("a terminal's running command"),
        _ => stopped.push("the terminals' running commands"),
    }
    let mut text = first.to_owned();
    if !stopped.is_empty() {
        text.push_str(&format!("\n\nClosing Hive stops {}.", stopped.join(", ")));
    }
    if stops.unsaved {
        text.push_str("\n\nAn editor held unsaved text. Reloading or closing loses it.");
    }
    Asked {
        heading,
        text,
        buttons,
    }
}

/// The page's failures and what Hive did about each, in Hive's own folder.
pub const LOG: &str = "page-failures.log";
/// The log's most; its oldest lines go first.
const LOG_MAX: usize = 64 * 1024;

/// Adds a line to the log in `dir`, dated in UTC. It says what failed and what Hive did, never
/// what a page or a session held.
pub fn note(dir: &Path, now: SystemTime, what: &str) -> io::Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut log = match std::fs::read(dir.join(LOG)) {
        Ok(log) => log,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    log.extend_from_slice(format!("{} {what}\n", utc(now)).as_bytes());
    if log.len() > LOG_MAX {
        let from = log.len() - LOG_MAX;
        let whole = log[from..].iter().position(|b| *b == b'\n').unwrap_or(0) + 1;
        log.drain(..from + whole);
    }
    crate::layout::write_whole_bytes(dir, LOG, &log)
}

/// `2026-12-30T19:14:33Z`.
fn utc(now: SystemTime) -> String {
    let seconds = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (days, second) = (seconds / 86_400, seconds % 86_400);
    // The civil date from the days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_shows_the_question_in_time_leaves_the_shell_silent() {
        let mut watch = CloseWatch::default();
        let wait = watch.pressed().unwrap();
        watch.shown();
        assert!(!watch.time_up(wait));
        assert!(watch.pressed().is_some(), "the next press waits anew");
    }

    #[test]
    fn a_page_that_shows_nothing_has_the_shell_ask_once() {
        let mut watch = CloseWatch::default();
        let wait = watch.pressed().unwrap();
        assert!(watch.time_up(wait));
        assert!(!watch.time_up(wait));
    }

    #[test]
    fn pressing_again_neither_restarts_the_wait_nor_asks_twice() {
        let mut watch = CloseWatch::default();
        let wait = watch.pressed().unwrap();
        assert_eq!(watch.pressed(), None, "while it waits");
        assert!(!watch.asking());
        assert!(watch.time_up(wait));
        assert!(watch.asking(), "X brings the box forward");
        assert_eq!(watch.pressed(), None, "while the question is up");
        watch.answered();
        assert!(watch.pressed().is_some(), "after Keep waiting");
    }

    #[test]
    fn an_ended_waits_timer_does_not_cut_a_newer_wait_short() {
        let mut watch = CloseWatch::default();
        let first = watch.pressed().unwrap();
        watch.shown();
        let second = watch.pressed().unwrap();
        assert!(!watch.time_up(first));
        assert!(watch.time_up(second));
    }

    #[test]
    fn a_page_that_began_during_the_wait_is_told_in_its_turn() {
        let mut watch = CloseWatch::default();
        let wait = watch.pressed().unwrap();
        assert!(watch.told_an_old_page(wait));
        let next = watch.pressed().unwrap();
        assert!(!watch.told_an_old_page(wait), "only its own wait");
        assert!(watch.time_up(next));
        assert!(!watch.told_an_old_page(next), "not once the box is up");
    }

    #[test]
    fn a_page_that_wakes_late_does_not_end_the_shells_question() {
        let mut watch = CloseWatch::default();
        let wait = watch.pressed().unwrap();
        assert!(watch.time_up(wait));
        watch.shown();
        assert_eq!(watch.pressed(), None);
    }

    #[test]
    fn one_box_at_a_time_whatever_it_asks() {
        let mut watch = CloseWatch::default();
        let wait = watch.pressed().unwrap();
        assert!(watch.may_ask());
        assert!(!watch.time_up(wait), "the wait ended with it");
        assert!(!watch.may_ask());
        watch.answered();
        assert!(watch.may_ask());
    }

    #[test]
    fn a_page_that_ends_loads_again_three_times_and_then_hive_asks() {
        let mut failures = Failures::default();
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let ended = FailureKind::PageExited;
        assert_eq!(failures.heard(ended, at(0)), Act::Reload(1));
        assert_eq!(failures.heard(ended, at(10)), Act::Reload(2));
        assert_eq!(failures.heard(ended, at(299)), Act::Reload(3));
        assert_eq!(failures.heard(ended, at(299)), Act::AskFailing);
        // The first is five minutes old: room for one more.
        assert_eq!(failures.heard(ended, at(300)), Act::Reload(3));
        assert_eq!(failures.heard(ended, at(301)), Act::AskFailing);
        failures.forget();
        assert_eq!(failures.heard(ended, at(302)), Act::Reload(1));
    }

    #[test]
    fn a_hang_is_noted_once_in_ten_minutes_and_never_acted_on() {
        let mut failures = Failures::default();
        let start = Instant::now();
        let hung =
            |f: &mut Failures, s| f.heard(FailureKind::PageHung, start + Duration::from_secs(s));
        assert_eq!(hung(&mut failures, 0), Act::Note);
        assert_eq!(hung(&mut failures, 599), Act::Nothing);
        assert_eq!(hung(&mut failures, 600), Act::Note);
        // Hangs leave the reloads as they were.
        assert_eq!(
            failures.heard(FailureKind::PageExited, start),
            Act::Reload(1)
        );
    }

    #[test]
    fn what_webview2_mends_itself_is_noted_and_its_own_end_is_asked_about() {
        let mut failures = Failures::default();
        let now = Instant::now();
        assert_eq!(failures.heard(FailureKind::Other(6), now), Act::Note);
        assert_eq!(
            failures.heard(FailureKind::BrowserExited, now),
            Act::AskGone
        );
    }

    #[test]
    fn a_question_says_what_closing_stops_and_what_reload_loses() {
        let all = Stops {
            sessions: true,
            remote: true,
            terminals: 2,
            unsaved: false,
        };
        let stuck = question(Why::Stuck, all);
        assert!(stuck.text.contains("not sent or saved is lost"));
        assert!(stuck.text.ends_with(
            "Closing Hive stops a session that is working or waiting on you, Remote Control, \
             the terminals' running commands."
        ));
        assert!(
            !question(Why::Stuck, Stops::default())
                .text
                .contains("Closing")
        );
    }

    #[test]
    fn every_questions_last_button_changes_nothing_and_a_gone_page_offers_no_reload() {
        for why in [Why::Stuck, Why::Failing, Why::NotBack, Why::Gone] {
            let asked = question(why, Stops::default());
            assert_eq!(asked.buttons.last().unwrap().1, Pick::Nothing, "{why:?}");
            assert!(asked.buttons.iter().any(|b| b.1 == Pick::Close), "{why:?}");
            assert_eq!(
                asked.buttons.iter().any(|b| b.1 == Pick::Reload),
                why != Why::Gone
            );
        }
    }

    #[test]
    fn unsaved_text_is_said_to_go_with_closing_too() {
        let unsaved = Stops {
            unsaved: true,
            ..Stops::default()
        };
        for why in [Why::Stuck, Why::Failing, Why::NotBack, Why::Gone] {
            assert!(question(why, unsaved).text.contains("closing loses it"));
            assert!(!question(why, Stops::default()).text.contains("loses it"));
        }
    }

    #[test]
    fn a_process_hive_ends_is_no_crash_and_only_that_one() {
        let mut page = Recovery::default();
        let now = Instant::now();
        assert!(page.may_end(page.begun()));
        assert_eq!(page.heard(FailureKind::PageExited, now), Act::LoadEnded);
        assert_eq!(page.heard(FailureKind::PageExited, now), Act::Reload(1));
        assert!(page.may_end(page.begun()));
        page.not_ended();
        assert_eq!(page.heard(FailureKind::PageExited, now), Act::Reload(2));
        // The page that began ends the wait for its process's end too.
        let seen = page.begun();
        assert!(page.may_end(seen));
        page.began();
        assert_eq!(page.heard(FailureKind::PageExited, now), Act::Reload(3));
        assert!(!page.may_end(seen), "a late answer leaves the new page be");
        assert_eq!(page.heard(FailureKind::PageExited, now), Act::AskFailing);
    }

    #[test]
    fn only_webview2s_own_end_says_the_page_is_gone_and_a_page_that_begins_unsays_it() {
        let mut page = Recovery::default();
        let now = Instant::now();
        page.heard(FailureKind::PageExited, now);
        assert_eq!(page.asks(Why::NotBack), Why::NotBack);
        assert_eq!(page.heard(FailureKind::BrowserExited, now), Act::AskGone);
        assert_eq!(page.asks(Why::Stuck), Why::Gone);
        page.began();
        assert_eq!(page.asks(Why::Stuck), Why::Stuck);
    }

    #[test]
    fn the_users_reload_starts_the_count_over_and_knows_the_next_page() {
        let mut page = Recovery::default();
        let now = Instant::now();
        for _ in 0..RELOADS {
            page.heard(FailureKind::PageExited, now);
        }
        assert_eq!(page.heard(FailureKind::PageExited, now), Act::AskFailing);
        let seen = page.reviving();
        assert!(!page.begun_since(seen));
        assert_eq!(page.heard(FailureKind::PageExited, now), Act::Reload(1));
        page.began();
        assert!(page.begun_since(seen));
    }

    #[test]
    fn the_log_keeps_its_newest_whole_lines_under_its_cap() {
        let tmp = tempfile::tempdir().unwrap();
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_658_073);
        note(tmp.path(), at, "first").unwrap();
        let read = || std::fs::read_to_string(tmp.path().join(LOG)).unwrap();
        assert_eq!(read(), "2026-12-30T19:14:33Z first\n");
        let long = "x".repeat(1000);
        for _ in 0..80 {
            note(tmp.path(), at, &long).unwrap();
        }
        note(tmp.path(), at, "last").unwrap();
        let log = read();
        assert!(log.len() <= LOG_MAX && log.len() > LOG_MAX - 2000);
        assert!(log.starts_with("2026-") && !log.contains("first"));
        assert!(log.ends_with("Z last\n"));
    }

    #[test]
    fn a_leap_day_and_a_years_ends_are_dated_right() {
        let on = |s| utc(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(on(0), "1970-01-01T00:00:00Z");
        assert_eq!(on(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(on(1_798_761_599), "2026-12-31T23:59:59Z");
    }
}

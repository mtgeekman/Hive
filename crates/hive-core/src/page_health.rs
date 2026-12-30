//! Hive's own page dying or hanging (Phase 7b.53): what the shell does when the page no longer
//! answers. The sessions run in the shell's process and go on without it.
//!
//! The page draws the "Close Hive?" question, so a dead page left the window's X doing nothing
//! while anything ran (2026-12-30). [`CloseWatch`] says when the shell asks instead.

use std::time::Duration;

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

    /// The user answered the shell's question.
    pub fn answered(&mut self) {
        self.at = At::Idle;
    }
}

/// What closing Hive would stop, for [`stuck_text`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Stops {
    /// A turn runs or a card waits.
    pub sessions: bool,
    pub remote: bool,
    /// How many projects' terminals run a command.
    pub terminals: usize,
}

/// The shell's question when the page does not answer: what Reload loses and Close stops.
pub fn stuck_text(stops: Stops) -> String {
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
    let mut text = "Reload brings the page back and stops nothing that is running. Text you typed \
                    and have not sent or saved is lost."
        .to_owned();
    if !stopped.is_empty() {
        text.push_str(&format!("\n\nClosing Hive stops {}.", stopped.join(", ")));
    }
    text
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
        assert!(watch.time_up(wait));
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
    fn a_page_that_wakes_late_does_not_end_the_shells_question() {
        let mut watch = CloseWatch::default();
        let wait = watch.pressed().unwrap();
        assert!(watch.time_up(wait));
        watch.shown();
        assert_eq!(watch.pressed(), None);
    }

    #[test]
    fn the_question_says_what_closing_stops_and_what_reload_loses() {
        let text = stuck_text(Stops {
            sessions: true,
            remote: true,
            terminals: 2,
        });
        assert!(text.contains("not sent or saved is lost"));
        assert!(text.ends_with(
            "Closing Hive stops a session that is working or waiting on you, Remote Control, \
             the terminals' running commands."
        ));
        assert!(!stuck_text(Stops::default()).contains("Closing"));
    }
}

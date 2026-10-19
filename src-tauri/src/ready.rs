//! Small pieces of the shell's startup and live tick, kept apart from Tauri so they can be tested.

use std::sync::OnceLock;
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::{Interval, MissedTickBehavior};

/// A value made once, on another thread, that callers wait for.
pub struct Ready<T> {
    cell: OnceLock<T>,
    notify: Notify,
}

impl<T> Ready<T> {
    pub fn new() -> Self {
        Self {
            cell: OnceLock::new(),
            notify: Notify::new(),
        }
    }

    /// The value, once it is made.
    pub async fn get(&self) -> &T {
        loop {
            let notified = self.notify.notified();
            if let Some(value) = self.cell.get() {
                return value;
            }
            notified.await;
        }
    }

    /// The value if it is made already.
    pub fn now(&self) -> Option<&T> {
        self.cell.get()
    }
}

impl<T> Ready<Result<T, String>> {
    /// Makes the value with `make` and wakes everyone waiting for it; called once. A panic in
    /// `make` becomes the error, so no one is left waiting for a value that will never come.
    pub fn fill(&self, make: impl FnOnce() -> Result<T, String>) {
        let value =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).unwrap_or_else(|panic| {
                let why = panic
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_owned())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "it panicked".to_owned());
                Err(why)
            });
        if self.cell.set(value).is_err() {
            unreachable!("a Ready value is made once");
        }
        self.notify.notify_waiters();
    }
}

/// The window's focus as the tick last heard it, starting focused.
pub struct Focus {
    focused: bool,
}

impl Focus {
    pub fn new() -> Self {
        Self { focused: true }
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Takes a focus event; returns the new focus only when it changed.
    pub fn change(&mut self, focused: bool) -> Option<bool> {
        if focused == self.focused {
            return None;
        }
        self.focused = focused;
        Some(focused)
    }
}

/// The rescan timer of the live tick. Its first tick is one interval away: the startup scan has
/// just read everything.
pub fn rescan_timer(every: Duration) -> Interval {
    let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
    timer
}

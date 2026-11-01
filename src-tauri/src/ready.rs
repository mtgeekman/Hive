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

/// Whether the live tick runs: while the window is focused and the bench has not paused it. The
/// two are kept apart so a focus event cannot undo the bench's pause, nor the pause ending
/// undo a focus loss. Starts focused and unpaused.
pub struct Focus {
    focused: bool,
    paused: bool,
}

impl Focus {
    pub fn new() -> Self {
        Self {
            focused: true,
            paused: false,
        }
    }

    pub fn is_active(&self) -> bool {
        self.focused && !self.paused
    }

    /// Takes a focus event; returns whether the tick runs, only when that changed.
    pub fn change(&mut self, focused: bool) -> Option<bool> {
        self.set(|f| f.focused = focused)
    }

    /// Takes the bench's pause; returns whether the tick runs, only when that changed.
    pub fn pause(&mut self, paused: bool) -> Option<bool> {
        self.set(|f| f.paused = paused)
    }

    fn set(&mut self, apply: impl FnOnce(&mut Self)) -> Option<bool> {
        let before = self.is_active();
        apply(self);
        let after = self.is_active();
        (after != before).then_some(after)
    }
}

/// The rescan timer of the live tick. Its first tick is one interval away: the startup scan has
/// just read everything.
pub fn rescan_timer(every: Duration) -> Interval {
    let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
    timer
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// 7b.7 review F8, item 149: whoever waits on the value finds done all that `make` does, which
    /// is why the shell gives the engine its copies inside it: a warm or a send waits here.
    #[tokio::test]
    async fn a_waiter_finds_done_all_that_making_the_value_did() {
        let ready = Arc::new(Ready::<Result<u32, String>>::new());
        let given = Arc::new(AtomicBool::new(false));
        let (filling, given_in) = (ready.clone(), given.clone());
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let filler = std::thread::spawn(move || {
            filling.fill(|| {
                wait.recv().unwrap();
                given_in.store(true, Ordering::SeqCst);
                Ok(7)
            });
        });
        assert!(ready.now().is_none(), "not until `make` has finished");
        go.send(()).unwrap();
        let value = ready.get().await;
        assert_eq!(value, &Ok(7));
        assert!(given.load(Ordering::SeqCst));
        filler.join().unwrap();
    }
}

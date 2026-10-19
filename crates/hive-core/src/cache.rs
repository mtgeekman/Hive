//! Where open transcripts are kept, so a session parsed once this run is never parsed again
//! (pillar 2, Views are free).
//!
//! The spec ships this seam with a trivial policy: [`MemoryCache`] keeps every opened
//! transcript in memory until Hive exits, with no eviction, since evicting would mean parsing
//! again. A disk cache can sit behind the same trait if cold opens ever miss their budget.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::transcript::open::OpenTranscript;

/// An open transcript, shared between the owner reading its history and whoever reads items.
/// Its lock is `parking_lot`'s, whose fair unlock lets the history reader hand the transcript to
/// a waiting reader between chunks (see `state::read_history`); it has no poisoning, so a panic
/// while it was held leaves the transcript as it was, as the standard lock's recovery did.
pub type Shared = Arc<parking_lot::Mutex<OpenTranscript>>;

/// `open`, ready to share.
pub fn share(open: OpenTranscript) -> Shared {
    Arc::new(parking_lot::Mutex::new(open))
}

/// Holds a shared transcript for reading or reading on.
pub fn hold(shared: &Shared) -> parking_lot::MutexGuard<'_, OpenTranscript> {
    shared.lock()
}

pub trait TranscriptCache: Send + Sync {
    /// The kept transcript for `session`, or the one `open` returns, kept from now on. The flag
    /// says whether `open` ran.
    fn get_or_open(
        &self,
        session: &str,
        open: &mut dyn FnMut() -> io::Result<OpenTranscript>,
    ) -> io::Result<(Shared, bool)>;

    fn get(&self, session: &str) -> Option<Shared>;

    /// Stops keeping a session's transcript (for a session deleted from disk).
    fn remove(&self, session: &str) -> Option<Shared>;

    /// The sessions kept.
    fn sessions(&self) -> Vec<String>;
}

/// One session's place in the cache.
#[derive(Default)]
struct Slot {
    /// Held across an open, so a session is parsed once; nothing else waits on it but another
    /// open, or a remove, of the same session.
    opening: Mutex<()>,
    /// Set once the transcript is open; read without waiting on anything.
    kept: OnceLock<Shared>,
}

/// Keeps every opened transcript in memory for the run.
#[derive(Default)]
pub struct MemoryCache {
    /// Held only to find, add or drop a slot, never across an open: a cold open of one session
    /// must not hold up serving another (the 50 ms view-switch target).
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    opened: AtomicU64,
}

impl MemoryCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many transcripts have been opened (parsed) this run; the pillar 2 counter.
    pub fn opened(&self) -> u64 {
        self.opened.load(Ordering::Relaxed)
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Arc<Slot>>> {
        lock(&self.slots)
    }

    /// Whether `slot` is still the one the map holds for `session`.
    fn current(&self, session: &str, slot: &Arc<Slot>) -> bool {
        self.slots()
            .get(session)
            .is_some_and(|now| Arc::ptr_eq(now, slot))
    }
}

/// A panic while a lock was held leaves what it guards as it was; keep using it.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl TranscriptCache for MemoryCache {
    fn get_or_open(
        &self,
        session: &str,
        open: &mut dyn FnMut() -> io::Result<OpenTranscript>,
    ) -> io::Result<(Shared, bool)> {
        loop {
            let slot = self.slots().entry(session.to_owned()).or_default().clone();
            if let Some(shared) = slot.kept.get() {
                return Ok((shared.clone(), false));
            }
            let _opening = lock(&slot.opening);
            if let Some(shared) = slot.kept.get() {
                return Ok((shared.clone(), false));
            }
            // A remove between finding the slot and locking it took the slot out of the map;
            // an open into it would be kept nowhere. Start again with the map's slot.
            if !self.current(session, &slot) {
                continue;
            }
            let shared = share(open()?);
            self.opened.fetch_add(1, Ordering::Relaxed);
            let _ = slot.kept.set(shared.clone());
            return Ok((shared, true));
        }
    }

    fn get(&self, session: &str) -> Option<Shared> {
        let slot = self.slots().get(session).cloned()?;
        slot.kept.get().cloned()
    }

    fn remove(&self, session: &str) -> Option<Shared> {
        let slot = self.slots().get(session).cloned()?;
        // An open of this session that is running finishes first, and is removed with it.
        let _opening = lock(&slot.opening);
        let mut slots = self.slots();
        // Another remove may have taken the slot out while this one waited; only the remove
        // that took it out returns what it held.
        if !slots
            .get(session)
            .is_some_and(|now| Arc::ptr_eq(now, &slot))
        {
            return None;
        }
        slots.remove(session);
        slot.kept.get().cloned()
    }

    fn sessions(&self) -> Vec<String> {
        // A slot whose open is still running, or failed, holds nothing yet.
        let mut sessions: Vec<String> = self
            .slots()
            .iter()
            .filter(|(_, slot)| slot.kept.get().is_some())
            .map(|(id, _)| id.clone())
            .collect();
        sessions.sort();
        sessions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, "{\"type\":\"user\",\"uuid\":\"u\",\"parentUuid\":null,\"message\":{\"content\":\"hi\"}}\n").unwrap();
        path
    }

    #[test]
    fn a_session_opens_once_per_run() {
        let tmp = tempfile::tempdir().unwrap();
        let path = transcript(tmp.path(), "a.jsonl");
        let cache = MemoryCache::new();
        let (first, opened) = cache
            .get_or_open("a", &mut || OpenTranscript::open(&path))
            .unwrap();
        assert!(opened);
        let (again, opened) = cache
            .get_or_open("a", &mut || panic!("opened a kept session again"))
            .unwrap();
        assert!(!opened);
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(cache.opened(), 1);
        assert!(cache.get("a").is_some());
        assert_eq!(cache.sessions(), ["a"]);
    }

    #[test]
    fn a_failed_open_keeps_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = MemoryCache::new();
        let missing = tmp.path().join("missing.jsonl");
        assert!(
            cache
                .get_or_open("m", &mut || OpenTranscript::open(&missing))
                .is_err()
        );
        assert_eq!((cache.opened(), cache.sessions().len()), (0, 0));
    }

    #[test]
    fn removing_a_session_lets_it_open_again() {
        let tmp = tempfile::tempdir().unwrap();
        let path = transcript(tmp.path(), "b.jsonl");
        let cache = MemoryCache::new();
        cache
            .get_or_open("b", &mut || OpenTranscript::open(&path))
            .unwrap();
        assert!(cache.remove("b").is_some());
        let (_, opened) = cache
            .get_or_open("b", &mut || OpenTranscript::open(&path))
            .unwrap();
        assert!(opened);
        assert_eq!(cache.opened(), 2);
    }
}

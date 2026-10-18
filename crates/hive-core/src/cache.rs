//! Where open transcripts are kept, so a session parsed once this run is never parsed again
//! (pillar 2, Views are free).
//!
//! The spec ships this seam with a trivial policy: [`MemoryCache`] keeps every opened
//! transcript in memory until Hive exits, with no eviction, since evicting would mean parsing
//! again. A disk cache can sit behind the same trait if cold opens ever miss their budget.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::transcript::open::OpenTranscript;

/// An open transcript, shared between the owner reading its history and whoever reads items.
pub type Shared = Arc<Mutex<OpenTranscript>>;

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

/// Keeps every opened transcript in memory for the run.
#[derive(Default)]
pub struct MemoryCache {
    kept: Mutex<HashMap<String, Shared>>,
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

    fn kept(&self) -> MutexGuard<'_, HashMap<String, Shared>> {
        // A panic while holding the lock leaves the map as it was; keep using it.
        self.kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl TranscriptCache for MemoryCache {
    fn get_or_open(
        &self,
        session: &str,
        open: &mut dyn FnMut() -> io::Result<OpenTranscript>,
    ) -> io::Result<(Shared, bool)> {
        // Held across the open, so two callers cannot parse the same session twice.
        let mut kept = self.kept();
        if let Some(shared) = kept.get(session) {
            return Ok((shared.clone(), false));
        }
        let shared = Arc::new(Mutex::new(open()?));
        self.opened.fetch_add(1, Ordering::Relaxed);
        kept.insert(session.to_owned(), shared.clone());
        Ok((shared, true))
    }

    fn get(&self, session: &str) -> Option<Shared> {
        self.kept().get(session).cloned()
    }

    fn remove(&self, session: &str) -> Option<Shared> {
        self.kept().remove(session)
    }

    fn sessions(&self) -> Vec<String> {
        let mut sessions: Vec<String> = self.kept().keys().cloned().collect();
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

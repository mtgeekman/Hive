//! Core's state for one Hive window: the index, the layout, live status and the open
//! transcripts. The shell keeps one behind a lock and turns its methods into commands and
//! events. Everything here is synchronous file work, so the shell calls it off the UI thread;
//! reading a session's history runs through [`read_history`] without holding the state.
//!
//! Every change to the layout is saved at once. A save that fails keeps the change for the run
//! and says so in [`Overview::layout_notice`].

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;
use ts_rs::TS;

use crate::cache::{MemoryCache, Shared, TranscriptCache, lock};
use crate::claude_paths::ClaudeRoot;
use crate::index::Index;
use crate::layout::{Cell, LayoutStore, Loaded, RegionError};
use crate::live::Live;
use crate::overview::{self, Overview};
use crate::render::{Item, PayloadRef, SessionFacts};
use crate::transcript::open::{OpenTranscript, Payload};

/// Items in one page of a session: the first screen, and each "earlier" step after it.
pub const PAGE_ITEMS: usize = 50;

/// A run of a session's items, in file order.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionPage {
    pub session: String,
    pub items: Vec<Item>,
    /// Whether there are items before the first one here, or may be once the history is read.
    pub more: bool,
    /// Whether the whole file has been read.
    pub complete: bool,
}

/// The pillar 2 counters (spec Verifiers): transcripts parsed and processes started this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Counters {
    pub opened: u64,
    pub started: u64,
}

pub struct State {
    root: ClaudeRoot,
    index: Index,
    layout: LayoutStore,
    /// What loading the layout file reported.
    load_notice: Option<String>,
    /// Why the last save failed, until one succeeds.
    save_error: Option<String>,
    live: Option<Live>,
    cache: MemoryCache,
    /// The last [`Overview::revision`] handed out.
    revision: AtomicU64,
}

impl State {
    /// Scans `root` and loads the layout from `layout_dir`; projects without a cell are placed
    /// and the layout saved.
    pub fn open(root: ClaudeRoot, layout_dir: &Path) -> Self {
        let index = Index::scan(&root);
        let Loaded { store, notice } = LayoutStore::load(layout_dir);
        let mut state = Self {
            root,
            index,
            layout: store,
            load_notice: notice,
            save_error: None,
            live: None,
            cache: MemoryCache::new(),
            revision: AtomicU64::new(0),
        };
        state.settle();
        state
    }

    /// The overview, stamped with the next revision.
    pub fn overview(&self) -> Overview {
        self.stamp(self.model())
    }

    /// The overview without a revision, for telling whether anything shown changed.
    fn model(&self) -> Overview {
        let notice = self.save_error.as_deref().or(self.load_notice.as_deref());
        overview::build(&self.index, &self.layout, self.live.as_ref(), notice)
    }

    fn stamp(&self, mut overview: Overview) -> Overview {
        overview.revision = self.revision.fetch_add(1, Ordering::Relaxed) + 1;
        overview
    }

    pub fn counters(&self) -> Counters {
        Counters {
            opened: self.cache.opened(),
            started: hive_protocol::driver::started(),
        }
    }

    /// Moves a tile; a shown tile on `cell` swaps with it.
    pub fn place(&mut self, key: &str, cell: Cell) -> Overview {
        let present = self.present();
        if self.layout.place(&refs(&present), key, cell) {
            self.save();
        }
        self.overview()
    }

    pub fn set_hidden(&mut self, key: &str, hidden: bool) -> Overview {
        let present = self.present();
        let changed = if hidden {
            let was = self.layout.is_hidden(key);
            self.layout.set_hidden(key, true);
            !was
        } else {
            let shown = self.layout.show(&refs(&present), key);
            self.layout.settle(&refs(&present));
            shown
        };
        if changed {
            self.save();
        }
        self.overview()
    }

    pub fn create_region(&mut self, name: &str, cells: &[Cell]) -> Result<Overview, RegionError> {
        self.layout.create_region(name, cells)?;
        self.save();
        Ok(self.overview())
    }

    pub fn update_region(
        &mut self,
        id: &str,
        name: Option<&str>,
        cells: Option<&[Cell]>,
    ) -> Result<Overview, RegionError> {
        self.layout.update_region(id, name, cells)?;
        self.save();
        Ok(self.overview())
    }

    pub fn delete_region(&mut self, id: &str) -> Result<Overview, RegionError> {
        self.layout.delete_region(id)?;
        self.save();
        Ok(self.overview())
    }

    pub fn tidy(&mut self) -> Overview {
        let present = self.present();
        if self.layout.tidy(&refs(&present)) {
            self.save();
        }
        self.overview()
    }

    /// Scans again, re-reading only sessions whose size or time changed. Returns the overview
    /// when what it shows changed.
    pub fn rescan(&mut self) -> Option<Overview> {
        let before = self.model();
        self.index = Index::rescan(&self.root, &self.index).index;
        self.settle();
        let after = self.model();
        (after != before).then(|| self.stamp(after))
    }

    /// Takes a new live listing. Returns the overview when what it shows changed.
    pub fn set_live(&mut self, live: Live) -> Option<Overview> {
        let before = self.model();
        self.live = Some(live);
        let after = self.model();
        (after != before).then(|| self.stamp(after))
    }

    /// The last page of session `id`, opening (parsing) its transcript only the first time;
    /// also the transcript, for [`read_history`].
    pub fn open_session(&self, id: &str) -> Result<(SessionPage, Shared), String> {
        let file = overview::session_file(&self.index, id)
            .ok_or_else(|| format!("there is no session {id}"))?;
        let (shared, _) = self
            .cache
            .get_or_open(id, &mut || OpenTranscript::open(file))
            .map_err(|e| format!("cannot open {}: {e}", file.display()))?;
        let page = {
            let open = lock(&shared);
            let model = open.model();
            page(id, &open, model.tail(PAGE_ITEMS))
        };
        Ok((page, shared))
    }

    /// The last `count` items of an open session: the window the UI shows, fetched again once
    /// the history is read, since reading it can change or remove items the first page showed.
    pub fn latest(&self, id: &str, count: usize) -> Result<SessionPage, String> {
        let shared = self.opened(id)?;
        let open = lock(&shared);
        let items = open.model().tail(count);
        Ok(page(id, &open, items))
    }

    /// The page before file offset `before` in an open session.
    pub fn earlier(&self, id: &str, before: u64) -> Result<SessionPage, String> {
        let shared = self.opened(id)?;
        let open = lock(&shared);
        let items = open.model().before(before, PAGE_ITEMS);
        Ok(page(id, &open, items))
    }

    /// The whole payload a preview in an open session points at.
    pub fn payload(&self, id: &str, source: PayloadRef) -> Result<Payload, String> {
        let shared = self.opened(id)?;
        let open = lock(&shared);
        open.payload(source)
            .map_err(|e| format!("cannot read that payload: {e}"))
    }

    /// The whole patch an edit's tool row heads, `source` being its result's preview source.
    pub fn patch(&self, id: &str, source: PayloadRef) -> Result<Vec<String>, String> {
        let shared = self.opened(id)?;
        let open = lock(&shared);
        open.patch(source)
            .map_err(|e| format!("cannot read that patch: {e}"))
    }

    /// What an open session's history says beside its rows, as far as it has been read.
    pub fn facts(&self, id: &str) -> Result<SessionFacts, String> {
        let shared = self.opened(id)?;
        let open = lock(&shared);
        Ok(open.model().facts())
    }

    fn opened(&self, id: &str) -> Result<Shared, String> {
        self.cache
            .get(id)
            .ok_or_else(|| format!("session {id} is not open"))
    }

    /// Project keys, most recently active first.
    fn present(&self) -> Vec<String> {
        let present = overview::present(&self.index);
        present.into_iter().map(str::to_owned).collect()
    }

    fn settle(&mut self) {
        let present = self.present();
        if self.layout.settle(&refs(&present)) {
            self.save();
        }
    }

    fn save(&mut self) {
        // A file Hive may not overwrite already says why in the load notice.
        if self.layout.read_only().is_some() {
            return;
        }
        self.save_error = self
            .layout
            .save()
            .err()
            .map(|e| format!("The layout could not be saved: {e}"));
    }
}

/// Core's state behind the one lock the shell holds, with the reads of a session the UI asks for.
pub struct Window {
    state: Mutex<State>,
}

impl Window {
    pub fn new(state: State) -> Self {
        Self {
            state: Mutex::new(state),
        }
    }

    /// Runs `f` on the state, holding the lock.
    pub fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.lock())
    }

    /// [`State::open_session`].
    pub fn open_session(&self, id: &str) -> Result<(SessionPage, Shared), String> {
        self.with(|s| s.open_session(id))
    }

    /// [`State::latest`].
    pub fn latest(&self, id: &str, count: usize) -> Result<SessionPage, String> {
        self.with(|s| s.latest(id, count))
    }

    /// [`State::earlier`].
    pub fn earlier(&self, id: &str, before: u64) -> Result<SessionPage, String> {
        self.with(|s| s.earlier(id, before))
    }

    /// [`State::payload`].
    pub fn payload(&self, id: &str, source: PayloadRef) -> Result<Payload, String> {
        self.with(|s| s.payload(id, source))
    }

    /// [`State::patch`].
    pub fn patch(&self, id: &str, source: PayloadRef) -> Result<Vec<String>, String> {
        self.with(|s| s.patch(id, source))
    }

    /// [`State::facts`].
    pub fn facts(&self, id: &str) -> Result<SessionFacts, String> {
        self.with(|s| s.facts(id))
    }

    /// A panic while the lock was held leaves the state as it was; keep using it.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Reads the rest of a session's history, one chunk per lock, so pages and payloads are served
/// between chunks. Returns at once when it is already read.
pub fn read_history(shared: &Shared) -> io::Result<()> {
    loop {
        let mut open = lock(shared);
        if open.history_done() {
            return Ok(());
        }
        open.read_history()?;
    }
}

fn page(id: &str, open: &OpenTranscript, items: Vec<Item>) -> SessionPage {
    let model = open.model();
    let earlier = items
        .first()
        .is_some_and(|first| !model.before(first.pos, 1).is_empty());
    let complete = open.history_done();
    SessionPage {
        session: id.to_owned(),
        more: earlier || !complete,
        complete,
        items,
    }
}

fn refs(keys: &[String]) -> Vec<&str> {
    keys.iter().map(String::as_str).collect()
}

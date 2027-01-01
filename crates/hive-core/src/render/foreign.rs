//! A session the render model reads that is not Claude Code's (7b.38): Codex's, from its
//! rollout's lines ([`super::codex`]), and Antigravity's, from the lines Hive keeps of its ACP
//! stream. Each model makes whole items from its own lines, by line offset, which the
//! [`super::Transcript`] orders and hands the UI as it does a Claude session's.

use super::{Change, Item, SideJob};

/// What one line added to a model.
pub(crate) enum Added {
    Nothing,
    /// An item at `pos`; `moved_from` when it is an earlier copy of one read before, there.
    Item {
        pos: u64,
        moved_from: Option<u64>,
    },
    Unreadable(String),
}

/// A non-Claude session's model. Lines may come in any order (a cold open reads back from the
/// end), so every item is kept by the offset of its line.
pub(crate) trait Foreign: Send + Sync {
    /// Reads one line, at `pos`, `len` bytes long.
    fn add(&mut self, bytes: &[u8], pos: u64, len: u64) -> Added;
    /// The item read at `pos`, a row or a notice. A model may leave out a tool call's input and
    /// result texts, never a failed result's ([`Foreign::item_now`] has them all).
    fn item(&self, pos: u64) -> Option<&Item>;
    /// The item at `pos` as it stands now, where a later line changed it.
    fn item_now(&self, pos: u64) -> Option<Item> {
        self.item(pos).cloned()
    }
    /// Drops the slack once the history is read.
    fn shrink(&mut self) {}
    /// Whether an item is at `pos`.
    fn holds(&self, pos: u64) -> bool;
    /// Prompts and replies read: what "the last screen of messages" counts.
    fn messages(&self) -> usize;
    /// Notice rows worked out again after a chunk, as upserts and removals.
    fn settle_notices(&mut self) -> Vec<Change> {
        Vec::new()
    }
    /// Line kinds read and not understood since the last call, with their counts.
    fn take_unknown_kinds(&mut self) -> Vec<(String, u64)> {
        Vec::new()
    }
    /// Items a later line changed since the last call, by offset.
    fn take_touched(&mut self) -> Vec<u64> {
        Vec::new()
    }
    /// The child session a subagent call `call` started, if the model knows it.
    fn child_of(&self, _call: &str) -> Option<&str> {
        None
    }
    /// The model the newest turn ran on.
    fn model(&self) -> Option<&str> {
        None
    }
    /// The mode the newest turn ran in.
    fn mode(&self) -> Option<&str> {
        None
    }
    /// The context the newest count used, in tokens.
    fn context(&self) -> Option<u64> {
        None
    }
    /// The newest reply's text.
    fn last_reply(&self) -> Option<&str> {
        None
    }
    /// The session's side jobs.
    fn jobs(&self) -> Vec<SideJob> {
        Vec::new()
    }
    /// Which engine's lines these are.
    fn engine(&self) -> crate::index::Engine;
}

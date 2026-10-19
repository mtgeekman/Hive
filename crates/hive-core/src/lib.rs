//! Hive's headless core: the session index, transcript reader and parser, render model,
//! transcript cache, layout store and the honeycomb's placement rules, live-elsewhere
//! detection, the Hive view's model ([`overview`]) and the window state the shell holds
//! ([`state`]). The warm process pool (spec Defaults) is not built yet.
//!
//! No Tauri dependency, and nothing here assumes Windows; Windows-only code belongs in
//! `hive-platform`. Only the [`claude_paths`] module names the Claude data directory, and
//! every file under it is opened through `claude_paths::open`, which is read-only.

pub mod cache;
pub mod claude_paths;
pub mod grid;
pub mod index;
pub mod layout;
pub mod live;
pub mod overview;
pub mod render;
pub mod state;
pub mod transcript;
pub mod typescript;

//! Hive's headless core: the session index, transcript parser, render model, warm process
//! pool and layout store.
//!
//! No Tauri dependency, and nothing here assumes Windows; Windows-only code belongs in
//! `hive-platform`. Only the [`claude_paths`] module names the Claude data directory, and
//! every file under it is opened through `claude_paths::open`, which is read-only.

pub mod cache;
pub mod claude_paths;
pub mod index;
pub mod layout;
pub mod live;
pub mod render;
pub mod transcript;
pub mod typescript;

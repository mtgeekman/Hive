//! Hive's headless core: the session index, transcript parser, render model, warm process
//! pool and layout store.
//!
//! No Tauri dependency, and nothing here assumes Windows; Windows-only code belongs in
//! `hive-platform`. Paths under the Claude data directory are built only in the
//! [`claude_paths`] module, which hands out read-only handles.

pub mod cache;
pub mod claude_paths;
pub mod index;
pub mod layout;
pub mod live;
pub mod render;
pub mod transcript;
pub mod typescript;

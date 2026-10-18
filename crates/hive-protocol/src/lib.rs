//! Claude Code's stream-json events and SDK control channel, and the driver that runs a
//! `claude` child process over them.
//!
//! The protocol is undocumented and version-coupled: every type here keeps a catch-all
//! variant for unknown message types and fields, and parsing never panics on them. No Tauri
//! dependency; Windows-only code belongs in `hive-platform`.

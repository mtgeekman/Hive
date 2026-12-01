//! Claude Code's stream-json events and SDK control channel, and the driver that runs a
//! `claude` child process over them.
//!
//! The protocol is undocumented and version-coupled: every type here keeps a catch-all
//! variant for unknown message types and fields, and parsing never panics on them. No Tauri
//! dependency; Windows-only code belongs in `hive-platform`.

pub mod acp;
pub mod auth;
pub mod child_env;
pub mod codex;
pub mod control;
pub mod driver;
pub mod event;
pub mod json;
mod lines;
pub mod message;
pub mod outbound;
pub mod version;

pub use control::{
    Annotation, Answer, AnswerBody, Applied, CliRequest, CliRequestKind, ControlResponse,
    ElicitAnswer, ElicitationRequest, McpServerRef, PermissionAnswer, PermissionRequest, Reply,
    Request, Requests, Resolved, Settings,
};
pub use driver::{
    AgySpawn, Child, ChildEvent, ChildEventKind, ChildId, Closed, Driver, Exit, SessionStart,
    SpawnOptions,
};
pub use event::{Event, parse, parse_counted};
pub use outbound::{Attachment, Outbound, UserInput};
pub use version::{Support, TESTED, Version};

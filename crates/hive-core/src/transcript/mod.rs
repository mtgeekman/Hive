//! Claude Code's session transcripts (`projects/<folder>/<session>.jsonl`): reading them in
//! line-aligned chunks and parsing their lines.
//!
//! The format is internal and undocumented; shapes are from the Phase 0 survey
//! (`reference/protocol-findings`, section c) and the 2.1.296 fixtures.

pub mod line;
pub mod open;
pub mod read;
pub mod tool_result;

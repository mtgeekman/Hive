//! Claude Code's session transcripts (`projects/<folder>/<session>.jsonl`): reading them in
//! line-aligned chunks and parsing their lines.
//!
//! The format is internal and undocumented; shapes are from the Phase 0 survey
//! (`reference/protocol-findings`, section c, and its dated updates for 2.1.305, 2.1.311 and
//! 2.1.316) and the fixtures of the tested versions.

pub mod line;
pub mod open;
pub mod read;
pub mod tool_result;

//! Phase 7b.32: an agent's context in use in the Active agents bar (the user's choice of
//! 2026-11-14): each reply carries the context it was given, as the session's facts read theirs.

use std::path::PathBuf;

use hive_core::render::ItemBody;
use hive_core::transcript::open::OpenTranscript;

/// p16's subagent (2.1.322): its one reply was given 2 input and 16,556 cache-creation tokens,
/// which the CLI's own totalTokens (16,605) counts with the reply's 47 output.
#[test]
fn a_reply_carries_the_context_it_was_given() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../fixtures/cli-2.1.322/transcripts/p16-subagent/71c8b7d2-9277-4696-a5a9-778607169b32/subagents/agent-ad76588c82b663290.jsonl",
    );
    let mut open = OpenTranscript::open(&path).unwrap();
    while !open.history_done() {
        open.read_history().unwrap();
    }
    let contexts: Vec<Option<u64>> = open
        .model()
        .items()
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Reply(reply) => Some(reply.context),
            _ => None,
        })
        .collect();
    assert_eq!(contexts.last(), Some(&Some(16_558)), "{contexts:?}");
    assert_eq!(
        open.model().facts().context,
        Some(16_558),
        "as the facts read it"
    );
}

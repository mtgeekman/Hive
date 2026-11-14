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

// The week's Fable limit in the top bar (7b.32, the user's request of 2026-11-13): the CLI's
// `seven_day_overage_included` window, which a Fable turn reports (p53) and Claude Code's `/usage`
// calls "Current week (Fable)" (the user's screen, 2026-11-14: 59% there, 58% in p53 a minute
// earlier).

fn fable_window(used: f64, resets_at: Option<u64>) -> hive_core::engine::UsageWindow {
    hive_core::engine::UsageWindow { used, resets_at }
}

fn report(
    fable: Option<hive_core::engine::UsageWindow>,
    seen_ms: u64,
) -> hive_core::engine::PlanUsage {
    hive_core::engine::PlanUsage {
        five_hour: Some(fable_window(0.1, Some(2_000_000_000))),
        seven_day: Some(fable_window(0.4, Some(2_000_000_000))),
        fable,
        fable_seen_ms: None,
        seen_ms,
    }
}

#[test]
fn a_fable_turns_rate_limit_line_reads_as_the_fable_week() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.322/stream/p53-fable-usage.jsonl");
    let windows = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .find_map(|l| {
            let row: serde_json::Value = serde_json::from_str(l).unwrap();
            match hive_protocol::event::parse(&row["msg"].to_string()) {
                hive_protocol::event::Event::RateLimit(line) => line.rate_limit_info.windows,
                _ => None,
            }
        })
        .expect("p53 holds a rate limit line");
    let usage = hive_core::engine::PlanUsage::read(&windows, 1);
    let fable = usage.fable.expect("the Fable week");
    assert_eq!(fable.used, 0.58);
    assert!(fable.resets_at.is_some());
    assert_eq!(usage.seven_day.unwrap().used, 0.41);
}

#[test]
fn a_report_without_the_fable_week_keeps_the_last_until_it_starts_again() {
    let before = report(Some(fable_window(0.59, Some(1_000))), 1);
    // A Haiku session's report, before the Fable week starts again: the last stays.
    let kept = report(None, 2).keeping_fable(Some(&before), 999);
    assert_eq!(kept.fable, Some(fable_window(0.59, Some(1_000))));
    // After it started again: gone.
    assert_eq!(
        report(None, 3).keeping_fable(Some(&before), 1_000).fable,
        None
    );
    // A report with its own Fable week wins.
    let newer = report(Some(fable_window(0.7, Some(1_000))), 4).keeping_fable(Some(&before), 5);
    assert_eq!(newer.fable.unwrap().used, 0.7);
    // Nothing before, nothing kept.
    assert_eq!(report(None, 5).keeping_fable(None, 5).fable, None);
}

#[test]
fn the_saved_report_keeps_the_fable_week_too() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = hive_core::state::State::open_with(
        hive_core::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
        None,
        &tmp.path().join("Hive"),
    );
    let far = 4_000_000_000;
    state
        .set_plan_usage(report(Some(fable_window(0.59, Some(far))), 1_000))
        .1
        .unwrap();
    state.set_plan_usage(report(None, 2_000)).1.unwrap();
    let saved = state.settings().plan_usage.unwrap();
    assert_eq!(saved.seen_ms, 2_000, "the newer report");
    assert_eq!(saved.fable, Some(fable_window(0.59, Some(far))));
}

/// The user's report (2026-11-14): an agent's session is kept with its parent across a restart,
/// so the session tabs leave it out then too; the same record again writes nothing.
#[test]
fn an_agents_parent_is_kept_across_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let open = || {
        hive_core::state::State::open_with(
            hive_core::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
            None,
            &tmp.path().join("Hive"),
        )
    };
    let mut state = open();
    assert!(state.settings().agent_parents.is_empty());
    state.remember_agent("agent-1", "parent-1").unwrap();
    let file = tmp.path().join("Hive").join("settings.json");
    let written = std::fs::metadata(&file).unwrap().modified().unwrap();
    state.remember_agent("agent-1", "parent-1").unwrap();
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        written,
        "the same record writes nothing"
    );
    let again = open();
    assert_eq!(
        again
            .settings()
            .agent_parents
            .get("agent-1")
            .map(String::as_str),
        Some("parent-1")
    );
}

// 7b.32's code review.

/// Finding 1: a kept Fable window keeps the time it was seen, so the bar can say how old it is.
#[test]
fn review_f1_a_kept_fable_window_keeps_when_it_was_seen() {
    let before = hive_core::engine::PlanUsage {
        fable_seen_ms: Some(1_000),
        ..report(Some(fable_window(0.59, Some(1_000_000))), 1_000)
    };
    let kept = report(None, 50_000).keeping_fable(Some(&before), 50);
    assert_eq!(
        kept.fable_seen_ms,
        Some(1_000),
        "the Fable reading's own time"
    );
    assert_eq!(kept.seen_ms, 50_000);
    // A report's own Fable window is as new as the report.
    let windows: hive_protocol::event::UsageWindows = serde_json::from_value(serde_json::json!({
        "seven_day_overage_included": {"utilization": 0.5, "resetsAt": 1_000_000}
    }))
    .unwrap();
    assert_eq!(
        hive_core::engine::PlanUsage::read(&windows, 7_000).fable_seen_ms,
        Some(7_000)
    );
}

/// Finding 8: a Fable window with no reset time is kept a week from when it was seen, not
/// forever.
#[test]
fn review_f8_a_fable_window_with_no_reset_time_is_kept_a_week() {
    let week_ms = 7 * 86_400 * 1000;
    let before = hive_core::engine::PlanUsage {
        fable_seen_ms: Some(1_000),
        ..report(Some(fable_window(0.59, None)), 1_000)
    };
    let within = report(None, 1_000 + week_ms - 1).keeping_fable(Some(&before), 0);
    assert!(within.fable.is_some());
    let after = report(None, 1_000 + week_ms + 1).keeping_fable(Some(&before), 0);
    assert_eq!(after.fable, None);
}

/// Finding 6: the saved report is the one the UI is shown, merged once in core.
#[test]
fn review_f6_saving_a_report_answers_the_merged_one() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = hive_core::state::State::open_with(
        hive_core::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
        None,
        &tmp.path().join("Hive"),
    );
    let far = 4_000_000_000;
    let first = hive_core::engine::PlanUsage {
        fable_seen_ms: Some(1_000),
        ..report(Some(fable_window(0.59, Some(far))), 1_000)
    };
    state.set_plan_usage(first).1.unwrap();
    let (shown, saved) = state.set_plan_usage(report(None, 2_000));
    saved.unwrap();
    assert_eq!(shown.fable, Some(fable_window(0.59, Some(far))));
    assert_eq!(shown.fable_seen_ms, Some(1_000));
    assert_eq!(state.settings().plan_usage, Some(shown));
}

/// Re-review RR1: when the report cannot be saved (here a newer Hive's settings, which this one
/// never writes), the report shown is still the merged one, the last Fable window kept.
#[test]
fn rr1_a_report_that_cannot_be_saved_is_still_merged() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Hive");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.json"), r#"{"version": 9999}"#).unwrap();
    let mut state = hive_core::state::State::open_with(
        hive_core::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
        None,
        &dir,
    );
    let far = 4_000_000_000;
    let first = hive_core::engine::PlanUsage {
        fable_seen_ms: Some(1_000),
        ..report(Some(fable_window(0.59, Some(far))), 1_000)
    };
    let (_, saved) = state.set_plan_usage(first);
    assert!(saved.is_err(), "a newer Hive's file is not written");
    let (shown, saved) = state.set_plan_usage(report(None, 2_000));
    assert!(saved.is_err());
    assert_eq!(shown.fable, Some(fable_window(0.59, Some(far))));
    // What is shown is what core holds this run, which the next report merges with.
    assert_eq!(state.settings().plan_usage, Some(shown));
}

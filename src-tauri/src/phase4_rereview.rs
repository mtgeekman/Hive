//! Regression tests for the Phase 4 re-review (round two, the shell); each names the finding it
//! pins.

use crate::ready::Focus;

/// R2-5: the bench pauses the live tick on its own flag, so a real focus event during the pause
/// (the user clicking the window) does not resume polling, and the pause ending restores
/// whatever the focus is by then.
#[test]
fn r2_5_a_focus_event_during_a_bench_pause_keeps_the_tick_paused() {
    let mut focus = Focus::new();
    assert!(focus.is_active());
    assert_eq!(focus.pause(true), Some(false));
    assert_eq!(focus.change(true), None, "focus came back during the pause");
    assert_eq!(focus.change(false), None);
    assert!(!focus.is_active());
    assert_eq!(
        focus.pause(false),
        None,
        "the window is unfocused: still paused"
    );
    assert_eq!(focus.change(true), Some(true));
    assert_eq!(focus.pause(true), Some(false));
    assert_eq!(focus.pause(false), Some(true));
}

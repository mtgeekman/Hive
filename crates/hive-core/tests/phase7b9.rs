//! Phase 7b.9 in core: dismissing the banner's notice (item 58) and the preview pane's width
//! (item 61), decided 2026-10-30.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::{PREVIEW_WIDTHS, SETTINGS_VERSION};
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.tmp.path().join("Hive").join(name)
    }
}

#[test]
fn dismissing_clears_each_notice_in_turn_for_this_run() {
    let r = Root::new();
    fs::write(r.file("layout.json"), "not json").unwrap();
    fs::write(r.file("settings.json"), "not json").unwrap();
    let mut state = r.open();
    let first = state.overview().layout_notice.expect("the layout's");
    assert!(first.contains("layout"), "{first}");
    let second = state
        .dismiss_notice(&first)
        .layout_notice
        .expect("the settings' was behind it");
    assert!(second.contains("settings"), "{second}");
    assert_eq!(state.dismiss_notice(&second).layout_notice, None);
    // Each file was set aside, so the next launch has nothing to say.
    drop(state);
    assert_eq!(r.open().overview().layout_notice, None);
}

#[test]
fn a_notice_that_took_the_dismissed_ones_place_stays() {
    let r = Root::new();
    fs::write(r.file("layout.json"), "not json").unwrap();
    let mut state = r.open();
    let shown = state.overview().layout_notice.unwrap();
    assert_eq!(
        state.dismiss_notice("an older notice").layout_notice,
        Some(shown)
    );
}

#[test]
fn a_newer_files_notice_comes_back_at_the_next_launch() {
    let r = Root::new();
    fs::write(r.file("layout.json"), r#"{"version": 9999}"#).unwrap();
    let mut state = r.open();
    let notice = state.overview().layout_notice.expect("a newer Hive's file");
    assert_eq!(state.dismiss_notice(&notice).layout_notice, None);
    drop(state);
    assert_eq!(r.open().overview().layout_notice, Some(notice));
}

#[test]
fn a_failed_save_dismissed_says_so_again_at_the_next_failure() {
    let r = Root::new();
    let project = r.tmp.path().join("claude/projects/E--p");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("11111111-1111-4111-8111-111111111111.jsonl"),
        concat!(
            r#"{"type":"user","uuid":"u","parentUuid":null,"isSidechain":false,"cwd":"E:\\p","#,
            r#""message":{"role":"user","content":"hello"}}"#,
            "\n"
        ),
    )
    .unwrap();
    // Opened with its folder there, then a file in the folder's place: only the saves fail. A file
    // there from the start would fail the load too, which Linux tells from a folder not yet made
    // (ENOTDIR, not NotFound), so that the layout would open refusing to save and never try.
    let folder = r.tmp.path().join("Hive-gone");
    let mut state = State::open(ClaudeRoot::at(r.tmp.path().join("claude")), &folder);
    assert_eq!(state.overview().layout_notice, None);
    fs::remove_dir_all(&folder).unwrap();
    fs::write(&folder, "a file where a folder should be").unwrap();
    let notice = state.set_hidden("E:\\p", true).layout_notice;
    let notice = notice.expect("the save failed");
    assert!(notice.contains("could not be saved"), "{notice}");
    let mut again = state.dismiss_notice(&notice);
    while let Some(next) = again.layout_notice.clone() {
        again = state.dismiss_notice(&next);
    }
    assert_eq!(again.layout_notice, None);
    // The next change's save fails too.
    let notice = state.set_hidden("E:\\p", false).layout_notice;
    assert!(notice.is_some_and(|n| n.contains("could not be saved")));
}

#[test]
fn the_preview_width_is_kept_across_a_restart_and_refused_outside_its_range() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().preview_width, None);
    assert_eq!(
        state.set_preview_width(Some(620)).unwrap().preview_width,
        Some(620)
    );
    let file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.file("settings.json")).unwrap()).unwrap();
    assert_eq!(file["previewWidth"], 620);
    assert_eq!(file["version"], SETTINGS_VERSION);
    for share in [PREVIEW_WIDTHS.start() - 1, PREVIEW_WIDTHS.end() + 1] {
        assert!(state.set_preview_width(Some(share)).is_err(), "{share}");
    }
    assert_eq!(
        state.settings().preview_width,
        Some(620),
        "a refusal keeps it"
    );
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().preview_width, Some(620));
    assert_eq!(again.set_preview_width(None).unwrap().preview_width, None);
}

#[test]
fn an_older_settings_file_reads_with_the_default_width() {
    let r = Root::new();
    fs::write(r.file("settings.json"), r#"{"version": 6}"#).unwrap();
    let state = r.open();
    assert_eq!(state.settings().preview_width, None);
    assert_eq!(state.overview().layout_notice, None);
}

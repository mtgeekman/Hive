//! Phase 7b.25, item 255: the git pane's reads and acts on real repositories made in a temp
//! folder, with a bare repository beside them as `origin`, so fetch, pull and push stay on this
//! machine. Each test's repository sets its own identity and turns signing off, whatever the
//! user's global settings say.

use std::fs;
use std::path::Path;
use std::process::Command;

use hive_core::git::{GitAct, Repo};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A repository on `main` with its identity set and signing off; `commit` makes a first commit.
fn repo(dir: &Path, commit: bool) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Hive Test"]);
    git(dir, &["config", "user.email", "hive@test.invalid"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    if commit {
        fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        git(dir, &["add", "a.txt"]);
        git(dir, &["commit", "-q", "-m", "first"]);
    }
}

/// The repository holding `dir`, with Claude's data folder beside it in `tmp`.
fn open(dir: &Path, tmp: &Path) -> Repo {
    // A folder beside the repositories, never above them: one inside it is refused (finding 3).
    let data = tmp.join("claude-data-elsewhere");
    fs::create_dir_all(&data).unwrap();
    Repo::holding(dir, &data).unwrap().expect("a repository")
}

#[test]
fn a_folder_outside_any_repository_has_none_and_one_holding_claudes_data_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    let data = tmp.path().join("elsewhere");
    fs::create_dir_all(&data).unwrap();
    assert!(Repo::holding(&plain, &data).unwrap().is_none());
    // A repository whose folder holds the Claude data directory (a home folder's).
    let home = tmp.path().join("home");
    repo(&home, false);
    let claude = home.join("claude-data");
    fs::create_dir_all(&claude).unwrap();
    let refused = Repo::holding(&home, &claude).unwrap_err();
    assert!(refused.contains("Claude's data folder"), "{refused}");
}

#[test]
fn stage_unstage_commit_and_read_it_back() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("r");
    repo(&dir, true);
    let r = open(&dir, tmp.path());
    fs::write(dir.join("a.txt"), "one\nTWO\nthree\n").unwrap();
    fs::write(dir.join("new file.txt"), "fresh\n").unwrap();
    let s = r.status().unwrap();
    assert_eq!(s.branch.as_deref(), Some("main"));
    let changed: Vec<(String, String, Option<u32>, Option<u32>)> = s
        .changed
        .iter()
        .map(|f| (f.kind.clone(), f.path.clone(), f.added, f.removed))
        .collect();
    assert_eq!(
        changed,
        [
            ("M".into(), "a.txt".into(), Some(2), Some(1)),
            ("?".into(), "new file.txt".into(), None, None)
        ]
    );
    assert!(s.staged.is_empty());
    // A file's diff, and an untracked one whole.
    let d = r.diff("a.txt", None, false, false).unwrap();
    assert!(d.lines.iter().any(|l| l.kind == "del" && l.text == "two"));
    assert!(d.lines.iter().any(|l| l.kind == "add" && l.text == "TWO"));
    let fresh = r.diff("new file.txt", None, false, true).unwrap();
    assert!(
        fresh
            .lines
            .iter()
            .any(|l| l.kind == "add" && l.text == "fresh")
    );
    // Stage one, then unstage it again.
    r.act(&GitAct::Stage {
        paths: vec!["a.txt".into()],
    })
    .unwrap();
    assert_eq!(r.status().unwrap().staged.len(), 1);
    assert!(
        r.diff("a.txt", None, true, false)
            .unwrap()
            .lines
            .iter()
            .any(|l| l.text == "TWO")
    );
    r.act(&GitAct::Unstage {
        paths: vec!["a.txt".into()],
    })
    .unwrap();
    assert!(r.status().unwrap().staged.is_empty());
    // Commit takes only what is staged: with nothing staged, git refuses.
    assert!(
        r.act(&GitAct::Commit {
            message: "nothing".into()
        })
        .is_err()
    );
    assert!(
        r.act(&GitAct::Commit {
            message: "  ".into()
        })
        .is_err()
    );
    r.act(&GitAct::StageAll).unwrap();
    assert_eq!(r.status().unwrap().staged.len(), 2);
    r.act(&GitAct::Commit {
        message: "second\n\nWith a body.".into(),
    })
    .unwrap();
    let s = r.status().unwrap();
    assert!(s.staged.is_empty() && s.changed.is_empty());
    // The history, and a commit opened.
    let log = r.log().unwrap();
    assert_eq!(
        log.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(),
        ["second", "first"]
    );
    let detail = r.commit_detail(&log[0].sha).unwrap();
    assert_eq!(detail.message, "second\n\nWith a body.");
    let files: Vec<(String, String)> = detail
        .files
        .iter()
        .map(|f| (f.kind.clone(), f.path.clone()))
        .collect();
    assert_eq!(
        files,
        [
            ("M".into(), "a.txt".into()),
            ("A".into(), "new file.txt".into())
        ]
    );
    assert_eq!(
        (detail.files[0].added, detail.files[0].removed),
        (Some(2), Some(1))
    );
    assert!(
        r.commit_diff(&log[0].sha, "a.txt")
            .unwrap()
            .lines
            .iter()
            .any(|l| l.text == "three")
    );
    assert!(r.commit_detail("--all").is_err());
}

#[test]
fn before_the_first_commit_staging_and_unstaging_work_and_the_history_is_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("r");
    repo(&dir, false);
    let r = open(&dir, tmp.path());
    fs::write(dir.join("b.txt"), "b\n").unwrap();
    assert!(r.log().unwrap().is_empty());
    r.act(&GitAct::StageAll).unwrap();
    assert_eq!(r.status().unwrap().staged.len(), 1);
    r.act(&GitAct::UnstageAll).unwrap();
    let s = r.status().unwrap();
    assert!(s.staged.is_empty(), "{s:?}");
    assert_eq!(s.changed.len(), 1);
    assert_eq!(s.head, None);
}

#[test]
fn branches_switch_and_make() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("r");
    repo(&dir, true);
    let r = open(&dir, tmp.path());
    r.act(&GitAct::CreateBranch {
        name: "feature/x".into(),
    })
    .unwrap();
    assert_eq!(r.status().unwrap().branch.as_deref(), Some("feature/x"));
    let names: Vec<String> = r.branches().unwrap().into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["feature/x", "main"]);
    r.act(&GitAct::Switch {
        branch: "main".into(),
    })
    .unwrap();
    assert_eq!(r.status().unwrap().branch.as_deref(), Some("main"));
    for bad in ["-b", "a..b", "with space", ""] {
        assert!(
            r.act(&GitAct::CreateBranch { name: bad.into() }).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn push_makes_the_upstream_fetch_counts_and_pull_fast_forwards_only() {
    let tmp = tempfile::tempdir().unwrap();
    let origin = tmp.path().join("origin.git");
    fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let mine = tmp.path().join("mine");
    repo(&mine, true);
    git(
        &mine,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    let r = open(&mine, tmp.path());
    assert_eq!(r.status().unwrap().upstream, None);
    // No upstream yet: Push makes it on origin and tracks it.
    r.act(&GitAct::Push).unwrap();
    assert_eq!(r.status().unwrap().upstream.as_deref(), Some("origin/main"));
    // Another clone pushes a commit; a fetch here counts it.
    let theirs = tmp.path().join("theirs");
    git(
        tmp.path(),
        &["clone", "-q", origin.to_str().unwrap(), "theirs"],
    );
    git(&theirs, &["config", "user.name", "Other"]);
    git(&theirs, &["config", "user.email", "other@test.invalid"]);
    git(&theirs, &["config", "commit.gpgsign", "false"]);
    fs::write(theirs.join("c.txt"), "c\n").unwrap();
    git(&theirs, &["add", "c.txt"]);
    git(&theirs, &["commit", "-q", "-m", "theirs"]);
    git(&theirs, &["push", "-q"]);
    assert_eq!(r.status().unwrap().behind, 0, "nothing fetched yet");
    r.act(&GitAct::Fetch).unwrap();
    let s = r.status().unwrap();
    assert_eq!((s.ahead, s.behind), (0, 1));
    assert!(s.fetched_ms.is_some());
    r.act(&GitAct::Pull).unwrap();
    assert_eq!(r.status().unwrap().behind, 0);
    // Diverged: a commit here and another there; Pull refuses to merge.
    fs::write(mine.join("d.txt"), "d\n").unwrap();
    r.act(&GitAct::StageAll).unwrap();
    r.act(&GitAct::Commit {
        message: "mine".into(),
    })
    .unwrap();
    fs::write(theirs.join("e.txt"), "e\n").unwrap();
    git(&theirs, &["add", "e.txt"]);
    git(&theirs, &["commit", "-q", "-m", "theirs again"]);
    git(&theirs, &["push", "-q"]);
    r.act(&GitAct::Fetch).unwrap();
    assert_eq!(
        {
            let s = r.status().unwrap();
            (s.ahead, s.behind)
        },
        (1, 1)
    );
    assert!(r.act(&GitAct::Pull).is_err(), "fast-forward only");
    assert_eq!(r.log().unwrap()[0].subject, "mine");
}

/// Tags (decided 2026-11-11): annotated with a message or lightweight, on the commit checked out,
/// listed newest first; one pushed to origin by name; a name git refuses, refused.
#[test]
fn tags_are_made_listed_and_pushed_one_by_one() {
    let tmp = tempfile::tempdir().unwrap();
    let origin = tmp.path().join("origin.git");
    fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let mine = tmp.path().join("mine");
    repo(&mine, true);
    git(
        &mine,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    let r = open(&mine, tmp.path());
    r.act(&GitAct::Push).unwrap();
    r.act(&GitAct::Tag {
        name: "v0.1.0".into(),
        message: Some("First release\n\nNotes.".into()),
    })
    .unwrap();
    r.act(&GitAct::Tag {
        name: "light".into(),
        message: None,
    })
    .unwrap();
    let tags = r.tags().unwrap();
    let head = r.status().unwrap().head.unwrap();
    let mut seen: Vec<(String, bool, String)> = tags
        .iter()
        .map(|t| (t.name.clone(), t.annotated, t.subject.clone()))
        .collect();
    seen.sort();
    assert_eq!(
        seen,
        [
            ("light".into(), false, "first".into()),
            ("v0.1.0".into(), true, "First release".into())
        ]
    );
    assert!(
        tags.iter()
            .all(|t| head.starts_with(&t.commit) || t.commit.starts_with(&head)),
        "{tags:?}"
    );
    assert!(
        r.act(&GitAct::Tag {
            name: "v0.1.1".into(),
            message: Some("  ".into())
        })
        .is_err()
    );
    for bad in ["-x", "a..b", "with space", ""] {
        assert!(
            r.act(&GitAct::Tag {
                name: bad.into(),
                message: None
            })
            .is_err(),
            "{bad}"
        );
    }
    // Push sends no tags; Push tag sends that one only.
    let on_origin = || {
        let out = Command::new("git")
            .current_dir(&origin)
            .args(["tag", "--list"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert!(on_origin().is_empty());
    r.act(&GitAct::PushTag {
        name: "v0.1.0".into(),
    })
    .unwrap();
    assert_eq!(on_origin(), ["v0.1.0"]);
}

/// 7b.25 review finding 3: a repository inside the Claude data directory (a plugin's clone, a
/// skill's own repository) is refused as one holding it is.
#[test]
fn a_repository_inside_claudes_data_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("claude-data");
    let plugin = data.join("plugins").join("marketplace");
    repo(&plugin, true);
    let refused = Repo::holding(&plugin, &data).unwrap_err();
    assert!(refused.contains("Claude's data folder"), "{refused}");
}

/// Re-review RR6: Push on a branch whose upstream was pruned keeps the remote it tracks, never
/// moving it to origin.
#[test]
fn push_keeps_a_pruned_upstreams_remote() {
    let tmp = tempfile::tempdir().unwrap();
    let fork = tmp.path().join("fork.git");
    fs::create_dir_all(&fork).unwrap();
    git(&fork, &["init", "-q", "--bare", "-b", "main"]);
    let origin = tmp.path().join("origin.git");
    fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let mine = tmp.path().join("mine");
    repo(&mine, true);
    git(
        &mine,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&mine, &["remote", "add", "fork", fork.to_str().unwrap()]);
    git(&mine, &["push", "-q", "-u", "fork", "main"]);
    git(&fork, &["branch", "-D", "main"]);
    git(&mine, &["fetch", "-q", "--prune", "fork"]);
    let r = open(&mine, tmp.path());
    let _ = r.act(&GitAct::Push);
    let out = Command::new("git")
        .current_dir(&mine)
        .args(["config", "--get", "branch.main.remote"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "fork");
}

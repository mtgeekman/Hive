//! Phase 7b.50 (pillar 1's amendment of 2026-12-22): the git pane's worktrees, on real
//! repositories in a temp folder. What git deletes without a word is what most of this pins.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hive_core::git::{GitAct, GitWorktree, Repo};

fn git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct Set {
    tmp: tempfile::TempDir,
    repo: Repo,
}

/// A repository `r` on `main` ignoring `out/` and `.env`, with a worktree `w` on `side`.
fn set() -> Set {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("r");
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Hive Test"),
        ("user.email", "hive@test.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        git(&dir, &["config", key, value]);
    }
    fs::write(dir.join(".gitignore"), "out/\n.env\n").unwrap();
    fs::write(dir.join("a.txt"), "one\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "first"]);
    git(&dir, &["worktree", "add", "-q", "../w", "-b", "side"]);
    let data = tmp.path().join("claude-data");
    fs::create_dir_all(&data).unwrap();
    let repo = Repo::holding(&dir, &data).unwrap().unwrap();
    Set { tmp, repo }
}

impl Set {
    fn at(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    /// The worktree whose folder is `name`, as git lists it.
    fn tree(&self, name: &str) -> GitWorktree {
        self.repo
            .worktrees()
            .unwrap()
            .into_iter()
            .find(|t| t.path.ends_with(&format!("/{name}")))
            .unwrap()
    }

    fn remove(&self, name: &str, ignored: &[&str]) -> Result<String, String> {
        self.repo.act(&GitAct::RemoveWorktree {
            path: self.tree(name).path,
            ignored: ignored.iter().map(|s| (*s).to_owned()).collect(),
        })
    }
}

#[test]
fn the_list_says_each_ones_branch_changes_and_which_is_the_projects() {
    let s = set();
    fs::write(s.at("w/a.txt"), "two\n").unwrap();
    fs::write(s.at("w/new.txt"), "x\n").unwrap();
    // A user's setting that hides untracked files hides none here.
    git(&s.at("r"), &["config", "status.showUntrackedFiles", "no"]);
    let all = s.repo.worktrees().unwrap();
    assert_eq!(all.len(), 2);
    assert!(
        all[0].main && all[0].here && all[0].changes == Some(0),
        "{all:?}"
    );
    assert!(!all[1].main && !all[1].here && !all[1].missing, "{all:?}");
    assert_eq!(all[1].branch.as_deref(), Some("side"));
    assert_eq!(all[1].changes, Some(2));
    // The branch menu knows which branch is open elsewhere, and the one here is not.
    let branches = s.repo.branches().unwrap();
    assert_eq!(branches[0].name, "main");
    assert_eq!(branches[0].worktree, None);
    assert_eq!(branches[1].worktree.as_deref(), Some(all[1].path.as_str()));
}

#[test]
fn another_worktree_stages_and_commits_there_and_nothing_else() {
    let s = set();
    fs::write(s.at("w/a.txt"), "two\n").unwrap();
    let w = s.repo.worktree(&s.tree("w").path).unwrap();
    assert_eq!(w.status().unwrap().branch.as_deref(), Some("side"));
    w.act(&GitAct::StageAll).unwrap();
    w.act(&GitAct::UnstageAll).unwrap();
    w.act(&GitAct::Stage {
        paths: vec!["a.txt".into()],
    })
    .unwrap();
    w.act(&GitAct::Commit {
        message: "there".into(),
    })
    .unwrap();
    assert_eq!(w.log().unwrap()[0].subject, "there");
    assert_eq!(s.repo.log().unwrap()[0].subject, "first");
    let name = || "x".to_owned();
    for act in [
        GitAct::Switch { branch: name() },
        GitAct::CreateBranch { name: name() },
        GitAct::Fetch,
        GitAct::Pull,
        GitAct::Push,
        GitAct::Tag {
            name: name(),
            message: None,
        },
        GitAct::PushTag { name: name() },
        GitAct::PruneWorktrees,
        GitAct::RemoveWorktree {
            path: s.tree("w").path,
            ignored: vec![],
        },
    ] {
        let why = w.act(&act).unwrap_err();
        assert!(why.contains("only stages"), "{act:?}: {why}");
    }
}

#[test]
fn only_a_worktree_git_lists_opens_and_never_one_with_claudes_data() {
    let s = set();
    let other = s.at("other");
    fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q"]);
    let why = s.repo.worktree(&other.to_string_lossy()).unwrap_err();
    assert!(why.contains("not a worktree"), "{why}");
    // The Claude data directory inside a worktree closes it, for reading and removing.
    let data = s.at("w/out/claude");
    fs::create_dir_all(&data).unwrap();
    let repo = Repo::holding(&s.at("r"), &data).unwrap().unwrap();
    let path = s.tree("w").path;
    assert!(
        repo.worktree(&path)
            .unwrap_err()
            .contains("Claude's data folder")
    );
    let remove = GitAct::RemoveWorktree {
        path,
        ignored: vec!["out/".into()],
    };
    assert!(
        repo.act(&remove)
            .unwrap_err()
            .contains("Claude's data folder")
    );
    assert!(data.exists());
    assert_eq!(repo.worktrees().unwrap()[1].changes, None);
}

#[test]
fn a_folder_that_lost_its_git_file_is_not_the_repository_above_it() {
    let s = set();
    git(
        &s.at("r"),
        &["worktree", "add", "-q", "out/in", "-b", "inner"],
    );
    let path = s.tree("in").path;
    fs::remove_file(s.at("r/out/in/.git")).unwrap();
    assert!(s.repo.worktree(&path).is_err());
    assert_eq!(s.tree("in").changes, None);
}

/// git still lists the entry, since the folder has a `.git`.
#[test]
fn a_folder_that_now_holds_another_repository_is_not_acted_on() {
    let s = set();
    fs::remove_file(s.at("w/.git")).unwrap();
    git(&s.at("w"), &["init", "-q"]);
    let tree = s.tree("w");
    assert!(!tree.missing && tree.changes.is_none(), "{tree:?}");
    let why = s.repo.worktree(&tree.path).unwrap_err();
    assert!(why.contains("any more"), "{why}");
    assert!(s.remove("w", &[]).is_err());
    assert!(s.at("w/a.txt").exists());
}

#[test]
fn removing_a_clean_one_lists_what_goes_and_keeps_the_branch() {
    let s = set();
    fs::write(s.at("w/.env"), "secret\n").unwrap();
    fs::create_dir_all(s.at("w/out")).unwrap();
    fs::write(s.at("w/out/o.bin"), "o\n").unwrap();
    let path = s.tree("w").path;
    let asked = s.repo.removal(&path).unwrap();
    assert_eq!(asked.ignored, [".env", "out/"]);
    // Something ignored that the user's list did not name stops it.
    let why = s.remove("w", &["out/"]).unwrap_err();
    assert!(why.contains(".env"), "{why}");
    assert!(s.at("w/.env").exists());
    let said = s.remove("w", &[".env", "out/"]).unwrap();
    assert!(said.contains("side is kept"), "{said}");
    assert!(!s.at("w").exists());
    assert_eq!(s.repo.worktrees().unwrap().len(), 1);
    assert_eq!(s.repo.branches().unwrap().len(), 2);
}

#[test]
fn one_with_changes_locked_the_main_one_and_the_projects_own_stay() {
    let s = set();
    let refused = |s: &Set, name: &str, word: &str| {
        let why = s.remove(name, &[]).unwrap_err();
        assert!(why.contains(word), "{name}: {why}");
        assert!(s.at(name).join("a.txt").exists());
    };
    refused(&s, "r", "main worktree");
    git(&s.at("r"), &["config", "status.showUntrackedFiles", "no"]);
    fs::write(s.at("w/new.txt"), "x\n").unwrap();
    refused(&s, "w", "1 uncommitted change");
    fs::remove_file(s.at("w/new.txt")).unwrap();
    git(&s.at("r"), &["worktree", "lock", "../w"]);
    refused(&s, "w", "locked");
    git(&s.at("r"), &["worktree", "unlock", "../w"]);
    // Opened from the worktree itself, as a project whose folder it is.
    let from = Repo::holding(&s.at("w"), &s.at("claude-data"))
        .unwrap()
        .unwrap();
    let why = from.removal(&s.tree("w").path).unwrap_err();
    assert!(why.contains("own folder"), "{why}");
}

/// git removes the outer one without a word, the inner's uncommitted work with it.
#[test]
fn one_holding_another_worktree_in_an_ignored_folder_stays() {
    let s = set();
    git(
        &s.at("w"),
        &["worktree", "add", "-q", "out/in", "-b", "inner"],
    );
    fs::write(s.at("w/out/in/wip.txt"), "wip\n").unwrap();
    let why = s.remove("w", &["out/"]).unwrap_err();
    assert!(why.contains("inside this one"), "{why}");
    assert!(s.at("w/out/in/wip.txt").exists());
}

#[test]
fn a_detached_one_goes_only_when_a_branch_or_tag_holds_its_commits() {
    let s = set();
    git(&s.at("w"), &["checkout", "-q", "--detach"]);
    s.repo.removal(&s.tree("w").path).unwrap();
    git(
        &s.at("w"),
        &["commit", "-q", "--allow-empty", "-m", "loose"],
    );
    let why = s.remove("w", &[]).unwrap_err();
    assert!(why.contains("on no branch"), "{why}");
    git(&s.at("w"), &["tag", "kept"]);
    let said = s.remove("w", &[]).unwrap();
    assert!(!said.contains("branch"), "{said}");
}

#[test]
fn clearing_takes_only_the_entries_whose_folder_is_gone() {
    let s = set();
    git(
        &s.at("r"),
        &["worktree", "add", "-q", "../gone", "-b", "gone"],
    );
    fs::remove_dir_all(s.at("gone")).unwrap();
    let gone = s.tree("gone");
    assert!(gone.missing && gone.changes.is_none());
    assert!(s.repo.worktree(&gone.path).unwrap_err().contains("gone"));
    s.repo.act(&GitAct::PruneWorktrees).unwrap();
    let left = s.repo.worktrees().unwrap();
    assert_eq!(left.len(), 2);
    assert!(s.at("w/a.txt").exists());
    assert_eq!(s.repo.branches().unwrap().len(), 3);
}

/// A linked folder (`node_modules`, say) is let go of, not emptied: a junction on Windows, which
/// takes no right to make, a symbolic link elsewhere.
#[test]
fn a_link_in_it_keeps_what_it_points_to() {
    let s = set();
    let real = s.at("real");
    fs::create_dir_all(&real).unwrap();
    fs::write(real.join("keep.txt"), "k\n").unwrap();
    fs::write(s.at("r/.git/info/exclude"), "linked\n").unwrap();
    let link = s.at("w").join("linked");
    let junction = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(&real)
        .output();
    if !junction.is_ok_and(|o| o.status.success()) {
        let made = Command::new("ln").arg("-s").arg(&real).arg(&link).status();
        assert!(made.unwrap().success());
    }
    let asked = s.repo.removal(&s.tree("w").path).unwrap();
    assert_eq!(asked.ignored.len(), 1, "{asked:?}");
    let seen: Vec<&str> = asked.ignored.iter().map(String::as_str).collect();
    let said = s.remove("w", &seen).unwrap();
    assert!(real.join("keep.txt").exists());
    assert_eq!(said.contains("still there"), s.at("w").exists(), "{said}");
}

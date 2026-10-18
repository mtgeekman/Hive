//! The session index over a temporary Claude data directory.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::index::{Index, TitleFrom};
use serde_json::{Value, json};

fn line(value: Value) -> String {
    let mut text = serde_json::to_string(&value).unwrap();
    text.push('\n');
    text
}

fn queue() -> String {
    line(json!({"type": "queue-operation", "operation": "enqueue", "sessionId": "s"}))
}

fn user(uuid: &str, cwd: &str, content: Value) -> String {
    line(
        json!({"type": "user", "uuid": uuid, "parentUuid": null, "isSidechain": false,
                "cwd": cwd, "timestamp": format!("2026-10-18T10:00:00.000Z#{uuid}"),
                "message": {"role": "user", "content": content}}),
    )
}

fn meta(kind: &str, field: &str, value: &str) -> String {
    line(json!({"type": kind, field: value, "sessionId": "s"}))
}

struct Root {
    _tmp: tempfile::TempDir,
    root: ClaudeRoot,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = ClaudeRoot::at(tmp.path());
        fs::create_dir_all(root.projects()).unwrap();
        Self { _tmp: tmp, root }
    }

    fn session(&self, folder: &str, id: &str, text: &str) -> PathBuf {
        let dir = self.root.projects().join(folder);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{id}.jsonl"));
        fs::write(&path, text).unwrap();
        path
    }

    fn scan(&self) -> Index {
        let index = Index::scan(&self.root);
        assert!(index.problems.is_empty(), "{:?}", index.problems);
        index
    }
}

fn set_mtime(path: &Path, secs_ago: u64) {
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[test]
fn projects_and_sessions_come_from_the_listing() {
    let r = Root::new();
    let a = r.session(
        "E--a",
        "s1",
        &format!("{}{}", queue(), user("u1", "E:\\a", json!("hello"))),
    );
    r.session("E--a", "s2", &user("u2", "E:\\a", json!("second")));
    r.session("E--b", "s3", &user("u3", "E:\\b", json!("other")));
    fs::create_dir_all(r.root.projects().join("E--notes-only/memory")).unwrap();
    fs::write(
        r.root.projects().join("E--notes-only/memory/MEMORY.md"),
        "x",
    )
    .unwrap();
    let sub = r.root.projects().join("E--a/s1/subagents");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("agent-x.jsonl"), user("u9", "E:\\a", json!("sub"))).unwrap();
    fs::write(r.root.projects().join("E--a/notes.txt"), "x").unwrap();
    set_mtime(&a, 100);
    let index = r.scan();
    let folders: Vec<&str> = index.projects.iter().map(|p| p.folder.as_str()).collect();
    assert_eq!(
        folders,
        ["E--a", "E--b"],
        "a folder with no session is not a project"
    );
    let ids: Vec<&str> = index.projects[0]
        .sessions
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        ids,
        ["s2", "s1"],
        "newest first; subagent transcripts are not sessions"
    );
    let s1 = &index.projects[0].sessions[1];
    assert_eq!(s1.cwd.as_deref(), Some("E:\\a"));
    assert_eq!(s1.started.as_deref(), Some("2026-10-18T10:00:00.000Z#u1"));
    assert_eq!(s1.size, fs::metadata(&a).unwrap().len());
    assert_eq!(index.projects[0].path.as_deref(), Some("E:\\a"));
    assert_eq!(index.projects[0].key(), "E:\\a");
}

#[test]
fn the_project_path_is_a_cwd_that_encodes_to_the_folder() {
    let r = Root::new();
    let newest = r.session("E--a-b", "s1", &user("u1", "E:\\a-b\\sub", json!("moved")));
    let older = r.session("E--a-b", "s2", &user("u2", "E:\\a-b", json!("home")));
    set_mtime(&older, 100);
    set_mtime(&newest, 10);
    let index = r.scan();
    assert_eq!(index.projects[0].path.as_deref(), Some("E:\\a-b"));
    let r = Root::new();
    r.session(
        "E--x",
        "s1",
        &user("u1", "D:\\elsewhere", json!("no match")),
    );
    let index = r.scan();
    assert_eq!(
        index.projects[0].path.as_deref(),
        Some("D:\\elsewhere"),
        "else the newest session's"
    );
    assert_eq!(
        index.projects[0].key(),
        "E--x",
        "a path that does not encode to the folder could be another project's: key by folder"
    );
}

#[test]
fn titles_follow_their_precedence() {
    let r = Root::new();
    let prompt = user("u1", "E:\\a", json!("the first prompt"));
    r.session(
        "E--a",
        "custom",
        &format!(
            "{prompt}{}{}",
            meta("custom-title", "customTitle", "Old"),
            meta("custom-title", "customTitle", "New")
        ),
    );
    let sidecar = r.session("E--a", "sidecar", &prompt);
    fs::create_dir_all(sidecar.with_extension("")).unwrap();
    fs::write(
        sidecar.with_extension("").join("custom-title.json"),
        r#"{"customTitle":"From sidecar"}"#,
    )
    .unwrap();
    r.session(
        "E--a",
        "ai",
        &format!("{prompt}{}", meta("ai-title", "aiTitle", "From AI")),
    );
    r.session("E--a", "prompt", &prompt);
    r.session("E--a", "none", &queue());
    let index = r.scan();
    let title = |id: &str| {
        let s = index.projects[0]
            .sessions
            .iter()
            .find(|s| s.id == id)
            .unwrap();
        (s.title.clone(), s.title_from)
    };
    assert_eq!(
        title("custom"),
        (Some("New".into()), TitleFrom::CustomTitle)
    );
    assert_eq!(
        title("sidecar"),
        (Some("From sidecar".into()), TitleFrom::Sidecar)
    );
    assert_eq!(title("ai"), (Some("From AI".into()), TitleFrom::AiTitle));
    assert_eq!(
        title("prompt"),
        (Some("the first prompt".into()), TitleFrom::FirstPrompt)
    );
    assert_eq!(title("none"), (None, TitleFrom::None));
}

#[test]
fn the_first_prompt_skips_injected_and_command_lines() {
    let r = Root::new();
    let text = format!(
        "{}{}{}",
        line(
            json!({"type": "user", "uuid": "m", "parentUuid": null, "isMeta": true, "cwd": "E:\\a",
                    "message": {"role": "user", "content": "injected"}})
        ),
        user("c", "E:\\a", json!("<command-name>/model</command-name>")),
        user(
            "p",
            "E:\\a",
            json!([{"type": "text", "text": "typed\nby hand"}])
        ),
    );
    r.session("E--a", "s", &text);
    assert_eq!(
        r.scan().projects[0].sessions[0].title.as_deref(),
        Some("typed by hand")
    );
}

#[test]
fn the_last_prompt_and_title_come_from_the_end_of_a_long_session() {
    let r = Root::new();
    let mut text = user("u0", "E:\\a", json!("start"));
    text += &meta("custom-title", "customTitle", "Too early");
    for i in 0..400 {
        text += &user(&format!("u{}", i + 1), "E:\\a", json!("x".repeat(400)));
    }
    text += &meta("last-prompt", "lastPrompt", "the last thing asked");
    text += &meta("custom-title", "customTitle", "Late title");
    text += "{\"type\":\"custom-title\",\"customTitle\":\"half writ";
    r.session("E--a", "s", &text);
    let s = &r.scan().projects[0].sessions[0];
    assert_eq!(s.last_prompt.as_deref(), Some("the last thing asked"));
    assert_eq!(
        s.title.as_deref(),
        Some("Late title"),
        "an unterminated last line is not read"
    );
}

#[test]
fn a_late_working_directory_is_still_found() {
    let r = Root::new();
    let big = line(
        json!({"type": "queue-operation", "operation": "enqueue", "content": "q".repeat(40_000)}),
    );
    r.session(
        "E--a",
        "s",
        &format!("{big}{big}{}", user("u1", "E:\\a", json!("late"))),
    );
    let s = &r.scan().projects[0].sessions[0];
    assert_eq!(s.cwd.as_deref(), Some("E:\\a"));
    assert_eq!(s.title.as_deref(), Some("late"));
}

#[test]
fn a_rescan_reads_only_changed_sessions() {
    let r = Root::new();
    let a = r.session("E--a", "s1", &user("u1", "E:\\a", json!("one")));
    r.session("E--a", "s2", &user("u2", "E:\\a", json!("two")));
    let first = r.scan();
    let again = Index::rescan(&r.root, &first);
    assert_eq!(again.reread, 0);
    assert_eq!(again.index, first);
    fs::write(
        &a,
        format!(
            "{}{}",
            user("u1", "E:\\a", json!("one")),
            meta("custom-title", "customTitle", "Named")
        ),
    )
    .unwrap();
    r.session("E--c", "s3", &user("u3", "E:\\c", json!("new project")));
    let third = Index::rescan(&r.root, &again.index);
    assert_eq!(third.reread, 2, "the grown session and the new one");
    assert_eq!(third.index.projects.len(), 2);
    let s1 = third.index.projects[0]
        .sessions
        .iter()
        .find(|s| s.id == "s1")
        .unwrap();
    assert_eq!(s1.title.as_deref(), Some("Named"));
}

#[test]
fn a_missing_projects_folder_is_a_problem_not_a_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let index = Index::scan(&ClaudeRoot::at(tmp.path().join("nowhere")));
    assert!(index.projects.is_empty());
    assert_eq!(index.problems.len(), 1);
}

#[test]
fn the_recorded_fixtures_index() {
    let r = Root::new();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cli-2.1.296/transcripts");
    for probe in fs::read_dir(&fixtures).unwrap() {
        for file in fs::read_dir(probe.unwrap().path()).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|e| e == "jsonl") {
                let id = path.file_stem().unwrap().to_string_lossy().into_owned();
                r.session(
                    "E--Development-Hive-sandbox",
                    &id,
                    &fs::read_to_string(&path).unwrap(),
                );
            }
        }
    }
    let index = r.scan();
    assert_eq!(index.projects.len(), 1);
    let project = &index.projects[0];
    assert_eq!(
        project.path.as_deref(),
        Some("E:\\Development\\Hive-sandbox")
    );
    assert!(project.sessions.len() >= 15);
    for s in &project.sessions {
        assert_eq!(
            s.cwd.as_deref(),
            Some("E:\\Development\\Hive-sandbox"),
            "{}",
            s.id
        );
        assert!(s.title.is_some(), "{}", s.id);
    }
}

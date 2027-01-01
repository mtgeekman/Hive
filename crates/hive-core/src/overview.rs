//! The Hive view's model: one tile per shown project with what its tile, hover card, session
//! list and the search need; the regions; the hidden list; the header's live count; and the
//! CLI's version and login for the banners. Built from the index, the layout and live status,
//! and sent whole whenever it changes (about 60 projects and 300 session summaries).

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};

use hive_protocol::auth::Login;
use hive_protocol::{Support, TESTED};
use serde::Serialize;
use ts_rs::TS;

use crate::chat::ChatFolders;
use crate::index::{Index, Project};
use crate::layout::{Cell, LayoutStore, Region};
use crate::live::Live;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// Grows with every overview the window's state builds, so the UI can drop one that arrives
    /// after a newer one (command answers and tick events travel separately); 0 from [`build`].
    pub revision: u64,
    /// Shown projects, most recently active first.
    pub tiles: Vec<Tile>,
    pub regions: Vec<Region>,
    /// Hidden projects that still exist, most recently active first.
    pub hidden: Vec<HiddenProject>,
    /// The shown projects pinned to the top of the chat's rail, by key, in the order pinned or
    /// moved, and since item 197 the groups pinned there, by id.
    pub pinned: Vec<String>,
    /// The groups the user made in the rail (item 197); the regions show there as groups too.
    pub groups: Vec<crate::layout::RailGroup>,
    /// The groups folded in the rail, by id, a region's included.
    pub folded: Vec<String>,
    pub live: LiveCount,
    /// Chat sessions (7b.40): the chat folders' sessions, which no tile, region or Focus set shows.
    pub chat: Chat,
    /// What the user should know about the layout file (moved aside, newer, or not saved) or,
    /// failing that, about how the settings or notes file loaded. The user can dismiss it for
    /// the run (`State::dismiss_notice`).
    pub layout_notice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Tile {
    /// [`Project::key`]: what the layout and the commands name the project by.
    pub key: String,
    /// The name the user gave it, else its folder's.
    pub name: String,
    /// The name the user gave it, if any (item 179).
    pub alias: Option<String>,
    /// The project it shows inside as a sub-project (item 178); it then has no tile of its own,
    /// and `cell` is its parent's.
    pub parent: Option<String>,
    pub path: Option<String>,
    pub cell: Cell,
    /// 0 to 359, stable for a key.
    pub hue: u32,
    /// The newest session's modification time.
    pub last_active_ms: u64,
    /// Newest first.
    pub sessions: Vec<SessionSummary>,
    /// Sessions listed by `claude agents --json`, matched by session id or else by `cwd`.
    pub live: u32,
    /// Of those, the busy ones.
    pub busy: u32,
    /// Of those, the ones with no transcript to list: a process run with
    /// `--no-session-persistence`, or one that has not written its first line (item 168). Matched
    /// by `cwd`, so it counts here and has no row in `sessions`.
    pub unsaved: u32,
}

/// Chat sessions (7b.40): where new chats start, and each chat folder's sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    /// The folder new chats start in.
    pub folder: String,
    /// The chat folders the index has sessions in, most recently active first.
    pub folders: Vec<ChatFolder>,
}

/// One chat folder's sessions: a project to the CLI, so what a tile holds of it, but no cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatFolder {
    /// [`Project::key`], which the session commands take as any project's.
    pub key: String,
    pub path: Option<String>,
    pub last_active_ms: u64,
    /// Newest first.
    pub sessions: Vec<SessionSummary>,
    pub live: u32,
    pub busy: u32,
    pub unsaved: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub title: Option<String>,
    pub last_prompt: Option<String>,
    pub modified_ms: u64,
    pub live: SessionLive,
    /// Set for a Codex session (7b.28); a Claude session leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub engine: Option<crate::index::Engine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SessionLive {
    NotLive,
    Idle,
    Busy,
    /// No listing yet, or the last one failed.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HiddenProject {
    pub key: String,
    pub name: String,
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LiveCount {
    /// Live sessions on the machine, each counted once; `None` while live status is unknown.
    pub sessions: Option<u32>,
    pub busy: u32,
    /// Why live status is unknown, once a listing has failed.
    pub unavailable: Option<String>,
}

/// How a move of sessions to the Recycle Bin came out (item 169). It may have gone part of the way,
/// so the overview comes back with what stopped it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionsMoved {
    pub overview: Overview,
    pub problem: Option<String>,
}

/// The CLI's version and login, for the banners.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CliStatus {
    pub version: VersionState,
    pub login: LoginState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VersionState {
    Checking,
    Tested {
        version: String,
    },
    Untested {
        version: String,
        tested: Vec<String>,
    },
    Unavailable {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoginState {
    Checking,
    /// How sessions authenticate, in the CLI's words (`hive_protocol::auth::Account`): the
    /// header's auth chip.
    #[serde(rename_all = "camelCase")]
    LoggedIn {
        method: Option<String>,
        key_source: Option<String>,
        plan: Option<String>,
    },
    LoggedOut,
    Unavailable {
        reason: String,
    },
}

impl Default for CliStatus {
    fn default() -> Self {
        Self {
            version: VersionState::Checking,
            login: LoginState::Checking,
        }
    }
}

impl From<&Support> for VersionState {
    fn from(support: &Support) -> Self {
        match support {
            Support::Tested(v) => Self::Tested {
                version: v.to_string(),
            },
            Support::Untested(v) => Self::Untested {
                version: v.to_string(),
                tested: TESTED.iter().map(ToString::to_string).collect(),
            },
            Support::Unavailable(reason) => Self::Unavailable {
                reason: reason.clone(),
            },
        }
    }
}

impl LoginState {
    /// Whether sessions run on the claude.ai login, by the CLI's own word. A key in the
    /// environment, a login not read yet or one that could not be read is not that.
    pub fn is_subscription(&self) -> bool {
        matches!(
            self,
            Self::LoggedIn { method: Some(method), key_source: None, .. } if method == "claude.ai"
        )
    }
}

impl From<&Login> for LoginState {
    fn from(login: &Login) -> Self {
        match login {
            Login::LoggedIn(account) => Self::LoggedIn {
                method: account.method.clone(),
                key_source: account.key_source.clone(),
                plan: account.plan.clone(),
            },
            Login::LoggedOut => Self::LoggedOut,
            Login::Unavailable(reason) => Self::Unavailable {
                reason: reason.clone(),
            },
        }
    }
}

/// Asks the CLI for its version and its login, both at once.
pub async fn check_cli(program: &OsStr, env: &[(OsString, OsString)]) -> CliStatus {
    let (support, login) = tokio::join!(
        hive_protocol::version::detect(program, env),
        hive_protocol::auth::status(program, env)
    );
    CliStatus {
        version: (&support).into(),
        login: (&login).into(),
    }
}

/// Asks the CLI whether it is logged in (again, after the banner said it was not).
pub async fn check_login(program: &OsStr, env: &[(OsString, OsString)]) -> LoginState {
    (&hive_protocol::auth::status(program, env).await).into()
}

/// Project keys, most recently active first (ties by key): the order the grid's rules take as
/// `present`.
pub fn present(index: &Index) -> Vec<&str> {
    let mut projects: Vec<&Project> = index.projects.iter().collect();
    projects.sort_by(|a, b| {
        last_active(b)
            .cmp(&last_active(a))
            .then(a.key().cmp(b.key()))
    });
    projects.into_iter().map(Project::key).collect()
}

fn last_active(project: &Project) -> u64 {
    let newest = project.sessions.iter().map(|s| s.modified_ms);
    newest.max().unwrap_or(0)
}

/// The tile's label: the project path's last part, or the folder name when there is no path.
pub fn project_name(project: &Project) -> String {
    let last = |text: &str| {
        let mut parts = text.split(['/', '\\']).filter(|p| !p.is_empty());
        parts.next_back().map(str::to_owned)
    };
    project
        .path
        .as_deref()
        .and_then(last)
        .unwrap_or_else(|| project.folder.clone())
}

/// A hue for `key`, the same on every run (FNV-1a, not the std hasher, whose output may change
/// between Rust releases).
pub fn hue(key: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in key.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash % 360
}

/// Builds the model. Projects the layout has not given a cell are left out, so settle the
/// layout first ([`LayoutStore::settle`]).
/// The overview. `agents` are the sessions agent tools started (`Settings::agent_parents`): a
/// project holding only those is not shown (7b.36, the user's choice of 2026-11-25), since each
/// is reached from its parent session's Active agents pane, as an agent run in its parent's own
/// folder is. An agent run in a subfolder had made that folder a project of its own. The chat
/// folders' projects (7b.40) are no tiles: they go to [`Overview::chat`].
pub fn build(
    index: &Index,
    layout: &LayoutStore,
    live: Option<&Live>,
    layout_notice: Option<&str>,
    agents: &HashSet<String>,
    chat: &ChatFolders,
) -> Overview {
    let listing = Listing::new(index, live);
    let by_key: HashMap<&str, &Project> = index.projects.iter().map(|p| (p.key(), p)).collect();
    let mut tiles = Vec::new();
    let mut hidden = Vec::new();
    let mut chat_folders = Vec::new();
    let mut keys = present(index);
    keys.retain(|key| {
        let project = by_key[key];
        if !chat.holds(project) {
            return true;
        }
        let (live, busy, unsaved) = listing.project(key);
        chat_folders.push(ChatFolder {
            key: (*key).to_owned(),
            path: project.path.clone(),
            last_active_ms: last_active(project),
            sessions: summaries(project, &listing),
            live,
            busy,
            unsaved,
        });
        false
    });
    // A project of agents' sessions alone is left out, unless a project shown is inside it: one is
    // drawn only inside its parent, so it would go too (7b.36 review finding 2).
    let agents_only: HashSet<&str> = keys
        .iter()
        .copied()
        .filter(|key| {
            let sessions = &by_key[key].sessions;
            !sessions.is_empty() && sessions.iter().all(|s| agents.contains(&s.id))
        })
        .collect();
    let holding: HashSet<&str> = keys
        .iter()
        .filter(|key| !agents_only.contains(*key) && !layout.is_hidden(key))
        .filter_map(|key| layout.parent_of(key, &keys))
        .collect();
    for &key in &keys {
        let project = by_key[key];
        if layout.is_hidden(key) {
            hidden.push(HiddenProject {
                key: key.to_owned(),
                name: layout
                    .alias(key)
                    .map_or_else(|| project_name(project), str::to_owned),
                path: project.path.clone(),
            });
            continue;
        }
        let parent = layout.parent_of(key, &keys);
        let placed = parent.unwrap_or(key);
        let Some(cell) = layout.layout().projects.get(placed).and_then(|p| p.cell) else {
            continue;
        };
        if agents_only.contains(key) && !holding.contains(key) {
            continue;
        }
        let sessions = summaries(project, &listing);
        let (live, busy, unsaved) = listing.project(key);
        let alias = layout.alias(key).map(str::to_owned);
        tiles.push(Tile {
            key: key.to_owned(),
            name: alias.clone().unwrap_or_else(|| project_name(project)),
            alias,
            parent: parent.map(str::to_owned),
            path: project.path.clone(),
            cell,
            hue: hue(key),
            last_active_ms: last_active(project),
            sessions,
            live,
            busy,
            unsaved,
        });
    }
    let shown: HashSet<&str> = tiles.iter().map(|t| t.key.as_str()).collect();
    let pinned = layout
        .pinned()
        .iter()
        .filter(|key| shown.contains(key.as_str()) || layout.is_group(key));
    Overview {
        revision: 0,
        regions: layout.regions().to_vec(),
        pinned: pinned.cloned().collect(),
        groups: layout.groups().to_vec(),
        folded: layout.folded().iter().cloned().collect(),
        tiles,
        hidden,
        live: listing.count,
        chat: Chat {
            folder: chat.current().to_owned(),
            folders: chat_folders,
        },
        layout_notice: layout_notice.map(str::to_owned),
    }
}

/// A project's sessions as its tile or chat folder lists them, newest first.
fn summaries(project: &Project, listing: &Listing) -> Vec<SessionSummary> {
    let mut sessions: Vec<SessionSummary> = project
        .sessions
        .iter()
        .map(|s| SessionSummary {
            id: s.id.clone(),
            title: s.title.clone(),
            last_prompt: s.last_prompt.clone(),
            modified_ms: s.modified_ms,
            // Claude's listing never names a Codex thread (7b.28 review), nor an Antigravity
            // session, whose agy keeps no listing (7b.38 review finding 7).
            live: if s.engine != crate::index::Engine::Claude {
                SessionLive::NotLive
            } else {
                listing.state(&s.id)
            },
            engine: (s.engine != crate::index::Engine::Claude).then_some(s.engine),
        })
        .collect();
    sessions.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then(a.id.cmp(&b.id)));
    sessions
}

/// Live sessions, by session id, with the project each belongs to.
struct Listing {
    /// `None` while live status is unknown.
    sessions: Option<HashMap<String, Listed>>,
    count: LiveCount,
}

struct Listed {
    busy: bool,
    project: Option<String>,
    /// The index holds its transcript.
    saved: bool,
}

impl Listing {
    fn new(index: &Index, live: Option<&Live>) -> Self {
        let agents = match live {
            None => {
                return Self {
                    sessions: None,
                    count: LiveCount {
                        sessions: None,
                        busy: 0,
                        unavailable: None,
                    },
                };
            }
            Some(Live::Unavailable(why) | Live::Guessed { why, .. }) => {
                return Self {
                    sessions: None,
                    count: LiveCount {
                        sessions: None,
                        busy: 0,
                        unavailable: Some(why.clone()),
                    },
                };
            }
            Some(Live::Listed(agents)) => agents,
        };
        let by_session: HashMap<&str, &str> = index
            .projects
            .iter()
            .flat_map(|p| p.sessions.iter().map(move |s| (s.id.as_str(), p.key())))
            .collect();
        let by_cwd: HashMap<String, &str> = index
            .projects
            .iter()
            .filter_map(|p| Some((same_path(p.path.as_deref()?), p.key())))
            .collect();
        let mut sessions: HashMap<String, Listed> = HashMap::new();
        for agent in agents {
            let saved = by_session.get(agent.session_id.as_str()).copied();
            let project = saved.or_else(|| by_cwd.get(&same_path(agent.cwd.as_deref()?)).copied());
            let entry = sessions
                .entry(agent.session_id.clone())
                .or_insert_with(|| Listed {
                    busy: false,
                    project: project.map(str::to_owned),
                    saved: saved.is_some(),
                });
            entry.busy |= agent.status == "busy";
        }
        let busy = sessions.values().filter(|s| s.busy).count() as u32;
        Self {
            count: LiveCount {
                sessions: Some(sessions.len() as u32),
                busy,
                unavailable: None,
            },
            sessions: Some(sessions),
        }
    }

    fn state(&self, session: &str) -> SessionLive {
        match &self.sessions {
            None => SessionLive::Unknown,
            Some(sessions) => match sessions.get(session) {
                None => SessionLive::NotLive,
                Some(s) if s.busy => SessionLive::Busy,
                Some(_) => SessionLive::Idle,
            },
        }
    }

    /// Live and busy sessions in project `key`.
    fn project(&self, key: &str) -> (u32, u32, u32) {
        let Some(sessions) = &self.sessions else {
            return (0, 0, 0);
        };
        let here: Vec<&Listed> = sessions
            .values()
            .filter(|s| s.project.as_deref() == Some(key))
            .collect();
        let busy = here.iter().filter(|s| s.busy).count();
        let unsaved = here.iter().filter(|s| !s.saved).count();
        (here.len() as u32, busy as u32, unsaved as u32)
    }
}

/// A path as Windows compares it: case and separators ignored, no trailing separator.
pub(crate) fn same_path(path: &str) -> String {
    let path = path.replace('/', "\\").to_lowercase();
    path.trim_end_matches('\\').to_owned()
}

/// The transcript file of session `id`.
pub fn session_file<'a>(index: &'a Index, id: &str) -> Option<&'a std::path::Path> {
    session_of(index, id).map(|s| s.file.as_path())
}

/// Session `id` as the index lists it.
pub fn session_of<'a>(index: &'a Index, id: &str) -> Option<&'a crate::index::Session> {
    let mut sessions = index.projects.iter().flat_map(|p| &p.sessions);
    sessions.find(|s| s.id == id)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::index::{Session, TitleFrom};
    use crate::live::Agent;

    fn no_chat() -> ChatFolders {
        ChatFolders::new(r"Z:\no chats here", &[])
    }

    fn session(id: &str, modified_ms: u64) -> Session {
        Session {
            id: id.to_owned(),
            file: PathBuf::from(format!("{id}.jsonl")),
            size: 1,
            modified_ms,
            cwd: None,
            started: None,
            title: Some(format!("title {id}")),
            title_from: TitleFrom::CustomTitle,
            last_prompt: None,
            first_user: None,
            engine: crate::index::Engine::Claude,
        }
    }

    fn project(path: &str, sessions: Vec<Session>) -> Project {
        Project {
            folder: path.replace([':', '\\', '/'], "-"),
            path: Some(path.to_owned()),
            sessions,
        }
    }

    fn agent(session: &str, cwd: &str, status: &str) -> Agent {
        Agent {
            pid: 1,
            session_id: session.to_owned(),
            status: status.to_owned(),
            kind: Some("interactive".into()),
            cwd: Some(cwd.to_owned()),
            name: None,
            started_at_ms: None,
        }
    }

    fn index() -> Index {
        Index {
            projects: vec![
                project("E:\\dev\\Old", vec![session("o1", 10)]),
                project("E:\\dev\\New", vec![session("n1", 50), session("n2", 90)]),
                project("E:\\dev\\Mid", vec![session("m1", 70)]),
            ],
            problems: Vec::new(),
            child_threads: Vec::new(),
        }
    }

    // 7b.40: a chat folder's sessions are listed under Chat, never as a tile, even when the layout
    // gave the folder a cell, and a pin of it does not show.
    #[test]
    fn a_chat_folder_is_no_tile() {
        let mut index = index();
        index.projects.push(project(
            r"C:\Hive\chat",
            vec![session("c1", 95), session("c2", 20)],
        ));
        index
            .projects
            .push(project(r"D:\oldchats", vec![session("d1", 5)]));
        let (_tmp, mut store) = settled(&index);
        store.set_pinned(r"C:\Hive\chat", true);
        let chat = ChatFolders::new(r"C:\Hive\chat", &[r"D:\oldchats".to_owned()]);
        let overview = build(&index, &store, None, None, &HashSet::new(), &chat);
        let tiles: Vec<&str> = overview.tiles.iter().map(|t| t.key.as_str()).collect();
        assert_eq!(tiles, [r"E:\dev\New", r"E:\dev\Mid", r"E:\dev\Old"]);
        assert!(overview.pinned.is_empty());
        assert_eq!(overview.chat.folder, r"C:\Hive\chat");
        let folders: Vec<(&str, Vec<&str>)> = overview
            .chat
            .folders
            .iter()
            .map(|f| {
                (
                    f.key.as_str(),
                    f.sessions.iter().map(|s| s.id.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            folders,
            [
                (r"C:\Hive\chat", vec!["c1", "c2"]),
                (r"D:\oldchats", vec!["d1"])
            ]
        );
        // Without chat folders, the same folder is a project like any other.
        let plain = build(&index, &store, None, None, &HashSet::new(), &no_chat());
        assert!(plain.tiles.iter().any(|t| t.key == r"C:\Hive\chat"));
        assert!(plain.chat.folders.is_empty());
    }

    fn settled(index: &Index) -> (tempfile::TempDir, LayoutStore) {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        store.settle(&present(index));
        (tmp, store)
    }

    #[test]
    fn present_orders_projects_by_their_newest_session() {
        assert_eq!(
            present(&index()),
            ["E:\\dev\\New", "E:\\dev\\Mid", "E:\\dev\\Old"]
        );
    }

    #[test]
    fn tiles_carry_names_cells_and_sessions_newest_first() {
        let index = index();
        let (_tmp, store) = settled(&index);
        let overview = build(&index, &store, None, None, &HashSet::new(), &no_chat());
        let names: Vec<&str> = overview.tiles.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["New", "Mid", "Old"]);
        let new = &overview.tiles[0];
        assert_eq!(new.cell, crate::grid::ORIGIN);
        assert_eq!(new.last_active_ms, 90);
        let ids: Vec<&str> = new.sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["n2", "n1"]);
        assert_eq!(new.hue, hue("E:\\dev\\New"));
        assert!(new.sessions.iter().all(|s| s.live == SessionLive::Unknown));
        assert_eq!(overview.live.sessions, None);
    }

    #[test]
    fn hidden_projects_are_listed_apart() {
        let index = index();
        let (_tmp, mut store) = settled(&index);
        store.set_hidden("E:\\dev\\Mid", true);
        store.set_hidden("E:\\gone", true);
        let overview = build(
            &index,
            &store,
            None,
            Some("note"),
            &HashSet::new(),
            &no_chat(),
        );
        let names: Vec<&str> = overview.tiles.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["New", "Old"]);
        let hidden: Vec<&str> = overview.hidden.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(
            hidden,
            ["Mid"],
            "a hidden project that no longer exists is not listed"
        );
        assert_eq!(overview.layout_notice.as_deref(), Some("note"));
    }

    #[test]
    fn live_sessions_map_by_id_then_by_cwd_and_count_once() {
        let index = index();
        let (_tmp, store) = settled(&index);
        let live = Live::Listed(vec![
            agent("n2", "E:\\elsewhere", "busy"),
            agent("n2", "E:\\elsewhere", "idle"),
            agent("fresh", "e:/dev/old/", "idle"),
            agent("stray", "E:\\nowhere", "busy"),
        ]);
        let overview = build(
            &index,
            &store,
            Some(&live),
            None,
            &HashSet::new(),
            &no_chat(),
        );
        let new = &overview.tiles[0];
        assert_eq!(
            (new.live, new.busy),
            (1, 1),
            "two pids, one session, busy wins"
        );
        assert_eq!(new.sessions[0].live, SessionLive::Busy);
        assert_eq!(new.sessions[1].live, SessionLive::NotLive);
        let old = &overview.tiles[2];
        assert_eq!(
            (old.live, old.busy),
            (1, 0),
            "matched by cwd, any case and separator"
        );
        assert_eq!(old.unsaved, 1, "it has no transcript to list (item 168)");
        assert!(old.sessions.iter().all(|s| s.id != "fresh"));
        assert_eq!(new.unsaved, 0, "the one matched by id has its transcript");
        assert_eq!(
            overview.live,
            LiveCount {
                sessions: Some(3),
                busy: 2,
                unavailable: None
            }
        );
    }

    #[test]
    fn a_failed_listing_is_unknown_with_its_reason() {
        let index = index();
        let (_tmp, store) = settled(&index);
        let live = Live::Unavailable("agents --json failed".into());
        let overview = build(
            &index,
            &store,
            Some(&live),
            None,
            &HashSet::new(),
            &no_chat(),
        );
        assert_eq!(overview.live.sessions, None);
        assert_eq!(
            overview.live.unavailable.as_deref(),
            Some("agents --json failed")
        );
        assert_eq!(overview.tiles[0].sessions[0].live, SessionLive::Unknown);
    }

    #[test]
    fn names_come_from_the_path_or_the_folder() {
        let mut p = project("E:\\dev\\Hive\\", vec![]);
        assert_eq!(project_name(&p), "Hive");
        p.path = Some("/home/me/repo".into());
        assert_eq!(project_name(&p), "repo");
        p.path = None;
        p.folder = "E--dev-thing".into();
        assert_eq!(project_name(&p), "E--dev-thing");
    }

    #[test]
    fn hues_are_stable_and_in_range() {
        assert_eq!(hue("E:\\dev\\Hive"), hue("E:\\dev\\Hive"));
        assert_ne!(hue("E:\\dev\\Hive"), hue("E:\\dev\\Hivf"));
        assert!((0..1000).all(|i| hue(&format!("p{i}")) < 360));
        // FNV-1a's offset basis for the empty key.
        assert_eq!(hue(""), 0x811c_9dc5 % 360);
    }

    #[test]
    fn only_the_claude_ai_login_with_no_key_is_a_subscription() {
        let login = |method: Option<&str>, key: Option<&str>| LoginState::LoggedIn {
            method: method.map(str::to_owned),
            key_source: key.map(str::to_owned),
            plan: None,
        };
        assert!(login(Some("claude.ai"), None).is_subscription());
        assert!(!login(Some("claude.ai"), Some("ANTHROPIC_API_KEY")).is_subscription());
        assert!(!login(Some("api_key"), Some("ANTHROPIC_API_KEY")).is_subscription());
        assert!(!login(None, None).is_subscription());
        assert!(!LoginState::Checking.is_subscription());
        assert!(!LoginState::LoggedOut.is_subscription());
    }

    #[test]
    fn cli_status_maps_the_protocol_verdicts() {
        let v = hive_protocol::Version::new(9, 9, 9);
        let VersionState::Untested { version, tested } = VersionState::from(&Support::of(v)) else {
            panic!()
        };
        assert_eq!(version, "9.9.9");
        assert_eq!(
            tested,
            [
                "2.1.296", "2.1.305", "2.1.311", "2.1.316", "2.1.318", "2.1.321", "2.1.322",
                "2.1.325", "2.1.332", "2.1.346", "2.1.353", "2.1.356", "2.1.358"
            ]
        );
        assert_eq!(
            LoginState::from(&Login::Unavailable("x".into())),
            LoginState::Unavailable { reason: "x".into() }
        );
    }
}

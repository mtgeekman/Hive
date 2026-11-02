//! The Hive view's model: one tile per shown project with what its tile, hover card, session
//! list and the search need; the regions; the hidden list; the header's live count; and the
//! CLI's version and login for the banners. Built from the index, the layout and live status,
//! and sent whole whenever it changes (about 60 projects and 300 session summaries).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{OsStr, OsString};

use hive_protocol::auth::Login;
use hive_protocol::{Support, TESTED};
use serde::Serialize;
use ts_rs::TS;

use crate::index::{Index, Project, Session};
use crate::layout::{Cell, LayoutStore, Region};
use crate::live::Live;
use crate::transcript::line::{ModelSpend, SessionCost};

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
    /// moved.
    pub pinned: Vec<String>,
    pub live: LiveCount,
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
    pub name: String,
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
    /// What its sessions have spent; none with no session to read it from.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub spend: Option<ProjectSpend>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub title: Option<String>,
    pub last_prompt: Option<String>,
    pub modified_ms: u64,
    pub live: SessionLive,
    /// The session's total as its transcript last said; a live session's may be newer.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cost_micros: Option<u64>,
}

/// What a project's sessions have spent (item 158), by the CLI's own figures in their transcripts,
/// so what the API would charge, not a plan's bill.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSpend {
    pub micros: u64,
    /// Largest first.
    pub models: Vec<ModelSpend>,
    /// Sessions with a figure.
    pub counted: u32,
    /// Sessions with none: an older CLI's, or a figure too far from the file's end to read.
    pub left_out: u32,
}

/// A project's spend. A fork's total starts from its parent's, so a fork counts what it adds beyond
/// the family's smallest total (probed on 2.1.316, 2026-11-02; a fork is told by the first prompt
/// line it copied). Should the parent have gone on since, the fork's own part reads low, and never
/// counts twice; a session's own resume is the same file, so it needs nothing.
pub fn project_spend(sessions: &[Session]) -> ProjectSpend {
    let mut base: HashMap<&str, &SessionCost> = HashMap::new();
    for s in sessions {
        if let (Some(first), Some(cost)) = (s.first_user.as_deref(), s.cost.as_ref()) {
            let least = base.entry(first).or_insert(cost);
            if cost.micros < least.micros {
                *least = cost;
            }
        }
    }
    let mut spend = ProjectSpend::default();
    let mut models: BTreeMap<&str, ModelSpend> = BTreeMap::new();
    for s in sessions {
        let Some(cost) = &s.cost else {
            spend.left_out += 1;
            continue;
        };
        spend.counted += 1;
        let parent = s
            .first_user
            .as_deref()
            .and_then(|first| base.get(first))
            .filter(|least| !std::ptr::eq(**least, cost));
        spend.micros += cost.micros.saturating_sub(parent.map_or(0, |p| p.micros));
        for m in &cost.models {
            let was = parent.and_then(|p| p.models.iter().find(|o| o.model == m.model));
            let sum = models.entry(&m.model).or_insert_with(|| ModelSpend {
                model: m.model.clone(),
                ..ModelSpend::default()
            });
            let less = |of: fn(&ModelSpend) -> u64| of(m).saturating_sub(was.map_or(0, of));
            sum.micros += less(|x| x.micros);
            sum.input += less(|x| x.input);
            sum.output += less(|x| x.output);
            sum.cache_read += less(|x| x.cache_read);
            sum.cache_creation += less(|x| x.cache_creation);
        }
    }
    spend.models = models.into_values().collect();
    spend
        .models
        .sort_by(|a, b| b.micros.cmp(&a.micros).then_with(|| a.model.cmp(&b.model)));
    spend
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
pub fn build(
    index: &Index,
    layout: &LayoutStore,
    live: Option<&Live>,
    layout_notice: Option<&str>,
) -> Overview {
    let listing = Listing::new(index, live);
    let by_key: HashMap<&str, &Project> = index.projects.iter().map(|p| (p.key(), p)).collect();
    let mut tiles = Vec::new();
    let mut hidden = Vec::new();
    for key in present(index) {
        let project = by_key[key];
        if layout.is_hidden(key) {
            hidden.push(HiddenProject {
                key: key.to_owned(),
                name: project_name(project),
                path: project.path.clone(),
            });
            continue;
        }
        let Some(cell) = layout.layout().projects.get(key).and_then(|p| p.cell) else {
            continue;
        };
        let mut sessions: Vec<SessionSummary> = project
            .sessions
            .iter()
            .map(|s| SessionSummary {
                id: s.id.clone(),
                title: s.title.clone(),
                last_prompt: s.last_prompt.clone(),
                modified_ms: s.modified_ms,
                live: listing.state(&s.id),
                cost_micros: s.cost.as_ref().map(|c| c.micros),
            })
            .collect();
        sessions.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then(a.id.cmp(&b.id)));
        let (live, busy) = listing.project(key);
        tiles.push(Tile {
            key: key.to_owned(),
            name: project_name(project),
            path: project.path.clone(),
            cell,
            hue: hue(key),
            last_active_ms: last_active(project),
            sessions,
            live,
            busy,
            spend: (!project.sessions.is_empty()).then(|| project_spend(&project.sessions)),
        });
    }
    let shown: HashSet<&str> = tiles.iter().map(|t| t.key.as_str()).collect();
    let pinned = layout
        .pinned()
        .iter()
        .filter(|key| shown.contains(key.as_str()));
    Overview {
        revision: 0,
        regions: layout.regions().to_vec(),
        pinned: pinned.cloned().collect(),
        tiles,
        hidden,
        live: listing.count,
        layout_notice: layout_notice.map(str::to_owned),
    }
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
            let project = by_session
                .get(agent.session_id.as_str())
                .copied()
                .or_else(|| by_cwd.get(&same_path(agent.cwd.as_deref()?)).copied());
            let entry = sessions
                .entry(agent.session_id.clone())
                .or_insert_with(|| Listed {
                    busy: false,
                    project: project.map(str::to_owned),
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
    fn project(&self, key: &str) -> (u32, u32) {
        let Some(sessions) = &self.sessions else {
            return (0, 0);
        };
        let here: Vec<&Listed> = sessions
            .values()
            .filter(|s| s.project.as_deref() == Some(key))
            .collect();
        let busy = here.iter().filter(|s| s.busy).count();
        (here.len() as u32, busy as u32)
    }
}

/// A path as Windows compares it: case and separators ignored, no trailing separator.
pub(crate) fn same_path(path: &str) -> String {
    let path = path.replace('/', "\\").to_lowercase();
    path.trim_end_matches('\\').to_owned()
}

/// The transcript file of session `id`.
pub fn session_file<'a>(index: &'a Index, id: &str) -> Option<&'a std::path::Path> {
    let mut sessions = index.projects.iter().flat_map(|p| &p.sessions);
    sessions.find(|s| s.id == id).map(|s| s.file.as_path())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::index::{Session, TitleFrom};
    use crate::live::Agent;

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
            cost: None,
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
        }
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
        let overview = build(&index, &store, None, None);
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
        let overview = build(&index, &store, None, Some("note"));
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
        let overview = build(&index, &store, Some(&live), None);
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
        let overview = build(&index, &store, Some(&live), None);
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
    fn cli_status_maps_the_protocol_verdicts() {
        let v = hive_protocol::Version::new(9, 9, 9);
        let VersionState::Untested { version, tested } = VersionState::from(&Support::of(v)) else {
            panic!()
        };
        assert_eq!(version, "9.9.9");
        assert_eq!(tested, ["2.1.296", "2.1.305", "2.1.311", "2.1.316"]);
        assert_eq!(
            LoginState::from(&Login::Unavailable("x".into())),
            LoginState::Unavailable { reason: "x".into() }
        );
    }

    fn cost(usd_micros: u64, model_input: u64) -> SessionCost {
        SessionCost {
            micros: usd_micros,
            models: vec![ModelSpend {
                model: "haiku".into(),
                micros: usd_micros,
                input: model_input,
                ..ModelSpend::default()
            }],
        }
    }

    fn costed(id: &str, first: Option<&str>, spent: Option<SessionCost>) -> Session {
        Session {
            first_user: first.map(str::to_owned),
            cost: spent,
            ..session(id, 1)
        }
    }

    #[test]
    fn a_projects_spend_is_its_sessions_and_says_how_many_were_left_out() {
        let spend = project_spend(&[
            costed("a", Some("u1"), Some(cost(1_000, 10))),
            costed("b", Some("u2"), Some(cost(2_000, 20))),
            costed("c", Some("u3"), None),
        ]);
        assert_eq!(spend.micros, 3_000);
        assert_eq!((spend.counted, spend.left_out), (2, 1));
        assert_eq!(spend.models[0].input, 30);
        assert_eq!(spend.models[0].micros, 3_000);
    }

    /// The probe's figures, 2026-11-02: a parent at 4663, its fork at 5044, which holds the parent's.
    #[test]
    fn a_fork_counts_only_what_it_adds() {
        let spend = project_spend(&[
            costed("parent", Some("u1"), Some(cost(4_663, 100))),
            costed("fork", Some("u1"), Some(cost(5_044, 130))),
            costed("second", Some("u1"), Some(cost(5_000, 110))),
        ]);
        assert_eq!(spend.micros, 4_663 + 381 + 337);
        assert_eq!(spend.models[0].input, 100 + 30 + 10);
        assert_eq!(spend.counted, 3);
    }

    #[test]
    fn sessions_with_no_first_prompt_are_not_a_family() {
        let spend = project_spend(&[
            costed("a", None, Some(cost(1_000, 1))),
            costed("b", None, Some(cost(1_000, 1))),
        ]);
        assert_eq!(spend.micros, 2_000);
    }

    #[test]
    fn two_sessions_of_equal_totals_in_a_family_count_once() {
        let spend = project_spend(&[
            costed("a", Some("u1"), Some(cost(1_000, 5))),
            costed("b", Some("u1"), Some(cost(1_000, 5))),
        ]);
        assert_eq!(spend.micros, 1_000);
    }
}

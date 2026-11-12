//! What a project's sessions have spent (item 158), by the CLI's own figures: a transcript's last
//! `cost-state` line holds the session's running total and its tokens by model. Those lines are
//! rare, and the last can be megabytes from the file's end (10.7 MB in the user's data, 2026-11-02,
//! holding most of a project's spend), so the index's small read at the end cannot find them, and
//! this reads back through the file when the project is looked at, not at startup. It reads each
//! file's new bytes only, once it has read the rest.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::Serialize;
use ts_rs::TS;

use crate::claude_paths;
use crate::index::Session;
use crate::transcript::line::{self, ModelSpend, SessionCost};

/// How a `cost-state` line appears in a line.
const COST_STATE: &[u8] = b"\"cost-state\"";
/// How much is read back at a time.
const CHUNK: u64 = 1 << 20;
/// How much of what was read is read again, in case its last line was still being written.
const OVERLAP: u64 = 64 << 10;

/// What a project's sessions have spent: what the API would charge, not a plan's bill.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSpend {
    pub micros: u64,
    /// Largest first.
    pub models: Vec<ModelSpend>,
    /// Sessions with a figure.
    pub counted: u32,
    /// Sessions with none: the CLI that wrote them wrote no figure.
    pub left_out: u32,
}

/// One session's part, for the UI to add what a live session has reported since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionSpend {
    pub id: String,
    /// The session's total as its transcript last said.
    pub cost_micros: Option<u64>,
    /// A fork's total starts from its family's smallest; none when it stands alone.
    pub base_micros: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSpends {
    pub spend: ProjectSpend,
    pub sessions: Vec<SessionSpend>,
}

/// What each file's last cost line said, as far as it has been read.
#[derive(Default)]
pub struct Scans {
    files: HashMap<PathBuf, (u64, Option<SessionCost>)>,
}

impl Scans {
    /// A file's last figure, reading only what it gained since the last time. A file that shrank
    /// was written again, and is read whole. One that cannot be read counts as having no figure.
    fn cost_of(&mut self, path: &Path) -> Option<SessionCost> {
        let (known, cost) = self.files.get(path).cloned().unwrap_or((0, None));
        let Ok(mut file) = claude_paths::open(path) else {
            return cost;
        };
        let Ok(len) = file.metadata().map(|m| m.len()) else {
            return cost;
        };
        if len == known {
            return cost;
        }
        let (from, earlier) = if len < known {
            (0, None)
        } else {
            (known.saturating_sub(OVERLAP), cost)
        };
        // Not kept when it could not be read, or the figure it missed would never be looked for.
        let Ok(read) = last_cost(&mut file, from, len) else {
            return earlier;
        };
        let found = read.or(earlier);
        self.files.insert(path.to_owned(), (len, found.clone()));
        found
    }
}

/// The last `cost-state` line in the bytes from `from` to `len`, read back from the end. A partial
/// line at the very end, still being written, does not read and is passed over; the next read
/// starts [`OVERLAP`] back, so it is read then.
fn last_cost(file: &mut File, from: u64, len: u64) -> io::Result<Option<SessionCost>> {
    let mut end = len;
    // The start of a line cut by the chunk read after this one, joined on to it.
    let mut carry: Vec<u8> = Vec::new();
    while end > from {
        let start = end.saturating_sub(CHUNK).max(from);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::with_capacity((end - start) as usize + carry.len());
        file.by_ref().take(end - start).read_to_end(&mut bytes)?;
        bytes.append(&mut carry);
        let mut search = bytes.len();
        while let Some(at) = memchr::memmem::rfind(&bytes[..search], COST_STATE) {
            let begin = memchr::memrchr(b'\n', &bytes[..at]);
            if begin.is_none() && start > from {
                // Its line starts in the chunk before: keep this much for that read.
                break;
            }
            let begin = begin.map_or(0, |nl| nl + 1);
            let stop = memchr::memchr(b'\n', &bytes[at..]).map_or(bytes.len(), |nl| at + nl);
            if let Some(cost) = line::cost_state(&bytes[begin..stop]) {
                return Ok(Some(cost));
            }
            search = begin;
        }
        // The first line may have begun in the chunk before: it is looked through again there.
        let first = memchr::memchr(b'\n', &bytes[..search.min(bytes.len())]);
        carry = match first {
            Some(nl) => bytes[..=nl].to_vec(),
            None => bytes[..search].to_vec(),
        };
        end = start;
    }
    Ok(None)
}

/// Reads a project's spend. A fork's total starts from its parent's, so a fork counts what it adds
/// beyond the family's smallest total (probed on 2.1.316, 2026-11-02; a fork is told by the first
/// prompt line it copied). That is an estimate: the file names no parent, so a family's shape is not
/// known. A parent that went on since makes a fork read low, and a fork of a fork counts what it
/// inherited from the fork between them (deferred/phase-07b16). A session's own resume is the same
/// file, so it needs nothing.
pub fn read(sessions: &[Session], scans: &mut Scans) -> ProjectSpends {
    let costs: Vec<Option<SessionCost>> = sessions.iter().map(|s| scans.cost_of(&s.file)).collect();
    add_up(sessions, &costs)
}

/// Whether a session ran only on local models (item 261): its last cost line names models, and
/// each is one of `models`. A session with no cost line is not known to be local.
pub fn local_only(session: &Session, models: &[&str], scans: &mut Scans) -> bool {
    scans.cost_of(&session.file).is_some_and(|cost| {
        !cost.models.is_empty()
            && cost
                .models
                .iter()
                .all(|m| models.contains(&m.model.as_str()))
    })
}

fn add_up(sessions: &[Session], costs: &[Option<SessionCost>]) -> ProjectSpends {
    let mut least: HashMap<&str, (usize, u64)> = HashMap::new();
    for (i, (session, cost)) in sessions.iter().zip(costs).enumerate() {
        if let (Some(first), Some(cost)) = (session.first_user.as_deref(), cost) {
            let held = least.entry(first).or_insert((i, cost.micros));
            if cost.micros < held.1 {
                *held = (i, cost.micros);
            }
        }
    }
    let mut family: HashMap<&str, u32> = HashMap::new();
    for session in sessions {
        if let Some(first) = session.first_user.as_deref() {
            *family.entry(first).or_default() += 1;
        }
    }
    let mut out = ProjectSpends::default();
    let mut models: BTreeMap<&str, ModelSpend> = BTreeMap::new();
    for (i, (session, cost)) in sessions.iter().zip(costs).enumerate() {
        let first = session.first_user.as_deref();
        let related = first.is_some_and(|f| family.get(f).copied().unwrap_or(0) > 1);
        let base = first
            .and_then(|f| least.get(f))
            .filter(|_| related)
            .copied();
        out.sessions.push(SessionSpend {
            id: session.id.clone(),
            cost_micros: cost.as_ref().map(|c| c.micros),
            base_micros: base
                .map(|(_, micros)| micros)
                .filter(|_| base.is_some_and(|(at, _)| at != i)),
        });
        let Some(cost) = cost else {
            out.spend.left_out += 1;
            continue;
        };
        out.spend.counted += 1;
        let parent = base
            .filter(|(at, _)| *at != i)
            .and_then(|(at, _)| costs[at].as_ref());
        out.spend.micros += cost.micros.saturating_sub(parent.map_or(0, |p| p.micros));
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
    out.spend.models = models.into_values().collect();
    out.spend
        .models
        .sort_by(|a, b| b.micros.cmp(&a.micros).then_with(|| a.model.cmp(&b.model)));
    out
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;

    use super::*;
    use crate::index::TitleFrom;

    fn cost_line(usd: f64) -> String {
        format!("{{\"type\":\"cost-state\",\"totalCostUSD\":{usd}}}\n")
    }

    fn filler(bytes: usize) -> String {
        format!("{{\"type\":\"mode\",\"x\":\"{}\"}}\n", "x".repeat(bytes))
    }

    fn cost(micros: u64, input: u64) -> SessionCost {
        SessionCost {
            micros,
            models: vec![ModelSpend {
                model: "haiku".into(),
                micros,
                input,
                ..ModelSpend::default()
            }],
        }
    }

    fn session(id: &str, first: Option<&str>) -> Session {
        Session {
            id: id.into(),
            file: PathBuf::new(),
            size: 0,
            modified_ms: 0,
            cwd: None,
            started: None,
            title: None,
            title_from: TitleFrom::None,
            last_prompt: None,
            first_user: first.map(str::to_owned),
            engine: crate::index::Engine::Claude,
        }
    }

    fn scan(path: &Path) -> Option<u64> {
        Scans::default().cost_of(path).map(|c| c.micros)
    }

    /// Review finding 5, measured on the user's data: the largest sat 10.7 MB from the end.
    #[test]
    fn a_figure_far_from_the_end_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let mut body = cost_line(1.0);
        body.push_str(&cost_line(770.45));
        body.push_str(&filler(3 * CHUNK as usize + 17));
        fs::write(&path, body).unwrap();
        assert_eq!(scan(&path), Some(770_450_000));
    }

    #[test]
    fn a_line_cut_by_a_chunk_is_still_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let line = cost_line(3.5);
        // Put the chunk's boundary inside the line, either side of its type.
        for cut in [2, 12, line.len() - 2] {
            let after = filler(CHUNK as usize - 40 - cut - 20);
            let mut body = line.clone();
            body.push_str(&after);
            let pad = (CHUNK as usize).saturating_sub(after.len() + line.len() - cut);
            body.push_str(&filler(pad));
            fs::write(&path, &body).unwrap();
            assert_eq!(scan(&path), Some(3_500_000), "cut {cut}");
        }
    }

    #[test]
    fn a_message_that_only_mentions_the_line_is_no_figure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let mention = "{\"type\":\"user\",\"text\":\"the \\\"cost-state\\\" line\"}\n";
        fs::write(&path, format!("{}{mention}", cost_line(2.0))).unwrap();
        assert_eq!(
            scan(&path),
            Some(2_000_000),
            "passed over for the one before it"
        );
        fs::write(&path, mention).unwrap();
        assert_eq!(scan(&path), None);
    }

    #[test]
    fn it_reads_only_what_a_file_gained_and_again_if_it_shrank() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        fs::write(&path, cost_line(1.0)).unwrap();
        let mut scans = Scans::default();
        assert_eq!(scans.cost_of(&path).unwrap().micros, 1_000_000);
        // Grown with no new figure: the last one stands.
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(filler(10).as_bytes()).unwrap();
        assert_eq!(scans.cost_of(&path).unwrap().micros, 1_000_000);
        file.write_all(cost_line(2.0).as_bytes()).unwrap();
        drop(file);
        assert_eq!(scans.cost_of(&path).unwrap().micros, 2_000_000);
        fs::write(&path, cost_line(0.5)).unwrap();
        assert_eq!(scans.cost_of(&path).unwrap().micros, 500_000);
        fs::write(&path, filler(1)).unwrap();
        assert_eq!(scans.cost_of(&path), None, "written again with none");
    }

    #[test]
    fn a_missing_file_has_no_figure() {
        assert_eq!(scan(Path::new("no/such/file.jsonl")), None);
    }

    #[test]
    fn a_projects_spend_is_its_sessions_and_says_how_many_were_left_out() {
        let out = add_up(
            &[
                session("a", Some("u1")),
                session("b", Some("u2")),
                session("c", Some("u3")),
            ],
            &[Some(cost(1_000, 10)), Some(cost(2_000, 20)), None],
        );
        assert_eq!(out.spend.micros, 3_000);
        assert_eq!((out.spend.counted, out.spend.left_out), (2, 1));
        assert_eq!(out.spend.models[0].input, 30);
        assert_eq!(out.spend.models[0].micros, 3_000);
        assert!(out.sessions.iter().all(|s| s.base_micros.is_none()));
    }

    /// The probe's figures, 2026-11-02: a parent at 4663, its fork at 5044, which holds the parent's.
    #[test]
    fn a_fork_counts_only_what_it_adds() {
        let out = add_up(
            &[
                session("parent", Some("u1")),
                session("fork", Some("u1")),
                session("second", Some("u1")),
            ],
            &[
                Some(cost(4_663, 100)),
                Some(cost(5_044, 130)),
                Some(cost(5_000, 110)),
            ],
        );
        assert_eq!(out.spend.micros, 4_663 + 381 + 337);
        assert_eq!(out.spend.models[0].input, 100 + 30 + 10);
        assert_eq!(out.spend.counted, 3);
        assert_eq!(
            out.sessions[0].base_micros, None,
            "the parent starts from nothing"
        );
        assert_eq!(out.sessions[1].base_micros, Some(4_663));
    }

    /// Review finding 6: a new fork has no figure, and its live total holds its parent's.
    #[test]
    fn a_fork_with_no_figure_yet_still_names_its_base() {
        let out = add_up(
            &[session("parent", Some("u1")), session("fork", Some("u1"))],
            &[Some(cost(5_000_000, 1)), None],
        );
        assert_eq!(out.sessions[1].base_micros, Some(5_000_000));
        assert_eq!(out.sessions[1].cost_micros, None);
        assert_eq!(out.spend.micros, 5_000_000);
    }

    #[test]
    fn sessions_with_no_first_prompt_are_not_a_family() {
        let out = add_up(
            &[session("a", None), session("b", None)],
            &[Some(cost(1_000, 1)), Some(cost(1_000, 1))],
        );
        assert_eq!(out.spend.micros, 2_000);
    }

    #[test]
    fn two_sessions_of_equal_totals_in_a_family_count_once() {
        let out = add_up(
            &[session("a", Some("u1")), session("b", Some("u1"))],
            &[Some(cost(1_000, 5)), Some(cost(1_000, 5))],
        );
        assert_eq!(out.spend.micros, 1_000);
    }

    #[test]
    fn a_line_still_being_written_is_read_once_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let line = cost_line(9.0);
        let (start, rest) = line.split_at(line.len() / 2);
        fs::write(&path, format!("{}{start}", cost_line(1.0))).unwrap();
        let mut scans = Scans::default();
        assert_eq!(
            scans.cost_of(&path).unwrap().micros,
            1_000_000,
            "the half line does not read"
        );
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(rest.as_bytes()).unwrap();
        drop(file);
        assert_eq!(scans.cost_of(&path).unwrap().micros, 9_000_000);
    }
}

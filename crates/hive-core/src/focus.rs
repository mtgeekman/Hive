//! The Focus view (Phase 6): one project's sessions on a coarse honeycomb, each with the side
//! jobs around it. This module holds which sessions show, the field they sit on and where each
//! sits; the layout file keeps the cells (since version 3), and [`crate::state`] reads each shown
//! session's facts.
//!
//! Decided at the Phase 6 open (2026-10-21): the newest [`NEWEST`] sessions show, and every live
//! one beyond them; the rest are listed as older. The field is the design canvas's: rows of four
//! and three cells, alternating, as deep as the sessions need.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;
use ts_rs::TS;

use crate::layout::Cell;
use crate::overview::{SessionLive, SessionSummary};
use crate::render::{SessionFacts, SideJob};

/// How many of a project's newest sessions show.
pub const NEWEST: usize = 12;
/// The shallowest field: three rows, eleven cells.
pub const MIN_ROWS: i32 = 3;
/// The deepest row a stored cell may name; one below it is not kept (a hand-edited file). The
/// field itself grows as deep as its sessions need (review RV13).
pub const MAX_ROWS: i32 = 64;

/// A project's Focus view.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Focus {
    /// The project's key ([`crate::index::Project::key`]).
    pub project: String,
    pub placement: Placement,
    /// The sessions shown, newest first.
    pub sessions: Vec<FocusSession>,
    /// The project's other sessions, newest first.
    pub older: Vec<SessionSummary>,
}

/// Where the shown sessions sit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    /// The field's depth: row `r` holds four cells when `r` is even and three when odd.
    pub rows: u32,
    pub cells: Vec<SessionCell>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionCell {
    pub session: String,
    pub cell: Cell,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FocusSession {
    /// The project it belongs to: the Focus view's own, or one of a set's (item 207).
    pub project: String,
    pub summary: SessionSummary,
    /// What its transcript says, as far as it has been read (its last page when first opened
    /// here); `None` when it could not be read, and `problem` says why.
    pub facts: Option<FocusFacts>,
    pub problem: Option<String>,
}

/// The parts of a session's facts the Focus view draws.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FocusFacts {
    pub model: Option<String>,
    pub context: Option<u64>,
    /// Newest first.
    pub jobs: Vec<SideJob>,
    pub last_reply: Option<String>,
}

impl From<SessionFacts> for FocusFacts {
    fn from(facts: SessionFacts) -> Self {
        Self {
            model: facts.model,
            context: facts.context,
            jobs: facts.jobs,
            last_reply: facts.last_reply,
        }
    }
}

/// Cells across row `r`.
pub fn width(r: i32) -> i32 {
    if r.rem_euclid(2) == 0 { 4 } else { 3 }
}

/// Whether `cell` is on a field `rows` deep. Axial coordinates, as the hive's: each row down
/// shifts half a cell right, so row `r` starts at `q = -(r / 2)`.
pub fn on_field(cell: Cell, rows: i32) -> bool {
    let column = cell.q + cell.r.div_euclid(2);
    (0..rows).contains(&cell.r) && (0..width(cell.r)).contains(&column)
}

/// The cells of a field `rows` deep, in reading order (row, then column).
pub fn cells(rows: i32) -> impl Iterator<Item = Cell> {
    (0..rows).flat_map(|r| {
        (0..width(r)).map(move |column| Cell {
            q: column - r.div_euclid(2),
            r,
        })
    })
}

/// How deep the field is for `count` sessions, one of which sits on row `deepest`: room for
/// them all and a free cell to drag to, at least [`MIN_ROWS`].
pub fn rows(count: usize, deepest: i32) -> i32 {
    let mut rows = MIN_ROWS.max(deepest + 1);
    while cells(rows).count() <= count {
        rows += 1;
    }
    rows
}

/// Splits a project's sessions (newest first) into those shown, the newest [`NEWEST`] and every
/// live one, and the others; both keep the order. Live status unknown is not live: when the
/// listing fails every session is unknown.
pub fn shown(sessions: &[SessionSummary]) -> (Vec<&SessionSummary>, Vec<&SessionSummary>) {
    let mut shown = Vec::new();
    let mut older = Vec::new();
    for (n, session) in sessions.iter().enumerate() {
        let live = matches!(session.live, SessionLive::Idle | SessionLive::Busy);
        if n < NEWEST || live {
            shown.push(session);
        } else {
            older.push(session);
        }
    }
    (shown, older)
}

/// Where each of `shown` (newest first) sits: its stored cell when that is on the field and no
/// session before it holds it; otherwise, newest first, the first free cell in reading order.
pub fn place(shown: &[&str], stored: &BTreeMap<String, Cell>) -> Placement {
    let deepest = shown
        .iter()
        .filter_map(|id| stored.get(*id))
        .filter(|c| on_field(**c, MAX_ROWS))
        .map(|c| c.r)
        .max()
        .unwrap_or(0);
    let depth = rows(shown.len(), deepest);
    let mut taken = HashSet::new();
    let mut at: Vec<Option<Cell>> = shown
        .iter()
        .map(|id| {
            stored
                .get(*id)
                .copied()
                .filter(|c| on_field(*c, depth) && taken.insert(*c))
        })
        .collect();
    let mut free = cells(depth).filter(|c| !taken.contains(c));
    for slot in at.iter_mut().filter(|slot| slot.is_none()) {
        *slot = free.next();
    }
    Placement {
        rows: depth as u32,
        cells: shown
            .iter()
            .zip(at)
            .map(|(id, cell)| SessionCell {
                session: (*id).to_owned(),
                cell: cell.expect("the field has a cell for every session"),
            })
            .collect(),
    }
}

/// Moves `session` to `to` on `placement`; a session already there takes the mover's cell.
/// Refused when `session` is not shown or `to` is not on the field.
pub fn moved(placement: &Placement, session: &str, to: Cell) -> Result<Placement, String> {
    if !on_field(to, placement.rows as i32) {
        return Err(format!("({}, {}) is not on the field", to.q, to.r));
    }
    let from = placement
        .cells
        .iter()
        .find(|c| c.session == session)
        .map(|c| c.cell)
        .ok_or_else(|| format!("session {session} is not shown"))?;
    let mut next = placement.clone();
    for cell in &mut next.cells {
        if cell.session == session {
            cell.cell = to;
        } else if cell.cell == to {
            cell.cell = from;
        }
    }
    Ok(next)
}

/// The key a set of projects' Focus view keeps its cells under (item 207): a group's id when the
/// set is a group of the rail, else the projects' keys, sorted, behind `p:` (a key holds no `|`,
/// which no Windows path does).
pub fn set_key(group: Option<&str>, keys: &[String]) -> String {
    match group {
        Some(id) => id.to_owned(),
        None => {
            let mut sorted: Vec<&str> = keys.iter().map(String::as_str).collect();
            sorted.sort_unstable();
            format!("p:{}", sorted.join("|"))
        }
    }
}

/// Where a set's sessions start, the first time it shows (item 207): each project's own cells,
/// the projects one under another in the order given, each moved down by whole pairs of rows so
/// its columns stay as they were. `projects` are each project's stored cells and how many of its
/// sessions show.
pub fn stacked(projects: &[(BTreeMap<String, Cell>, usize)]) -> BTreeMap<String, Cell> {
    let mut out = BTreeMap::new();
    let mut down = 0;
    for (cells, count) in projects {
        let deepest = cells
            .values()
            .filter(|c| on_field(**c, MAX_ROWS))
            .map(|c| c.r)
            .max()
            .unwrap_or(0);
        let depth = rows(*count, deepest);
        for (id, cell) in cells.iter().filter(|(_, c)| on_field(**c, MAX_ROWS)) {
            out.insert(
                id.clone(),
                Cell {
                    q: cell.q - down / 2,
                    r: cell.r + down,
                },
            );
        }
        // An even number of rows, so a moved row keeps its width and its columns.
        down += depth + depth % 2;
    }
    out
}

/// The cells to store for a project: those of `placement`, and the stored cells of its other
/// sessions that still exist (`present`), so a session that shows again finds its place.
pub fn stored_after(
    placement: &Placement,
    stored: &BTreeMap<String, Cell>,
    present: &[&str],
) -> BTreeMap<String, Cell> {
    let present: HashSet<&str> = present.iter().copied().collect();
    let mut cells: BTreeMap<String, Cell> = stored
        .iter()
        .filter(|(id, _)| present.contains(id.as_str()))
        .map(|(id, cell)| (id.clone(), *cell))
        .collect();
    for c in &placement.cells {
        cells.insert(c.session.clone(), c.cell);
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(q: i32, r: i32) -> Cell {
        Cell { q, r }
    }

    fn summary(id: &str, live: SessionLive) -> SessionSummary {
        SessionSummary {
            id: id.to_owned(),
            title: None,
            last_prompt: None,
            modified_ms: 0,
            live,
            engine: None,
        }
    }

    fn at(placement: &Placement) -> Vec<(&str, Cell)> {
        placement
            .cells
            .iter()
            .map(|c| (c.session.as_str(), c.cell))
            .collect()
    }

    /// The canvas's field: rows of four and three, each row half a cell right of the one above.
    #[test]
    fn the_field_alternates_four_and_three_cells() {
        let three: Vec<Cell> = cells(3).collect();
        assert_eq!(three.len(), 11);
        assert_eq!(
            &three[..4],
            [cell(0, 0), cell(1, 0), cell(2, 0), cell(3, 0)]
        );
        assert_eq!(&three[4..7], [cell(0, 1), cell(1, 1), cell(2, 1)]);
        assert_eq!(
            &three[7..],
            [cell(-1, 2), cell(0, 2), cell(1, 2), cell(2, 2)]
        );
        assert!(three.iter().all(|c| on_field(*c, 3)));
        for off in [
            cell(4, 0),
            cell(-1, 0),
            cell(3, 1),
            cell(-1, 1),
            cell(3, 2),
            cell(0, 3),
            cell(0, -1),
        ] {
            assert!(!on_field(off, 3), "{off:?}");
        }
        assert!(on_field(cell(0, 3), 4));
    }

    #[test]
    fn the_field_is_deep_enough_for_every_session_and_one_free_cell() {
        assert_eq!(rows(0, 0), 3);
        assert_eq!(rows(10, 0), 3, "11 cells");
        assert_eq!(rows(11, 0), 4, "14 cells");
        assert_eq!(rows(13, 0), 4);
        assert_eq!(rows(14, 0), 5);
        assert_eq!(rows(2, 6), 7, "down to the deepest stored row");
    }

    /// Decided at the Phase 6 open: the newest twelve, and every live one beyond them.
    #[test]
    fn the_newest_twelve_and_every_live_session_show() {
        let mut sessions: Vec<SessionSummary> = (0..15)
            .map(|n| summary(&format!("s{n:02}"), SessionLive::NotLive))
            .collect();
        sessions[13].live = SessionLive::Busy;
        sessions[2].live = SessionLive::Idle;
        let (visible, older) = shown(&sessions);
        let ids = |list: &[&SessionSummary]| list.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        let mut expected: Vec<String> = (0..12).map(|n| format!("s{n:02}")).collect();
        expected.push("s13".into());
        assert_eq!(ids(&visible), expected);
        assert_eq!(ids(&older), ["s12", "s14"]);
        let unknown: Vec<SessionSummary> = (0..14)
            .map(|n| summary(&format!("u{n}"), SessionLive::Unknown))
            .collect();
        assert_eq!(
            shown(&unknown).0.len(),
            12,
            "live status unknown is not live"
        );
    }

    #[test]
    fn stored_cells_are_kept_and_newcomers_take_the_first_free_cells() {
        let stored: BTreeMap<String, Cell> = [
            ("old".to_owned(), cell(0, 0)),
            ("mid".to_owned(), cell(2, 1)),
        ]
        .into();
        let placed = place(&["new", "mid", "old"], &stored);
        assert_eq!(placed.rows, 3);
        assert_eq!(
            at(&placed),
            [
                ("new", cell(1, 0)),
                ("mid", cell(2, 1)),
                ("old", cell(0, 0))
            ]
        );
    }

    #[test]
    fn a_stored_cell_off_the_field_or_taken_is_given_up() {
        let stored: BTreeMap<String, Cell> = [
            ("a".to_owned(), cell(1, 0)),
            ("b".to_owned(), cell(1, 0)),
            ("c".to_owned(), cell(9, 0)),
            ("d".to_owned(), cell(0, 900)),
        ]
        .into();
        let placed = place(&["a", "b", "c", "d"], &stored);
        assert_eq!(
            placed.rows, 3,
            "a row past the deepest field is no reason to deepen it"
        );
        assert_eq!(
            at(&placed),
            [
                ("a", cell(1, 0)),
                ("b", cell(0, 0)),
                ("c", cell(2, 0)),
                ("d", cell(3, 0))
            ],
            "the newer of two on one cell keeps it"
        );
    }

    #[test]
    fn a_deep_stored_cell_deepens_the_field() {
        let stored: BTreeMap<String, Cell> = [("a".to_owned(), cell(-2, 5))].into();
        let placed = place(&["a"], &stored);
        assert_eq!(placed.rows, 6);
        assert_eq!(at(&placed), [("a", cell(-2, 5))]);
    }

    #[test]
    fn moving_onto_a_session_swaps_them_and_onto_a_free_cell_moves_one() {
        let placed = place(&["a", "b"], &BTreeMap::new());
        assert_eq!(at(&placed), [("a", cell(0, 0)), ("b", cell(1, 0))]);
        let swapped = moved(&placed, "a", cell(1, 0)).unwrap();
        assert_eq!(at(&swapped), [("a", cell(1, 0)), ("b", cell(0, 0))]);
        let free = moved(&swapped, "b", cell(-1, 2)).unwrap();
        assert_eq!(at(&free), [("a", cell(1, 0)), ("b", cell(-1, 2))]);
        assert!(moved(&placed, "a", cell(4, 0)).is_err(), "off the field");
        assert!(moved(&placed, "z", cell(2, 0)).is_err(), "not shown");
    }

    /// Review RV13: the field is as deep as its sessions need; `place` gives every one a cell,
    /// however many show (every live session shows).
    #[test]
    fn rv13_every_session_gets_a_cell_however_many_show() {
        let ids: Vec<String> = (0..300).map(|n| format!("s{n}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let placed = place(&refs, &BTreeMap::new());
        let cells: HashSet<Cell> = placed.cells.iter().map(|c| c.cell).collect();
        assert_eq!(cells.len(), 300);
        assert!(cells.iter().all(|c| on_field(*c, placed.rows as i32)));
    }

    #[test]
    fn the_stored_cells_keep_sessions_not_shown_until_they_are_gone() {
        let stored: BTreeMap<String, Cell> = [
            ("hidden".to_owned(), cell(3, 0)),
            ("deleted".to_owned(), cell(2, 0)),
        ]
        .into();
        let placed = place(&["a"], &stored);
        let after = stored_after(&placed, &stored, &["a", "hidden"]);
        assert_eq!(
            after,
            [
                ("a".to_owned(), cell(0, 0)),
                ("hidden".to_owned(), cell(3, 0))
            ]
            .into()
        );
    }
}

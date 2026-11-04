//! The honeycomb's rules: who moves when a tile lands on another, where a project with no cell
//! goes, where a hidden project comes back, and how "tidy by activity" orders a region. They act
//! on the layout store. The caller says which projects exist, most recently active first, as
//! `present`; a project is shown when it is present and not hidden, and only shown projects
//! hold cells against each other (a hidden or vanished project keeps its cell in the file, but
//! another tile may take it).

use std::collections::HashSet;

use crate::layout::{Cell, LayoutStore, RegionError};

/// The six neighbours of a cell, clockwise from the right.
pub const DIRECTIONS: [Cell; 6] = [
    Cell { q: 1, r: 0 },
    Cell { q: 0, r: 1 },
    Cell { q: -1, r: 1 },
    Cell { q: -1, r: 0 },
    Cell { q: 0, r: -1 },
    Cell { q: 1, r: -1 },
];

/// Where the first tile goes, and around which new projects gather.
pub const ORIGIN: Cell = Cell { q: 0, r: 0 };

/// Steps between two cells.
pub fn distance(a: Cell, b: Cell) -> i32 {
    let (dq, dr) = (a.q - b.q, a.r - b.r);
    (dq.abs() + dr.abs() + (dq + dr).abs()) / 2
}

/// The cells `k` steps from `center`, clockwise from the top left; `[center]` for 0.
pub fn ring(center: Cell, k: i32) -> Vec<Cell> {
    if k == 0 {
        return vec![center];
    }
    let mut cell = Cell {
        q: center.q + DIRECTIONS[4].q * k,
        r: center.r + DIRECTIONS[4].r * k,
    };
    let mut out = Vec::with_capacity(6 * k as usize);
    for step in DIRECTIONS {
        for _ in 0..k {
            out.push(cell);
            cell = Cell {
                q: cell.q + step.q,
                r: cell.r + step.r,
            };
        }
    }
    out
}

/// Every cell, nearest `center` first: `center`, then each ring outwards.
pub fn spiral(center: Cell) -> impl Iterator<Item = Cell> {
    (0..).flat_map(move |k| ring(center, k))
}

impl LayoutStore {
    /// The projects with a tile of their own: not hidden, and no sub-project shown inside another
    /// (item 178), which holds no cell.
    fn shown<'a>(&self, present: &[&'a str]) -> Vec<&'a str> {
        present
            .iter()
            .copied()
            .filter(|p| !self.is_hidden(p) && self.parent_of(p, present).is_none())
            .collect()
    }

    fn cell_of(&self, project: &str) -> Option<Cell> {
        self.layout().projects.get(project).and_then(|p| p.cell)
    }

    /// The cells shown projects other than `except` hold.
    fn taken(&self, present: &[&str], except: &str) -> HashSet<Cell> {
        let shown = self.shown(present).into_iter().filter(|p| *p != except);
        shown.filter_map(|p| self.cell_of(p)).collect()
    }

    /// Moves `project` to `target`. A shown project already there takes `project`'s old cell
    /// (a swap), or the free cell nearest `target` if `project` had none. Returns whether
    /// anything changed; a project that is hidden or not present does not move.
    pub fn place(&mut self, present: &[&str], project: &str, target: Cell) -> bool {
        if !present.contains(&project) || self.is_hidden(project) {
            return false;
        }
        let old = self.cell_of(project);
        if old == Some(target) {
            return false;
        }
        let shown = self.shown(present);
        let occupant = shown
            .into_iter()
            .find(|p| *p != project && self.cell_of(p) == Some(target));
        if let Some(occupant) = occupant {
            let to = old.unwrap_or_else(|| {
                let mut taken = self.taken(present, occupant);
                taken.insert(target);
                nearest_free(target, &taken)
            });
            self.set_cell(occupant, Some(to));
        }
        self.set_cell(project, Some(target));
        true
    }

    /// Moves region `id` by `offset` with the projects on it, by its title (Phase 7b.1). Refused,
    /// changing nothing, when a cell it would land on is another region's or holds a shown
    /// project that is not on the region (decided 2026-10-22): a region's move moves nothing but
    /// the region and its own tiles. Returns whether anything moved.
    pub fn move_region(
        &mut self,
        present: &[&str],
        id: &str,
        offset: Cell,
    ) -> Result<bool, RegionError> {
        let region = self
            .regions()
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| RegionError::NoSuchRegion(id.to_owned()))?;
        if offset == (Cell { q: 0, r: 0 }) {
            return Ok(false);
        }
        let own: HashSet<Cell> = region.cells.iter().copied().collect();
        let landing: HashSet<Cell> = own
            .iter()
            .map(|c| Cell {
                q: c.q + offset.q,
                r: c.r + offset.r,
            })
            .collect();
        if let Some(other) = self
            .regions()
            .iter()
            .find(|r| r.id != id && r.cells.iter().any(|c| landing.contains(c)))
        {
            return Err(RegionError::OnRegion(other.name.clone()));
        }
        let stray = self.shown(present).into_iter().find(|p| {
            self.cell_of(p)
                .is_some_and(|c| !own.contains(&c) && landing.contains(&c))
        });
        if let Some(project) = stray {
            return Err(RegionError::OnTile(project.to_owned()));
        }
        self.shift_region(id, offset);
        Ok(true)
    }

    /// Shows a hidden project again: on its old cell if no shown project holds it, else on the
    /// free cell nearest it. One with no cell is placed by [`LayoutStore::settle`].
    pub fn show(&mut self, present: &[&str], project: &str) -> bool {
        if !self.is_hidden(project) {
            return false;
        }
        self.set_hidden(project, false);
        if let Some(old) = self.cell_of(project) {
            let taken = self.taken(present, project);
            if taken.contains(&old) {
                self.set_cell(project, Some(nearest_free(old, &taken)));
            }
        }
        true
    }

    /// Gives a cell to every shown project that has none or shares one. With nothing placed yet
    /// they spiral out from [`ORIGIN`], most recently active at the centre; later a new project
    /// takes the free cell nearest the origin outside every region (spec Defaults, project
    /// discovery). Of two sharing a cell, the more recently active keeps it and the other moves
    /// to the free cell nearest it. Returns whether anything changed.
    pub fn settle(&mut self, present: &[&str]) -> bool {
        // A sub-project shown inside its project holds no cell, or another tile could share it
        // (7b.19 review 7).
        let mut changed = false;
        let inside: Vec<&str> = present
            .iter()
            .copied()
            .filter(|p| self.parent_of(p, present).is_some() && self.cell_of(p).is_some())
            .collect();
        for project in inside {
            self.set_cell(project, None);
            changed = true;
        }
        let mut taken = HashSet::new();
        let mut homeless = Vec::new();
        for project in self.shown(present) {
            match self.cell_of(project) {
                Some(cell) if taken.insert(cell) => {}
                anchor => homeless.push((project, anchor)),
            }
        }
        if homeless.is_empty() {
            return changed;
        }
        let regions: HashSet<Cell> = self
            .regions()
            .iter()
            .flat_map(|r| r.cells.iter().copied())
            .collect();
        for (project, anchor) in homeless {
            let cell = match anchor.or_else(|| self.stored_parent_cell(project)) {
                Some(near) => nearest_free(near, &taken),
                None => spiral(ORIGIN)
                    .find(|c| !taken.contains(c) && !regions.contains(c))
                    .expect("the grid is unbounded"),
            };
            taken.insert(cell);
            self.set_cell(project, Some(cell));
        }
        true
    }

    /// Puts `project` on the free cell nearest `near`, moving no other tile (7b.19 review 1).
    pub fn place_beside(&mut self, present: &[&str], project: &str, near: Cell) {
        let taken = self.taken(present, project);
        self.set_cell(project, Some(nearest_free(near, &taken)));
    }

    /// "Tidy by activity": in each region, its tiles move into its cells in reading order (row,
    /// then column), most recently active first. Tiles outside regions stay put. Returns
    /// whether anything changed.
    pub fn tidy(&mut self, present: &[&str]) -> bool {
        let shown = self.shown(present);
        let mut moves = Vec::new();
        for region in self.regions() {
            let cells: HashSet<Cell> = region.cells.iter().copied().collect();
            let tiles = shown
                .iter()
                .filter(|p| self.cell_of(p).is_some_and(|c| cells.contains(&c)));
            // Region cells are stored in reading order.
            for (project, cell) in tiles.zip(&region.cells) {
                if self.cell_of(project) != Some(*cell) {
                    moves.push((*project, *cell));
                }
            }
        }
        for (project, cell) in &moves {
            self.set_cell(project, Some(*cell));
        }
        !moves.is_empty()
    }
}

/// The cell nearest `near` that is not taken; `near` itself when free.
fn nearest_free(near: Cell, taken: &HashSet<Cell>) -> Cell {
    spiral(near)
        .find(|c| !taken.contains(c))
        .expect("the grid is unbounded")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(q: i32, r: i32) -> Cell {
        Cell { q, r }
    }

    fn store() -> (tempfile::TempDir, LayoutStore) {
        let tmp = tempfile::tempdir().unwrap();
        let store = LayoutStore::load(tmp.path()).store;
        (tmp, store)
    }

    /// Region "home" on (0,0) and (1,0) with tiles a and b on them, a hidden project on (1,0)
    /// too, region "other" on (3,0), a stray tile on (0,2).
    fn regions() -> (tempfile::TempDir, LayoutStore, String) {
        let (tmp, mut store) = store();
        let home = store.create_region("home", &[c(0, 0), c(1, 0)]).unwrap();
        store.create_region("other", &[c(3, 0)]).unwrap();
        store.set_cell("a", Some(c(0, 0)));
        store.set_cell("b", Some(c(1, 0)));
        store.set_cell("hid", Some(c(1, 0)));
        store.set_hidden("hid", true);
        store.set_cell("stray", Some(c(0, 2)));
        (tmp, store, home)
    }

    const PRESENT: [&str; 4] = ["a", "b", "hid", "stray"];

    fn cells_of(store: &LayoutStore, id: &str) -> Vec<Cell> {
        store
            .regions()
            .iter()
            .find(|r| r.id == id)
            .unwrap()
            .cells
            .clone()
    }

    #[test]
    fn a_region_moves_with_its_tiles_hidden_ones_too() {
        let (_tmp, mut store, home) = regions();
        assert_eq!(store.move_region(&PRESENT, &home, c(0, 1)), Ok(true));
        assert_eq!(cells_of(&store, &home), [c(0, 1), c(1, 1)]);
        assert_eq!(store.cell_of("a"), Some(c(0, 1)));
        assert_eq!(store.cell_of("b"), Some(c(1, 1)));
        assert_eq!(
            store.cell_of("hid"),
            Some(c(1, 1)),
            "comes back with its region"
        );
        assert_eq!(
            store.cell_of("stray"),
            Some(c(0, 2)),
            "a tile off the region stays"
        );
        // One step left, onto part of itself.
        assert_eq!(store.move_region(&PRESENT, &home, c(-1, 0)), Ok(true));
        assert_eq!(cells_of(&store, &home), [c(-1, 1), c(0, 1)]);
    }

    #[test]
    fn a_region_does_not_land_on_another_region_or_a_stray_tile() {
        let (_tmp, mut store, home) = regions();
        let before = store.layout().clone();
        // (1,0) + (2,0) = (3,0), the other region's.
        assert_eq!(
            store.move_region(&PRESENT, &home, c(2, 0)),
            Err(RegionError::OnRegion("other".into()))
        );
        // (0,0) + (0,2) = (0,2), the stray tile's.
        assert_eq!(
            store.move_region(&PRESENT, &home, c(0, 2)),
            Err(RegionError::OnTile("stray".into()))
        );
        assert_eq!(store.layout(), &before, "a refused move changes nothing");
    }

    #[test]
    fn a_hidden_or_vanished_project_off_the_region_does_not_block_it() {
        let (_tmp, mut store, home) = regions();
        store.set_cell("gone", Some(c(0, 1)));
        store.set_cell("away", Some(c(1, 1)));
        store.set_hidden("away", true);
        assert_eq!(store.move_region(&PRESENT, &home, c(0, 1)), Ok(true));
        assert_eq!(
            store.cell_of("gone"),
            Some(c(0, 1)),
            "only the region's own move"
        );
    }

    #[test]
    fn no_move_and_no_region_change_nothing() {
        let (_tmp, mut store, home) = regions();
        assert_eq!(store.move_region(&PRESENT, &home, c(0, 0)), Ok(false));
        assert_eq!(
            store.move_region(&PRESENT, "r99", c(0, 1)),
            Err(RegionError::NoSuchRegion("r99".into()))
        );
    }

    #[test]
    fn rings_hold_six_k_cells_at_distance_k() {
        assert_eq!(ring(c(3, -2), 0), [c(3, -2)]);
        for k in 1..5 {
            let cells = ring(c(3, -2), k);
            assert_eq!(cells.len(), 6 * k as usize);
            assert!(
                cells.iter().all(|&x| distance(x, c(3, -2)) == k),
                "{cells:?}"
            );
            let unique: HashSet<Cell> = cells.iter().copied().collect();
            assert_eq!(unique.len(), cells.len());
        }
        let first: Vec<Cell> = spiral(ORIGIN).take(7).collect();
        assert_eq!(first[0], ORIGIN);
        assert_eq!(
            first[1..].iter().copied().collect::<HashSet<_>>(),
            DIRECTIONS.into_iter().collect::<HashSet<_>>()
        );
    }

    #[test]
    fn first_launch_spirals_out_most_recent_first() {
        let (_tmp, mut store) = store();
        let present = ["new", "mid", "old"];
        assert!(store.settle(&present));
        let spiral: Vec<Cell> = spiral(ORIGIN).take(3).collect();
        for (project, cell) in present.iter().zip(spiral) {
            assert_eq!(store.cell_of(project), Some(cell), "{project}");
        }
        assert!(!store.settle(&present), "settled once, nothing moves again");
    }

    #[test]
    fn a_new_project_lands_nearest_the_origin_outside_every_region() {
        let (_tmp, mut store) = store();
        store.set_cell("a", Some(ORIGIN));
        let ring1 = ring(ORIGIN, 1);
        store.create_region("r", &ring1[..5]).unwrap();
        assert!(store.settle(&["a", "fresh"]));
        assert_eq!(store.cell_of("fresh"), Some(ring1[5]));
        assert_eq!(store.cell_of("a"), Some(ORIGIN), "placed tiles stay put");
    }

    #[test]
    fn hidden_and_absent_projects_are_not_placed_and_hold_no_cell() {
        let (_tmp, mut store) = store();
        store.set_hidden("hid", true);
        store.set_cell("gone", Some(ORIGIN));
        assert!(store.settle(&["hid", "a"]));
        assert_eq!(store.cell_of("hid"), None);
        assert_eq!(
            store.cell_of("a"),
            Some(ORIGIN),
            "the vanished project's cell is free"
        );
    }

    #[test]
    fn of_two_on_one_cell_the_more_recent_keeps_it() {
        let (_tmp, mut store) = store();
        store.set_cell("older", Some(c(2, 2)));
        store.set_cell("newer", Some(c(2, 2)));
        assert!(store.settle(&["newer", "older"]));
        assert_eq!(store.cell_of("newer"), Some(c(2, 2)));
        let moved = store.cell_of("older").unwrap();
        assert_eq!(
            distance(moved, c(2, 2)),
            1,
            "the nearest free cell: {moved:?}"
        );
    }

    #[test]
    fn placing_on_an_empty_cell_moves_and_on_a_shown_tile_swaps() {
        let (_tmp, mut store) = store();
        let present = ["a", "b"];
        store.set_cell("a", Some(c(0, 0)));
        store.set_cell("b", Some(c(1, 0)));
        assert!(store.place(&present, "a", c(5, 5)));
        assert_eq!(store.cell_of("a"), Some(c(5, 5)));
        assert!(store.place(&present, "a", c(1, 0)));
        assert_eq!(
            (store.cell_of("a"), store.cell_of("b")),
            (Some(c(1, 0)), Some(c(5, 5)))
        );
        assert!(!store.place(&present, "a", c(1, 0)), "already there");
    }

    #[test]
    fn a_hidden_or_vanished_tile_on_the_target_is_not_swapped() {
        let (_tmp, mut store) = store();
        store.set_cell("a", Some(c(0, 0)));
        store.set_cell("hid", Some(c(1, 0)));
        store.set_hidden("hid", true);
        store.set_cell("gone", Some(c(2, 0)));
        let present = ["a", "hid"];
        assert!(store.place(&present, "a", c(1, 0)));
        assert_eq!(
            store.cell_of("hid"),
            Some(c(1, 0)),
            "kept until it is shown"
        );
        assert!(store.place(&present, "a", c(2, 0)));
        assert_eq!(store.cell_of("gone"), Some(c(2, 0)));
        assert!(
            !store.place(&present, "hid", c(7, 7)),
            "a hidden tile does not move"
        );
        assert!(
            !store.place(&present, "gone", c(7, 7)),
            "nor does a vanished one"
        );
    }

    #[test]
    fn swapping_with_an_unplaced_project_sends_the_occupant_to_the_nearest_free_cell() {
        let (_tmp, mut store) = store();
        store.set_cell("b", Some(c(0, 0)));
        store.set_cell("x", Some(c(1, 0)));
        assert!(store.place(&["a", "b", "x"], "a", c(0, 0)));
        assert_eq!(store.cell_of("a"), Some(c(0, 0)));
        let b = store.cell_of("b").unwrap();
        assert_eq!(distance(b, c(0, 0)), 1);
        assert_ne!(b, c(1, 0), "not onto another tile");
    }

    #[test]
    fn a_shown_project_returns_to_its_cell_or_the_nearest_free_one() {
        let (_tmp, mut store) = store();
        let present = ["a", "b"];
        store.set_cell("a", Some(c(0, 0)));
        store.set_hidden("a", true);
        assert!(store.show(&present, "a"));
        assert_eq!(store.cell_of("a"), Some(c(0, 0)));
        store.set_hidden("a", true);
        store.set_cell("b", Some(c(0, 0)));
        assert!(store.show(&present, "a"));
        assert!(!store.is_hidden("a"));
        assert_eq!(
            store.cell_of("b"),
            Some(c(0, 0)),
            "the shown tile keeps its cell"
        );
        assert_eq!(distance(store.cell_of("a").unwrap(), c(0, 0)), 1);
        assert!(!store.show(&present, "a"), "already shown");
    }

    #[test]
    fn tidy_orders_each_region_by_recency_in_reading_order() {
        let (_tmp, mut store) = store();
        let cells = [c(0, 0), c(1, 0), c(0, 1)];
        store.create_region("r", &cells).unwrap();
        store.set_cell("old", Some(c(0, 0)));
        store.set_cell("new", Some(c(0, 1)));
        store.set_cell("outside", Some(c(9, 9)));
        let present = ["new", "outside", "old"];
        assert!(store.tidy(&present));
        assert_eq!(store.cell_of("new"), Some(c(0, 0)));
        assert_eq!(store.cell_of("old"), Some(c(1, 0)));
        assert_eq!(store.cell_of("outside"), Some(c(9, 9)));
        assert!(!store.tidy(&present), "tidy twice changes nothing");
    }

    #[test]
    fn tidy_leaves_hidden_tiles_out() {
        let (_tmp, mut store) = store();
        store.create_region("r", &[c(0, 0), c(1, 0)]).unwrap();
        store.set_cell("hid", Some(c(0, 0)));
        store.set_hidden("hid", true);
        store.set_cell("a", Some(c(1, 0)));
        assert!(store.tidy(&["hid", "a"]));
        assert_eq!(store.cell_of("a"), Some(c(0, 0)));
        assert_eq!(
            store.cell_of("hid"),
            Some(c(0, 0)),
            "resolved when it is shown again"
        );
    }
}

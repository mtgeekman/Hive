//! The layout file: where each project's tile sits on the honeycomb, which projects are hidden,
//! the named regions painted on the floor, where each session sits in a project's Focus view, and
//! the projects pinned to the top of the chat's rail. One versioned JSON file per machine (spec D13), in
//! the directory the shell passes (`%APPDATA%\Hive`); core never works that directory out
//! itself. The rules for moving tiles live in [`crate::grid`].
//!
//! Loading never fails. A missing file is an empty layout. A file that cannot be read is moved
//! aside (`layout.json.bad-<seconds>`) and Hive starts empty, saying so. A file from a newer
//! Hive is read as far as it can be and never overwritten. Writes go to a temporary file that
//! then replaces the old one, so a crash mid-write leaves the old layout whole.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::claude_paths::ClaudeRoot;

/// The schema written today. Each older version gets a step in `migrate`.
pub const LAYOUT_VERSION: u32 = 6;
/// The longest region name, in characters; the region's tag is one line on the floor.
pub const REGION_NAME_MAX: usize = 40;
/// The longest name a sidebar group can be given, in characters (item 197).
pub const GROUP_NAME_MAX: usize = 40;
/// The longest name a project can be given, in characters (item 179).
pub const ALIAS_MAX: usize = 60;
/// How far up a stored chain of projects `parent_of` looks.
const PARENT_DEPTH: u8 = 8;
const FILE: &str = "layout.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub version: u32,
    /// By project key ([`crate::index::Project::key`]). Only projects that differ from the
    /// default (shown, not yet placed) are listed.
    #[serde(default)]
    pub projects: BTreeMap<String, ProjectLayout>,
    /// Since version 2. No two regions share a cell.
    #[serde(default)]
    pub regions: Vec<Region>,
    /// Since version 4: the projects pinned to the top of the chat's rail, by key, in the order
    /// pinned, or as moved by hand (decided 2026-10-25; moving, 2026-10-27). A hidden or missing
    /// project keeps its pin.
    /// Since version 6 (item 197), a pin may also name a group, by its id (`g1`, or a region's
    /// `r1`), which never reads as a project's key.
    #[serde(default)]
    pub pinned: Vec<String>,
    /// Since version 6 (item 197): the groups the user made in the chat's rail, beside the Hive
    /// view's regions, which show there as groups too. A project sits in one group at most.
    #[serde(default)]
    pub groups: Vec<RailGroup>,
    /// Since version 6: the groups folded in the rail, by id, a region's included.
    #[serde(default)]
    pub folded: BTreeSet<String>,
    /// Since version 6 (item 207): where each session sits in a set of projects' Focus view, by
    /// the set's key ([`crate::focus::set_key`]), then by session id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub focus_sets: BTreeMap<String, BTreeMap<String, Cell>>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            version: LAYOUT_VERSION,
            projects: BTreeMap::new(),
            regions: Vec::new(),
            pinned: Vec::new(),
            groups: Vec::new(),
            folded: BTreeSet::new(),
            focus_sets: BTreeMap::new(),
        }
    }
}

/// A group the user made in the chat's rail (item 197). Its projects show in it, and not in the
/// region their tile sits on; their tiles stay where they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RailGroup {
    /// `g1`, `g2`, ...; never reused while the group exists.
    pub id: String,
    pub name: String,
    /// By project key, in the order put in.
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLayout {
    #[serde(default)]
    pub hidden: bool,
    /// The tile's cell in axial coordinates; `None` until the project is placed.
    #[serde(default)]
    pub cell: Option<Cell>,
    /// Since version 3: each session's cell in the project's Focus view, by session id
    /// ([`crate::focus`] says which cells the field has).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sessions: BTreeMap<String, Cell>,
    /// Since version 5 (item 179): the name the user gave the project, in place of its folder's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// Since version 5 (item 178): the project, by key, this one shows inside as a sub-project.
    /// It counts only while that project is shown and is no sub-project itself
    /// ([`LayoutStore::parent_of`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// A honeycomb cell in axial coordinates (pointy-top hexes): `q` runs along a row, and each
/// step of `r` is one row down and half a cell to the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
pub struct Cell {
    pub q: i32,
    pub r: i32,
}

/// A named patch of floor. A tile belongs to the region whose cell it sits on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    /// `r1`, `r2`, ...; never reused while the region exists.
    pub id: String,
    pub name: String,
    /// Which of the UI's floor colours, counted from 0; the UI wraps it to its palette.
    pub tint: u32,
    /// Sorted in reading order (row, then column), with no repeats; never empty.
    pub cells: Vec<Cell>,
}

/// Why a region edit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegionError {
    NoSuchRegion(String),
    EmptyName,
    LongName,
    NoCells,
    /// A moved region would land on another region, named here.
    OnRegion(String),
    /// A moved region would land on a project that is not on it, by key.
    OnTile(String),
}

impl std::fmt::Display for RegionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSuchRegion(id) => write!(f, "there is no region {id}"),
            Self::EmptyName => write!(f, "a region needs a name"),
            Self::LongName => write!(f, "a region's name is at most {REGION_NAME_MAX} characters"),
            Self::NoCells => write!(f, "a region needs at least one cell"),
            Self::OnRegion(name) => write!(f, "the region would land on the region {name}"),
            Self::OnTile(_) => write!(f, "the region would land on a project outside it"),
        }
    }
}

impl std::error::Error for RegionError {}

pub struct LayoutStore {
    dir: PathBuf,
    layout: Layout,
    /// Why saving is refused, when it is.
    read_only: Option<String>,
}

/// A store and anything the user should be told about how its file was found.
pub struct Loaded {
    pub store: LayoutStore,
    pub notice: Option<String>,
}

impl LayoutStore {
    /// Loads `dir/layout.json`; see the module docs for what happens when it cannot be read.
    pub fn load(dir: &Path) -> Loaded {
        let path = dir.join(FILE);
        let store = |layout, read_only| LayoutStore {
            dir: dir.to_owned(),
            layout,
            read_only,
        };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Loaded {
                    store: store(Layout::default(), None),
                    notice: None,
                };
            }
            Err(e) => {
                let why = format!(
                    "{} could not be read ({e}); changes will not be saved",
                    path.display()
                );
                return Loaded {
                    store: store(Layout::default(), Some(why.clone())),
                    notice: Some(why),
                };
            }
        };
        match migrate(&text) {
            Ok(mut layout) => {
                let notice = repair_regions(&mut layout)
                    .map(|what| format!("{} held regions Hive repaired ({what})", path.display()));
                Loaded {
                    store: store(layout, None),
                    notice,
                }
            }
            Err(Unreadable::Newer(version, mut layout)) => {
                repair_regions(&mut layout);
                let why = format!(
                    "{} was written by a newer Hive (layout version {version}); changes will not be saved",
                    path.display()
                );
                Loaded {
                    store: store(*layout, Some(why.clone())),
                    notice: Some(why),
                }
            }
            Err(Unreadable::Bad(error)) => {
                let notice = match set_aside(&path) {
                    Ok(aside) => format!(
                        "{} could not be read ({error}); it was kept as {} and Hive started with an empty layout",
                        path.display(),
                        aside.display()
                    ),
                    Err(e) => {
                        let why = format!(
                            "{} could not be read ({error}) or moved aside ({e}); changes will not be saved",
                            path.display()
                        );
                        return Loaded {
                            store: store(Layout::default(), Some(why.clone())),
                            notice: Some(why),
                        };
                    }
                };
                Loaded {
                    store: store(Layout::default(), None),
                    notice: Some(notice),
                }
            }
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Why saving is refused, if it is.
    pub fn read_only(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    pub fn is_hidden(&self, project: &str) -> bool {
        self.layout.projects.get(project).is_some_and(|p| p.hidden)
    }

    /// Projects that are hidden, by key.
    pub fn hidden(&self) -> Vec<&str> {
        let hidden = self.layout.projects.iter().filter(|(_, p)| p.hidden);
        hidden.map(|(key, _)| key.as_str()).collect()
    }

    pub fn set_hidden(&mut self, project: &str, hidden: bool) {
        self.edit(project, |p| p.hidden = hidden);
    }

    /// The projects pinned to the rail, in the order pinned or moved.
    pub fn pinned(&self) -> &[String] {
        &self.layout.pinned
    }

    /// Pins a project after the others, or unpins it; whether that changed anything (a pinned
    /// project keeps its spot when pinned again).
    pub fn set_pinned(&mut self, project: &str, pinned: bool) -> bool {
        let at = self.layout.pinned.iter().position(|p| p == project);
        match (pinned, at) {
            (true, None) => self.layout.pinned.push(project.to_owned()),
            (false, Some(at)) => {
                self.layout.pinned.remove(at);
            }
            _ => return false,
        }
        true
    }

    /// Moves a pinned project to just before the pinned project `before`, or to the end with
    /// `None` (Phase 7b.5: pins are reordered by hand). Places are named by project, not by index,
    /// because the list also keeps the pins of projects not shown. Whether that changed anything:
    /// a project not pinned, a `before` not pinned or the project itself, or a move to where it
    /// already is changes nothing.
    pub fn move_pin(&mut self, project: &str, before: Option<&str>) -> bool {
        let pins = &mut self.layout.pinned;
        let Some(from) = pins.iter().position(|p| p == project) else {
            return false;
        };
        // A `before` of the project itself is not found once it is taken out, so it is no move.
        let mut next = pins.clone();
        let moved = next.remove(from);
        let to = match before {
            None => next.len(),
            Some(b) => match next.iter().position(|p| p == b) {
                Some(at) => at,
                None => return false,
            },
        };
        next.insert(to, moved);
        if next == *pins {
            return false;
        }
        *pins = next;
        true
    }

    /// The name the user gave `project`, if any.
    pub fn alias(&self, project: &str) -> Option<&str> {
        self.layout.projects.get(project)?.alias.as_deref()
    }

    pub fn set_alias(&mut self, project: &str, alias: Option<String>) {
        self.edit(project, |p| p.alias = alias);
    }

    /// The project `project` shows inside, while it counts: the parent is among `present`, is
    /// shown, and is no sub-project itself. Anything else leaves `project` a project of its own.
    pub fn parent_of<'a>(&'a self, project: &str, present: &[&str]) -> Option<&'a str> {
        self.counted_parent(project, present, PARENT_DEPTH)
    }

    /// [`Self::parent_of`] with `depth` steps left: the parent counts when it stands alone
    /// itself, by this same rule (the 7b.19 review and its re-review). A stored loop ends where
    /// the steps do.
    fn counted_parent<'a>(&'a self, project: &str, present: &[&str], depth: u8) -> Option<&'a str> {
        let parent = self.layout.projects.get(project)?.parent.as_deref()?;
        let counts = depth > 0
            && parent != project
            && present.contains(&parent)
            && !self.is_hidden(parent)
            && self.counted_parent(parent, present, depth - 1).is_none();
        counts.then_some(parent)
    }

    /// Where a project with no cell goes back to: beside the nearest project up its stored chain
    /// that has a cell (the re-review: not out by the origin).
    pub fn stored_parent_cell(&self, project: &str) -> Option<Cell> {
        let mut at = project;
        for _ in 0..PARENT_DEPTH {
            let parent = self.layout.projects.get(at)?.parent.as_deref()?;
            if let Some(cell) = self.layout.projects.get(parent).and_then(|p| p.cell) {
                return Some(cell);
            }
            at = parent;
        }
        None
    }

    pub fn set_parent(&mut self, project: &str, parent: Option<String>) {
        self.edit(project, |p| p.parent = parent);
    }

    pub fn set_cell(&mut self, project: &str, cell: Option<Cell>) {
        self.edit(project, |p| p.cell = cell);
    }

    /// Where each session sits in the project's Focus view, by session id.
    pub fn session_cells(&self, project: &str) -> BTreeMap<String, Cell> {
        let project = self.layout.projects.get(project);
        project.map(|p| p.sessions.clone()).unwrap_or_default()
    }

    pub fn set_session_cells(&mut self, project: &str, cells: BTreeMap<String, Cell>) {
        self.edit(project, |p| p.sessions = cells);
    }

    pub fn regions(&self) -> &[Region] {
        &self.layout.regions
    }

    /// Paints a new region over `cells`, taking them from any region that held them, and
    /// returns its id.
    pub fn create_region(&mut self, name: &str, cells: &[Cell]) -> Result<String, RegionError> {
        let name = region_name(name)?;
        let cells = region_cells(cells)?;
        let number = self
            .layout
            .regions
            .iter()
            .filter_map(|r| r.id.strip_prefix('r')?.parse::<u64>().ok())
            .max()
            .map_or(1, |n| n + 1);
        let tint = self
            .layout
            .regions
            .iter()
            .map(|r| r.tint)
            .max()
            .map_or(0, |t| t + 1);
        let id = format!("r{number}");
        self.claim(&id, &cells);
        self.layout.regions.push(Region {
            id: id.clone(),
            name,
            tint,
            cells,
        });
        Ok(id)
    }

    /// Renames a region, repaints it, or both. Repainting takes the new cells from any region
    /// that held them; a region left with no cells is dropped.
    pub fn update_region(
        &mut self,
        id: &str,
        name: Option<&str>,
        cells: Option<&[Cell]>,
    ) -> Result<(), RegionError> {
        if !self.layout.regions.iter().any(|r| r.id == id) {
            return Err(RegionError::NoSuchRegion(id.to_owned()));
        }
        let name = name.map(region_name).transpose()?;
        let cells = cells.map(region_cells).transpose()?;
        if let Some(cells) = &cells {
            self.claim(id, cells);
        }
        let region = self.layout.regions.iter_mut().find(|r| r.id == id);
        let region = region.expect("checked above, and claim never drops the region it paints");
        if let Some(name) = name {
            region.name = name;
        }
        if let Some(cells) = cells {
            region.cells = cells;
        }
        Ok(())
    }

    /// Removes a region; its tiles stay where they are, outside any region. Its pin and its fold
    /// in the rail go with it.
    pub fn delete_region(&mut self, id: &str) -> Result<(), RegionError> {
        let before = self.layout.regions.len();
        self.layout.regions.retain(|r| r.id != id);
        if self.layout.regions.len() == before {
            return Err(RegionError::NoSuchRegion(id.to_owned()));
        }
        self.forget_group(id);
        Ok(())
    }

    /// Where each session sits in a set's Focus view (item 207), by the set's key; `None` before
    /// the set first showed.
    pub fn set_cells(&self, key: &str) -> Option<&BTreeMap<String, Cell>> {
        self.layout.focus_sets.get(key)
    }

    pub fn set_set_cells(&mut self, key: &str, cells: BTreeMap<String, Cell>) {
        self.layout.focus_sets.insert(key.to_owned(), cells);
    }

    /// The groups the user made in the rail (item 197).
    pub fn groups(&self) -> &[RailGroup] {
        &self.layout.groups
    }

    /// The groups folded in the rail, by id.
    pub fn folded(&self) -> &BTreeSet<String> {
        &self.layout.folded
    }

    /// Makes an empty group in the rail and returns its id.
    pub fn create_group(&mut self, name: &str) -> Result<String, String> {
        let name = group_name(name)?;
        let number = self
            .layout
            .groups
            .iter()
            .filter_map(|g| g.id.strip_prefix('g')?.parse::<u64>().ok())
            .max()
            .map_or(1, |n| n + 1);
        let id = format!("g{number}");
        self.layout.groups.push(RailGroup {
            id: id.clone(),
            name,
            members: Vec::new(),
        });
        Ok(id)
    }

    pub fn rename_group(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = group_name(name)?;
        let group = self.layout.groups.iter_mut().find(|g| g.id == id);
        let group = group.ok_or_else(|| format!("there is no group {id}"))?;
        group.name = name;
        Ok(())
    }

    /// Removes a group the user made; its projects go back to where they were shown before.
    pub fn delete_group(&mut self, id: &str) -> Result<(), String> {
        let before = self.layout.groups.len();
        self.layout.groups.retain(|g| g.id != id);
        if self.layout.groups.len() == before {
            return Err(format!("there is no group {id}"));
        }
        self.forget_group(id);
        Ok(())
    }

    /// The group the user made that holds `project`, if any.
    pub fn group_of(&self, project: &str) -> Option<&str> {
        let held = self
            .layout
            .groups
            .iter()
            .find(|g| g.members.iter().any(|m| m == project));
        held.map(|g| g.id.as_str())
    }

    /// Puts `project` in the group the user made `group` (at its end), taking it out of any other,
    /// or out of all of them with `None`. Whether that changed anything.
    pub fn set_group(&mut self, project: &str, group: Option<&str>) -> Result<bool, String> {
        if let Some(id) = group
            && !self.layout.groups.iter().any(|g| g.id == id)
        {
            return Err(format!("there is no group {id}"));
        }
        if self.group_of(project) == group {
            return Ok(false);
        }
        for g in &mut self.layout.groups {
            g.members.retain(|m| m != project);
        }
        if let Some(id) = group
            && let Some(g) = self.layout.groups.iter_mut().find(|g| g.id == id)
        {
            g.members.push(project.to_owned());
        }
        Ok(true)
    }

    /// Folds or unfolds a group in the rail, a region's included; whether that changed anything.
    pub fn set_folded(&mut self, id: &str, folded: bool) -> Result<bool, String> {
        if !self.is_group(id) {
            return Err(format!("there is no group {id}"));
        }
        Ok(if folded {
            self.layout.folded.insert(id.to_owned())
        } else {
            self.layout.folded.remove(id)
        })
    }

    /// A group of the rail by this id: one the user made, or a region.
    pub fn is_group(&self, id: &str) -> bool {
        self.layout.groups.iter().any(|g| g.id == id)
            || self.layout.regions.iter().any(|r| r.id == id)
    }

    /// Moves region `id`'s cells by `offset`, and every project on them, shown or not, so a
    /// hidden project comes back with its region. Checks nothing: [`LayoutStore::move_region`]
    /// holds the rules.
    pub(crate) fn shift_region(&mut self, id: &str, offset: Cell) {
        let by = |c: Cell| Cell {
            q: c.q + offset.q,
            r: c.r + offset.r,
        };
        let Some(region) = self.layout.regions.iter_mut().find(|r| r.id == id) else {
            return;
        };
        let cells: std::collections::HashSet<Cell> = region.cells.iter().copied().collect();
        region.cells = region.cells.iter().map(|&c| by(c)).collect();
        region.cells.sort_by_key(|c| (c.r, c.q));
        for project in self.layout.projects.values_mut() {
            if let Some(cell) = project.cell.filter(|c| cells.contains(c)) {
                project.cell = Some(by(cell));
            }
        }
    }

    /// Takes `cells` from every region but `id`, dropping a region that loses its last cell.
    fn claim(&mut self, id: &str, cells: &[Cell]) {
        for region in self.layout.regions.iter_mut().filter(|r| r.id != id) {
            region.cells.retain(|c| !cells.contains(c));
        }
        let dropped: Vec<String> = self
            .layout
            .regions
            .iter()
            .filter(|r| r.id != id && r.cells.is_empty())
            .map(|r| r.id.clone())
            .collect();
        self.layout
            .regions
            .retain(|r| r.id == id || !r.cells.is_empty());
        for gone in &dropped {
            self.forget_group(gone);
        }
    }

    /// Takes what is kept under a group's id away with it: its pin, its fold and its Focus set's
    /// cells. Ids come back (the next region is the highest number plus one), so nothing of an old
    /// group may wait for a new one (7b.21 review finding 3).
    fn forget_group(&mut self, id: &str) {
        self.layout.pinned.retain(|p| p != id);
        self.layout.folded.remove(id);
        self.layout.focus_sets.remove(id);
    }

    pub(crate) fn edit(&mut self, project: &str, change: impl FnOnce(&mut ProjectLayout)) {
        let entry = self.layout.projects.entry(project.to_owned()).or_default();
        change(entry);
        if *entry == ProjectLayout::default() {
            self.layout.projects.remove(project);
        }
    }

    /// Writes the layout: to a temporary file, which then replaces `layout.json`.
    pub fn save(&self) -> io::Result<()> {
        if let Some(why) = &self.read_only {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone()));
        }
        write_whole(&self.dir, FILE, &self.layout)
    }
}

/// A group's name as kept: trimmed, not empty, at most [`GROUP_NAME_MAX`] characters.
fn group_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a group needs a name".into());
    }
    if name.chars().count() > GROUP_NAME_MAX {
        return Err(format!(
            "a group's name is at most {GROUP_NAME_MAX} characters"
        ));
    }
    Ok(name.to_owned())
}

/// Writes `value` as `dir/name`'s whole JSON: to a temporary file, which then replaces it, so a
/// crash mid-write leaves the old file whole. Refuses a `dir` inside the Claude data directory
/// (pillar 1). Hive's own files (the layout, the settings) are written only through here.
pub(crate) fn write_whole(dir: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    text.push('\n');
    write_whole_bytes(dir, name, text.as_bytes())
}

/// [`write_whole`] for a file that is not one JSON value: an Antigravity session's rows, one JSON
/// line each (7b.38).
pub(crate) fn write_whole_bytes(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    if let Some(root) = ClaudeRoot::for_current_user()
        && inside(dir, root.dir())
    {
        // Pillar 1: Hive never writes in the Claude data directory.
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is inside the Claude data directory", dir.display()),
        ));
    }
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{name}.tmp"));
    // On the disk before it takes the old file's place (7b.43): a rename can outlive a power
    // loss that the text behind it did not, leaving the file there and empty.
    let mut file = fs::File::create(&temp)?;
    io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, dir.join(name))
}

/// Moves a file that cannot be read aside, as `<name>.bad-<seconds>`, and says where.
pub(crate) fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".bad-{seconds}"));
    let aside = path.with_file_name(name);
    fs::rename(path, &aside)?;
    Ok(aside)
}

/// Makes a file's regions what Hive writes, since the file may have been edited by hand: cells in
/// reading order without repeats, a cell claimed by an earlier region taken from a later one, no
/// empty region, no repeated id. Returns what was repaired, if anything.
fn repair_regions(layout: &mut Layout) -> Option<String> {
    let mut repairs = Vec::new();
    let mut claimed = std::collections::HashSet::new();
    let mut ids = std::collections::HashSet::new();
    let mut next = layout
        .regions
        .iter()
        .filter_map(|r| r.id.strip_prefix('r')?.parse::<u64>().ok())
        .max()
        .map_or(1, |n| n + 1);
    let mut kept = Vec::new();
    for mut region in std::mem::take(&mut layout.regions) {
        let written = region.cells.clone();
        region.cells.sort_by_key(|c| (c.r, c.q));
        region.cells.dedup();
        region.cells.retain(|c| claimed.insert(*c));
        if region.cells != written {
            repairs.push(format!("cells of {}", region.id));
        }
        if region.cells.is_empty() {
            repairs.push(format!("{} dropped, no cells left", region.id));
            continue;
        }
        if !ids.insert(region.id.clone()) {
            let id = format!("r{next}");
            next += 1;
            repairs.push(format!("a second {} renamed {id}", region.id));
            ids.insert(id.clone());
            region.id = id;
        }
        kept.push(region);
    }
    layout.regions = kept;
    (!repairs.is_empty()).then(|| repairs.join(", "))
}

fn region_name(name: &str) -> Result<String, RegionError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(RegionError::EmptyName);
    }
    if name.chars().count() > REGION_NAME_MAX {
        return Err(RegionError::LongName);
    }
    Ok(name.to_owned())
}

/// The cells in reading order (row, then column), without repeats.
fn region_cells(cells: &[Cell]) -> Result<Vec<Cell>, RegionError> {
    let mut cells = cells.to_vec();
    cells.sort_by_key(|c| (c.r, c.q));
    cells.dedup();
    if cells.is_empty() {
        return Err(RegionError::NoCells);
    }
    Ok(cells)
}

enum Unreadable {
    /// A version this Hive does not know, and what could be read of it.
    Newer(u32, Box<Layout>),
    Bad(String),
}

/// Reads any version of the file into today's [`Layout`].
fn migrate(text: &str) -> Result<Layout, Unreadable> {
    let value: Value = serde_json::from_str(text).map_err(|e| Unreadable::Bad(e.to_string()))?;
    let version = value
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| Unreadable::Bad("no numeric `version`".into()))?;
    let read =
        |value: &Value| Layout::deserialize(value).map_err(|e| Unreadable::Bad(e.to_string()));
    match version {
        // Version 2 added `regions`, version 3 the sessions' cells and version 4 the pins; an
        // older file holds none of the later ones, whatever it has under those names.
        1..=3 => {
            let mut layout = read(&value)?;
            if version == 1 {
                layout.regions.clear();
            }
            if version <= 2 {
                for project in layout.projects.values_mut() {
                    project.sessions.clear();
                }
                layout
                    .projects
                    .retain(|_, p| *p != ProjectLayout::default());
            }
            layout.pinned.clear();
            layout.groups.clear();
            layout.folded.clear();
            layout.focus_sets.clear();
            layout.version = LAYOUT_VERSION;
            Ok(layout)
        }
        // Version 5 added the names and sub-projects, which a version 4 file reads as none, and
        // version 6 the rail's groups and folds (item 197), which a version 4 or 5 file reads as
        // none.
        4..=6 => {
            let mut layout = read(&value)?;
            if version <= 5 {
                layout.groups.clear();
                layout.folded.clear();
                layout.focus_sets.clear();
            }
            layout.version = LAYOUT_VERSION;
            Ok(layout)
        }
        newer if newer > u64::from(LAYOUT_VERSION) => {
            let mut layout = Layout::deserialize(&value).unwrap_or_default();
            layout.version = LAYOUT_VERSION;
            Err(Unreadable::Newer(newer as u32, Box::new(layout)))
        }
        older => Err(Unreadable::Bad(format!("unknown layout version {older}"))),
    }
}

/// Whether `dir` is `root` or inside it, ignoring case (Windows paths are case-insensitive).
/// Both are resolved first, so another spelling of a place inside the root (`..`, a short
/// name, a link) is still inside it.
pub(crate) fn inside(dir: &Path, root: &Path) -> bool {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(&resolve(dir)).starts_with(lower(&resolve(root)))
}

/// `path` made absolute and walked one part at a time: wherever the path so far exists it is
/// replaced by what the file system says it is (links, short names, real case, and `..` as the
/// OS takes it: through a link on Unix, by spelling on Windows); while it does not exist yet,
/// `.` and `..` are folded by spelling. A missing folder's `..` can climb back into folders
/// that exist, so this is checked after every part, not once.
fn resolve(path: &Path) -> PathBuf {
    let absolute = match std::env::current_dir() {
        Ok(cwd) if path.is_relative() => cwd.join(path),
        _ => path.to_owned(),
    };
    let mut out = PathBuf::new();
    for part in absolute.components() {
        match part {
            // A drive prefix alone ("C:") would canonicalize to that drive's current folder.
            Component::Prefix(_) | Component::RootDir => out.push(part),
            Component::CurDir => {}
            // What is built so far is already resolved wherever it exists (a link replaced by
            // its target), so dropping its last part is the `..` the OS would take.
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => {
                out.push(name);
                if let Ok(real) = fs::canonicalize(&out) {
                    out = real;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(q: i32, r: i32) -> Option<Cell> {
        Some(Cell { q, r })
    }

    #[test]
    fn a_missing_file_is_an_empty_layout_and_saves_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Hive");
        let Loaded { mut store, notice } = LayoutStore::load(&dir);
        assert_eq!((store.layout(), notice), (&Layout::default(), None));
        store.set_hidden("E:\\a", true);
        store.set_cell("E:\\b", cell(2, -1));
        store.save().unwrap();
        let text = fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(
            text.contains(&format!("\"version\": {LAYOUT_VERSION}")),
            "{text}"
        );
        let again = LayoutStore::load(&dir);
        assert_eq!(again.notice, None);
        assert_eq!(again.store.layout(), store.layout());
        assert!(again.store.is_hidden("E:\\a"));
        assert_eq!(again.store.hidden(), ["E:\\a"]);
        assert_eq!(again.store.layout().projects["E:\\b"].cell, cell(2, -1));
        assert!(!dir.join(format!("{FILE}.tmp")).exists());
    }

    #[test]
    fn a_project_back_at_the_default_leaves_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        store.set_hidden("p", true);
        store.set_cell("p", cell(0, 0));
        store.set_hidden("p", false);
        assert!(store.layout().projects.contains_key("p"));
        store.set_cell("p", None);
        assert!(store.layout().projects.is_empty());
    }

    #[test]
    fn an_unreadable_file_is_moved_aside() {
        for bad in [
            "{not json",
            r#"{"projects": {}}"#,
            r#"{"version": 0}"#,
            r#"{"version": 1, "projects": {"p": {"hidden": "yes"}}}"#,
        ] {
            let tmp = tempfile::tempdir().unwrap();
            fs::write(tmp.path().join(FILE), bad).unwrap();
            let Loaded { mut store, notice } = LayoutStore::load(tmp.path());
            assert!(
                notice.as_deref().is_some_and(|n| n.contains("kept as")),
                "{bad}: {notice:?}"
            );
            assert_eq!(store.layout(), &Layout::default());
            let aside: Vec<_> = fs::read_dir(tmp.path())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert!(
                aside.iter().any(|n| n.starts_with("layout.json.bad-")),
                "{aside:?}"
            );
            assert_eq!(
                fs::read_to_string(
                    tmp.path().join(
                        aside
                            .iter()
                            .find(|n| n.starts_with("layout.json.bad-"))
                            .unwrap()
                    )
                )
                .unwrap(),
                bad
            );
            store.set_hidden("p", true);
            store.save().unwrap();
        }
    }

    #[test]
    fn a_newer_file_is_read_and_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let newer = r#"{"version": 9, "projects": {"p": {"hidden": true, "regions": [1]}}, "future": true}"#;
        fs::write(tmp.path().join(FILE), newer).unwrap();
        let Loaded { mut store, notice } = LayoutStore::load(tmp.path());
        assert!(notice.unwrap().contains("newer Hive (layout version 9)"));
        assert!(store.is_hidden("p"), "what could be read is used");
        store.set_hidden("q", true);
        let error = store.save().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(store.read_only().is_some());
        assert_eq!(fs::read_to_string(tmp.path().join(FILE)).unwrap(), newer);
    }

    #[test]
    fn unknown_fields_in_a_current_file_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join(FILE), r#"{"version": 1, "extra": 1, "projects": {"p": {"cell": {"q": 1, "r": 2}, "note": "x"}}}"#).unwrap();
        let Loaded { store, notice } = LayoutStore::load(tmp.path());
        assert_eq!(notice, None);
        assert_eq!(store.layout().projects["p"].cell, cell(1, 2));
    }

    #[test]
    fn a_version_1_file_migrates_with_no_regions() {
        let tmp = tempfile::tempdir().unwrap();
        let v1 = r#"{"version": 1, "projects": {"E:\\a": {"hidden": true}, "E:\\b": {"cell": {"q": -1, "r": 2}}}}"#;
        fs::write(tmp.path().join(FILE), v1).unwrap();
        let Loaded { store, notice } = LayoutStore::load(tmp.path());
        assert_eq!(notice, None);
        assert_eq!(store.layout().version, LAYOUT_VERSION);
        assert!(store.regions().is_empty());
        assert!(store.is_hidden("E:\\a"));
        assert_eq!(store.layout().projects["E:\\b"].cell, cell(-1, 2));
        assert_eq!(
            fs::read_to_string(tmp.path().join(FILE)).unwrap(),
            v1,
            "loading never writes"
        );
        store.save().unwrap();
        let text = fs::read_to_string(tmp.path().join(FILE)).unwrap();
        assert!(
            text.contains(&format!("\"version\": {LAYOUT_VERSION}")),
            "{text}"
        );
        assert!(text.contains("\"regions\": []"), "{text}");
        assert_eq!(LayoutStore::load(tmp.path()).store.layout(), store.layout());
    }

    /// A version 1 file never held regions, so anything under that name is not one.
    #[test]
    fn a_version_1_file_with_a_regions_key_keeps_none() {
        let tmp = tempfile::tempdir().unwrap();
        let v1 = r#"{"version": 1, "regions": [{"id": "r1", "name": "x", "tint": 0, "cells": [{"q": 0, "r": 0}]}]}"#;
        fs::write(tmp.path().join(FILE), v1).unwrap();
        assert!(LayoutStore::load(tmp.path()).store.regions().is_empty());
    }

    /// Version 3 added the sessions' cells in the Focus view; a version 2 file has none, so
    /// anything under that name is not one, and a project left at the default goes.
    #[test]
    fn a_version_2_file_migrates_with_no_session_cells() {
        let tmp = tempfile::tempdir().unwrap();
        let v2 = r#"{"version": 2, "projects": {"E:\\a": {"cell": {"q": 0, "r": 1}, "sessions": {"s1": {"q": 0, "r": 0}}}, "E:\\b": {"sessions": {"s2": {"q": 1, "r": 0}}}}, "regions": []}"#;
        fs::write(tmp.path().join(FILE), v2).unwrap();
        let Loaded { store, notice } = LayoutStore::load(tmp.path());
        assert_eq!(notice, None);
        assert_eq!(store.layout().version, LAYOUT_VERSION);
        assert_eq!(store.layout().projects["E:\\a"].cell, cell(0, 1));
        assert!(store.session_cells("E:\\a").is_empty());
        assert!(!store.layout().projects.contains_key("E:\\b"));
    }

    /// Version 4 added the pins; a version 3 file has none, so anything under that name is not
    /// one, and its sessions' cells stay.
    #[test]
    fn a_version_3_file_migrates_with_no_pins() {
        let tmp = tempfile::tempdir().unwrap();
        let v3 = r#"{"version": 3, "projects": {"E:\\a": {"cell": {"q": 0, "r": 1}, "sessions": {"s1": {"q": 0, "r": 0}}}}, "regions": [], "pinned": ["E:\\a"]}"#;
        fs::write(tmp.path().join(FILE), v3).unwrap();
        let Loaded { store, notice } = LayoutStore::load(tmp.path());
        assert_eq!(notice, None);
        assert_eq!(store.layout().version, LAYOUT_VERSION);
        assert!(store.pinned().is_empty());
        assert_eq!(store.session_cells("E:\\a").len(), 1);
    }

    #[test]
    fn pins_keep_their_order_and_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        assert!(store.set_pinned("E:\\b", true));
        assert!(store.set_pinned("E:\\a", true));
        assert!(
            !store.set_pinned("E:\\b", true),
            "pinned again keeps its spot"
        );
        assert!(!store.set_pinned("E:\\c", false), "not pinned");
        store.save().unwrap();
        let mut again = LayoutStore::load(tmp.path()).store;
        assert_eq!(again.pinned(), ["E:\\b", "E:\\a"]);
        assert!(again.set_pinned("E:\\b", false));
        assert_eq!(again.pinned(), ["E:\\a"]);
    }

    #[test]
    fn a_pin_moves_before_another_or_to_the_end_and_the_order_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        for p in ["E:\\a", "E:\\b", "E:\\c", "E:\\d"] {
            store.set_pinned(p, true);
        }
        assert!(store.move_pin("E:\\d", Some("E:\\b")));
        assert_eq!(store.pinned(), ["E:\\a", "E:\\d", "E:\\b", "E:\\c"]);
        assert!(store.move_pin("E:\\a", None));
        assert_eq!(store.pinned(), ["E:\\d", "E:\\b", "E:\\c", "E:\\a"]);
        // Down: before the one after its new place.
        assert!(store.move_pin("E:\\d", Some("E:\\c")));
        assert_eq!(store.pinned(), ["E:\\b", "E:\\d", "E:\\c", "E:\\a"]);
        store.save().unwrap();
        assert_eq!(
            LayoutStore::load(tmp.path()).store.pinned(),
            ["E:\\b", "E:\\d", "E:\\c", "E:\\a"]
        );
    }

    #[test]
    fn a_pin_move_that_names_nothing_pinned_or_goes_nowhere_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        store.set_pinned("E:\\a", true);
        store.set_pinned("E:\\b", true);
        assert!(!store.move_pin("E:\\z", None), "not pinned");
        assert!(
            !store.move_pin("E:\\a", Some("E:\\z")),
            "before is not pinned"
        );
        assert!(!store.move_pin("E:\\a", Some("E:\\a")), "before itself");
        assert!(!store.move_pin("E:\\a", Some("E:\\b")), "already there");
        assert!(!store.move_pin("E:\\b", None), "already last");
        assert_eq!(store.pinned(), ["E:\\a", "E:\\b"]);
    }

    #[test]
    fn session_cells_round_trip_and_stay_out_of_the_file_when_none() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        store.set_cell("E:\\a", cell(0, 0));
        store.save().unwrap();
        let text = fs::read_to_string(tmp.path().join(FILE)).unwrap();
        assert!(!text.contains("sessions"), "{text}");
        let cells: BTreeMap<String, Cell> = [("s1".to_owned(), Cell { q: 1, r: 0 })].into();
        store.set_session_cells("E:\\a", cells.clone());
        store.save().unwrap();
        let again = LayoutStore::load(tmp.path()).store;
        assert_eq!(again.session_cells("E:\\a"), cells);
        // Cleared, a project otherwise at the default leaves the file.
        store.set_cell("E:\\b", None);
        store.set_session_cells("E:\\b", [("s2".to_owned(), Cell { q: 0, r: 0 })].into());
        store.set_session_cells("E:\\b", BTreeMap::new());
        assert!(!store.layout().projects.contains_key("E:\\b"));
    }

    #[test]
    fn regions_round_trip_and_number_their_ids_and_tints() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        let a = store
            .create_region("  Active dev ", &[cell(1, 0).unwrap(), cell(0, 0).unwrap()])
            .unwrap();
        let b = store
            .create_region("Archive", &[cell(5, 5).unwrap()])
            .unwrap();
        assert_eq!((a.as_str(), b.as_str()), ("r1", "r2"));
        let first = &store.regions()[0];
        assert_eq!(first.name, "Active dev", "names are trimmed");
        assert_eq!(first.tint, 0);
        assert_eq!(store.regions()[1].tint, 1);
        store.delete_region("r1").unwrap();
        let c = store.create_region("Mods", &[cell(9, 9).unwrap()]).unwrap();
        assert_eq!(c, "r3", "numbered past the highest id");
        assert_eq!(store.regions()[1].tint, 2);
        store.save().unwrap();
        assert_eq!(LayoutStore::load(tmp.path()).store.layout(), store.layout());
    }

    #[test]
    fn region_cells_are_kept_in_reading_order_without_repeats() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        let cells = [cell(2, 1), cell(0, 0), cell(-3, 1), cell(0, 0), cell(5, -1)];
        let cells: Vec<Cell> = cells.into_iter().flatten().collect();
        store.create_region("x", &cells).unwrap();
        let expected = [cell(5, -1), cell(0, 0), cell(-3, 1), cell(2, 1)];
        let expected: Vec<Cell> = expected.into_iter().flatten().collect();
        assert_eq!(store.regions()[0].cells, expected);
    }

    #[test]
    fn painting_takes_cells_from_other_regions_and_drops_an_emptied_one() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        let (c00, c10, c20) = (
            cell(0, 0).unwrap(),
            cell(1, 0).unwrap(),
            cell(2, 0).unwrap(),
        );
        store.create_region("a", &[c00, c10]).unwrap();
        store.create_region("b", &[c20]).unwrap();
        store.create_region("c", &[c10]).unwrap();
        assert_eq!(store.regions()[0].cells, [c00], "a lost the cell c took");
        store.update_region("r3", None, Some(&[c10, c20])).unwrap();
        let ids: Vec<&str> = store.regions().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["r1", "r3"], "b lost its last cell and was dropped");
        assert_eq!(store.regions()[1].cells, [c10, c20]);
    }

    #[test]
    fn region_edits_refuse_bad_input_and_change_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        let c00 = cell(0, 0).unwrap();
        assert_eq!(
            store.create_region(" ", &[c00]),
            Err(RegionError::EmptyName)
        );
        assert_eq!(store.create_region("x", &[]), Err(RegionError::NoCells));
        let long = "n".repeat(REGION_NAME_MAX + 1);
        assert_eq!(
            store.create_region(&long, &[c00]),
            Err(RegionError::LongName)
        );
        let at_limit = "n".repeat(REGION_NAME_MAX);
        store.create_region(&at_limit, &[c00]).unwrap();
        let before = store.layout().clone();
        assert_eq!(
            store.update_region("r9", Some("y"), None),
            Err(RegionError::NoSuchRegion("r9".into()))
        );
        assert_eq!(
            store.update_region("r1", Some(""), Some(&[cell(4, 4).unwrap()])),
            Err(RegionError::EmptyName)
        );
        assert_eq!(
            store.update_region("r1", None, Some(&[])),
            Err(RegionError::NoCells)
        );
        assert_eq!(
            store.delete_region("r9"),
            Err(RegionError::NoSuchRegion("r9".into()))
        );
        assert_eq!(store.layout(), &before);
        store.update_region("r1", Some("Renamed"), None).unwrap();
        assert_eq!(store.regions()[0].name, "Renamed");
        assert_eq!(store.regions()[0].cells, [c00], "a rename keeps the cells");
    }

    #[test]
    fn inside_compares_whole_components_ignoring_case() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Data-Root");
        fs::create_dir_all(&root).unwrap();
        assert!(inside(&root, &root));
        assert!(inside(&tmp.path().join("data-root").join("hive"), &root));
        assert!(!inside(&tmp.path().join("AppData").join("Hive"), &root));
        assert!(!inside(&tmp.path().join("Data-Root-other"), &root));
    }

    /// R2-4: on Unix the kernel resolves `link/..` through the link, so the guard must too.
    #[cfg(unix)]
    #[test]
    fn r2_4_dot_dot_after_a_link_goes_through_the_link() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        fs::create_dir_all(root.join("inner")).unwrap();
        std::os::unix::fs::symlink(root.join("inner"), tmp.path().join("link")).unwrap();
        let through = tmp.path().join("link").join("..").join("hive");
        assert!(inside(&through, &root), "{}", through.display());
    }

    /// R3-1: a missing folder's `..` climbs back into folders that exist, and a link there is
    /// still resolved.
    #[cfg(unix)]
    #[test]
    fn r3_1_a_link_after_a_missing_folders_dot_dot_is_resolved() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        fs::create_dir_all(root.join("inner")).unwrap();
        std::os::unix::fs::symlink(root.join("inner"), tmp.path().join("link")).unwrap();
        let into = tmp
            .path()
            .join("missing")
            .join("..")
            .join("link")
            .join("hive");
        assert!(inside(&into, &root), "{}", into.display());
        let up = tmp
            .path()
            .join("missing")
            .join("..")
            .join("link")
            .join("..")
            .join("hive");
        assert!(inside(&up, &root), "{}", up.display());
        let away = tmp.path().join("missing").join("..").join("other");
        assert!(!inside(&away, &root), "{}", away.display());
    }

    /// F9: another spelling of a place inside the root is still inside it.
    #[test]
    fn f9_inside_sees_through_other_spellings() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Data-Root");
        fs::create_dir_all(tmp.path().join("other")).unwrap();
        fs::create_dir_all(&root).unwrap();
        let via_parent = tmp
            .path()
            .join("other")
            .join("..")
            .join("Data-Root")
            .join("hive");
        assert!(inside(&via_parent, &root), "{}", via_parent.display());
        let via_dot = tmp.path().join(".").join("Data-Root");
        assert!(inside(&via_dot, &root), "{}", via_dot.display());
        let not_yet = tmp
            .path()
            .join("other")
            .join("..")
            .join("elsewhere")
            .join("..")
            .join("x");
        assert!(!inside(&not_yet, &root), "{}", not_yet.display());
    }

    #[test]
    fn saving_inside_the_claude_data_directory_is_refused() {
        let Some(root) = ClaudeRoot::for_current_user() else {
            return;
        };
        let dir = root.dir().join("hive-layout-must-not-exist");
        let mut store = LayoutStore::load(&dir).store;
        store.set_hidden("p", true);
        let error = store.save().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            !dir.exists(),
            "the refusal comes before anything is created"
        );
    }
}

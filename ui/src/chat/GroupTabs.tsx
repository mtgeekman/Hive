// A project's sub-projects' session tabs in its tab bar (item 178, from the user's check): a toggle
// beside the tabs of a project that holds sub-projects shows them in a row of their own, each
// tab saying which project it is in, and hides them again. The row stays while one of those
// sessions shows, holding the rest of the group: the project and its other sub-projects.

import type { SessionSummary, Tile } from "../generated/core";
import { useHive } from "../store";
import { Tip } from "../chrome/Tip";
import { sessionName, tabsFor, tabState } from "./Tabs";

const NO_TILES: Tile[] = [];
const NO_IDS: string[] = [];

/** The project a group belongs to, for `project`: itself, or the project it is inside. */
export function groupOf(project: string, tiles: Tile[]): { parent: string; members: Tile[] } | null {
  const here = tiles.find((t) => t.key === project);
  if (!here) return null;
  const parent = here.parent ?? here.key;
  const members = tiles.filter((t) => t.key === parent || t.parent === parent);
  return members.length > 1 ? { parent, members } : null;
}

export function GroupTabs({ project, current }: { project: string; current: string }) {
  const tiles = useHive((s) => s.overview?.tiles ?? NO_TILES);
  const subTabs = useHive((s) => s.settings?.subTabs ?? NO_IDS);
  const setSubTabs = useHive((s) => s.setSubTabs);
  const hiddenAll = useHive((s) => s.settings?.hiddenSessions);
  const pinnedAll = useHive((s) => s.settings?.pinnedSessions);
  const live = useHive((s) => s.live);
  const openSession = useHive((s) => s.openSession);
  const group = groupOf(project, tiles);
  if (!group) return null;
  const shown = subTabs.includes(group.parent);
  const parentName = group.members.find((t) => t.key === group.parent)?.name ?? group.parent;
  // Each other project's strip as its own tab bar would show it: pins first, hidden left out.
  const others = group.members.filter((t) => t.key !== project);
  const tabs: { tile: Tile; session: SessionSummary }[] = shown
    ? others.flatMap((tile) =>
        tabsFor(tile.sessions, "", pinnedAll?.[tile.key] ?? NO_IDS, hiddenAll?.[tile.key] ?? NO_IDS).shown.map((session) => ({ tile, session })),
      )
    : [];
  const label = project === group.parent ? "sub-projects'" : `${parentName}'s group's`;
  return (
    <div className="group-tabs" role="tablist" aria-label={`Sessions in ${parentName}'s sub-projects`}>
      <Tip text={shown ? `Hide the ${label} sessions` : `Show the ${label} sessions here`}>
        <button type="button" className="button bare group-toggle" aria-pressed={shown} onClick={() => void setSubTabs(group.parent, !shown)}>
          {shown ? "Hide" : "Show"} {project === group.parent ? `sub-projects (${others.length})` : `${parentName} and its sub-projects`}
        </button>
      </Tip>
      {tabs.map(({ tile, session }) => {
        const dot = tabState(session, live[session.id]);
        return (
          <button
            key={`${tile.key} ${session.id}`}
            type="button"
            role="tab"
            aria-selected={session.id === current}
            className={`tab${session.id === current ? " current" : ""}`}
            onClick={() => openSession(tile.key, session.id)}
          >
            <span className={`tab-dot ${dot}${dot === "running" ? " pulse" : ""}`} aria-hidden="true" />
            <span className="tab-project">{tile.name} ·</span>
            <span className="tab-name">{sessionName(session)}</span>
          </button>
        );
      })}
    </div>
  );
}

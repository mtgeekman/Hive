// Test helper: finds a Hive view tile by its project's name. Since Phase 7b.5 the project rail
// also stands beside the Hive view, and its hexes are named as tiles are ("atlas, 1 live"), so a
// search by accessible name alone finds both; this one keeps to the tiles.

import { act, screen, waitFor } from "@testing-library/react";
import { useHive } from "./store";

/** The tile of the project named `name`, which must show now. */
export function getTile(name: string): HTMLElement {
  const found = screen.getAllByRole("button", { name: new RegExp(`^${name},`) }).find((el) => el.classList.contains("tile"));
  if (!found) throw new Error(`no tile named ${name}`);
  return found;
}

/** The tile of the project named `name`, once it shows. */
export function findTile(name: string): Promise<HTMLElement> {
  return waitFor(() => getTile(name));
}

/** Says a process runs `session` elsewhere, so a job with no end may still be running (item 126). */
export function markRunning(session: string) {
  act(() =>
    useHive.setState((s) => ({
      overview: s.overview && {
        ...s.overview,
        tiles: s.overview.tiles.map((t) => ({ ...t, sessions: t.sessions.map((one) => (one.id === session ? { ...one, live: "idle" as const } : one)) })),
      },
    })),
  );
}

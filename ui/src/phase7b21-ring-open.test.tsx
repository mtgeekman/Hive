// Phase 7b.21 item 208: a subagent's hex in a session's Focus ring opens that side job, as Open on
// its row in the details panel does; the "+N" hex selects the session, whose panel lists them all.

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

beforeEach(() => {
  useHive.setState(initial, true);
  setIpc(createFake({ now: Date.now() }));
});

afterEach(cleanup);

const core = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });

async function focus(project: string) {
  render(<App />);
  fireEvent.keyDown(await findTile(project), { key: "f" });
  await core(`${project} session 1`);
}

describe("item 208: the ring's hexes are clickable", () => {
  test("a subagent's hex opens the session with that job's sheet", async () => {
    await focus("ember");
    fireEvent.click(screen.getByRole("button", { name: "Open Explore, done · 1m" }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", session: "ember-s0" }));
    expect(useHive.getState().sheet).toMatchObject({ session: "ember-s0", kind: "job", job: { id: "ember-s0-j2", name: "Explore" } });
  });

  test("the +N hex selects its session and opens nothing", async () => {
    await focus("ember");
    fireEvent.click(screen.getByRole("button", { name: "2 more subagents; the panel lists every side job" }));
    expect(useHive.getState().view).toMatchObject({ kind: "focus" });
    expect((await core("ember session 5")).getAttribute("aria-pressed")).toBe("true");
  });

  test("an open slot is not a button", async () => {
    await focus("ember");
    const cluster = (await core("ember session 1")).closest(".cluster")!;
    expect(cluster.querySelectorAll("button.ring-hex")).toHaveLength(1);
    expect(cluster.querySelectorAll(".ring-hex.open")).toHaveLength(5);
  });
});

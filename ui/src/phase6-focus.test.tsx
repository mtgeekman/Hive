// Phase 6, the Focus view against the fake: getting there and back, the sessions and their
// rings (kinds, states, the "+N" hex), the details panel and its actions, moving sessions by
// keyboard and by drag, the glossary, and reading again when what shows changes.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { FOLLOW_EVERY_MS } from "./focus/FocusView";
import { center } from "./focus/field";
import type { SessionSummary } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const tile = findTile;
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const key = (name: string) => `E:\\dev\\${name}`;
const core = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
const panel = () => screen.getByRole("complementary", { name: "Selected session" });

/** Opens `project`'s Focus view with F on its tile, as a keyboard user would. */
async function focus(project: string) {
  render(<App />);
  fireEvent.keyDown(await tile(project), { key: "f" });
  await screen.findByRole("heading", { name: project, level: 1 });
  await screen.findByRole("region", { name: "Sessions" });
  await core(`${project} session 1`);
}

/** Ring hexes of a session's cluster, by their titles. */
function ring(name: string): string[] {
  const cluster = screen.getByRole("button", { name: new RegExp(`^${name},`) }).closest(".cluster")!;
  return [...cluster.querySelectorAll(".ring-hex")].map((h) => `${h.className.replace(/ring-hex | hex/g, "")}:${h.getAttribute("title")}`);
}

describe("the Focus view", () => {
  test("F on a tile opens it, Esc goes back, and the chat's button opens it again", async () => {
    await focus("cinder");
    expect(calls("focus ")).toEqual([`focus ${key("cinder")}`]);
    expect(screen.getByText(/E:\\dev\\cinder · 3 sessions/)).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(useHive.getState().view).toEqual({ kind: "hive" }));
    fireEvent.click(await tile("cinder"));
    fireEvent.click(await screen.findByRole("button", { name: "Focus project" }));
    await waitFor(() => expect(useHive.getState().view).toEqual({ kind: "focus", project: key("cinder") }));
    expect(calls("focus ")).toHaveLength(2);
  });

  test("the tile's menu and the palette's Shift Enter open it too", async () => {
    render(<App />);
    fireEvent.contextMenu(await tile("beacon"));
    fireEvent.click(screen.getByRole("menuitem", { name: /Focus project/ }));
    await screen.findByRole("heading", { name: "beacon", level: 1 });
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const search = await screen.findByRole("textbox", { name: "Search projects and sessions" });
    fireEvent.change(search, { target: { value: "delta" } });
    fireEvent.keyDown(search, { key: "Enter", shiftKey: true });
    await screen.findByRole("heading", { name: "delta-api", level: 1 });
  });

  // Since 7b.21 item 209 the ring holds subagents only; phase7b21-focus-ring.test.tsx pins that.
  test("each session shows its subagents by state, and more than six as +N", async () => {
    await focus("ember");
    // The fake's sessions: s0 a skill, a done subagent and a shell; s4 a skill and seven subagents.
    expect(ring("ember session 1")).toEqual([
      "done:Explore · done · 1m",
      "open:Open slot",
      "open:Open slot",
      "open:Open slot",
      "open:Open slot",
      "open:Open slot",
    ]);
    const five = ring("ember session 5");
    expect(five.slice(0, 5).every((h) => h.startsWith("done:general-purpose"))).toBe(true);
    expect(five[5]).toBe("more:2 more subagents; the panel lists every side job");
    expect(within(await core("ember session 5")).getByText("7 subagents")).toBeDefined();
    expect(within(await core("ember session 3")).getByText("no subagents")).toBeDefined();
  });

  test("a session running in another window shows its jobs running, and is followed", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await focus("atlas");
    expect(within(await core("atlas session 1")).getByText(/Running elsewhere/)).toBeDefined();
    // Its skill and its shell are listed running in the details panel; the ring holds only its
    // subagent, which is done (7b.21 item 209).
    const states = [...panel().querySelectorAll(".focus-job-line")].map((l) => l.textContent);
    expect(states).toEqual(
      expect.arrayContaining([expect.stringMatching(/^doc-reconcilerunning · 3m/), expect.stringMatching(/^cargo test --watchrunning · 9m/)]),
    );
    expect(ring("atlas session 1")[0]).toBe("done:Explore · done · 1m");
    expect(calls("followSession ")).toEqual([]);
    await act(async () => {
      vi.advanceTimersByTime(FOLLOW_EVERY_MS);
    });
    expect(calls("followSession ")).toEqual(["followSession atlas-s0"]);
  });

  test("the details panel shows the selected session, and its action opens the chat; Esc comes back", async () => {
    await focus("cinder");
    expect(within(panel()).getByText("cinder session 1")).toBeDefined();
    fireEvent.click(await core("cinder session 2"));
    expect(within(panel()).getByText("cinder session 2")).toBeDefined();
    expect((await core("cinder session 2")).getAttribute("aria-pressed")).toBe("true");
    expect(within(panel()).getByText("Side jobs · 2")).toBeDefined();
    fireEvent.click(within(panel()).getByRole("button", { name: "Resume in chat" }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", session: "cinder-s1" }));
    expect(screen.getByRole("button", { name: /Back to Focus/ })).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(useHive.getState().view).toEqual({ kind: "focus", project: key("cinder") }));
    // The selection is kept.
    expect(within(panel()).getByText("cinder session 2")).toBeDefined();
  });

  test("a session waiting on you is amber, selected first, and offers the request and Stop", async () => {
    await focus("cinder");
    act(() => {
      fake.live.ask("cinder-s2", "git commit -m x");
    });
    const waiting = await core("cinder session 3");
    await waitFor(() => expect(waiting.className).toContain("waiting"));
    expect(within(panel()).getByText("cinder session 3")).toBeDefined();
    expect(within(panel()).getByText("Needs you")).toBeDefined();
    fireEvent.click(within(panel()).getByRole("button", { name: "Review the request" }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", session: "cinder-s2" }));
    // Esc in a chat whose turn runs would stop the turn (5b); the back link returns to Focus.
    fireEvent.click(screen.getByRole("button", { name: /Back to Focus/ }));
    await waitFor(() => expect(useHive.getState().view).toEqual({ kind: "focus", project: key("cinder") }));
    expect(within(panel()).getByText("cinder session 3")).toBeDefined();
    fireEvent.click(within(panel()).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls("interrupt ")).toEqual(["interrupt cinder-s2"]));
  });

  test("Shift and an arrow move a session; an arrow moves the focus", async () => {
    await focus("cinder");
    const first = await core("cinder session 1");
    first.focus();
    fireEvent.keyDown(first, { key: "ArrowRight" });
    expect(document.activeElement).toBe(await core("cinder session 2"));
    fireEvent.keyDown(first, { key: "ArrowDown", shiftKey: true });
    await waitFor(() => expect(calls("placeSession ")).toEqual([`placeSession ${key("cinder")} cinder-s0 0,1`]));
    // Off the field (above row 0): nothing is asked.
    fireEvent.keyDown(await core("cinder session 2"), { key: "ArrowUp", shiftKey: true });
    expect(calls("placeSession ")).toHaveLength(1);
  });

  test("dragging a session onto another swaps them", async () => {
    await focus("cinder");
    const first = await core("cinder session 1");
    // jsdom's field sits at (0, 0), so field points are client points.
    const from = center({ q: 0, r: 0 });
    const to = center({ q: 1, r: 0 });
    fireEvent.pointerDown(first, { button: 0, clientX: from.x, clientY: from.y, pointerId: 1 });
    fireEvent.pointerMove(first, { clientX: from.x + 40, clientY: from.y, pointerId: 1 });
    fireEvent.pointerMove(first, { clientX: to.x, clientY: to.y, pointerId: 1 });
    expect(document.querySelector(".ghost-hex")).not.toBeNull();
    fireEvent.pointerUp(first, { clientX: to.x, clientY: to.y, pointerId: 1 });
    fireEvent.click(first);
    await waitFor(() => expect(calls("placeSession ")).toEqual([`placeSession ${key("cinder")} cinder-s0 1,0`]));
    await waitFor(() => {
      const placed = useHive.getState().focus[key("cinder")]!.placement.cells;
      expect(placed.find((c) => c.session === "cinder-s1")!.cell).toEqual({ q: 0, r: 0 });
    });
    // The drag's own click does not select; the selection was set by the drag.
    expect(useHive.getState().focusSelected[key("cinder")]).toBe("cinder-s0");
  });

  test("the glossary closes, and stays closed for the run", async () => {
    await focus("cinder");
    const glossary = screen.getByText(/Glossary: reading a session/).closest("details")!;
    expect(glossary.open).toBe(true);
    fireEvent.click(screen.getByText(/Glossary: reading a session/));
    act(() => {
      glossary.open = false;
      glossary.dispatchEvent(new Event("toggle"));
    });
    expect(useHive.getState().glossaryOpen).toBe(false);
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.keyDown(await tile("beacon"), { key: "f" });
    await screen.findByRole("heading", { name: "beacon", level: 1 });
    expect((screen.getByText(/Glossary: reading a session/).closest("details") as HTMLDetailsElement).open).toBe(false);
  });

  test("the newest twelve show, the rest are older; a new session is read again", async () => {
    const harbor = fake.state.tiles.find((t) => t.name === "harbor")!;
    const at = harbor.sessions[0]!.modifiedMs;
    harbor.sessions = Array.from({ length: 14 }, (_, n): SessionSummary => ({
      id: `harbor-s${n}`,
      title: `harbor session ${n + 1}`,
      lastPrompt: null,
      modifiedMs: at - n * 60_000,
      live: "notLive",
    }));
    await focus("harbor");
    const older = screen.getByRole("button", { name: "+2 older sessions" });
    fireEvent.click(older);
    expect(screen.getByRole("button", { name: /harbor session 14/ })).toBeDefined();
    expect(screen.queryByRole("button", { name: /^harbor session 13,/ })).toBeNull();
    expect(calls("focus ")).toHaveLength(1);
    act(() => {
      const next = structuredClone(fake.state);
      next.revision += 1;
      const tile = next.tiles.find((t) => t.name === "harbor")!;
      tile.sessions.unshift({ id: "harbor-new", title: "harbor session new", lastPrompt: null, modifiedMs: at + 60_000, live: "notLive" });
      fake.emitOverview(next);
    });
    await waitFor(() => expect(calls("focus ")).toHaveLength(2));
    await core("harbor session new");
  });
});

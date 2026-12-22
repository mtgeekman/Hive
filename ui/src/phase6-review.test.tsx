// Phase 6 code review: the Focus view's findings and the Monitor row's, each named by its id.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { stateLabel } from "./chat/ToolRow";
import { createFake, type Fake } from "./fake";
import { center } from "./focus/field";
import type { Focus, LiveState, ToolCall } from "./generated/core";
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
  vi.restoreAllMocks();
});

const tile = findTile;

const core = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });

const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));

const pause = (ms: number) => act(() => new Promise((r) => setTimeout(r, ms)));

const CINDER = "E:\\dev\\cinder";

async function focus(project: string) {
  render(<App />);
  fireEvent.keyDown(await tile(project), { key: "f" });
  await core(`${project} session 1`);
}

describe("phase 6 review", () => {
  test("RV1: a Focus view that differs from the overview is read again once, not in a loop", async () => {
    const real = fake.focus.bind(fake);
    // Core already lists a session the overview the UI holds does not (its event is late).
    fake.focus = async (project) => {
      const read = await real(project);
      read.sessions.push({ ...read.sessions[0]!, summary: { ...read.sessions[0]!.summary, id: "core-only" } });
      return read;
    };
    await focus("cinder");
    await pause(300);
    // The open's read, and one read again for the difference (third round: not zero).
    expect(calls("focus ").length).toBe(2);
  });

  test("RV3: a Monitor's row does not show the time its call took to start it", () => {
    const at = (s: number) => new Date(Date.UTC(2026, 9, 21, 10, 0, s)).toISOString();
    const call = (name: string, job: string): ToolCall => ({
      id: "t1",
      name,
      subject: "watch",
      agent: null,
      background: false,
      job,
      jobState: "done",
      time: at(0),
      input: { text: "{}", fullLen: 2, source: { offset: 0, len: 0, block: 0 } },
      reports: [],
      result: {
        text: { text: "", fullLen: 0, source: { offset: 0, len: 0, block: 0 } },
        isError: false,
        images: [],
        time: at(1),
        detail: null,
        launched: false,
        task: null,
      },
    });
    expect(stateLabel(call("Monitor", "shell"), "done")).toBe("done");
    // A subagent run in place still shows how long it ran.
    expect(stateLabel(call("Agent", "agent"), "done")).toBe("done · 1.0s");
  });

  test("RV4: a read answered after a move does not put the session back", async () => {
    await focus("cinder");
    const real = fake.focus.bind(fake);
    let hold = true;
    let release: () => void = () => {};
    // The read's answer is computed now and delivered after the move (and after the read the
    // move makes once it is done, third round RR2).
    fake.focus = async (project) => {
      const read: Focus = await real(project);
      if (hold) {
        hold = false;
        await new Promise<void>((r) => (release = r));
      }
      return read;
    };
    const reading = useHive.getState().refreshFocus(CINDER);
    await act(() => useHive.getState().placeSession(CINDER, "cinder-s0", { q: 3, r: 0 }));
    release();
    await act(() => reading);
    const cells = useHive.getState().focus[CINDER]!.placement.cells;
    expect(cells.find((c) => c.session === "cinder-s0")!.cell).toEqual({ q: 3, r: 0 });
  });

  test("RV5: the Focus view draws nothing while another view shows", async () => {
    await focus("cinder");
    expect(document.querySelectorAll(".cluster").length).toBe(3);
    fireEvent.doubleClick(await core("cinder session 1"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session" }));
    expect(document.querySelectorAll(".cluster").length).toBe(0);
  });

  test("RV8: a drag whose pointer capture is lost ends without a move", async () => {
    await focus("cinder");
    const first = await core("cinder session 1");
    const from = center({ q: 0, r: 0 });
    fireEvent.pointerDown(first, { button: 0, clientX: from.x, clientY: from.y, pointerId: 1 });
    fireEvent.pointerMove(first, { clientX: from.x + 200, clientY: from.y, pointerId: 1 });
    expect(document.querySelector(".ghost-hex")).not.toBeNull();
    fireEvent.lostPointerCapture(first, { pointerId: 1 });
    expect(document.querySelector(".ghost-hex")).toBeNull();
    expect(first.closest(".cluster")!.className).not.toContain("dragging");
    fireEvent.pointerUp(first, { clientX: from.x + 252, clientY: from.y, pointerId: 1 });
    await pause(50);
    expect(calls("placeSession ")).toEqual([]);
  });

  test("RV9: a shown session whose facts cannot be read says so", async () => {
    await focus("cinder");
    fake.facts = async (session) => {
      throw `cannot read ${session}`;
    };
    act(() => fake.live.reply("cinder-s1", "more"));
    await waitFor(() => expect(useHive.getState().error).toBe("cannot read cinder-s1"), { timeout: 2000 });
  });

  test("RR2: a read dropped for a move is made again once the move is done", async () => {
    await focus("cinder");
    const real = fake.focus.bind(fake);
    let hold = true;
    let release: () => void = () => {};
    fake.focus = async (project) => {
      const read: Focus = await real(project);
      if (hold) {
        hold = false;
        await new Promise<void>((r) => (release = r));
      }
      return read;
    };
    // A new session: the view reads again, and that read is still out when a move begins.
    act(() => {
      const next = structuredClone(fake.state);
      next.revision += 1;
      const at = Date.now();
      next.tiles.find((t) => t.name === "cinder")!.sessions.unshift({ id: "cinder-new", title: "cinder session new", lastPrompt: null, modifiedMs: at, live: "notLive" });
      fake.emitOverview(next);
    });
    await waitFor(() => expect(calls("focus ")).toHaveLength(2));
    await act(() => useHive.getState().placeSession(CINDER, "cinder-s0", { q: 3, r: 0 }));
    release();
    await core("cinder session new");
  });

  test("RR2: two moves answered out of order end where the second put the session", async () => {
    await focus("cinder");
    const real = fake.placeSession.bind(fake);
    let first = true;
    let release: () => void = () => {};
    fake.placeSession = async (project, session, cell) => {
      const placed = await real(project, session, cell);
      if (first) {
        first = false;
        await new Promise<void>((r) => (release = r));
      }
      return placed;
    };
    const one = useHive.getState().placeSession(CINDER, "cinder-s0", { q: 3, r: 0 });
    await act(() => useHive.getState().placeSession(CINDER, "cinder-s0", { q: 0, r: 1 }));
    release();
    await act(() => one);
    await waitFor(() => {
      const cells = useHive.getState().focus[CINDER]!.placement.cells;
      expect(cells.find((c) => c.session === "cinder-s0")!.cell).toEqual({ q: 0, r: 1 });
    });
  });

  test("RR3: no spend is shown before a turn ends in Hive, in Focus or in the chat", async () => {
    const started = (session: string): LiveState => ({
      session,
      revision: 99,
      textSeq: 0,
      process: { kind: "live", pid: 7, sinceMs: 0 },
      turn: { kind: "idle" },
      model: null,
      typedModel: null,
      mode: null,
      effort: null,
      cards: [],
      decisions: [],
      sent: [],
      spendUsd: 0,
      local: null,
      agentCards: [],
      agents: [],
      agentOf: null,
      turns: 0,
      jobs: [],
      foreground: [],
      overlay: null,
      notice: null,
      refused: null,
      info: null,
      sites: [],
      proposals: [], elicitations: [],
    });
    await focus("cinder");
    act(() => fake.live.emitState(started("cinder-s0")));
    const panel = screen.getByRole("complementary", { name: "Selected session" });
    await within(panel).findByText("Known once a turn ends · 41k tokens");
    expect(within(panel).queryByText(/\$0\.00/)).toBeNull();
    fireEvent.doubleClick(await core("cinder session 1"));
    const right = await screen.findByRole("complementary", { name: "This session" });
    expect(within(right).queryByText("Spend")).toBeNull();
  });

  test("RV11: a session Hive has not run this run says so, not that Hive never ran it", async () => {
    await focus("cinder");
    const panel = screen.getByRole("complementary", { name: "Selected session" });
    expect(within(panel).getByText("Not run in Hive this run · 41k tokens")).toBeDefined();
  });
});

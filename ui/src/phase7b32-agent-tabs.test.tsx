// Phase 7b.32, the user's report (2026-11-14): an agent a session started through Hive's agent
// tools (start_agent) showed as a session tab of its own beside its parent's. An agent is watched
// from its parent's Active agents pane: the session tabs leave it out (the user's choice), known
// from the parent's live list this run and from Hive's record after a restart. One opened on
// purpose keeps its tab while it shows.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const SESSION = "cinder-s0";
const AGENT = "cinder-s1";

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

async function open() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
}

describe("an agent's session has no tab of its own", () => {
  test("this run: its parent's live list names it", async () => {
    await open();
    expect(screen.getAllByRole("tab", { name: /cinder session 2/ }).length).toBeGreaterThan(0);
    await act(() => fake.live.warm({ session: SESSION, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    const run = { session: AGENT, model: "qwen", mode: "readOnly" as const, task: "Count the files.", startedMs: Date.now(), state: "running" as const, endedMs: null as number | null };
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [run], revision: 5000 }));
    expect(screen.queryByRole("tab", { name: /cinder session 2/ })).toBeNull();
  });

  test("after a restart: Hive's record names it", async () => {
    fake.settingsState = { ...fake.settingsState, agentParents: { [AGENT]: SESSION } };
    await open();
    expect(screen.queryByRole("tab", { name: /cinder session 2/ })).toBeNull();
  });

  // A rule pin: it passed before the fix too (a session on view always had its tab).
  test("opened on purpose, it keeps its tab while it shows", async () => {
    fake.settingsState = { ...fake.settingsState, agentParents: { [AGENT]: SESSION } };
    await open();
    act(() => useHive.setState({ view: { kind: "session", project: useHive.getState().view.kind === "session" ? (useHive.getState().view as { project: string }).project : "", session: AGENT } }));
    expect(screen.getAllByRole("tab", { name: /cinder session 2/ }).length).toBeGreaterThan(0);
  });
});


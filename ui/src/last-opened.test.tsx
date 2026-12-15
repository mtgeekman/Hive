// Coming back to a project opens the session last open in it this run (the user's report,
// 2026-12-14): it opened the newest, which while a Codex agent ran was the agent's own session,
// so the Active agents pane showed that session's agents, none. A project not opened yet this run
// still opens its newest.

import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const key = (name: string) => `E:\\dev\\${name}`;

beforeEach(() => {
  useHive.setState(initial, true);
  setIpc(createFake({ now: Date.now() }));
});

afterEach(() => cleanup());

/** The sessions the overview lists for `name`, newest first. */
function sessionsOf(name: string): string[] {
  return useHive.getState().overview?.tiles.find((t) => t.key === key(name))?.sessions.map((s) => s.id) ?? [];
}

function viewed(): string | null {
  const view = useHive.getState().view;
  return view.kind === "session" ? view.session : null;
}

async function ready() {
  render(<App />);
  await waitFor(() => expect(sessionsOf("cinder").length).toBeGreaterThan(1));
}

describe("coming back to a project", () => {
  test("opens the session last open there, not the newest", async () => {
    await ready();
    const [newest = "", older = ""] = sessionsOf("cinder");
    act(() => useHive.getState().openProject(key("cinder")));
    expect(viewed()).toBe(newest);
    act(() => useHive.getState().openSession(key("cinder"), older));
    act(() => useHive.getState().openProject(key("atlas")));
    expect(viewed()).toBe(sessionsOf("atlas")[0]);
    act(() => useHive.getState().openProject(key("cinder")));
    expect(viewed()).toBe(older);
  });

  test("opens the newest once the one last open is no longer the project's", async () => {
    await ready();
    const [newest] = sessionsOf("cinder");
    act(() => useHive.setState({ lastOpened: { [key("cinder")]: "gone-session" } }));
    act(() => useHive.getState().openProject(key("cinder")));
    expect(viewed()).toBe(newest);
  });

  test("opens a new session's draft again, and the session it became", async () => {
    await ready();
    let draft = "";
    act(() => {
      draft = useHive.getState().newSession(key("cinder"), key("cinder"));
    });
    act(() => useHive.getState().openProject(key("atlas")));
    act(() => useHive.getState().openProject(key("cinder")));
    expect(viewed()).toBe(draft);
    act(() => useHive.getState().renamed(draft, "cinder-thread"));
    expect(useHive.getState().lastOpened[key("cinder")]).toBe("cinder-thread");
  });
});

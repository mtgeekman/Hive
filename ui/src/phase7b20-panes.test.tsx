// Phase 7b.20 items 190 and 193: whether the terminal, the CLAUDE.md editor and the skills pane are
// open is kept per session (and for a project's Focus view), not for the whole app. A session
// coming back into view has them as it left them; another session of the same project starts
// with them closed.

import { act, cleanup } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { forgetAway } from "./chrome/ClaudeMd";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive, type View } from "./store";

const initial = useHive.getState();
const P = "E:\\p";
const Q = "E:\\q";
const a: View = { kind: "session", project: P, session: "a" };
const b: View = { kind: "session", project: P, session: "b" };
const c: View = { kind: "session", project: Q, session: "c" };
let stop = () => undefined as void;

beforeEach(async () => {
  useHive.setState(initial, true);
  setIpc(createFake({ now: Date.now() }));
  act(() => useHive.setState({ view: a }));
  await act(async () => {
    stop = useHive.getState().start();
    await Promise.resolve();
  });
});

afterEach(() => {
  stop();
  cleanup();
  forgetAway();
});

const go = (view: View) => act(() => useHive.setState({ view }));
const state = () => useHive.getState();

describe("item 190: the terminal's dock", () => {
  test("open in one session is closed in another of the same project, and open again on coming back", () => {
    act(() => state().toggleDock());
    expect(state().dockOpen).toBe(true);
    go(b);
    expect(state().dockOpen).toBe(false);
    go(a);
    expect(state().dockOpen).toBe(true);
  });

  test("closed in a session stays closed there while another keeps its own open", () => {
    act(() => state().toggleDock());
    go(b);
    act(() => state().toggleDock());
    act(() => state().setDockOpen(false));
    go(a);
    expect(state().dockOpen).toBe(true);
    go(b);
    expect(state().dockOpen).toBe(false);
  });

  test("the hive shows no dock, and leaving through it keeps the session's", () => {
    act(() => state().toggleDock());
    go({ kind: "hive" });
    expect(state().dockOpen).toBe(false);
    go(a);
    expect(state().dockOpen).toBe(true);
  });

  test("a project's Focus view keeps its own", () => {
    go({ kind: "focus", project: P });
    expect(state().dockOpen).toBe(false);
    act(() => state().toggleDock());
    go(a);
    expect(state().dockOpen).toBe(false);
    go({ kind: "focus", project: P });
    expect(state().dockOpen).toBe(true);
  });

  test("a Run opens the dock where it was asked", () => {
    act(() => state().runCommand(P, "ls", true));
    expect(state().dockOpen).toBe(true);
    go(b);
    expect(state().dockOpen).toBe(false);
    go(a);
    expect(state().dockOpen).toBe(true);
  });
});

// Since 7b.36 (the user's decision of 2026-11-25) the room beside a session is kept per project, as
// the other side panes are; item 193 kept it per session.
describe("item 193: the CLAUDE.md editor", () => {
  test("open in a session stays open in another of the same project", () => {
    act(() => state().openClaudeMd(P));
    go(b);
    expect(state().claudeMdOpen).toBe(P);
    go(a);
    expect(state().claudeMdOpen).toBe(P);
  });

  test("comes back after a visit to another project, as the user asked", () => {
    act(() => state().openClaudeMd(P));
    go(c);
    expect(state().claudeMdOpen).toBeNull();
    go(a);
    expect(state().claudeMdOpen).toBe(P);
  });

  test("closed before leaving, it stays closed on coming back", () => {
    act(() => state().openClaudeMd(P));
    act(() => state().closeClaudeMd(true));
    go(b);
    go(a);
    expect(state().claudeMdOpen).toBeNull();
  });

  test("leaving the project with unsaved text asks nothing, and the pane is clean on coming back", () => {
    act(() => state().openClaudeMd(P));
    act(() => state().setClaudeMdDirty(true));
    go(c);
    expect(state().claudeMdOpen).toBeNull();
    expect(state().claudeMdDirty).toBe(false);
    expect(state().claudeMdLeaving).toBe(false);
    go(a);
    expect(state().claudeMdOpen).toBe(P);
    expect(state().claudeMdLeaving).toBe(false);
  });

  test("another session of the project keeps the editor mounted, with its unsaved state", () => {
    act(() => state().openClaudeMd(P));
    act(() => state().setClaudeMdDirty(true));
    go(b);
    expect(state().claudeMdOpen).toBe(P);
    expect(state().claudeMdDirty).toBe(true);
  });

  // 7b.20 review finding 3: open in both sessions, the editor stays mounted across the switch and
  // tells its unsaved state only when that changes, so the store must keep what it was told.
  test("open in both sessions of a project, a switch keeps its unsaved state, so Close still asks", () => {
    act(() => state().openClaudeMd(P));
    go(b);
    act(() => state().openClaudeMd(P));
    act(() => state().setClaudeMdDirty(true));
    go(a);
    expect(state().claudeMdOpen).toBe(P);
    expect(state().claudeMdDirty).toBe(true);
    act(() => state().closeClaudeMd(false));
    expect(state().claudeMdLeaving).toBe(true);
  });

  test("the skills pane open in both keeps its unsaved state too", () => {
    act(() => state().openSkills(P));
    go(b);
    act(() => state().openSkills(P));
    act(() => state().setSkillsDirty(true));
    go(a);
    expect(state().skillsDirty).toBe(true);
  });

  test("the Focus view's dialog is kept for that view", () => {
    go({ kind: "focus", project: P });
    act(() => state().openClaudeMd(P));
    go(a);
    expect(state().claudeMdOpen).toBeNull();
    go({ kind: "focus", project: P });
    expect(state().claudeMdOpen).toBe(P);
  });
});

describe("item 193: the skills pane", () => {
  test("open in a project stays open across its sessions, closed in another project, back on return", () => {
    act(() => state().openSkills(P));
    go(b);
    expect(state().skillsOpen).toBe(P);
    go(c);
    expect(state().skillsOpen).toBeNull();
    go(a);
    expect(state().skillsOpen).toBe(P);
    expect(state().claudeMdOpen).toBeNull();
  });

  test("never comes back in a Focus view, which draws no skills pane", () => {
    go({ kind: "focus", project: P });
    act(() => state().openSkills(P));
    go(a);
    go({ kind: "focus", project: P });
    expect(state().skillsOpen).toBeNull();
  });

  test("a project keeps whichever tab it had last, whichever session showed it", () => {
    act(() => state().openSkills(P));
    go(b);
    act(() => state().openClaudeMd(P));
    go(a);
    expect(state().claudeMdOpen).toBe(P);
    expect(state().skillsOpen).toBeNull();
    go(c);
    act(() => state().openSkills(Q));
    go(b);
    expect(state().claudeMdOpen).toBe(P);
    go(c);
    expect(state().skillsOpen).toBe(Q);
  });
});

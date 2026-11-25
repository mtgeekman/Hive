// Phase 7b.34's code review: each test names its finding.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { applyChange } from "./tasks/lists";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const ATLAS = "E:\\dev\\atlas";
const BEACON = "E:\\dev\\beacon";
const CINDER = "E:\\dev\\cinder";

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

async function openChat(tile = "atlas") {
  render(<App />);
  fireEvent.click(await findTile(tile));
  await screen.findByRole("region", { name: "Conversation" });
}

const gitMenu = () => screen.queryByRole("menu", { name: "Git actions" });

describe("7b.34 review: the Git button's menu", () => {
  test("finding 1: Esc with the focus on the arrow closes the menu, and leaves the session", async () => {
    await openChat();
    const arrow = screen.getByRole("button", { name: "Git actions" });
    fireEvent.click(arrow);
    await waitFor(() => expect(gitMenu()).not.toBeNull());
    fireEvent.keyDown(arrow, { key: "Escape" });
    expect(gitMenu()).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
  });

  test("finding 2: an open menu counts as a quick menu, so the preview page gives way", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Git actions" }));
    await waitFor(() => expect(gitMenu()).not.toBeNull());
    expect(useHive.getState().quickMenu).toBe(true);
  });

  test("finding 3: a Commit… ask not taken goes when the view moves to another project", async () => {
    await openChat();
    act(() => useHive.setState({ claudeMdOpen: ATLAS }));
    act(() => useHive.getState().askGitCommit());
    act(() => useHive.getState().openProject(CINDER));
    await waitFor(() => expect(useHive.getState().gitCommitPending).toBeFalsy());
  });

  test("finding 7: the menu closes when the project changes under it", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Git actions" }));
    await waitFor(() => expect(gitMenu()).not.toBeNull());
    act(() => useHive.getState().openProject(CINDER));
    await waitFor(() => expect((useHive.getState().view as { project?: string }).project).toBe(CINDER));
    expect(gitMenu()).toBeNull();
  });

  test("finding 8: a failed read says why, not that the folder is no repository", async () => {
    fake.gitStatus = async () => {
      throw "git was not found on PATH";
    };
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Git actions" }));
    const status = await within(gitMenu()!).findByRole("status");
    await waitFor(() => expect(status.textContent).toContain("git was not found"));
    expect(within(gitMenu()!).queryByText("Not in a git repository")).toBeNull();
  });
});

describe("7b.34 review: hidden sub-projects", () => {
  test("finding 4: a hidden sub-project's session that needs you marks its project's row", async () => {
    render(<App />);
    await findTile("cinder");
    await act(async () => {
      await useHive.getState().setParent(BEACON, CINDER);
    });
    act(() => useHive.getState().setSubprojectsHidden(CINDER, true));
    act(() => useHive.setState({ waiting: [{ project: BEACON, session: "beacon-s0" }] as never }));
    const rail = screen.getByRole("navigation", { name: "Projects" });
    await waitFor(() => expect(within(rail).getByRole("button", { name: /^cinder/ }).getAttribute("aria-label")).toContain("needs you"));
  });

  test("finding 9: a hide core refuses is taken back", async () => {
    fake.setSubprojectsHidden = async () => {
      throw "there is no project E:\\dev\\cinder";
    };
    render(<App />);
    await findTile("cinder");
    act(() => useHive.getState().setSubprojectsHidden(CINDER, true));
    await waitFor(() => expect(useHive.getState().settings?.hiddenSubprojects).toEqual([]));
  });
});

describe("7b.34 review: finished phases", () => {
  test("finding 6: a list of finished phases only says where they are, and the pills count what shows", async () => {
    fake.settingsState = { ...fake.settingsState, taskLists: true };
    const user = { kind: "user" as const };
    const list = applyChange(fake.tasksState, ATLAS, { kind: "addPhase", name: "Shipped", status: "done" }, user, 1);
    applyChange(fake.tasksState, ATLAS, { kind: "addTask", phase: list.phases[0]!.id, title: "Old work", status: "done" }, user, 1);
    await openChat();
    fireEvent.click(await screen.findByRole("button", { name: /^Tasks/ }));
    const pane = await screen.findByRole("complementary", { name: "Tasks" });
    expect(await within(pane).findByText(/Every phase is finished/)).toBeTruthy();
    expect(within(pane).getByRole("button", { name: "Done" }).textContent).toContain("0");
  });
});

describe("7b.34 re-review", () => {
  // Since 7b.36 Agent Instructions is one of the side panes: the git pane takes the room from it,
  // so a Commit… ask shows the commit box at once instead of being dropped.
  test("RR1: a Commit… ask with Agent Instructions open takes the room and the ask", async () => {
    await openChat();
    act(() => useHive.getState().openClaudeMd(ATLAS));
    act(() => useHive.getState().askGitCommit());
    expect(useHive.getState().claudeMdOpen).toBeNull();
    await screen.findByRole("region", { name: "Git pane" });
    await waitFor(() => expect(useHive.getState().gitCommitPending).toBeNull());
  });

  test("RR1: a pane whose read fails drops the ask", async () => {
    fake.gitStatus = async () => {
      throw "a lock is held";
    };
    await openChat();
    act(() => useHive.getState().askGitCommit());
    await screen.findByRole("region", { name: "Git pane" });
    await waitFor(() => expect(useHive.getState().gitCommitPending).toBeNull());
  });

  test("RR2: the menu closes when the focus goes elsewhere, so what took it gets the next Esc", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Git actions" }));
    await waitFor(() => expect(gitMenu()).not.toBeNull());
    const elsewhere = screen.getByRole("button", { name: "Commands" });
    act(() => elsewhere.focus());
    expect(gitMenu()).toBeNull();
  });

  test("RR3: a refused hide takes back only its own project", async () => {
    let refuse: (why: string) => void = () => {};
    fake.setSubprojectsHidden = (key) =>
      key === CINDER ? new Promise((_, reject) => (refuse = reject)) : Promise.resolve(fake.settingsState);
    render(<App />);
    await findTile("cinder");
    act(() => useHive.getState().setSubprojectsHidden(CINDER, true));
    act(() => useHive.getState().setSubprojectsHidden(ATLAS, true));
    await act(async () => refuse("there is no project"));
    await waitFor(() => expect(useHive.getState().settings?.hiddenSubprojects).toEqual([ATLAS]));
  });

  test("RR4: a failed read after an act says the counts are not fresh", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Git actions" }));
    const push = await within(gitMenu()!).findByRole("menuitem", { name: /Push/ });
    fake.gitStatus = async () => {
      throw "a lock is held";
    };
    fireEvent.click(push);
    const status = within(gitMenu()!).getByRole("status");
    await waitFor(() => expect(status.textContent).toContain("a lock is held"));
    expect(status.className).toContain("failed");
  });
});

describe("7b.34 third round", () => {
  test("T1: an ask reaching a pane whose earlier read failed reads again, and takes the focus then", async () => {
    let fail = true;
    const status = fake.git.status;
    fake.gitStatus = async () => {
      if (fail) throw "a lock is held";
      return structuredClone(status);
    };
    await openChat();
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    await within(pane).findByText(/a lock is held/);
    fail = false;
    act(() => useHive.getState().askGitCommit());
    await waitFor(() => expect(document.activeElement).toBe(within(pane).getByRole("textbox", { name: "Commit message" })));
    expect(useHive.getState().gitCommitPending).toBeNull();
  });
});


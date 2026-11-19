// Phase 7b.34: the user's items of 2026-11-17 to 2026-11-19.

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

async function openChat() {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
}

describe("a side pane's divider and the header's menus", () => {
  test("the bug: the Commands menu draws over a side pane's divider, its highlight included", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Active agents" }));
    const grip = await screen.findByRole("separator", { name: "Active agents width" });
    fireEvent.click(screen.getByRole("button", { name: "Run a command" }));
    const menu = await screen.findByRole("menu", { name: "Run a command" });
    const z = (el: Element) => Number(getComputedStyle(el).zIndex);
    expect(z(menu)).toBeGreaterThan(z(grip));
  });
});

describe("item 1: the Git button's menu", () => {
  const menu = () => screen.getByRole("menu", { name: "Git actions" });

  test("Fetch, Pull and Push, with how far behind and ahead, each saying what git said", async () => {
    fake.git.status = { ...fake.git.status!, ahead: 2, behind: 1 };
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Git actions" }));
    await within(menu()).findByRole("menuitem", { name: "↑ Push 2" });
    expect(within(menu()).getByRole("menuitem", { name: "↓ Pull 1" })).toBeTruthy();
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "↑ Push 2" }));
    await waitFor(() => expect(fake.calls).toContain("gitAct push"));
    // It stays open, saying what git said.
    expect(await within(menu()).findByRole("status")).toBeTruthy();
    fake.git.fail = "rejected: non-fast-forward";
    fireEvent.click(within(menu()).getByRole("menuitem", { name: "⟳ Fetch" }));
    await waitFor(() => expect(within(menu()).getByRole("status").textContent).toContain("non-fast-forward"));
  });

  test("Commit… opens the git pane with the cursor in its commit box", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Git actions" }));
    fireEvent.click(await within(menu()).findByRole("menuitem", { name: "Commit…" }));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    await waitFor(() => expect(document.activeElement).toBe(within(pane).getByRole("textbox", { name: "Commit message" })));
    expect(screen.queryByRole("menu", { name: "Git actions" })).toBeNull();
    expect(useHive.getState().gitCommitPending).toBe(false);
  });

  test("Esc closes the menu and stops no turn", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Git actions" }));
    const fetch = await within(menu()).findByRole("menuitem", { name: "⟳ Fetch" });
    fireEvent.keyDown(fetch, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Git actions" })).toBeNull();
    expect(fake.calls.some((c) => c.startsWith("interrupt"))).toBe(false);
    expect(useHive.getState().view.kind).toBe("session");
  });
});

describe("item 2: a project's sub-projects hide from the rail", () => {
  test("the rail's menu on a project holding one hides and shows them, kept", async () => {
    render(<App />);
    await findTile("cinder");
    await act(async () => {
      await useHive.getState().setParent(BEACON, CINDER);
    });
    const rail = screen.getByRole("navigation", { name: "Projects" });
    const beacon = () => within(rail).queryByRole("button", { name: /^beacon, a sub-project/ });
    await waitFor(() => expect(beacon()).not.toBeNull());
    fireEvent.contextMenu(within(rail).getByRole("button", { name: /^cinder/ }));
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Hide sub-projects" }));
    await waitFor(() => expect(beacon()).toBeNull());
    expect(fake.calls).toContain(`setSubprojectsHidden ${CINDER} true`);
    expect(fake.settingsState.hiddenSubprojects).toEqual([CINDER]);
    fireEvent.contextMenu(within(rail).getByRole("button", { name: /^cinder/ }));
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Show sub-projects" }));
    await waitFor(() => expect(beacon()).not.toBeNull());
  });

  test("a project with no sub-projects offers neither", async () => {
    render(<App />);
    await findTile("cinder");
    const rail = screen.getByRole("navigation", { name: "Projects" });
    fireEvent.contextMenu(within(rail).getByRole("button", { name: /^cinder/ }));
    expect(within(screen.getByRole("menu")).queryByRole("menuitem", { name: /sub-projects$/ })).toBeNull();
  });
});

describe("item 4: finished phases in the Tasks pane", () => {
  test("hidden until the Finished phases pill shows them, and the choice is kept", async () => {
    fake.settingsState = { ...fake.settingsState, taskLists: true };
    const key = ATLAS;
    const user = { kind: "user" as const };
    applyChange(fake.tasksState, key, { kind: "addPhase", name: "Now", status: "active" }, user, 1);
    applyChange(fake.tasksState, key, { kind: "addPhase", name: "Shipped", status: "done" }, user, 1);
    applyChange(fake.tasksState, key, { kind: "addPhase", name: "Abandoned", status: "dropped" }, user, 1);
    await openChat();
    fireEvent.click(await screen.findByRole("button", { name: /^Tasks/ }));
    const pane = await screen.findByRole("complementary", { name: "Tasks" });
    await within(pane).findByRole("region", { name: "Now" });
    expect(within(pane).queryByRole("region", { name: "Shipped" })).toBeNull();
    expect(within(pane).queryByRole("region", { name: "Abandoned" })).toBeNull();
    const pill = within(pane).getByRole("button", { name: "Finished phases" });
    expect(pill.textContent).toContain("2");
    fireEvent.click(pill);
    expect(await within(pane).findByRole("region", { name: "Shipped" })).toBeTruthy();
    expect(within(pane).getByRole("region", { name: "Abandoned" })).toBeTruthy();
    await waitFor(() => expect(fake.calls).toContain("setTasksFinishedShown true"));
  });
});

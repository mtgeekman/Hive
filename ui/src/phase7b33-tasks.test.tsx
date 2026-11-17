// Phase 7b.33: each project's task list in a pane beside the chat, as phase cards (the design
// canvas's direction B). Off until turned on in Settings. The user adds, edits, reorders, moves,
// marks and deletes phases and items, a phase holding items asked first; a session's change
// arrives at once and names the session; done and dropped items are hidden by default; and the
// header's Tasks button counts what is still to do.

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

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

async function openChat(on = true) {
  fake.settingsState = { ...fake.settingsState, taskLists: on };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
}

async function openPane() {
  await openChat();
  fireEvent.click(await screen.findByRole("button", { name: /^Tasks/ }));
  return screen.findByRole("complementary", { name: "Tasks" });
}

const project = () => (useHive.getState().view as { project: string }).project;
const tasksButton = () => screen.queryByRole("button", { name: /^Tasks/ });

async function addPhase(pane: HTMLElement, name: string) {
  fireEvent.click(within(pane).getByRole("button", { name: "Add a phase" }));
  fireEvent.change(within(pane).getByRole("textbox", { name: "New phase" }), { target: { value: name } });
  fireEvent.click(within(pane).getByRole("button", { name: "Save" }));
  const phase = await within(pane).findByRole("region", { name });
  // A new phase is planned, so folded: opened to add to it.
  fireEvent.click(titleOf(phase, name, false));
  return phase;
}

/** A phase's title, the button that folds and opens it. */
function titleOf(phase: HTMLElement, name: string, expanded: boolean) {
  return within(phase).getByRole("button", { name: new RegExp(`^${name}`), expanded });
}

async function addItem(phase: HTMLElement, name: string, title: string) {
  const box = within(phase).getByRole("textbox", { name: `New item in ${name}` });
  fireEvent.change(box, { target: { value: title } });
  fireEvent.submit(box.closest("form")!);
  return within(phase).findByRole("listitem", { name: title });
}

function act_on(card: HTMLElement, label: string, item: string) {
  fireEvent.click(within(card).getByRole("button", { name: label }));
  fireEvent.click(within(card).getByRole("menuitem", { name: item }));
}

describe("the task lists' switch", () => {
  test("off by default: no Tasks button; on, it shows; off again, the pane goes with it", async () => {
    await openChat(false);
    expect(tasksButton()).toBeNull();
    await act(() => useHive.getState().setTaskLists(true));
    fireEvent.click(await screen.findByRole("button", { name: /^Tasks/ }));
    expect(await screen.findByRole("complementary", { name: "Tasks" })).toBeTruthy();
    await act(() => useHive.getState().setTaskLists(false));
    expect(tasksButton()).toBeNull();
    expect(screen.queryByRole("complementary", { name: "Tasks" })).toBeNull();
    expect(fake.calls).toContain("setTaskLists false");
  });
});

describe("the task list's pane", () => {
  test("adds a phase and its items, each by you, and the Tasks button counts what is open", async () => {
    const pane = await openPane();
    expect(await within(pane).findByText(/No phases yet/)).toBeTruthy();
    const phase = await addPhase(pane, "Fixes");
    const first = await addItem(phase, "Fixes", "Fix the zoom test");
    await addItem(phase, "Fixes", "Retry the pipeline");
    expect(first.textContent).toContain("you");
    expect(within(first).getByText("Next")).toBeTruthy();
    expect(within(phase).getByRole("listitem", { name: "Retry the pipeline" }).textContent).toContain("Later");
    await waitFor(() => expect(tasksButton()!.textContent).toContain("2"));
    act_on(within(phase).getByRole("listitem", { name: "Retry the pipeline" }), "Actions for Retry the pipeline", "Move up");
    await waitFor(() => expect(within(phase).getAllByRole("listitem")[0]!.getAttribute("aria-label")).toBe("Retry the pipeline"));
    // Started: its tag says Now, and the phase's line says one is in progress.
    act_on(within(phase).getByRole("listitem", { name: "Fix the zoom test" }), "Actions for Fix the zoom test", "Start (active)");
    await waitFor(() => expect(within(within(phase).getByRole("listitem", { name: "Fix the zoom test" })).getByText("Now")).toBeTruthy());
    expect(phase.textContent).toContain("1 in progress");
  });

  test("a done item is hidden until Done is shown, and a dropped one until Dropped is; each pill counts", async () => {
    const pane = await openPane();
    const phase = await addPhase(pane, "Fixes");
    await addItem(phase, "Fixes", "Finish me");
    await addItem(phase, "Fixes", "Drop me");
    act_on(within(phase).getByRole("listitem", { name: "Finish me" }), "Actions for Finish me", "Mark done");
    act_on(within(phase).getByRole("listitem", { name: "Drop me" }), "Actions for Drop me", "Drop");
    await waitFor(() => expect(within(phase).queryAllByRole("listitem")).toHaveLength(0));
    await waitFor(() => expect(tasksButton()!.textContent).toBe("Tasks"));
    expect(within(pane).getByRole("button", { name: "Done" }).textContent).toContain("1");
    fireEvent.click(within(pane).getByRole("button", { name: "Done" }));
    expect(await within(phase).findByRole("listitem", { name: "Finish me" })).toBeTruthy();
    expect(within(phase).queryByRole("listitem", { name: "Drop me" })).toBeNull();
    fireEvent.click(within(pane).getByRole("button", { name: "Dropped" }));
    expect(await within(phase).findByRole("listitem", { name: "Drop me" })).toBeTruthy();
  });

  test("an active phase opens and the rest fold to one line; Make active opens one", async () => {
    const pane = await openPane();
    const phase = await addPhase(pane, "Later work");
    await addItem(phase, "Later work", "Something");
    // Folded again, as planned phases are, then made active from its line.
    fireEvent.click(titleOf(phase, "Later work", true));
    await waitFor(() => expect(within(phase).queryByRole("listitem")).toBeNull());
    expect(phase.textContent).toContain("Planned · 0 of 1 done");
    fireEvent.click(within(phase).getByRole("button", { name: "Make active" }));
    expect(await within(phase).findByRole("listitem", { name: "Something" })).toBeTruthy();
  });

  test("an item moves to another phase, and its note is kept", async () => {
    const pane = await openPane();
    const now = await addPhase(pane, "Now");
    await addPhase(pane, "Later");
    const item = await addItem(now, "Now", "Park this");
    act_on(item, "Actions for Park this", "Add a note");
    fireEvent.change(within(item).getByRole("textbox", { name: "Note on Park this" }), { target: { value: "after the release" } });
    fireEvent.click(within(item).getByRole("button", { name: "Save" }));
    await within(now).findByText(/after the release/);
    act_on(within(now).getByRole("listitem", { name: "Park this" }), "Actions for Park this", "Move to…");
    const moving = await screen.findByRole("dialog", { name: "Move “Park this” to" });
    fireEvent.click(within(moving).getByRole("button", { name: /^Later/ }));
    const later = within(pane).getByRole("region", { name: "Later" });
    expect(await within(later).findByRole("listitem", { name: "Park this" })).toBeTruthy();
    expect(within(later).getByText(/after the release/)).toBeTruthy();
    expect(within(now).queryByRole("listitem")).toBeNull();
  });

  test("an item and an empty phase delete at once; a phase holding items asks first, naming them", async () => {
    const pane = await openPane();
    const phase = await addPhase(pane, "Doomed");
    await addItem(phase, "Doomed", "One");
    await addItem(phase, "Doomed", "Two");
    act_on(within(phase).getByRole("listitem", { name: "One" }), "Actions for One", "Delete");
    await waitFor(() => expect(within(phase).queryByRole("listitem", { name: "One" })).toBeNull());
    // The phase still holds Two: asked first.
    act_on(phase, "Actions for phase Doomed", "Delete");
    const dialog = await screen.findByRole("alertdialog", { name: "Delete “Doomed”?" });
    expect(dialog.textContent).toContain("1 item");
    expect(within(dialog).getByText("Two")).toBeTruthy();
    // Esc is the dialog's: it goes, and the phase stays.
    fireEvent.keyDown(within(dialog).getByRole("button", { name: "Cancel" }), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(within(pane).getByRole("region", { name: "Doomed" })).toBeTruthy();
    act_on(phase, "Actions for phase Doomed", "Delete");
    fireEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Delete phase and 1 item" }));
    await waitFor(() => expect(within(pane).queryByRole("region", { name: "Doomed" })).toBeNull());
    // An empty one goes with no question.
    const empty = await addPhase(pane, "Empty");
    act_on(empty, "Actions for phase Empty", "Delete");
    await waitFor(() => expect(within(pane).queryByRole("region", { name: "Empty" })).toBeNull());
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(fake.tasksState.lists[project()]).toBeUndefined();
  });

  test("a session's change shows at once, with the session as its author, a link that opens it", async () => {
    const pane = await openPane();
    const key = project();
    const tile = useHive.getState().overview!.tiles.find((t) => t.key === key)!;
    const other = tile.sessions[1] ?? tile.sessions[0]!;
    const list = applyChange(fake.tasksState, key, { kind: "addPhase", name: "From the agent", status: "active" }, { kind: "session", id: other.id }, 1);
    const withItem = applyChange(fake.tasksState, key, { kind: "addTask", phase: list.phases[0]!.id, title: "Parked by the agent", status: "planned" }, { kind: "session", id: other.id }, 2);
    act(() => fake.emitTasks(key, withItem));
    const item = await within(pane).findByRole("listitem", { name: "Parked by the agent" });
    const link = within(item).getByRole("button", { name: other.title ?? other.lastPrompt ?? other.id });
    expect(tasksButton()!.textContent).toContain("1");
    fireEvent.click(link);
    await waitFor(() => expect((useHive.getState().view as { session: string }).session).toBe(other.id));
  });

  test("a change core refuses says why and leaves the list as it was", async () => {
    await openPane();
    const ok = await useHive.getState().changeTasks(project(), { kind: "addTask", phase: "p999", title: "x", status: "planned" });
    expect(ok).toBe(false);
    expect(useHive.getState().error).toContain("no phase");
  });
});

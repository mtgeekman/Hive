// Phase 7b.33: each project's task list in a pane beside the chat. The user adds, edits, reorders,
// moves and marks phases and items; a session's change arrives at once and names the session;
// done and dropped items are hidden by default, a done phase folds, and the header's Tasks button
// counts what is still to do.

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

async function openPane() {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
  fireEvent.click(screen.getByRole("button", { name: /^Tasks/ }));
  return screen.findByRole("complementary", { name: "Tasks" });
}

const project = () => (useHive.getState().view as { project: string }).project;

async function add(pane: HTMLElement, label: string, text: string) {
  fireEvent.change(within(pane).getByRole("textbox", { name: label }), { target: { value: text } });
  const form = within(pane).getByRole("textbox", { name: label }).closest("form")!;
  fireEvent.click(within(form).getByRole("button", { name: "Add" }));
}

describe("the task list's pane", () => {
  test("adds a phase and its items, each by you, and the Tasks button counts what is open", async () => {
    const pane = await openPane();
    expect(await within(pane).findByText(/No phases yet/)).toBeTruthy();
    await add(pane, "New phase", "Fixes");
    const phase = await within(pane).findByRole("region", { name: "Fixes" });
    await add(phase, "New item in Fixes", "Fix the zoom test");
    await add(phase, "New item in Fixes", "Retry the pipeline");
    const item = await within(phase).findByRole("listitem", { name: "Fix the zoom test" });
    expect(item.textContent).toContain("Added by you");
    await waitFor(() => expect(screen.getByRole("button", { name: /^Tasks/ }).textContent).toContain("2"));
    // Reordered: the second goes first.
    fireEvent.click(within(phase).getByRole("button", { name: "Move Retry the pipeline up" }));
    await waitFor(() => expect(within(phase).getAllByRole("listitem")[0]!.getAttribute("aria-label")).toBe("Retry the pipeline"));
  });

  test("a done item is hidden until Done is shown, and a dropped one until Dropped is", async () => {
    const pane = await openPane();
    await add(pane, "New phase", "Fixes");
    const phase = await within(pane).findByRole("region", { name: "Fixes" });
    await add(phase, "New item in Fixes", "Finish me");
    await add(phase, "New item in Fixes", "Drop me");
    await within(phase).findByRole("listitem", { name: "Drop me" });
    fireEvent.change(within(phase).getByRole("combobox", { name: "Status of Finish me" }), { target: { value: "done" } });
    fireEvent.change(within(phase).getByRole("combobox", { name: "Status of Drop me" }), { target: { value: "dropped" } });
    await waitFor(() => expect(within(phase).queryAllByRole("listitem")).toHaveLength(0));
    await waitFor(() => expect(screen.getByRole("button", { name: /^Tasks/ }).textContent).toBe("Tasks"));
    fireEvent.click(within(pane).getByRole("button", { name: "Done" }));
    expect(await within(phase).findByRole("listitem", { name: "Finish me" })).toBeTruthy();
    expect(within(phase).queryByRole("listitem", { name: "Drop me" })).toBeNull();
    fireEvent.click(within(pane).getByRole("button", { name: "Dropped" }));
    expect(await within(phase).findByRole("listitem", { name: "Drop me" })).toBeTruthy();
  });

  test("a done phase folds to one line, and opens on a click", async () => {
    const pane = await openPane();
    await add(pane, "New phase", "Old work");
    const phase = await within(pane).findByRole("region", { name: "Old work" });
    await add(phase, "New item in Old work", "Something");
    await within(phase).findByRole("listitem", { name: "Something" });
    fireEvent.change(within(phase).getByRole("combobox", { name: "Status of phase Old work" }), { target: { value: "done" } });
    await waitFor(() => expect(within(phase).queryByRole("listitem")).toBeNull());
    expect(within(phase).getByText("1 open, 0 done")).toBeTruthy();
    fireEvent.click(within(phase).getByRole("button", { expanded: false }));
    expect(await within(phase).findByRole("listitem", { name: "Something" })).toBeTruthy();
  });

  test("an item moves to another phase, and its note is kept", async () => {
    const pane = await openPane();
    await add(pane, "New phase", "Now");
    await add(pane, "New phase", "Later");
    const now = await within(pane).findByRole("region", { name: "Now" });
    await add(now, "New item in Now", "Park this");
    const item = await within(now).findByRole("listitem", { name: "Park this" });
    fireEvent.click(within(item).getByRole("button", { name: "Note" }));
    fireEvent.change(within(item).getByRole("textbox", { name: "Note on Park this" }), { target: { value: "after the release" } });
    fireEvent.click(within(item).getByRole("button", { name: "Save" }));
    await within(now).findByText(/after the release/);
    fireEvent.change(within(now).getByRole("combobox", { name: "Move Park this to phase" }), { target: { value: "p2" } });
    const later = within(pane).getByRole("region", { name: "Later" });
    expect(await within(later).findByRole("listitem", { name: "Park this" })).toBeTruthy();
    expect(within(later).getByText(/after the release/)).toBeTruthy();
    expect(within(now).queryByRole("listitem")).toBeNull();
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
    expect(screen.getByRole("button", { name: /^Tasks/ }).textContent).toContain("1");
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

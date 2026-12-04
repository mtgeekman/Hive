// Phase 7b.33's code review: the Tasks pane's findings, each test naming its finding.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { applyChange } from "./tasks/lists";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const ATLAS = "E:\\dev\\atlas";

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  fake.settingsState = { ...fake.settingsState, taskLists: true };
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const user = { kind: "user" as const };

/** Atlas's list as `build` leaves it, then its pane opened. */
async function paneWith(build: () => void) {
  build();
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
  fireEvent.click(await screen.findByRole("button", { name: /^Tasks/ }));
  return screen.findByRole("complementary", { name: "Tasks" });
}

function phase(name: string, status: "active" | "planned" = "active") {
  return applyChange(fake.tasksState, ATLAS, { kind: "addPhase", name, status }, user, 1).phases.at(-1)!.id;
}

function item(phase: string, title: string, status: "planned" | "done" = "planned") {
  applyChange(fake.tasksState, ATLAS, { kind: "addTask", phase, title, status }, user, 1);
}

describe("7b.33 review", () => {
  test("finding 5: Move up and down go among the items shown, not past hidden ones", async () => {
    const pane = await paneWith(() => {
      const p = phase("Fixes");
      item(p, "A", "done");
      item(p, "B");
      item(p, "C");
    });
    const card = within(pane).getByRole("region", { name: "Fixes" });
    const b = await within(card).findByRole("listitem", { name: "B" });
    fireEvent.click(within(b).getByRole("button", { name: "Actions for B" }));
    // B is the first shown: done A above it is hidden.
    expect((within(b).getByRole("menuitem", { name: "Move up" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(b).getByRole("button", { name: "Actions for B" }));
    const c = within(card).getByRole("listitem", { name: "C" });
    fireEvent.click(within(c).getByRole("button", { name: "Actions for C" }));
    fireEvent.click(within(c).getByRole("menuitem", { name: "Move up" }));
    // One click puts C above B, the item shown above it.
    await waitFor(() => expect(within(card).getAllByRole("listitem").map((i) => i.getAttribute("aria-label"))).toEqual(["C", "B"]));
  });

  test("re-review RR4: Move down goes past a hidden item to below the one shown next", async () => {
    const pane = await paneWith(() => {
      const p = phase("Fixes");
      item(p, "A");
      item(p, "B", "done");
      item(p, "C");
    });
    const card = within(pane).getByRole("region", { name: "Fixes" });
    const a = await within(card).findByRole("listitem", { name: "A" });
    fireEvent.click(within(a).getByRole("button", { name: "Actions for A" }));
    fireEvent.click(within(a).getByRole("menuitem", { name: "Move down" }));
    await waitFor(() => expect(within(card).getAllByRole("listitem").map((i) => i.getAttribute("aria-label"))).toEqual(["C", "A"]));
  });

  test("re-review RR5: a filter cleared by its phase's rename stays cleared when a phase of that name comes back", async () => {
    const pane = await paneWith(() => {
      const a = phase("A");
      item(a, "In A");
      phase("B");
    });
    fireEvent.change(within(pane).getByRole("combobox", { name: "Phase" }), { target: { value: "A" } });
    const a = within(pane).getByRole("region", { name: "A" });
    fireEvent.click(within(a).getByRole("button", { name: "Actions for phase A" }));
    fireEvent.click(within(a).getByRole("menuitem", { name: "Rename" }));
    fireEvent.change(within(a).getByRole("textbox", { name: "Name of A" }), { target: { value: "A2" } });
    fireEvent.click(within(a).getByRole("button", { name: "Save" }));
    await within(pane).findByRole("region", { name: "A2" });
    // A session adds a new phase named A.
    const list = applyChange(fake.tasksState, ATLAS, { kind: "addPhase", name: "A", status: "active" }, { kind: "session", id: "s1" }, 2);
    act(() => fake.emitTasks(ATLAS, list));
    await within(pane).findByRole("region", { name: "A" });
    expect(within(pane).getByRole("region", { name: "A2" })).toBeTruthy();
    expect(within(pane).getByRole("region", { name: "B" })).toBeTruthy();
  });

  test("finding 6: a phase filter whose phase was renamed shows every phase again", async () => {
    const pane = await paneWith(() => {
      const a = phase("A");
      item(a, "In A");
      phase("B");
    });
    fireEvent.change(within(pane).getByRole("combobox", { name: "Phase" }), { target: { value: "A" } });
    await waitFor(() => expect(within(pane).queryByRole("region", { name: "B" })).toBeNull());
    const a = within(pane).getByRole("region", { name: "A" });
    fireEvent.click(within(a).getByRole("button", { name: "Actions for phase A" }));
    fireEvent.click(within(a).getByRole("menuitem", { name: "Rename" }));
    fireEvent.change(within(a).getByRole("textbox", { name: "Name of A" }), { target: { value: "A2" } });
    fireEvent.click(within(a).getByRole("button", { name: "Save" }));
    expect(await within(pane).findByRole("region", { name: "A2" })).toBeTruthy();
    expect(within(pane).getByRole("region", { name: "B" })).toBeTruthy();
  });

  test("finding 8: a count read at startup does not bring back one a list read since has cleared", async () => {
    let answer: (counts: Record<string, { phases: number; tasks: number }>) => void = () => {};
    fake.taskCounts = () => new Promise((resolve) => (answer = resolve));
    await paneWith(() => {});
    await waitFor(() => expect(useHive.getState().tasks[ATLAS]).toBeDefined());
    await act(async () => answer({ [ATLAS]: { phases: 1, tasks: 5 } }));
    expect(screen.getByRole("button", { name: /^Tasks/ }).textContent).toBe("Tasks");
  });

  test("finding 10: two phases of one name give each Move to its own entry", async () => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const pane = await paneWith(() => {
      const here = phase("Here");
      item(here, "Mover");
      phase("Fixes", "planned");
      phase("Fixes", "planned");
    });
    const mover = await within(pane).findByRole("listitem", { name: "Mover" });
    fireEvent.click(within(mover).getByRole("button", { name: "Actions for Mover" }));
    fireEvent.click(within(mover).getByRole("menuitem", { name: "Move to…" }));
    const dialog = await screen.findByRole("dialog", { name: "Move “Mover” to" });
    expect(within(dialog).getAllByRole("button", { name: /^Fixes/ })).toHaveLength(2);
    expect(errors.mock.calls.some((c) => String(c[0]).includes("same key"))).toBe(false);
  });

  test("the user's report: the Tasks pane's divider drags and steps, as the git pane's does", async () => {
    const pane = await paneWith(() => {});
    const rect = (left: number, width: number) => ({ left, right: left + width, width, top: 0, bottom: 800, height: 800, x: left, y: 0, toJSON: () => ({}) });
    vi.spyOn(pane, "getBoundingClientRect").mockReturnValue(rect(550, 450));
    vi.spyOn(pane.previousElementSibling!, "getBoundingClientRect").mockReturnValue(rect(0, 550));
    vi.spyOn(pane.parentElement!, "getBoundingClientRect").mockReturnValue(rect(0, 1000));
    const grip = within(pane).getByRole("separator", { name: "Tasks pane width" });
    // The grip stands outside the pane's left edge, as the others' do: a pane that clips its
    // overflow hides it (the user's report: the divider did not drag).
    expect(getComputedStyle(pane).overflow).not.toBe("hidden");
    const share = () => pane.style.getPropertyValue("--preview-width");
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 550 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientX: 400 });
    expect(share()).toBe("60%");
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 400 });
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("setPreviewWidth 600"))).toBe(true));
  });
});

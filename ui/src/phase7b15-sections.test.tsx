// Phase 7b.15, item 145: the Commands dialog's sections. jsdom lays nothing out, so each row and
// header is a 40 px band.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { commandDropped, groupsOf, inOrder, rowKey, sectionKey, sectionMoved } from "./chrome/commandGroups";
import { createFake, projectNotes, type Fake } from "./fake";
import type { ProjectCommand } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
const ROW = 40;
const PROJECT = "E:\\dev\\atlas";
let fake: Fake;

const cmd = (name: string, section?: string): ProjectCommand => ({
  name,
  command: `run ${name}`,
  description: "",
  ...(section === undefined ? {} : { section }),
});
const lay = (list: ProjectCommand[]) => list.map((c) => `${c.section ?? "-"}/${c.name}`);

/** free; Build: a, b; Test: c. Kept out of order, as a proposal's new command can leave them. */
const mixed = [cmd("a", "Build"), cmd("c", "Test"), cmd("free"), cmd("b", "Build")];

describe("how commands group", () => {
  test("those with none first, then each section where its first command stands", () => {
    expect(groupsOf(mixed).map((g) => [g.section, g.commands.map((c) => c.name)])).toEqual([
      [null, ["free"]],
      ["Build", ["a", "b"]],
      ["Test", ["c"]],
    ]);
    expect(groupsOf([]).length).toBe(0);
    expect(groupsOf([cmd("x", "")])[0]?.section).toBe(null);
  });

  const order = inOrder(groupsOf(mixed));

  test("a command dropped before a row joins that row's section", () => {
    expect(lay(commandDropped(order, "free", rowKey("c")))).toEqual(["Build/a", "Build/b", "Test/free", "Test/c"]);
    expect(lay(commandDropped(order, "b", rowKey("a")))).toEqual(["-/free", "Build/b", "Build/a", "Test/c"]);
  });

  test("before a header it ends the section above, at the end it ends the last", () => {
    expect(lay(commandDropped(order, "c", sectionKey("Test")))).toEqual(["-/free", "Build/a", "Build/b", "Build/c"]);
    expect(lay(commandDropped(order, "a", sectionKey("Build")))).toEqual(["-/free", "-/a", "Build/b", "Test/c"]);
    expect(lay(commandDropped(order, "free", null))).toEqual(["Build/a", "Build/b", "Test/c", "Test/free"]);
  });

  test("above the first header with no commands of none, it leaves every section", () => {
    const named = [cmd("a", "Build"), cmd("c", "Test")];
    const out = commandDropped(named, "c", sectionKey("Build"));
    expect(lay(out)).toEqual(["-/c", "Build/a"]);
    expect("section" in out[0]!).toBe(false);
  });

  test("a section left with nothing is gone, and dropping on itself changes nothing", () => {
    expect(lay(commandDropped(order, "c", rowKey("free")))).toEqual(["-/c", "-/free", "Build/a", "Build/b"]);
    expect(commandDropped(order, "a", rowKey("a"))).toBe(order);
    expect(commandDropped(order, "gone", null)).toBe(order);
    expect(commandDropped(order, "a", sectionKey("Nowhere"))).toBe(order);
  });

  test("a section moves with its commands, and the commands with none stay first", () => {
    expect(lay(sectionMoved(order, "Test", "Build"))).toEqual(["-/free", "Test/c", "Build/a", "Build/b"]);
    expect(lay(sectionMoved(order, "Build", null))).toEqual(["-/free", "Test/c", "Build/a", "Build/b"]);
  });
});

describe("the dialog", () => {
  beforeEach(() => {
    useHive.setState(initial, true);
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      const at = [...document.querySelectorAll("[data-drop]")].indexOf(this);
      const top = at < 0 ? 0 : at * ROW;
      const height = at < 0 ? 1000 : ROW;
      return { top, bottom: top + height, height, left: 0, right: 700, width: 700, x: 0, y: top, toJSON: () => ({}) } as DOMRect;
    });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  async function dialog(commands = mixed) {
    fake.notesState[PROJECT] = projectNotes("", null, { commands });
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Commands" }));
    return screen.findByRole("dialog", { name: "Commands for atlas" });
  }

  /** What the list shows, top to bottom. */
  const shown = (box: HTMLElement) =>
    [...box.querySelectorAll<HTMLElement>("[data-drop]")].map((el) => el.dataset.drop);
  const saved = () => lay(fake.notesState[PROJECT]!.commands);

  function dragTo(el: HTMLElement, from: number, y: number) {
    fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 5, clientY: from });
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 5, clientY: y });
    fireEvent.pointerUp(el, { pointerId: 1, clientX: 5, clientY: y });
  }

  test("shows the commands with none, then each header above its own", async () => {
    const box = await dialog();
    expect(shown(box)).toEqual(["row:free", "section:Build", "row:a", "row:b", "section:Test", "row:c"]);
    expect(within(box).getByRole("group", { name: "Section Build" }).textContent).toContain("2");
  });

  test("a section's commands are inset, its form too, and those with none are not", async () => {
    const box = await dialog();
    const inset = (name: string) => within(box).getByRole("group", { name: `Command ${name}` }).classList.contains("in-section");
    expect(inset("a")).toBe(true);
    expect(inset("c")).toBe(true);
    expect(inset("free")).toBe(false);
    fireEvent.click(within(box).getByRole("button", { name: "More for a" }));
    fireEvent.click(within(box).getByRole("menuitem", { name: "Edit" }));
    const form = within(box).getByRole("form", { name: "Edit a" });
    expect(form.closest("li")?.classList.contains("in-section")).toBe(true);
  });

  test("a header folds its commands and keeps that per project in the settings", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: /^Build/ }));
    expect(shown(box)).toEqual(["row:free", "section:Build", "section:Test", "row:c"]);
    expect(within(box).getByRole("button", { name: /^Build/ }).getAttribute("aria-expanded")).toBe("false");
    await waitFor(() => expect(fake.settingsState.folded[PROJECT]).toEqual(["commands:Build"]));
    fireEvent.click(within(box).getByRole("button", { name: /^Build/ }));
    expect(shown(box)).toContain("row:a");
    await waitFor(() => expect(fake.settingsState.folded[PROJECT]).toBeUndefined());
  });

  test("a section folded before opens folded", async () => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    fake.settingsState = { ...fake.settingsState, folded: { [PROJECT]: ["commands:Test"] } };
    const box = await dialog();
    expect(shown(box)).toEqual(["row:free", "section:Build", "row:a", "row:b", "section:Test"]);
  });

  test("a row's handle takes it into another section", async () => {
    const box = await dialog();
    const handle = within(box).getByRole("button", { name: "Drag free to reorder" });
    // Bands: free 0, Build 1, a 2, b 3, Test 4, c 5. Above c's middle and below Test's.
    dragTo(handle, ROW / 2, 5 * ROW + 5);
    await waitFor(() => expect(saved()).toEqual(["Build/a", "Build/b", "Test/free", "Test/c"]));
  });

  test("a section's handle moves it whole, landing only before a header", async () => {
    const box = await dialog();
    const handle = within(box).getByRole("button", { name: "Drag section Test to reorder" });
    // Over row a: the next header below is Test itself, so this first drag changes nothing.
    dragTo(handle, 4 * ROW + 20, 2 * ROW + 20);
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("setCommands")).length).toBe(0));
    dragTo(handle, 4 * ROW + 20, ROW + 5);
    await waitFor(() => expect(saved()).toEqual(["-/free", "Test/c", "Build/a", "Build/b"]));
  });

  test("a section dragged over a row lands at the next header, or the end past the last", async () => {
    const box = await dialog();
    const handle = within(box).getByRole("button", { name: "Drag section Build to reorder" });
    // Over row c, in the last section: no header follows it.
    dragTo(handle, ROW + 20, 5 * ROW);
    await waitFor(() => expect(saved()).toEqual(["-/free", "Test/c", "Build/a", "Build/b"]));
  });

  test("a section's menu moves it up and down, and has no Edit or Remove", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "More for section Build" }));
    const menu = within(box).getByRole("menu", { name: "section Build" });
    expect(within(menu).queryByRole("menuitem", { name: "Edit" })).toBeNull();
    expect(within(menu).queryByRole("menuitem", { name: "Remove" })).toBeNull();
    expect((within(menu).getByRole("menuitem", { name: "Move up" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Move down" }));
    await waitFor(() => expect(saved()).toEqual(["-/free", "Test/c", "Build/a", "Build/b"]));
  });

  test("what lands in a folded section opens it, so it does not vanish (review 7)", async () => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    fake.settingsState = { ...fake.settingsState, folded: { [PROJECT]: ["commands:Test"] } };
    const box = await dialog();
    // Bands with Test folded: free 0, Build 1, a 2, b 3, Test 4: past Test's middle is the end.
    dragTo(within(box).getByRole("button", { name: "Drag free to reorder" }), ROW / 2, 4 * ROW + 30);
    await waitFor(() => expect(saved()).toContain("Test/free"));
    await waitFor(() => expect(shown(box)).toContain("row:free"));
    await waitFor(() => expect(fake.settingsState.folded[PROJECT]).toBeUndefined());
  });

  test("a saved form's folded section opens too", async () => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    fake.settingsState = { ...fake.settingsState, folded: { [PROJECT]: ["commands:Test"] } };
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "Add command" }));
    const form = within(box).getByRole("form", { name: "New command" });
    fireEvent.change(within(form).getByLabelText("Name"), { target: { value: "one" } });
    fireEvent.change(within(form).getByLabelText("Command line"), { target: { value: "npm test" } });
    fireEvent.change(within(form).getByLabelText("Section"), { target: { value: "Test" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(shown(box)).toContain("row:one"));
  });

  test("a row's Move stays inside its section", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "More for a" }));
    const menu = within(box).getByRole("menu", { name: "Command a" });
    expect((within(menu).getByRole("menuitem", { name: "Move up" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Move down" }));
    await waitFor(() => expect(saved()).toEqual(["-/free", "Build/b", "Build/a", "Test/c"]));
    fireEvent.click(within(box).getByRole("button", { name: "More for a" }));
    const again = within(box).getByRole("menu", { name: "Command a" });
    expect((within(again).getByRole("menuitem", { name: "Move down" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("the form names a section, offers those there are, and an empty one takes it out", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "Add command" }));
    const form = within(box).getByRole("form", { name: "New command" });
    expect([...form.querySelectorAll<HTMLOptionElement>("datalist option")].map((o) => o.value)).toEqual(["Build", "Test"]);
    fireEvent.change(within(form).getByLabelText("Name"), { target: { value: "ship" } });
    fireEvent.change(within(form).getByLabelText("Command line"), { target: { value: "npm run ship" } });
    fireEvent.change(within(form).getByLabelText("Section"), { target: { value: " Ship " } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(saved()).toContain("Ship/ship"));
    fireEvent.click(within(box).getByRole("button", { name: "More for a" }));
    fireEvent.click(within(box).getByRole("menuitem", { name: "Edit" }));
    const edit = within(box).getByRole("form", { name: "Edit a" });
    expect((within(edit).getByLabelText("Section") as HTMLInputElement).value).toBe("Build");
    fireEvent.change(within(edit).getByLabelText("Section"), { target: { value: "" } });
    fireEvent.click(within(edit).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(saved()).toContain("-/a"));
  });
});

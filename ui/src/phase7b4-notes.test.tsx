// Phase 7b.4, project notes (enhancement project-notes): a Notes button in the chat's project
// header and the Focus view's bar opens a panel of the project's Markdown notes and its wiki link;
// typing is saved a moment after it stops, the link when its field is left; a Wiki button opens
// the link in the browser; the Hive view's hover card shows the notes' first lines; Esc closes the
// panel before the sheet, and a move to another project closes it.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { noteLines } from "./chrome/Notes";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const key = (name: string) => `E:\\dev\\${name}`;
const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
const saves = () => fake.calls.filter((c) => c.startsWith("setNotes"));
const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;

async function openAtlas() {
  render(<App />);
  fireEvent.click(await tile("atlas"));
  await screen.findByRole("navigation", { name: "Projects" });
}

async function openNotes() {
  fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
  return screen.findByRole("region", { name: "Notes for atlas" });
}

describe("a project's notes", () => {
  test("the Notes button opens them; typing is saved once it stops; the hover card shows the first lines", async () => {
    await openAtlas();
    expect(within(head()).getByRole("button", { name: "Notes" }).getAttribute("aria-expanded")).toBe("false");
    expect(within(head()).queryByRole("button", { name: "Wiki" })).toBeNull();
    const panel = await openNotes();
    // Empty notes open for editing, the text area focused.
    const text = within(panel).getByRole("textbox", { name: "Notes" });
    expect(document.activeElement).toBe(text);
    fireEvent.change(text, { target: { value: "## Where I am" } });
    fireEvent.change(text, { target: { value: "## Where I am\n- **rail** done\n\n- notes next\n- then search" } });
    // Not while typing may still go on.
    await new Promise((r) => setTimeout(r, 250));
    expect(saves()).toEqual([]);
    await waitFor(() => expect(saves()).toHaveLength(1));
    expect(saves()[0]).toBe(`setNotes ${key("atlas")} ${JSON.stringify("## Where I am\n- **rail** done\n\n- notes next\n- then search")} ""`);
    expect(await within(panel).findByText("Saved")).toBeDefined();
    // Esc closes the notes, then leaves the session.
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Notes for atlas" })).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(useHive.getState().view.kind).toBe("hive"));
    fireEvent.pointerEnter(await tile("atlas"));
    const lines = [...document.querySelectorAll(".hover-card .card-note")].map((n) => n.textContent);
    expect(lines).toEqual(["Where I am", "rail done", "notes next"]);
  });

  test("the wiki link is kept when its field is left, refused when it is no web address, and opens from the Wiki button", async () => {
    await openAtlas();
    const panel = await openNotes();
    const field = within(panel).getByRole("textbox", { name: "Wiki page" });
    fireEvent.change(field, { target: { value: "wiki/hive" } });
    fireEvent.blur(field);
    expect(await within(panel).findByText("wiki/hive is not an http or https address")).toBeDefined();
    expect(within(head()).queryByRole("button", { name: "Wiki" })).toBeNull();
    // Text typed while the link is half typed is saved with the link as kept.
    fireEvent.change(field, { target: { value: "https://wiki.localhost" } });
    fireEvent.change(within(panel).getByRole("textbox", { name: "Notes" }), { target: { value: "x" } });
    await waitFor(() => expect(saves().at(-1)).toBe(`setNotes ${key("atlas")} "x" ""`));
    fireEvent.change(field, { target: { value: "https://wiki.localhost/claude/projects/hive" } });
    fireEvent.keyDown(field, { key: "Enter" });
    await waitFor(() => expect(saves().at(-1)).toBe(`setNotes ${key("atlas")} "x" "https://wiki.localhost/claude/projects/hive"`));
    expect(within(panel).queryByText(/not an http or https address/)).toBeNull();
    fireEvent.click(await within(head()).findByRole("button", { name: "Wiki" }));
    expect(fake.calls).toContain("openLink https://wiki.localhost/claude/projects/hive");
    // Leaving the field with the link unchanged saves nothing more.
    const before = saves().length;
    fireEvent.blur(field);
    expect(saves().length).toBe(before);
  });

  test("a link refused right after typing does not take the typing with it", async () => {
    await openAtlas();
    const panel = await openNotes();
    fireEvent.change(within(panel).getByRole("textbox", { name: "Notes" }), { target: { value: "keep me" } });
    const field = within(panel).getByRole("textbox", { name: "Wiki page" });
    fireEvent.change(field, { target: { value: "not a link" } });
    fireEvent.blur(field);
    expect(await within(panel).findByText("not a link is not an http or https address")).toBeDefined();
    await waitFor(() => expect(saves().at(-1)).toBe(`setNotes ${key("atlas")} "keep me" ""`));
    expect(fake.notesState[key("atlas")]?.text).toBe("keep me");
  });

  test("closed before typing stops, the typing is saved", async () => {
    await openAtlas();
    const panel = await openNotes();
    fireEvent.change(within(panel).getByRole("textbox", { name: "Notes" }), { target: { value: "half a thought" } });
    fireEvent.click(within(panel).getByRole("button", { name: /^Close/ }));
    expect(screen.queryByRole("region", { name: "Notes for atlas" })).toBeNull();
    await waitFor(() => expect(saves()).toEqual([`setNotes ${key("atlas")} "half a thought" ""`]));
    // Once, not again when the wait would have run out.
    await new Promise((r) => setTimeout(r, 700));
    expect(saves()).toHaveLength(1);
  });

  test("kept notes show rendered, their links open in the browser, and Edit edits them", async () => {
    fake.notesState = { [key("atlas")]: { text: "See [the plan](https://wiki.localhost/plan).", link: "https://wiki.localhost/hive" } };
    await openAtlas();
    const panel = await openNotes();
    expect(within(panel).queryByRole("textbox", { name: "Notes" })).toBeNull();
    expect((within(panel).getByRole("textbox", { name: "Wiki page" }) as HTMLInputElement).value).toBe("https://wiki.localhost/hive");
    fireEvent.click(within(panel).getByRole("link", { name: "the plan" }));
    expect(fake.calls).toContain("openLink https://wiki.localhost/plan");
    fireEvent.click(within(panel).getByRole("button", { name: "Edit" }));
    expect((within(panel).getByRole("textbox", { name: "Notes" }) as HTMLTextAreaElement).value).toBe("See [the plan](https://wiki.localhost/plan).");
    // Done with typing waiting saves it at once.
    fireEvent.change(within(panel).getByRole("textbox", { name: "Notes" }), { target: { value: "Plan changed." } });
    fireEvent.click(within(panel).getByRole("button", { name: "Done" }));
    expect(saves()).toEqual([`setNotes ${key("atlas")} "Plan changed." "https://wiki.localhost/hive"`]);
    expect(await within(panel).findByText("Plan changed.")).toBeDefined();
  });

  test("Esc closes the notes before the sheet over the conversation", async () => {
    await openAtlas();
    act(() => useHive.getState().openSheet({ session: "atlas-s0", kind: "calls", view: "table" }));
    await openNotes();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Notes for atlas" })).toBeNull();
    expect(useHive.getState().sheet).not.toBeNull();
  });

  test("belong to their project: moving to another closes them", async () => {
    await openAtlas();
    await openNotes();
    const rail = screen.getByRole("navigation", { name: "Projects" });
    fireEvent.click(within(rail).getByRole("button", { name: /^beacon\b/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ project: key("beacon") }));
    expect(useHive.getState().notesOpen).toBeNull();
    expect(screen.queryByRole("region", { name: /^Notes for/ })).toBeNull();
  });

  test("the Focus view's bar opens them too", async () => {
    fake.notesState = { [key("cinder")]: { text: "", link: "https://wiki.localhost/cinder" } };
    render(<App />);
    fireEvent.keyDown(await tile("cinder"), { key: "f" });
    const bar = (await screen.findByRole("heading", { name: "cinder", level: 1 })).closest(".focus-bar") as HTMLElement;
    fireEvent.click(within(bar).getByRole("button", { name: "Wiki" }));
    expect(fake.calls).toContain("openLink https://wiki.localhost/cinder");
    fireEvent.click(within(bar).getByRole("button", { name: "Notes" }));
    expect(await screen.findByRole("region", { name: "Notes for cinder" })).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Notes for cinder" })).toBeNull();
    expect(useHive.getState().view.kind).toBe("focus");
  });
});

describe("a glance at the notes", () => {
  test("is their first three lines with something in them, without Markdown marks", () => {
    expect(noteLines("# Title\n\n> quoted\n- [x] done *well*\n1. first\n2. second")).toEqual(["Title", "quoted", "done well"]);
    expect(noteLines("   \n\n")).toEqual([]);
    expect(noteLines(undefined)).toEqual([]);
  });
});

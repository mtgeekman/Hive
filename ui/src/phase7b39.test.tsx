// Phase 7b.39 in the UI. Start in project, from a chat's reply, can make a new project: pick a
// folder, as Add project does, and the session opens there with the reply in its box, unsent
// (the user's request of 2026-12-03).

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { CHAT_DEFAULT, createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(cleanup);

/** A chat on screen, Start in project's picker open on its newest reply. */
async function pickerOpen() {
  const now = Date.now();
  fake.state.chat = {
    folder: CHAT_DEFAULT,
    folders: [
      {
        key: CHAT_DEFAULT,
        path: CHAT_DEFAULT,
        lastActiveMs: now,
        sessions: [{ id: "chat-new", title: "Plan a recipe app", lastPrompt: null, modifiedMs: now, live: "notLive" }],
        live: 0,
        busy: 0,
        unsaved: 0,
      },
    ],
  };
  render(<App />);
  await findTile("cinder");
  act(() => useHive.getState().openSession(CHAT_DEFAULT, "chat-new"));
  await screen.findByRole("heading", { name: "Chat" });
  fireEvent.click((await screen.findAllByRole("button", { name: "Message actions" })).at(-1)!);
  fireEvent.click(screen.getByRole("menuitem", { name: "Start in project..." }));
  return screen.getByRole("dialog", { name: "Start in project" });
}

describe("7b.39: Start in project makes a new project", () => {
  test("New project picks a folder and opens a session there with the reply in its box", async () => {
    const picker = await pickerOpen();
    fake.live.folder = "E:\\dev\\brand-new";
    await act(async () => {
      fireEvent.click(within(picker).getByRole("button", { name: "New project..." }));
    });
    expect(fake.calls).toContain("pickFolder");
    expect(screen.queryByRole("dialog", { name: "Start in project" })).toBeNull();
    const view = useHive.getState().view;
    expect(view).toMatchObject({ kind: "session", project: "E:\\dev\\brand-new" });
    if (view.kind !== "session") return;
    expect(useHive.getState().drafts[view.session]?.cwd).toBe("E:\\dev\\brand-new");
    expect(useHive.getState().fromChat[view.session]).toBe("chat-new");
    const box = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: "Message" });
    expect(box.value.length).toBeGreaterThan(0);
    expect(fake.calls.some((c) => c.startsWith("send "))).toBe(false);
  });

  test("a folder that is already a project starts there, as picking it from the list does", async () => {
    const picker = await pickerOpen();
    // Windows's own spelling may differ in case from the tile's.
    fake.live.folder = "e:\\DEV\\Cinder";
    await act(async () => {
      fireEvent.click(within(picker).getByRole("button", { name: "New project..." }));
    });
    expect(useHive.getState().view).toMatchObject({ kind: "session", project: "E:\\dev\\cinder" });
  });

  test("the folder picker cancelled leaves the dialog open", async () => {
    const picker = await pickerOpen();
    fake.live.folder = null;
    await act(async () => {
      fireEvent.click(within(picker).getByRole("button", { name: "New project..." }));
    });
    expect(screen.getByRole("dialog", { name: "Start in project" })).toBeDefined();
    expect(useHive.getState().view).toMatchObject({ kind: "session", session: "chat-new" });
  });

  test("a chat's folder is refused, as a chat is no project", async () => {
    const picker = await pickerOpen();
    fake.live.folder = CHAT_DEFAULT;
    await act(async () => {
      fireEvent.click(within(picker).getByRole("button", { name: "New project..." }));
    });
    expect(useHive.getState().error).toContain("chat");
    expect(useHive.getState().view).toMatchObject({ kind: "session", session: "chat-new" });
  });

  test("Save to project notes offers no new project", async () => {
    await pickerOpen();
    act(() => useHive.getState().closeChatHandoff());
    fireEvent.click((await screen.findAllByRole("button", { name: "Message actions" })).at(-1)!);
    fireEvent.click(screen.getByRole("menuitem", { name: "Save to project notes..." }));
    const notes = screen.getByRole("dialog", { name: "Save to project notes" });
    expect(within(notes).queryByRole("button", { name: "New project..." })).toBeNull();
  });
});

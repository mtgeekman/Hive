// Phase 7b.1, the sheet over the conversation: a changed file in the right panel opens that
// file's edits from the session, as the chat's own diff rows, oldest first; Esc and Close take it
// away, and it belongs to the session it was opened in.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

/** Opens cinder's newest session and its first changed file's edits. */
async function openEdits() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^cinder,/ }));
  await screen.findByText("Reply 119");
  const file = await screen.findByRole("button", { name: /: see its edits$/ });
  fireEvent.click(file);
  return screen.findByRole("region", { name: /^Edits to / });
}

describe("a changed file's edits", () => {
  test("open in the sheet as the chat's diff rows, oldest first", async () => {
    const sheet = await openEdits();
    expect(fake.calls.filter((c) => c.startsWith("fileEdits"))).toHaveLength(1);
    const note = await within(sheet).findByText(/edits?, oldest first$/);
    const count = Number(note.textContent!.split(" ")[0]);
    expect(count).toBeGreaterThan(0);
    // Each edit is the chat's own edit row: its name, its file, and its diff.
    expect(within(sheet).getAllByRole("button", { name: /^Edit / })).toHaveLength(count);
    expect(sheet.querySelectorAll(".diff").length).toBe(count);
    // The conversation stays under it.
    expect(screen.getByRole("region", { name: "Conversation" })).toBeDefined();
  });

  test("Esc closes the sheet first; the next Esc goes back to the hive", async () => {
    await openEdits();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("region", { name: /^Edits to / })).toBeNull());
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useHive.getState().view.kind).toBe("hive");
  });

  test("Close closes it, and it shows only over the session it was opened in", async () => {
    const sheet = await openEdits();
    fireEvent.click(within(sheet).getByRole("button", { name: /Close/ }));
    expect(screen.queryByRole("region", { name: /^Edits to / })).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: /: see its edits$/ }));
    await screen.findByRole("region", { name: /^Edits to / });
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(screen.queryByRole("region", { name: /^Edits to / })).toBeNull());
  });
});

// Phase 7b.1, the sheet over the conversation: a changed file in the right panel opens that
// file's edits from the session, as the chat's own diff rows, oldest first; Esc and Close take it
// away, and it belongs to the session it was opened in. A side job opens there too: a subagent's
// own transcript as a conversation, a shell's output as it grows; a skill does not open.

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

/** Opens cinder's newest session; its right panel lists a skill, a subagent and a shell. */
async function openCinder() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^cinder,/ }));
  await screen.findByText("Reply 119");
}

describe("a side job", () => {
  test("a subagent opens as a conversation of its own", async () => {
    await openCinder();
    fireEvent.click(await screen.findByRole("button", { name: /^Explore: see what it is doing$/ }));
    const sheet = await screen.findByRole("region", { name: /^subagent Explore$/ });
    expect(within(sheet).getByText("Subagent")).toBeDefined();
    expect(await within(sheet).findByText(/^The task given to /)).toBeDefined();
    expect(within(sheet).getByText("Working on it.")).toBeDefined();
    expect(fake.calls.filter((c) => c.startsWith("openAgent"))).toHaveLength(1);
  });

  test("a running shell shows its output, and what it adds", async () => {
    await openCinder();
    fireEvent.click(await screen.findByRole("button", { name: /^cargo test --watch: see what it is doing$/ }));
    const sheet = await screen.findByRole("region", { name: /^background shell cargo test --watch$/ });
    expect(await within(sheet).findByText(/build started/)).toBeDefined();
    await waitFor(() => expect(within(sheet).getByText(/step \d+/)).toBeDefined(), { timeout: 3000 });
    const reads = fake.calls.filter((c) => c.startsWith("taskOutput"));
    expect(reads[0]).toMatch(/ end$/);
    expect(reads[1]).toMatch(/ \d+$/);
  });

  test("a skill runs in the session itself, so it does not open", async () => {
    await openCinder();
    await screen.findByRole("button", { name: /^Explore: see what it is doing$/ });
    expect(screen.queryByRole("button", { name: /^doc-reconcile: see what it is doing$/ })).toBeNull();
    expect(screen.getByText("doc-reconcile")).toBeDefined();
  });

  test("the Focus view's row opens the session with the job in its sheet", async () => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    render(<App />);
    // F on a tile opens its Focus view, with its newest session selected.
    fireEvent.keyDown(await screen.findByRole("button", { name: /^cinder,/ }), { key: "f" });
    const panel = await screen.findByRole("complementary", { name: "Selected session" });
    const row = await within(panel).findByRole("button", { name: /^Explore: see what it is doing$/ });
    fireEvent.click(row);
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    expect(useHive.getState().sheet?.kind).toBe("job");
    expect(await screen.findByRole("region", { name: /^subagent Explore$/ })).toBeDefined();
  });
});

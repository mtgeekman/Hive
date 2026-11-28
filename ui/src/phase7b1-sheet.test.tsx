// Phase 7b.1, the sheet over the conversation: a changed file in the right panel opens that
// file's edits from the session, as the chat's own diff rows, oldest first; Esc and Close take it
// away, and it belongs to the session it was opened in. A side job opens there too: a subagent's
// own transcript as a conversation, a shell's output as it grows (and, since Phase 7b.3, what a
// skill did: phase7b3-skill.test.tsx).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { modelOf } from "./chat/Sheet";
import chatCss from "./chat/chat.css?raw";
import type { Item } from "./generated/core";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile, markRunning } from "./testTiles";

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
  fireEvent.click(await findTile("cinder"));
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

/** Opens cinder's newest session; its right panel lists a skill and a subagent, and it holds a shell. */
async function openCinder() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
}

describe("a subagent's model", () => {
  const reply = (id: string, model: string | null, apiError: string | null = null): Item => ({
    id,
    pos: 0,
    time: null,
    abandoned: false,
    body: { kind: "reply", model, apiError, blocks: [] },
  });

  test("is its newest reply's, past an error and a synthetic reply", () => {
    expect(modelOf([reply("a", "one"), reply("b", "two"), reply("c", "<synthetic>"), reply("d", "three", "failed")])).toBe("two");
    expect(modelOf([])).toBeNull();
    expect(modelOf(undefined)).toBeNull();
  });

  test("is found without reading every row (review finding 7)", () => {
    const rows = Array.from({ length: 1000 }, (_, i) => reply(`r${i}`, "one"));
    let read = 0;
    const counted = new Proxy(rows, {
      get(target, key, receiver) {
        if (typeof key === "string" && /^[0-9]+$/.test(key)) read += 1;
        return Reflect.get(target, key, receiver) as unknown;
      },
    });
    expect(modelOf(counted)).toBe("one");
    expect(read).toBeLessThan(5);
  });
});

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

  test("its head says the model it runs on (item 64), and its rows start with the job (item 66)", async () => {
    await openCinder();
    fireEvent.click(await screen.findByRole("button", { name: /^Explore: see what it is doing$/ }));
    const sheet = await screen.findByRole("region", { name: /^subagent Explore$/ });
    await within(sheet).findByText("Working on it.");
    // The rows tell the sheet whose they are in an effect after they draw, so the model comes a
    // moment after them: waited for, not read at once (it raced on a loaded runner, pipeline 929).
    expect(await within(sheet).findByText("claude-haiku-5-5", { selector: ".sheet-state" })).toBeDefined();
    expect(sheet.querySelector(".chat-start")?.textContent).toMatch(/^Explore: /);
    // A long one stays on its line, whole on hover (review finding 10).
    expect(sheet.querySelector(".chat-start")?.getAttribute("title")).toMatch(/^Explore: /);
    expect(/\.chat-start \{[^}]*text-overflow: ellipsis/.test(chatCss)).toBe(true);
    expect(within(sheet).queryByText("The start of this session")).toBeNull();
  });

  test("the model goes with the sheet that showed it", async () => {
    await openCinder();
    fireEvent.click(await screen.findByRole("button", { name: /^Explore: see what it is doing$/ }));
    const sheet = await screen.findByRole("region", { name: /^subagent Explore$/ });
    await within(sheet).findByText("Working on it.");
    fireEvent.click(within(sheet).getByRole("button", { name: /Close/ }));
    fireEvent.click(await screen.findByRole("button", { name: /: see its edits$/ }));
    const edits = await screen.findByRole("region", { name: /^Edits to / });
    expect(within(edits).queryByText("claude-haiku-5-5", { selector: ".sheet-state" })).toBeNull();
  });

  test("a running shell shows its output, and what it adds", async () => {
    await openCinder();
    markRunning("cinder-s0");
    // Its row in the conversation opens it; the panel lists no shells (item 173).
    const job = await waitFor(() => {
      const found = useHive.getState().facts["cinder-s0"]?.jobs.find((j) => j.kind === "shell");
      expect(found).toBeDefined();
      return found!;
    });
    act(() => useHive.getState().openSheet({ session: "cinder-s0", kind: "job", job }));
    const sheet = await screen.findByRole("region", { name: /^background shell cargo test --watch$/ });
    expect(await within(sheet).findByText(/build started/)).toBeDefined();
    await waitFor(() => expect(within(sheet).getByText(/step \d+/)).toBeDefined(), { timeout: 3000 });
    const reads = fake.calls.filter((c) => c.startsWith("taskOutput"));
    expect(reads[0]).toMatch(/ end$/);
    expect(reads[1]).toMatch(/ \d+$/);
  });

  test("a skill opens too, since Phase 7b.3", async () => {
    await openCinder();
    fireEvent.click(await screen.findByRole("button", { name: /^doc-reconcile: see what it is doing$/ }));
    expect(await screen.findByRole("region", { name: /^skill doc-reconcile$/ })).toBeDefined();
  });

  test("the Focus view's row opens the session with the job in its sheet", async () => {
    fake = createFake({ now: Date.now() });
    setIpc(fake);
    render(<App />);
    // F on a tile opens its Focus view, with its newest session selected.
    fireEvent.keyDown(await findTile("cinder"), { key: "f" });
    const panel = await screen.findByRole("complementary", { name: "Selected session" });
    const row = await within(panel).findByRole("button", { name: /^Explore: see what it is doing$/ });
    fireEvent.click(row);
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    expect(useHive.getState().sheet?.kind).toBe("job");
    expect(await screen.findByRole("region", { name: /^subagent Explore$/ })).toBeDefined();
  });
});

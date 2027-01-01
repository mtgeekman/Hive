// Phase 7b.2, the composer's history (enhancement composer-history; decided 2026-10-23: this
// session's own messages): Up brings back what the user sent, newest first, as a shell does; Down
// goes forward again and past the newest back to the draft; Esc puts the draft back; a typed
// slash command is in it too.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { history } from "./chat/live";
import { createFake, type Fake } from "./fake";
import type { Item, LiveState, SessionPage } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const prompt = (id: string, pos: number, text: string, source: string | null = null): Item => ({
  id,
  pos,
  time: null,
  abandoned: false,
  body: { kind: "prompt", text, attachments: [], queued: false, source },
});
const reply = (id: string, pos: number): Item => ({
  id,
  pos,
  time: null,
  abandoned: false,
  body: { kind: "reply", model: "claude-test", apiError: null, blocks: [{ kind: "text", text: `Reply at ${pos}` }] },
});
const command = (id: string, pos: number, name: string, args: string): Item => ({
  id,
  pos,
  time: null,
  abandoned: false,
  body: { kind: "command", name, args, output: null, errors: null, source: null },
});

const ITEMS: Item[] = [
  prompt("line:p1", 0, "first"),
  reply("reply:r1", 1000),
  command("command:c1", 2000, "/model", "haiku"),
  prompt("line:p2", 3000, "second\nline two"),
  reply("reply:r2", 4000),
];

describe("what the history holds", () => {
  test("messages on their way, then the session's messages and typed commands, newest first", () => {
    const on = (uuid: string, text: string) => ({ uuid, text, attachments: 0, joinedTurn: false });
    const sent = { sent: [on("u-1", "sent first"), on("u-2", "just sent")] } as unknown as LiveState;
    expect(history(ITEMS, undefined)).toEqual(["second\nline two", "/model haiku", "first"]);
    expect(history(ITEMS, sent)).toEqual(["just sent", "sent first", "second\nline two", "/model haiku", "first"]);
    // One whose row is above the rows loaded comes after them, being older (7b.54 review finding 1).
    const above = sent.sent.find((m) => m.text === "sent first")!.uuid;
    expect(history(ITEMS, sent, [above])).toEqual(["just sent", "second\nline two", "/model haiku", "first", "sent first"]);
  });

  test("a message sent twice in a row is there once; an abandoned one is still the user's", () => {
    const again = [...ITEMS, prompt("line:p3", 5000, "second\nline two"), { ...prompt("line:p4", 6000, "rewound"), abandoned: true }];
    expect(history(again, undefined)).toEqual(["rewound", "second\nline two", "/model haiku", "first"]);
  });

  test("a message with only attachments, or only spaces, is not", () => {
    expect(history([prompt("line:p1", 0, "  "), prompt("line:p2", 1000, "kept")], undefined)).toEqual(["kept"]);
  });
});

/** Opens cinder's newest session on `items`; returns the composer. */
async function composer(items: Item[] = ITEMS) {
  fake = createFake({ now: Date.now() });
  const page: SessionPage = { session: "cinder-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply at 4000");
  return screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
}

const key = (box: HTMLTextAreaElement, k: string) => fireEvent.keyDown(box, { key: k });
const type = (box: HTMLTextAreaElement, text: string) => fireEvent.change(box, { target: { value: text } });

describe("Up and Down in the composer", () => {
  test("Up brings back the newest message, then each one before it, and stops at the oldest", async () => {
    const box = await composer();
    key(box, "ArrowUp");
    expect(box.value).toBe("second\nline two");
    // A message of several lines: Up goes on through the history, not up its lines.
    key(box, "ArrowUp");
    expect(box.value).toBe("/model haiku");
    key(box, "ArrowUp");
    expect(box.value).toBe("first");
    key(box, "ArrowUp");
    expect(box.value).toBe("first");
  });

  test("Down goes forward, and past the newest gives the draft back", async () => {
    const box = await composer();
    type(box, "a draft");
    key(box, "ArrowUp");
    key(box, "ArrowUp");
    expect(box.value).toBe("/model haiku");
    key(box, "ArrowDown");
    expect(box.value).toBe("second\nline two");
    key(box, "ArrowDown");
    expect(box.value).toBe("a draft");
    // Not browsing, Down is the textarea's own.
    key(box, "ArrowDown");
    expect(box.value).toBe("a draft");
  });

  test("Esc gives the draft back and goes no further", async () => {
    const box = await composer();
    type(box, "a draft");
    key(box, "ArrowUp");
    const esc = fireEvent.keyDown(box, { key: "Escape" });
    expect(box.value).toBe("a draft");
    expect(esc).toBe(false);
    expect(screen.getByRole("textbox", { name: "Message" })).toBe(box);
  });

  test("Up on a later line of the draft is the textarea's own", async () => {
    const box = await composer();
    type(box, "one\ntwo");
    box.setSelectionRange(6, 6);
    key(box, "ArrowUp");
    expect(box.value).toBe("one\ntwo");
    // On its first line, Up goes to the history, and the draft comes back after.
    box.setSelectionRange(1, 1);
    key(box, "ArrowUp");
    expect(box.value).toBe("second\nline two");
    key(box, "ArrowDown");
    expect(box.value).toBe("one\ntwo");
  });

  test("a message brought back and edited is the draft", async () => {
    const box = await composer();
    key(box, "ArrowUp");
    type(box, "second, edited");
    key(box, "ArrowUp");
    expect(box.value).toBe("second\nline two");
    key(box, "ArrowDown");
    expect(box.value).toBe("second, edited");
  });

  test("a message just sent is the first Up brings back", async () => {
    const box = await composer();
    type(box, "just sent");
    await act(async () => void fireEvent.keyDown(box, { key: "Enter" }));
    expect(box.value).toBe("");
    key(box, "ArrowUp");
    expect(box.value).toBe("just sent");
  });

  test("a session with nothing sent leaves Up alone", async () => {
    const box = await composer([reply("reply:r1", 0), reply("reply:r2", 4000)]);
    // The composer keeps a session's text across tabs, and so across these tests.
    type(box, "");
    key(box, "ArrowUp");
    expect(box.value).toBe("");
  });
});

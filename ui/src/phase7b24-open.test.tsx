// Phase 7b.24, item 245: Open on a SendMessage row that resumed a subagent opens that subagent's
// side job, its whole transcript, as Open on the Agent row does.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { Item, SessionPage, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile, showEveryCall } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  showEveryCall(fake);
});

afterEach(() => cleanup());

const at = (s: number) => new Date(Date.UTC(2026, 10, 4, 10, 0, 0) + s * 1000).toISOString();
const preview = (text: string, offset: number) => ({ text, fullLen: text.length, source: { offset, len: 10, block: 0 } });

function tool(id: string, name: string, extra: Partial<ToolCall>): ToolCall & { kind: "tool" } {
  return {
    kind: "tool",
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: at(0),
    input: preview('{"command":"ls"}', 100),
    result: { text: preview("done", 600), isError: false, images: [], time: at(1), detail: null, launched: false, task: null },
    reports: [],
    ...extra,
  };
}

async function openWith(calls: (ToolCall & { kind: "tool" })[]) {
  const items: Item[] = [{ id: "reply:x", pos: 0, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks: calls } }];
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  fake.toolCall = async (s, id) => {
    fake.calls.push(`toolCall ${s} ${id}`);
    return structuredClone(calls.find((c) => c.id === id)!);
  };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

const agent = () => tool("t1", "Agent", { subject: "map callers", agent: "Explore", job: "agent", jobState: "done", background: true, input: preview('{"prompt":"Find them"}', 100) });
const resume = (resumedCall?: string) =>
  tool("t2", "SendMessage", { input: preview('{"to":"a1","message":"go on"}', 200), ...(resumedCall === undefined ? {} : { resumedCall }) });

describe("item 245: Open on a SendMessage row", () => {
  test("that resumed a subagent opens the subagent's side job", async () => {
    const conversation = await openWith([agent(), resume("t1")]);
    expect(within(conversation).queryByRole("button", { name: "Open SendMessage in the inspector" })).toBeNull();
    const opens = within(conversation).getAllByRole("button", { name: /^See what .* did$/ });
    fireEvent.click(opens[opens.length - 1]!);
    const sheet = useHive.getState().sheet;
    expect(sheet).toMatchObject({ kind: "job", job: { id: "t1" }, callName: "Agent" });
  });

  test("that resumed none still opens the call", async () => {
    const conversation = await openWith([agent(), resume()]);
    expect(within(conversation).getByRole("button", { name: "Open SendMessage in the inspector" })).toBeDefined();
  });
});

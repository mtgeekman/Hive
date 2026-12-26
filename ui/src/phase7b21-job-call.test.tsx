// Phase 7b.21 item 198: Open on a tool call's row inside a side job's transcript showed the main
// session instead of the call. The rows of a subagent's transcript are kept under its own id, and
// Open filed the call's sheet under that id, which is not the session on screen, so the chat
// dropped the sheet. The call now opens in the same sheet, read from the subagent's transcript,
// with Back to the side job.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { Item, ReplyBlock, SessionPage, ToolCall } from "./generated/core";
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

const preview = (text: string) => ({ text, fullLen: text.length, source: { offset: 500, len: 10, block: 0 } });

function tool(id: string, name: string, extra: Partial<ToolCall>): ReplyBlock {
  return {
    kind: "tool",
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: "2026-10-19T10:00:00.000Z",
    input: preview('{"command":"cargo test"}'),
    result: {
      text: preview("ok"),
      isError: false,
      images: [],
      time: "2026-10-19T10:00:04.200Z",
      detail: null,
      launched: false,
      task: null,
    },
    reports: [],
    ...extra,
  };
}

function reply(id: string, pos: number, blocks: ReplyBlock[]): Item {
  return { id, pos, time: null, abandoned: false, body: { kind: "reply", model: "claude-test", apiError: null, blocks } };
}

/** atlas's latest session, holding one Explore subagent whose own transcript ran `cargo test`. */
async function openExplore() {
  const page: SessionPage = {
    session: "atlas-s0",
    items: [
      reply("reply:j", 0, [
        tool("t1", "Agent", { subject: "map callers", agent: "Explore", job: "agent", jobState: "done" }),
        tool("m1", "Read", { subject: "src/main.rs" }),
      ]),
    ],
    more: false,
    complete: true,
  };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  const openAgent = fake.openAgent.bind(fake);
  fake.openAgent = async (session, job) => {
    const own = await openAgent(session, job);
    const items = [...own.items, reply(`${own.session}:r2`, 2000, [tool("a1", "Bash", { subject: "cargo test" })])];
    return { ...own, items };
  };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  const conversation = await screen.findByRole("region", { name: "Conversation" });
  fireEvent.click(within(conversation).getByRole("button", { name: /^Started Explore as a side job/ }));
  return screen.findByRole("region", { name: "subagent Explore" });
}

describe("item 198: a call opened inside a side job's transcript", () => {
  test("opens in the sheet over the same session, read from the subagent's transcript", async () => {
    const sheet = await openExplore();
    fireEvent.click(await within(sheet).findByRole("button", { name: "Open Bash in the inspector" }));
    expect(await screen.findByRole("region", { name: "Tool call Bash" })).toBeDefined();
    expect(useHive.getState().view).toMatchObject({ kind: "session", session: "atlas-s0" });
    expect(useHive.getState().sheet).toMatchObject({ session: "atlas-s0", kind: "call", call: "a1", of: "agent:t1" });
    // The inspector reads the call from the subagent's transcript, where it is.
    await waitFor(() => expect(fake.calls).toContain("toolCall agent:t1 a1"));
    expect(fake.calls).not.toContain("toolCall atlas-s0 a1");
  });

  test("Back to the side job returns to the subagent's transcript", async () => {
    const sheet = await openExplore();
    fireEvent.click(await within(sheet).findByRole("button", { name: "Open Bash in the inspector" }));
    fireEvent.click(await screen.findByRole("button", { name: "Back to the side job" }));
    expect(await screen.findByRole("region", { name: "subagent Explore" })).toBeDefined();
    // The job keeps its own call's name, not the row's, so "Open the call" opens the Agent call.
    await waitFor(() => expect(useHive.getState().sheet).toMatchObject({ session: "atlas-s0", kind: "job", job: { id: "t1" }, callName: "Agent" }));
    expect(screen.getByRole("button", { name: "Open the call" })).toBeDefined();
  });

  test("a call in the session's own conversation opens as before", async () => {
    await openExplore();
    fireEvent.click(screen.getByRole("button", { name: "Close Esc" }));
    const conversation = screen.getByRole("region", { name: "Conversation" });
    fireEvent.click(within(conversation).getByRole("button", { name: "Open Read in the inspector" }));
    await waitFor(() => expect(useHive.getState().sheet).toMatchObject({ session: "atlas-s0", kind: "call", call: "m1" }));
    expect(useHive.getState().sheet).not.toHaveProperty("of");
  });
});

// 7b.22 item 221, what item 198 left unswept: Open on a side job's row inside a subagent's own
// transcript filed the job under the transcript's id, so the sheet dropped it.
describe("item 221: a side job opened inside a subagent's transcript", () => {
  async function openNested() {
    const page: SessionPage = {
      session: "atlas-s0",
      items: [reply("reply:j", 0, [tool("t1", "Agent", { subject: "map callers", agent: "Explore", job: "agent", jobState: "done" })])],
      more: false,
      complete: true,
    };
    const open = fake.openSession.bind(fake);
    fake.openSession = async (s) => {
      await open(s);
      return page;
    };
    const openAgent = fake.openAgent.bind(fake);
    fake.openAgent = async (session, job) => {
      const own = await openAgent(session, job);
      if (session !== "atlas-s0") return own;
      const nested = tool("a2", "Agent", { subject: "look deeper", agent: "Deep", job: "agent", jobState: "done" });
      return { ...own, items: [...own.items, reply(`${own.session}:r2`, 2000, [nested])] };
    };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    const conversation = await screen.findByRole("region", { name: "Conversation" });
    fireEvent.click(within(conversation).getByRole("button", { name: /^Started Explore as a side job/ }));
    return screen.findByRole("region", { name: "subagent Explore" });
  }

  test("opens in the sheet over the same session, read from the subagent's transcript", async () => {
    const sheet = await openNested();
    fireEvent.click(await within(sheet).findByRole("button", { name: /^Started Deep as a side job/ }));
    expect(await screen.findByRole("region", { name: "subagent Deep" })).toBeDefined();
    expect(useHive.getState().view).toMatchObject({ kind: "session", session: "atlas-s0" });
    expect(useHive.getState().sheet).toMatchObject({ session: "atlas-s0", kind: "job", job: { id: "a2" }, of: "agent:t1" });
    // Read from the subagent's transcript, where its row is.
    await waitFor(() => expect(fake.calls).toContain("openAgent agent:t1 a2"));
  });
});

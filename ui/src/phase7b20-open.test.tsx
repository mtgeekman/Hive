// Phase 7b.20 item 185: Open on an agent's or a skill's row in the conversation opens its side
// job's page, as the side job's own row does; the call that started it is one step on, from that
// page, and Back returns.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { Item, SessionPage, ToolCall } from "./generated/core";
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

const agent = () => tool("t1", "Agent", { subject: "map callers", agent: "Explore", job: "agent", jobState: "done", input: preview('{"prompt":"Find them"}', 100) });
const skill = () => tool("s1", "Skill", { subject: "code-review", input: preview('{"skill":"code-review"}', 100) });

describe("item 185: Open on an agent's row", () => {
  test("opens the side job's page, not the call in the inspector", async () => {
    const conversation = await openWith([agent()]);
    const row = within(conversation).getByText("map callers").closest(".job-row") as HTMLElement;
    expect(within(row).queryByRole("button", { name: "Open Agent in the inspector" })).toBeNull();
    const open = within(row).getByRole("button", { name: "See what Explore did" });
    expect(open.textContent).toBe("Open");
    fireEvent.click(open);
    expect(await screen.findByRole("region", { name: "subagent Explore" })).toBeDefined();
  });

  test("the page reaches the call, and Back returns to the page", async () => {
    const conversation = await openWith([agent()]);
    const row = within(conversation).getByText("map callers").closest(".job-row") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: "See what Explore did" }));
    const page = await screen.findByRole("region", { name: "subagent Explore" });
    fireEvent.click(within(page).getByRole("button", { name: "Open the call" }));
    const inspector = await screen.findByRole("region", { name: "Tool call Agent" });
    expect(within(inspector).getByText("Find them")).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Back to the side job" }));
    expect(await screen.findByRole("region", { name: "subagent Explore" })).toBeDefined();
  });

  test("the row's own click opens the page with the same way to the call", async () => {
    const conversation = await openWith([agent()]);
    fireEvent.click(within(conversation).getByRole("button", { name: /^Started Explore as a side job/ }));
    const page = await screen.findByRole("region", { name: "subagent Explore" });
    expect(within(page).getByRole("button", { name: "Open the call" })).toBeDefined();
  });
});

describe("item 185: Open on a skill's row", () => {
  test("is the row's one Open, and opens what the skill did", async () => {
    const conversation = await openWith([skill()]);
    const row = within(conversation).getByText("code-review").closest(".tool") as HTMLElement;
    expect(within(row).queryByRole("button", { name: "Open Skill in the inspector" })).toBeNull();
    expect(within(row).queryByText("Steps")).toBeNull();
    const open = within(row).getByRole("button", { name: "See what code-review did" });
    expect(open.textContent).toBe("Open");
    fireEvent.click(open);
    const page = await screen.findByRole("region", { name: "skill code-review" });
    fireEvent.click(within(page).getByRole("button", { name: "Open the call" }));
    expect(await screen.findByRole("region", { name: "Tool call Skill" })).toBeDefined();
  });
});

describe("item 185 leaves the rest as it was", () => {
  test("a background shell's row still opens its call", async () => {
    const conversation = await openWith([tool("b1", "Bash", { subject: "npm run dev", job: "shell", background: true, jobState: "started" })]);
    const row = within(conversation).getByText(/a background shell/).closest(".job-row") as HTMLElement;
    expect(within(row).getByRole("button", { name: "Open Bash in the inspector" })).toBeDefined();
  });

  test("a plain call's row still opens the call", async () => {
    const conversation = await openWith([tool("p1", "Bash", { subject: "ls" })]);
    fireEvent.click(within(conversation).getByRole("button", { name: "Open Bash in the inspector" }));
    expect(await screen.findByRole("region", { name: "Tool call Bash" })).toBeDefined();
  });

  test("a side job opened from the panel has no call to go to, so no button for one", async () => {
    await openWith([agent()]);
    useHive.getState().openSheet({ session: "atlas-s0", kind: "job", job: { id: "t1", kind: "agent", name: "Explore", detail: "map callers", state: "done", started: at(0), ended: at(1), task: null } });
    const page = await screen.findByRole("region", { name: "subagent Explore" });
    expect(within(page).queryByRole("button", { name: "Open the call" })).toBeNull();
  });
});
